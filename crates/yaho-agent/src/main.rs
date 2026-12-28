//! Runs in the user's session and opens the window. Two kinds of programs ask for it:
//! polkit over D-Bus (apps, system settings) and pam_yaho over a socket (sudo).
//! It has no rights of its own: whether a login succeeds is decided by root's side.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::zvariant::{OwnedValue, Value};

const PATH: &str = "/yaho/agent";
/// Changed only for tests, and only when building.
const TEST: Option<&str> = option_env!("YAHO_TEST_DIR");

/// One window at a time, whoever asks.
static SCREEN: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn uid() -> u32 {
    // SAFETY: only reads a number.
    unsafe { libc::getuid() }
}

fn open_window(state: &str, who: &str, what: &str) -> Result<(Child, ChildStdin, ChildStdout)> {
    let program = std::env::current_exe()?.with_file_name("yaho-window");
    let mut child = Command::new(program)
        .args([state, who, what])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("open yaho-window")?;
    let (i, o) = (child.stdin.take().context("no stdin")?, child.stdout.take().context("no stdout")?);
    Ok((child, i, o))
}

/// Sends every line on, and `None` at the end.
fn forward<T: Send + 'static>(from: impl std::io::Read + Send + 'static, to: Sender<T>, wrap: impl Fn(Option<String>) -> T + Send + 'static) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            if to.send(wrap(Some(line))).is_err() {
                return;
            }
        }
        let _ = to.send(wrap(None));
    });
}

// ---------------------------------------------------------------- sudo

fn peer(s: &UnixStream) -> Option<u32> {
    let mut c = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `c` and `len` describe a buffer of the right size for SO_PEERCRED.
    let done = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut c).cast(), &mut len) };
    (done == 0).then_some(c.uid)
}

/// pam_yaho and the window speak the same lines, so we only pass them on.
fn serve_sudo(client: UnixStream) -> Result<()> {
    // the answer may be a password: only root may ask
    let who = peer(&client).context("unknown caller")?;
    anyhow::ensure!(who == 0 || TEST.is_some(), "uid {who} may not ask");
    let mut from_pam = BufReader::new(client.try_clone()?);
    let mut line = String::new();
    from_pam.read_line(&mut line)?;
    let mut parts = line.trim_end().splitn(3, '\t');
    let (Some(state), Some(name), Some(what)) = (parts.next(), parts.next(), parts.next()) else {
        anyhow::bail!("bad request");
    };
    let _screen = lock(&SCREEN);
    let (mut child, mut to_window, from_window) = open_window(state, name, what)?;
    let mut to_pam = client.try_clone()?;
    let back = std::thread::spawn(move || {
        for line in BufReader::new(from_window).lines().map_while(Result::ok) {
            // said aloud, because a window that merely died must still lead to the text prompt
            if writeln!(to_pam, "{line}").is_err() || line == "cancel" {
                break;
            }
        }
        let _ = to_pam.shutdown(Shutdown::Both);
    });
    for line in from_pam.lines().map_while(Result::ok) {
        if writeln!(to_window, "{line}").is_err() {
            break;
        }
    }
    drop(to_window);
    let _ = back.join();
    child.wait()?;
    Ok(())
}

// ---------------------------------------------------------------- polkit

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
}

enum Event {
    Window(Option<String>),
    /// With the number of the try, because an old helper may still speak.
    Helper(u32, Option<String>),
}

type Open = Arc<Mutex<HashMap<String, Child>>>;

struct Polkit {
    open: Open,
}

/// polkit's helper runs PAM as root and tells polkit about success itself.
fn start_helper(user: &str, cookie: &str, n: u32, events: &Sender<Event>) -> Result<UnixStream> {
    let path = TEST.map_or("/run/polkit/agent-helper.socket".into(), |t| format!("{t}/helper.sock"));
    let mut s = UnixStream::connect(path).context("reach polkit's helper")?;
    write!(s, "{user}\n{cookie}\n")?;
    forward(s.try_clone()?, events.clone(), move |l| Event::Helper(n, l));
    Ok(s)
}

const WRONG_PASSWORDS: u32 = 5;

