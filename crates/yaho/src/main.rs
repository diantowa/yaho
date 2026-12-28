//! yaho: unlock Linux with your face.

use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use yaho_core::camera::{self, Camera};
use yaho_core::faces::{self, Faces, SAME};
use yaho_core::light;
use yaho_core::look::{self, Answer, Glance, Looker};
use yaho_core::usb::Node;
use yaho_core::vision::Vision;

const HELP: &str = "yaho setup          learn your face, test it, then switch yaho on
yaho status         what works and what is missing
yaho on | off       use your face for sudo and app dialogs, or stop
yaho add            learn your face again
yaho style [NAME]   how the window looks: felt, comic or simple
yaho update         get the newest version
yaho remove         take yaho off this computer
yaho test [N]       look for your face N times and show how sure it is (default 1)

For finding problems:
yaho scan           find the infrared camera, without switching it on
yaho camera [N]     start the camera N times and check its light (default 1)
yaho look           ask the service to look once, as the lock screen does
yaho ready          say whether the service could look now";

const SOCKET: &str = "/run/yaho/oni.sock";
/// Changes the login settings, and puts them back.
const UNINSTALL: &str = "/usr/local/share/yaho/install.sh";
const LOGIN: &str = "/usr/local/libexec/yaho-login";

/// Pictures looked at per start, after the ones where the exposure settles.
const SETTLE: usize = 4;
const LOOK: usize = 20;

fn check_light(starts: usize) -> Result<()> {
    let node = camera::find()?;
    let mut good = 0;
    for n in 1..=starts {
        let begin = Instant::now();
        let mut cam = Camera::start(&node)?;
        let mut brightness = Vec::new();
        let mut first = None;
        while brightness.len() < SETTLE + LOOK {
            brightness.push(cam.picture()?.brightness());
            first.get_or_insert_with(|| begin.elapsed().as_millis());
        }
        let took = begin.elapsed().as_millis();
        drop(cam);
        let s = light::summary(&brightness[SETTLE..]);
        let ok = s.blinking >= 0.8;
        good += ok as usize;
        println!(
            "{n:3}  {}  lit {:5.1}  dark {:5.1}  blinking {:3.0}%  first picture {:4} ms  all {took} ms",
            if ok { "ok  " } else { "FAIL" },
            s.lit,
            s.dark,
            s.blinking * 100.0,
            first.unwrap_or(0),
        );
    }
    println!("{good} of {starts} starts had a working light");
    if good != starts {
        bail!("the light did not work every time");
    }
    Ok(())
}

fn models() -> PathBuf {
    let installed = PathBuf::from(faces::MODELS);
    if installed.join("sface.onnx").exists() { installed } else { concat!(env!("CARGO_MANIFEST_DIR"), "/../../models").into() }
}

/// Starts again through sudo if needed, so that nobody has to remember which command needs it.
fn as_root() -> Result<()> {
    // SAFETY: only reads a number.
    if unsafe { libc::geteuid() } == 0 {
        return Ok(());
    }
    let e = Command::new("sudo").arg(std::env::current_exe()?).args(std::env::args_os().skip(1)).exec();
    Err(e).context("start sudo")
}

