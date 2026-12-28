//! PAM module. It asks for a face or a password in yaho's window and lets yaho-oni look.
//! It never decides that a password is right: it hands it to the next module.
//! Whatever goes wrong here, the answer is "ignore", and the password prompt follows.
//! Only when the user cancels is the answer "abort", which ends the login.
//!
//! For polkit the window belongs to yaho-agent, which reads our PAM messages.
//! For sudo we reach yaho-agent through its socket in the user's runtime folder.

use libc::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

const SUCCESS: c_int = 0;
const IGNORE: c_int = 25;
const ABORT: c_int = 26;
const SERVICE: c_int = 1;
const RHOST: c_int = 4;
const CONV: c_int = 5;
const AUTHTOK: c_int = 6;
const PROMPT: c_int = 1; // PAM_PROMPT_ECHO_OFF
const INFO: c_int = 4; // PAM_TEXT_INFO

/// Fixed when building. Reading it from the environment would let any user of sudo
/// put their own service in place of ours.
const TEST: Option<&str> = option_env!("YAHO_TEST_DIR");

// These last as long as one sudo, over all of its tries.
static TYPED: AtomicBool = AtomicBool::new(false);
static NO_WINDOW: AtomicBool = AtomicBool::new(false);

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

#[repr(C)]
struct Conversation {
    call: Option<unsafe extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int>,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_get_user(h: *mut Handle, user: *mut *const c_char, prompt: *const c_char) -> c_int;
    fn pam_get_item(h: *const Handle, kind: c_int, item: *mut *const c_void) -> c_int;
    fn pam_set_item(h: *mut Handle, kind: c_int, item: *const c_void) -> c_int;
}

struct Pam(*mut Handle);

impl Pam {
    fn text(&self, kind: c_int) -> String {
        let mut p = std::ptr::null();
        // SAFETY: the handle is valid during the call; these items are C strings or null.
        unsafe {
            if pam_get_item(self.0, kind, &mut p) != SUCCESS || p.is_null() {
                return String::new();
            }
            CStr::from_ptr(p.cast()).to_string_lossy().into_owned()
        }
    }

    fn uid(&self) -> Option<u32> {
        let mut name = std::ptr::null();
        // SAFETY: PAM returns a C string that lives as long as the handle; getpwnam's
        // result is read at once.
        unsafe {
            if pam_get_user(self.0, &mut name, std::ptr::null()) != SUCCESS || name.is_null() {
                return None;
            }
            libc::getpwnam(name).as_ref().map(|p| p.pw_uid)
        }
    }

    /// One message to the program that asked for the login, with its answer.
    fn converse(&self, style: c_int, text: &str) -> Option<String> {
        let text = CString::new(text).ok()?;
        let message = Message { style, text: text.as_ptr() };
        let (list, mut answer) = (&raw const message, std::ptr::null_mut::<Response>());
        let mut conv = std::ptr::null();
        // SAFETY: PAM keeps a valid `pam_conv`; the answer is an array of one that we own.
        unsafe {
            if pam_get_item(self.0, CONV, &mut conv) != SUCCESS {
                return None;
            }
            let conv = conv.cast::<Conversation>().as_ref()?;
            if (conv.call?)(1, &list, &mut answer, conv.data) != SUCCESS || answer.is_null() {
                return None;
            }
            let said = (*answer).text;
            let mut out = String::new();
            if !said.is_null() {
                out = CStr::from_ptr(said).to_string_lossy().into_owned();
                libc::explicit_bzero(said.cast(), libc::strlen(said));
                libc::free(said.cast());
            }
            libc::free(answer.cast());
            Some(out)
        }
    }

    fn hand_over(&self, password: &str) {
        if let Ok(p) = CString::new(password) {
            // SAFETY: PAM copies the string.
            unsafe { pam_set_item(self.0, AUTHTOK, p.as_ptr().cast()) };
            wipe(p.into_bytes());
        }
    }
}

fn wipe(mut secret: Vec<u8>) {
    // SAFETY: clears exactly the bytes of this vector.
    unsafe { libc::explicit_bzero(secret.as_mut_ptr().cast(), secret.len()) };
}

/// Lines over a socket.
struct Line(UnixStream);

impl Line {
    fn open(path: &str) -> Option<Self> {
        let s = UnixStream::connect(path).ok()?;
        s.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
        Some(Self(s))
    }

    fn say(&mut self, line: &str) -> Option<()> {
        self.0.write_all(format!("{line}\n").as_bytes()).ok()
    }

    /// Byte by byte, so that nothing of the next line is swallowed. `None` also when
    /// Ctrl+C interrupts the wait.
    fn hear(&mut self) -> Option<String> {
        let (mut out, mut byte) = (Vec::new(), [0]);
        loop {
            match self.0.read(&mut byte) {
                Ok(1) if byte[0] == b'\n' => return String::from_utf8(out).ok(),
                Ok(1) if out.len() < 4096 => out.push(byte[0]),
                _ => return None,
            }
        }
    }