fn ask_for_polkit(open: &Open, user: &str, cookie: &str, who: &str, what: &str) -> Result<(), Refusal> {
    let failed = |e: anyhow::Error| Refusal::Failed(format!("{e:#}"));
    let _screen = lock(&SCREEN);
    let (tx, events) = channel();
    let mut n = 0;
    let mut helper = start_helper(user, cookie, n, &tx).map_err(failed)?;
    let mut window: Option<ChildStdin> = None;
    // what PAM waits for: `Some(true)` means a face or a password, `Some(false)` a password
    let mut asked: Option<bool> = None;
    let mut answer: Option<String> = None;
    let mut sent_password = false;
    let result = loop {
        let mut show: Option<String> = None;
        match events.recv() {
            Ok(Event::Window(Some(l))) if l != "cancel" => answer = Some(l),
            Ok(Event::Window(_)) | Err(_) => break Err(Refusal::Cancelled("closed by the user".into())),
            Ok(Event::Helper(from, _)) if from != n => {}
            Ok(Event::Helper(_, Some(l))) => {
                if let Some(prompt) = l.strip_prefix("PAM_PROMPT_ECHO_OFF ").or(l.strip_prefix("PAM_PROMPT_ECHO_ON ")) {
                    let face = prompt.trim() == "yaho ask";
                    asked = Some(face);
                    if window.is_none() {
                        let (child, i, o) = open_window(if face { "ask" } else { "password" }, who, what).map_err(failed)?;
                        lock(open).insert(cookie.into(), child);
                        forward(o, tx.clone(), Event::Window);
                        window = Some(i);
                    } else if !face {
                        show = Some("password".into());
                    }
                } else if let Some(state) = l.strip_prefix("PAM_TEXT_INFO yaho ") {
                    // the tick is shown when polkit has accepted it too
                    show = Some(state.trim().to_owned()).filter(|s| s != "yes");
                } else if l == "SUCCESS" {
                    if let Some(w) = &mut window {
                        let _ = writeln!(w, "yes");
                    }
                    break Ok(());
                }
            }
            Ok(Event::Helper(_, None)) => {
                n += 1;
                if !std::mem::take(&mut sent_password) || n >= WRONG_PASSWORDS {
                    break Err(Refusal::Failed("not authorized".into()));
                }
                show = Some("wrong-password".into());
                (asked, answer) = (None, None);
                helper = start_helper(user, cookie, n, &tx).map_err(failed)?;
            }
        }
        if let (Some(face), Some(a)) = (asked, &answer) {
            let reply = match a.strip_prefix("password ") {
                Some(p) => {
                    sent_password = true;
                    show = Some("checking".into());
                    Some(p)
                }
                None => (a == "start" && face).then_some(""),
            };
            if let Some(r) = reply {
                let _ = writeln!(helper, "{r}");
                asked = None;
            }
            answer = None;
        }
        if let (Some(state), Some(w)) = (show, &mut window) {
            let _ = writeln!(w, "{state}");
        }
    };
    let _ = helper.shutdown(Shutdown::Both);
    drop(window); // it closes by itself, after the tick if there is one
    if let Some(mut child) = lock(open).remove(cookie) {
        std::thread::spawn(move || child.wait());
    }
    result
}

fn name_of(uid: u32) -> Option<String> {
    let all = std::fs::read_to_string("/etc/passwd").ok()?;
    all.lines().find_map(|l| {
        let mut f = l.split(':');
        let name = f.next()?;
        (f.nth(1)?.parse() == Ok(uid)).then(|| name.to_owned())
    })
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Polkit {
    async fn begin_authentication(
        &self,
        action: String,
        message: String,
        _icon: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> Result<(), Refusal> {
        let ids: Vec<u32> = identities
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, d)| d.get("uid").and_then(|v| u32::try_from(v).ok()))
            .collect();
        // ourselves if allowed, otherwise an administrator
        let id = ids.iter().copied().find(|i| *i == uid()).or(ids.first().copied());
        let user = id.and_then(name_of).ok_or(Refusal::Failed("nobody may confirm this".into()))?;
        let app = details.get("polkit.subject-pid").or(details.get("polkit.caller-pid"));
        let app = app.and_then(|p| std::fs::read_link(format!("/proc/{p}/exe")).ok());
        let app = app.and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
        // its program is only called "python3", and it does not tell us the website
        let (who, message) = if action == "io.github.virt-fido2.authenticate" {
            ("Passkey".into(), "Your browser wants to use a passkey".into())
        } else if action == "org.yaho.passkey.use" {
            ("Passkey".into(), message)
        } else {
            (app.unwrap_or_else(|| "System".into()), message)
        };
        let what = if id == Some(uid()) { message } else { format!("{message} (password of {user})") };
        let open = self.open.clone();
        blocking::unblock(move || ask_for_polkit(&open, &user, &cookie, &who, &what)).await
    }

    /// The app gave up. Closing the window ends the rest.
    async fn cancel_authentication(&self, cookie: String) {
        if let Some(child) = lock(&self.open).get_mut(&cookie) {
            let _ = child.kill();
        }
    }
}

fn register() -> Result<zbus::blocking::Connection> {
    let bus = zbus::blocking::connection::Builder::system()?
        .serve_at(PATH, Polkit { open: Open::default() })?
        .build()?;
    // the graphical session of this user; a user service has none of its own
    let user: zbus::zvariant::OwnedObjectPath = bus
        .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "GetUser", &uid())?
        .body()
        .deserialize()?;
    let display: OwnedValue = bus
        .call_method(
            Some("org.freedesktop.login1"),
            &user,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.login1.User", "Display"),
        )?
        .body()
        .deserialize()?;
    let (session, _): (String, zbus::zvariant::OwnedObjectPath) = display.try_into()?;
    let subject = ("unix-session", HashMap::from([("session-id", Value::from(session))]));
    let locale = std::env::var("LANG").unwrap_or_else(|_| "C".into());
    bus.call_method(
        Some("org.freedesktop.PolicyKit1"),
        "/org/freedesktop/PolicyKit1/Authority",
        Some("org.freedesktop.PolicyKit1.Authority"),
        "RegisterAuthenticationAgent",
        &(subject, locale, PATH),
    )
    .context("register with polkit")?;
    Ok(bus)
}

fn main() -> Result<()> {
    let folder = TEST.map_or_else(|| std::env::var("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set"), |t| Ok(t.into()))?;
    let path = format!("{folder}/yaho-agent.sock");
    let _bus = if TEST.is_some() { None } else { Some(register()?) };
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    if TEST.is_some() && std::env::args().nth(1).as_deref() == Some("polkit") {
        let r = ask_for_polkit(&Open::default(), "me", "cookie", "KeePassXC", "Authentication is required to unlock your passwords");
        println!("{r:?}");
        std::thread::sleep(std::time::Duration::from_secs(1));
        return Ok(());
    }
    for client in listener.incoming().flatten() {
        std::thread::spawn(|| {
            if let Err(e) = serve_sudo(client) {
                eprintln!("{e:#}");
            }
        });
    }
    Ok(())
}