/// Faces belong to root. The account is the one that called sudo.
fn owner() -> Result<u32> {
    let uid = std::env::var("SUDO_UID").ok().and_then(|u| u.parse().ok()).filter(|u| *u != 0);
    // SAFETY: only reads a number.
    match uid {
        Some(uid) if unsafe { libc::geteuid() } == 0 => Ok(uid),
        _ => bail!("run this from your own account, not as root: yaho has to know whose face it is"),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pose {
    Straight,
    Side,
    OtherSide,
}

const POSES: [(&str, Pose); 5] = [
    ("Look straight at the camera", Pose::Straight),
    ("Turn your head a little to one side, eyes on the screen", Pose::Side),
    ("Now a little to the other side", Pose::OtherSide),
    ("Look straight again and lean back a bit", Pose::Straight),
    ("Lean in a bit, still looking straight", Pose::Straight),
];
const PER_POSE: usize = 3;
const POSE_TIME: Duration = Duration::from_secs(20);

/// What to change, or nothing if the pose is right. `turn` counts from the user's own
/// straight look, `side` is where they turned first.
fn hint(pose: Pose, turn: f32, side: f32) -> Option<&'static str> {
    let amount = match pose {
        Pose::Straight => return (turn.abs() > 0.12).then_some("look straight"),
        Pose::Side => turn.abs(),
        Pose::OtherSide if side == 0.0 => turn.abs(),
        Pose::OtherSide => -turn * side.signum(),
    };
    if amount < -0.05 {
        Some("the other way")
    } else if amount < 0.07 {
        Some("turn a bit more")
    } else if amount > 0.45 {
        Some("turn a bit less")
    } else {
        None
    }
}

fn usable_camera() -> Result<Node> {
    let node = camera::wait(|| false)?;
    if camera::is_blocked(&node) {
        bail!("The camera is switched off. Press the camera key first.");
    }
    Ok(node)
}

fn add() -> Result<()> {
    let uid = owner()?;
    let node = usable_camera()?;
    let vision = Vision::load(&models())?;
    println!("The camera is on now. Pictures are not saved, only numbers. Ctrl+C stops.\n");
    let mut eye = Looker::new(Camera::start(&node)?);
    let mut faces = Faces::default();
    let (mut side, mut straight) = (0.0f32, 0.0f32);
    for (n, (say, pose)) in POSES.into_iter().enumerate() {
        println!("{}/{}  {say}", n + 1, POSES.len());
        // time to read and move
        let ready = Instant::now() + Duration::from_millis(1500);
        let end = ready + POSE_TIME;
        let mut turns = Vec::new();
        let mut shown = "";
        while turns.len() < PER_POSE && Instant::now() < end {
            let glance = eye.glance(&vision)?;
            if Instant::now() < ready {
                continue;
            }
            let tip = match glance {
                Glance::Waiting => continue,
                Glance::Nobody => "I can't see your face",
                Glance::TooFar => "come closer",
                Glance::NotReal => "come a bit closer to the light",
                Glance::Face(seen) => {
                    let turn = seen.face.turn() - straight;
                    // the first look decides what straight means, so it may be further off
                    let wrong = if n == 0 { (turn.abs() > 0.25).then_some("look straight") } else { hint(pose, turn, side) };
                    // someone else must not slip in halfway
                    let stranger = !faces.0.is_empty() && faces.best(&seen.print) < 0.4;
                    match wrong {
                        Some(w) => w,
                        None if stranger => "hold still",
                        None => {
                            faces.0.push(seen.print);
                            turns.push(turn);
                            "good, hold still"
                        }
                    }
                }
            };
            if tip != shown {
                print!("\r     {tip:<32}");
                std::io::stdout().flush()?;
                shown = tip;
            }
        }
        let mean = turns.iter().sum::<f32>() / turns.len().max(1) as f32;
        let done = turns.len() == PER_POSE;
        println!("\r     {:<32}", if done { format!("done ({mean:+.2})") } else { "skipped, that one is optional".into() });
        match n {
            0 if !done => bail!("I couldn't see you clearly. Nothing was saved, please try again."),
            0 => straight = mean,
            1 if done => side = mean,
            // without a first side, either side will do
            _ => {}
        }
    }
    if faces.0.len() < PER_POSE * 3 {
        bail!("Too few good looks. Nothing was saved, please try again.");
    }
    faces.save(&faces::file_of(uid))?;
    println!("\nDone, yaho knows your face.");
    Ok(())
}

fn test(times: usize) -> Result<()> {
    let known = Faces::load(&faces::file_of(owner()?)).context("no face yet, run: yaho add")?;
    let node = usable_camera()?;
    println!("The camera is on now.");
    let mut matched = 0;
    for n in 1..=times {
        let begin = Instant::now();
        let o = look::search(&node, &models(), &known, || false)?;
        matched += (o.answer == Answer::Yes) as usize;
        let say = match o.answer {
            Answer::Yes => "it is you",
            Answer::No => "someone else",
            Answer::Nobody => "nobody seen",
            Answer::TooFar => "too far away",
            Answer::NotReal => "a face without our light on it, such as a screen",
        };
        println!(
            "{n:3}  {say}  likeness {:.2} (needs {SAME})  light on face {:.0}  {} ms",
            o.best,
            o.reached,
            begin.elapsed().as_millis()
        );
    }
    println!("{matched} of {times} matched");
    if matched * 5 < times * 4 {
        bail!("that is not reliable enough");
    }
    Ok(())
}

/// Asks the service, as the lock screen does. 0 = it is you, 1 = not, 2 = cannot look, 3 = camera off.
fn ask_service(order: &str) -> Result<()> {
    let code = (|| -> std::io::Result<i32> {
        let mut s = UnixStream::connect(SOCKET)?;
        // SAFETY: only reads a number.
        writeln!(s, "{order} {}", unsafe { libc::getuid() })?;
        for line in BufReader::new(s).lines() {
            let line = line?;
            println!("{line}");
            return Ok(match line.as_str() {
                "waiting" | "looking" => continue,
                "yes" | "ready" => 0,
                "no" | "nobody" => 1,
                "blocked" => 3,
                _ => 2,
            });
        }
        Ok(2)
    })();
    std::process::exit(code.unwrap_or(2))
}

fn login(order: &str) -> Result<()> {
    let done = Command::new(LOGIN).arg(order).status().with_context(|| format!("start {LOGIN}, is yaho installed?"))?;
    if !done.success() {
        std::process::exit(done.code().unwrap_or(1));
    }
    Ok(())
}

/// Everything after installing, in one go. Safe to repeat: finished steps are skipped.
fn setup() -> Result<()> {
    if faces::file_of(owner()?).exists() {
        println!("yaho already knows your face. To learn it again: yaho add\n");
    } else {
        add()?;
    }
    println!("\nChecking that it recognises you, 5 times. Look at the camera.");
    test(5).context("Your login settings were not changed. Learn your face again with: yaho add")?;
    println!();
    login("on")
}

/// One word from the service about this user, without switching the camera on.
fn service_says(uid: u32) -> Option<String> {
    let mut s = UnixStream::connect(SOCKET).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    writeln!(s, "ready {uid}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    Some(line.trim().to_owned()).filter(|l| !l.is_empty())
}

fn status() -> Result<()> {
    let line = |ok: bool, name: &str, text: &str| println!("{} {name:<9} {text}", if ok { "ok" } else { "--" });
    // SAFETY: only reads a number.
    let uid = unsafe { libc::getuid() };
    match camera::find() {
        Ok(n) if camera::is_blocked(&n) => line(false, "Camera", "switched off, press the camera key"),
        Ok(n) => line(true, "Camera", &n.name),
        Err(e) => line(false, "Camera", &format!("{e:#}")),
    }
    let said = service_says(uid);
    line(said.is_some(), "Service", if said.is_some() { "running" } else { "not running, try: sudo systemctl restart yaho-oni" });
    match said.as_deref() {
        Some("ready") => line(true, "Face", "known"),
        Some("none") => line(false, "Face", "not learned yet, run: yaho setup"),
        Some("locked") => line(false, "Face", "too many wrong faces, use your password once"),
        Some("away") => line(false, "Face", "not used now: the lid is closed or this is not the active session"),
        _ => line(false, "Face", "unknown while the service is not running"),
    }
    let window = UnixStream::connect(format!("/run/user/{uid}/yaho-agent.sock")).is_ok();
    line(window, "Window", if window { "ready" } else { "yaho-agent is not running, so you get the text password prompt" });
    let on = Command::new(LOGIN).arg("is-on").status().is_ok_and(|s| s.success());
    line(on, "Used for", if on { "sudo and app dialogs" } else { "nothing yet, run: yaho setup" });
    Ok(())
}

/// `1.2.3` from the address of a release, and nothing else: it becomes part of a command.
fn version_in(address: &str) -> Option<[u32; 3]> {
    let mut parts = address.trim().rsplit_once("/tag/v")?.1.split('.').map(|n| n.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// One word in your own settings, read by the window each time it opens.
fn style(new: Option<&str>) -> Result<()> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config");
    let file = config.unwrap_or_else(home).join("yaho/style");
    if let Some(name) = new {
        std::fs::create_dir_all(file.with_file_name(""))?;
        std::fs::write(&file, format!("{name}\n")).with_context(|| format!("write {}", file.display()))?;
        println!("The window is in the {name} style now. To see it: sudo -k; sudo true");
    } else {
        let word = std::fs::read_to_string(&file).unwrap_or_default();
        let now = ["comic", "simple"].into_iter().find(|s| *s == word.trim()).unwrap_or("felt");
        println!("{now}\nTo change it: yaho style felt, comic or simple");
    }
    Ok(())
}

fn update() -> Result<()> {
    // GitHub sends this address on to the newest release
    let out = Command::new("curl")
        .args(["-fsS", "-o", "/dev/null", "-w", "%{redirect_url}", "https://github.com/diantowa/yaho/releases/latest"])
        .output()
        .context("start curl")?;
    let newest = version_in(&String::from_utf8_lossy(&out.stdout)).context("I can't reach the releases on GitHub. Are you online?")?;
    let mine = env!("CARGO_PKG_VERSION");
    if version_in(&format!("/tag/v{mine}")) >= Some(newest) {
        println!("You have the newest yaho, {mine}.");
        return Ok(());
    }
    let newest = newest.map(|n| n.to_string()).join(".");
    println!("Updating yaho from {mine} to {newest}");
    let line = format!("curl -fsSL https://raw.githubusercontent.com/diantowa/yaho/v{newest}/get.sh | sh");
    let e = Command::new("sh").args(["-c", &line]).exec();
    Err(e).context("start the installer")
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["setup"] => as_root().and_then(|_| setup()),
        ["status"] => status(),
        [order @ ("on" | "off")] => as_root().and_then(|_| login(order)),
        ["scan"] => {
            let n = camera::find()?;
            println!("{} ({}:{}) on USB port {}, {}", n.name, n.vendor, n.product, n.port, n.dev.display());
            Ok(())
        }
        ["camera"] => check_light(1),
        ["camera", n] => check_light(n.parse()?),
        ["version" | "--version"] => {
            println!("yaho {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["update"] => update(),
        ["style"] => style(None),
        ["style", name @ ("felt" | "comic" | "simple")] => style(Some(name)),
        ["remove"] => {
            // not as root: it also clears up in your own folders
            let e = Command::new("sh").args([UNINSTALL, "remove"]).exec();
            Err(e).context("start the uninstaller")
        }
        ["add"] => as_root().and_then(|_| add()),
        [order @ ("look" | "ready")] => ask_service(order),
        ["test"] => as_root().and_then(|_| test(1)),
        ["test", n] => as_root().and_then(|_| test(n.parse()?)),
        [] | ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => bail!("I don't know that command.\n\n{HELP}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions_strictly() {
        assert_eq!(version_in("https://github.com/a/b/releases/tag/v0.10.2\n"), Some([0, 10, 2]));
        assert!(Some([0, 10, 0]) > Some([0, 9, 9]));
        for bad in ["", "https://github.com/a/b/releases", "/tag/v1.2", "/tag/v1.2.3.4", "/tag/v1.2.3;id", "/tag/v1.2.x"] {
            assert_eq!(version_in(bad), None, "{bad}");
        }
    }

    #[test]
    fn hints_lead_to_the_right_pose() {
        assert_eq!(hint(Pose::Straight, 0.05, 0.0), None);
        assert_eq!(hint(Pose::Straight, -0.2, 0.0), Some("look straight"));
        assert_eq!(hint(Pose::Side, -0.2, 0.0), None);
        assert_eq!(hint(Pose::Side, 0.03, 0.0), Some("turn a bit more"));
        assert_eq!(hint(Pose::OtherSide, 0.2, -0.2), None);
        assert_eq!(hint(Pose::OtherSide, -0.2, -0.2), Some("the other way"));
        assert_eq!(hint(Pose::OtherSide, 0.6, -0.2), Some("turn a bit less"));
        assert_eq!(hint(Pose::OtherSide, 0.2, 0.0), None);
    }
}