    fn uid(&self) -> Option<u32> {
        let mut c = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `c` and `len` describe a buffer of the right size for SO_PEERCRED.
        let done =
            unsafe { libc::getsockopt(self.0.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut c).cast(), &mut len) };
        (done == 0).then_some(c.uid)
    }
}

enum Choice {
    Face,
    Password(String),
    Cancel,
    /// The window broke or never opened.
    Gone,
}

/// Where the user sees and answers us.
enum Front<'a> {
    Polkit(&'a Pam),
    Window(Line),
}

impl Front<'_> {
    fn choice(&mut self) -> Choice {
        match self {
            Self::Polkit(pam) => match pam.converse(PROMPT, "yaho ask") {
                Some(p) if p.is_empty() => Choice::Face,
                Some(p) => Choice::Password(p),
                None => Choice::Cancel,
            },
            Self::Window(line) => match line.hear().as_deref() {
                Some("start") => Choice::Face,
                Some("cancel") => Choice::Cancel,
                Some(l) => l.strip_prefix("password ").map_or(Choice::Gone, |p| Choice::Password(p.into())),
                None => Choice::Gone,
            },
        }
    }

    fn show(&mut self, state: &str) {
        match self {
            Self::Polkit(pam) => _ = pam.converse(INFO, &format!("yaho {state}")),
            Self::Window(line) => _ = line.say(state),
        }
    }

    /// sudo reports any early end as a "critical error", so say first what really happened.
    fn cancel(&self, pam: &Pam) -> Option<c_int> {
        if let Self::Window(_) = self {
            pam.converse(INFO, "Cancelled. The command was not run.");
        }
        Some(ABORT)
    }

    /// Once the window has gone during a search: whether the user closed it.
    fn cancelled(&mut self) -> bool {
        match self {
            Self::Polkit(_) => true, // its agent hangs up only when the request is over
            Self::Window(line) => {
                // without this, a search that takes too long would wait here for the user
                let _ = line.0.set_read_timeout(Some(Duration::from_millis(200)));
                std::iter::from_fn(|| line.hear()).any(|l| l == "cancel")
            }
        }
    }

    fn fd(&self) -> c_int {
        match self {
            Self::Polkit(_) => 0, // polkit's helper talks to the agent through its stdin
            Self::Window(line) => line.0.as_raw_fd(),
        }
    }
}

/// Waits until `oni` has something to say. False if the window went away first: then
/// we hang up, and the camera goes off.
fn wait(oni: &Line, window: c_int) -> bool {
    let mut p = [
        libc::pollfd { fd: oni.0.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: window, events: libc::POLLRDHUP, revents: 0 },
    ];
    // SAFETY: two valid pollfds. A search never takes this long.
    let n = unsafe { libc::poll(p.as_mut_ptr(), 2, 15_000) };
    n > 0 && p[1].revents == 0 && p[0].revents != 0
}

/// A login over the network must not open windows at the laptop.
fn remote(pam: &Pam) -> bool {
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let session = cgroup.split('/').find_map(|p| p.trim().strip_prefix("session-")?.strip_suffix(".scope"));
    let far = session.is_some_and(|id| {
        std::fs::read_to_string(format!("/run/systemd/sessions/{id}")).is_ok_and(|s| s.lines().any(|l| l == "REMOTE=1"))
    });
    far || std::env::var_os("SSH_CONNECTION").is_some() || !matches!(pam.text(RHOST).as_str(), "" | "localhost")
}

/// Longer commands say how much is missing.
const LONGEST: usize = 2000;

/// What sudo was asked to run; `None` if it was told not to ask, or to ask elsewhere.
fn sudo_command(args: &[String]) -> Option<String> {
    let mut args = args.iter().skip(1);
    let mut rest: Vec<&str> = Vec::new();
    while let Some(a) = args.next() {
        if a == "--" {
            break;
        }
        if matches!(a.as_str(), "--non-interactive" | "--stdin" | "--askpass") {
            return None;
        }
        if a.starts_with("--") {
            continue;
        }
        if let Some(letters) = a.strip_prefix('-') {
            for (i, l) in letters.char_indices() {
                match l {
                    'n' | 'S' | 'A' => return None,
                    // these take a value, here or in the next argument
                    'u' | 'g' | 'h' | 'p' | 'C' | 'D' | 'R' | 'T' | 'U' | 'r' | 't' | 'c' | 'a' => {
                        if i + 1 == letters.len() {
                            args.next();
                        }
                        break;
                    }
                    _ => {}
                }
            }
            continue;
        }
        rest.push(a);
        break;
    }
    rest.extend(args.map(String::as_str));
    let text: String = rest.join(" ").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{} ... and {} more characters", &text[..end], text[end..].chars().count()),
        None => text,
    };
    Some(if text.is_empty() { "wants to work as root".into() } else { format!("wants to run {text}") })
}

