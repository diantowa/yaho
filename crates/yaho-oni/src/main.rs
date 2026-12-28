//! The only part of yaho that touches the camera. Runs as root and answers on a socket.
//!
//!   ready UID   -> ready | none | away | locked
//!   look UID    -> waiting (only if the camera is not there yet), looking,
//!                  then yes | no | nobody | blocked | lost | none | away | locked | error
//!   reset UID   -> ok        (root only: a correct password was typed)
//!
//! Users may only ask about themselves. Hanging up switches the camera off.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use yaho_core::camera;
use yaho_core::faces::{self, Faces};
use yaho_core::look::{self, Answer};

/// Changed only for tests, and only when building.
const RUN: &str = match option_env!("YAHO_TEST_DIR") {
    Some(dir) => dir,
    None => "/run/yaho",
};
const TEST: bool = option_env!("YAHO_TEST_DIR").is_some();

/// Wrong faces in a row before only the password works.
const TRIES: u32 = 5;
/// The lock screen cannot report a correct password, so it also ends by itself.
const LOCKED_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct Strikes(HashMap<u32, (u32, Option<Instant>)>);

impl Strikes {
    fn wrong(&mut self, uid: u32, now: Instant) {
        let (count, last) = self.0.entry(uid).or_default();
        *count += 1;
        *last = Some(now);
    }

    fn clear(&mut self, uid: u32) {
        self.0.remove(&uid);
    }

    fn locked(&mut self, uid: u32, now: Instant) -> bool {
        match self.0.get(&uid) {
            Some((count, Some(last))) if *count >= TRIES => {
                if now.duration_since(*last) < LOCKED_FOR {
                    return true;
                }
                self.clear(uid);
                false
            }
            _ => false,
        }
    }
}

struct Oni {
    strikes: Mutex<Strikes>,
    camera: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn peer(s: &UnixStream) -> Option<u32> {
    let mut c = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `c` and `len` describe a buffer of the right size for SO_PEERCRED.
    let done = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut c).cast(), &mut len) };
    (done == 0).then_some(c.uid)
}

fn hung_up(s: &UnixStream) -> bool {
    let mut p = libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
    // SAFETY: one valid pollfd, no waiting.
    unsafe { libc::poll(&mut p, 1, 0) > 0 }
}

/// Whether this user is the one sitting at the laptop, with the lid open.
fn present(uid: u32) -> bool {
    // logind's own library reads the same file
    let seat = std::fs::read_to_string("/run/systemd/seats/seat0").unwrap_or_default();
    let lid_closed = std::fs::read_dir("/proc/acpi/button/lid")
        .into_iter()
        .flatten()
        .flatten()
        .any(|d| std::fs::read_to_string(d.path().join("state")).is_ok_and(|s| s.contains("closed")));
    seat.lines().any(|l| l == format!("ACTIVE_UID={uid}")) && !lid_closed
}

fn face_file(uid: u32) -> PathBuf {
    if TEST { Path::new(RUN).join(uid.to_string()) } else { faces::file_of(uid) }
}

impl Oni {
    /// Why we cannot look, if so.
    fn obstacle(&self, uid: u32) -> Option<&'static str> {
        if !face_file(uid).exists() {
            Some("none")
        } else if !present(uid) {
            Some("away")
        } else if lock(&self.strikes).locked(uid, Instant::now()) {
            Some("locked")
        } else {
            None
        }
    }

    fn look(&self, uid: u32, client: &mut UnixStream) -> Result<&'static str> {
        let _one_at_a_time = lock(&self.camera);
        if let Some(why) = self.obstacle(uid) {
            return Ok(why);
        }
        let node = match camera::find() {
            Ok(n) => n,
            Err(_) => {
                writeln!(client, "waiting")?;
                match camera::wait(|| hung_up(client)) {
                    Ok(n) => n,
                    Err(e) => {
                        eprintln!("uid {uid}: {e:#}");
                        return Ok("lost");
                    }
                }
            }
        };
        if camera::is_blocked(&node) {
            return Ok("blocked");
        }
        let known = Faces::load(&face_file(uid))?;
        // told first, so that the window says so before the camera goes on
        writeln!(client, "looking")?;
        let models = if TEST { Path::new(RUN) } else { Path::new(faces::MODELS) };
        let began = Instant::now();
        let seen = look::search(&node, models, &known, || hung_up(client))?;
        eprintln!("uid {uid}: {:?}, likeness {:.2}, {} ms", seen.answer, seen.best, began.elapsed().as_millis());
        let mut strikes = lock(&self.strikes);
        Ok(match seen.answer {
            Answer::Yes => {
                strikes.clear(uid);
                "yes"
            }
            Answer::No => {
                strikes.wrong(uid, Instant::now());
                if strikes.locked(uid, Instant::now()) { "locked" } else { "no" }
            }
            Answer::Nobody | Answer::TooFar | Answer::NotReal => "nobody",
        })
    }

    fn serve(&self, mut client: UnixStream) -> Result<()> {
        let who = peer(&client).context("unknown caller")?;
        client.set_write_timeout(Some(Duration::from_secs(2)))?;
        // a line is short; whoever sends more gets nothing
        let mut lines = BufReader::new(std::io::Read::take(client.try_clone()?, 4096));
        let mut line = String::new();
        while lines.read_line(&mut line)? > 0 {
            let (order, uid) = line.trim().split_once(' ').context("bad request")?;
            let uid: u32 = uid.parse()?;
            anyhow::ensure!(who == 0 || who == uid, "uid {who} asked about uid {uid}");
            let answer = match order {
                "ready" => self.obstacle(uid).unwrap_or("ready"),
                "look" => self.look(uid, &mut client).unwrap_or_else(|e| {
                    eprintln!("{e:#}");
                    "error"
                }),
                "reset" if who == 0 => {
                    lock(&self.strikes).clear(uid);
                    "ok"
                }
                _ => anyhow::bail!("bad request"),
            };
            writeln!(client, "{answer}")?;
            line.clear();
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    let path = Path::new(RUN).join("oni.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).with_context(|| format!("listen on {}", path.display()))?;
    // everyone may connect; `serve` checks who it is
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o666))?;
    let oni = Oni { strikes: Mutex::default(), camera: Mutex::new(()) };
    std::thread::scope(|s| {
        for client in listener.incoming().flatten() {
            s.spawn(|| {
                if let Err(e) = oni.serve(client) {
                    eprintln!("{e:#}");
                }
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_wrong_faces_lock_until_a_password_or_time_passes() {
        let (mut s, now) = (Strikes::default(), Instant::now());
        for _ in 0..4 {
            s.wrong(1, now);
        }
        assert!(!s.locked(1, now));
        s.wrong(1, now);
        assert!(s.locked(1, now) && !s.locked(2, now));
        assert!(!s.locked(1, now + LOCKED_FOR));
        // starts from zero afterwards, not from four
        s.wrong(1, now);
        assert!(!s.locked(1, now));
        for _ in 0..5 {
            s.wrong(1, now);
        }
        s.clear(1);
        assert!(!s.locked(1, now));
    }
}