fn front<'a>(pam: &'a Pam, uid: u32) -> Option<Front<'a>> {
    if pam.text(SERVICE) == "polkit-1" {
        return Some(Front::Polkit(pam));
    }
    if NO_WINDOW.load(Relaxed) || remote(pam) {
        return None;
    }
    let raw = std::fs::read("/proc/self/cmdline").ok()?;
    let args: Vec<String> = raw.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let what = sudo_command(args.strip_suffix(&[String::new()]).unwrap_or(&args))?;
    let folder = TEST.map_or_else(|| format!("/run/user/{uid}"), Into::into);
    let mut line = Line::open(&format!("{folder}/yaho-agent.sock"))?;
    // a password goes only to the program of the same user
    if line.uid() != Some(uid) {
        return None;
    }
    let first = if TYPED.load(Relaxed) { "wrong-password" } else { "ask" };
    line.say(&format!("{first}\tsudo\t{what}"))?;
    Some(Front::Window(line))
}

fn authenticate(pam: &Pam) -> Option<c_int> {
    let uid = pam.uid()?;
    let mut oni = Line::open(&format!("{}/oni.sock", TEST.unwrap_or("/run/yaho")))?;
    oni.0.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    oni.say(&format!("ready {uid}"))?;
    if oni.hear()? != "ready" {
        return None;
    }
    let mut front = front(pam, uid)?;
    loop {
        match front.choice() {
            Choice::Cancel => {
                return front.cancel(pam);
            }
            Choice::Gone => {
                NO_WINDOW.store(true, Relaxed);
                return None;
            }
            Choice::Password(p) => {
                TYPED.store(true, Relaxed);
                pam.hand_over(&p);
                wipe(p.into_bytes());
                return None;
            }
            Choice::Face => {}
        }
        oni.say(&format!("look {uid}"))?;
        loop {
            if !wait(&oni, front.fd()) {
                if front.cancelled() {
                    return front.cancel(pam);
                }
                NO_WINDOW.store(true, Relaxed);
                return None;
            }
            match oni.hear()?.as_str() {
                said @ ("waiting" | "looking") => front.show(said),
                "yes" => {
                    TYPED.store(false, Relaxed);
                    front.show("yes");
                    return Some(SUCCESS);
                }
                said @ ("no" | "nobody" | "blocked" | "lost" | "locked") => {
                    front.show(said);
                    break;
                }
                _ => return None,
            }
        }
    }
}

/// # Safety
/// Called by PAM with a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_authenticate(h: *mut Handle, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    catch_unwind(AssertUnwindSafe(|| authenticate(&Pam(h)))).ok().flatten().unwrap_or(IGNORE)
}

/// # Safety
/// Called by PAM with a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_setcred(_: *mut Handle, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    IGNORE
}

/// Reached only after a successful login. If that was by password, faces may be tried again.
///
/// # Safety
/// Called by PAM with a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_acct_mgmt(h: *mut Handle, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if TYPED.swap(false, Relaxed) {
            let uid = Pam(h).uid()?;
            let mut oni = Line::open(&format!("{}/oni.sock", TEST.unwrap_or("/run/yaho")))?;
            oni.0.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
            oni.say(&format!("reset {uid}"))?;
            oni.hear()?;
        }
        Some(())
    }));
    IGNORE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(s: &str) -> Option<String> {
        sudo_command(&s.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn shows_the_command_without_sudos_own_options() {
        assert_eq!(cmd("sudo zypper dup").unwrap(), "wants to run zypper dup");
        assert_eq!(cmd("sudo -u root -E ls -n").unwrap(), "wants to run ls -n");
        assert_eq!(cmd("sudo -uroot -- ls -S").unwrap(), "wants to run ls -S");
        let long = "x".repeat(LONGEST);
        assert_eq!(cmd(&format!("sudo {long}")).unwrap(), format!("wants to run {long}"));
        assert_eq!(cmd(&format!("sudo {long}yz")).unwrap(), format!("wants to run {long} ... and 2 more characters"));
        assert_eq!(cmd("sudo -i").unwrap(), "wants to work as root");
        assert!(!cmd("sudo a\nb").unwrap().contains('\n'));
    }

    #[test]
    fn stays_away_when_sudo_must_not_ask() {
        for c in ["sudo -n true", "sudo -kn true", "sudo -S ls", "sudo -A ls", "sudo --non-interactive ls", "sudo -u root -n ls"] {
            assert!(cmd(c).is_none(), "{c}");
        }
    }
}
