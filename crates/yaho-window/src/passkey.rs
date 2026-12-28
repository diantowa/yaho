//! The passkey window. The browser starts it for each request of a website, through our
//! extension: one request comes in on stdin, one answer goes out on stdout, each as JSON with
//! its length in front. If the browser hangs up, the request is over and we leave.
//!
//!   in:   {"kind": "create" | "get", "options": "..."}
//!   out:  {"response": ...} | {"error": {"name", "message"}} | {"other": true}
//!
//! `other`: the user wants the browser's own dialog, for a phone or a USB key.

use gtk4::prelude::*;
use gtk4::{Align, Orientation, gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use yaho_fido::store::{Passkey, Store};
use yaho_fido::tpm::Tpm;
use yaho_fido::{Kind, Refusal, Request};
use yaho_window::{Face, Pause, Scan, State, cover, draw_on_cpu, label, red_dot, shake};

/// Nobody is there: the site may ask again.
const PATIENCE: Duration = Duration::from_secs(170);

fn receive() -> Option<serde_json::Value> {
    let mut len = [0; 4];
    let mut i = std::io::stdin().lock();
    i.read_exact(&mut len).ok()?;
    let len = u32::from_ne_bytes(len);
    let mut raw = vec![0; usize::try_from(len).ok().filter(|n| *n < 1 << 20)?];
    i.read_exact(&mut raw).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn reply(answer: &serde_json::Value) {
    let raw = answer.to_string();
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(&(raw.len() as u32).to_ne_bytes()).and_then(|_| o.write_all(raw.as_bytes())).and_then(|_| o.flush());
}

/// The login password, asked by the system's own prompt.
fn password_is_right() -> bool {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // the program's name comes before the last ')' and may contain anything
    let Some(start) = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(19)) else { return false };
    // SAFETY: only reads a number.
    let me = format!("{},{start},{}", std::process::id(), unsafe { libc::getuid() });
    let args = ["--action-id", "org.yaho.passkey.use", "--allow-user-interaction", "--process", &me];
    Command::new("pkcheck").args(args).stdout(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    /// Confirm with a face.
    Ask,
    /// Nothing to sign in with.
    None,
    /// The site's account already has a passkey here.
    Already,
    /// Only a last message.
    Done,
}

struct Ui {
    app: gtk4::Application,
    window: gtk4::ApplicationWindow,
    card: gtk4::Overlay,
    face: Face,
    status: gtk4::Label,
    list: gtk4::ListBox,
    go: gtk4::Button,
    password: gtk4::Button,
    other: gtk4::Button,
    request: Arc<Request>,
    passkeys: Vec<Passkey>,
    page: Cell<Page>,
    scan: Scan,
    answered: Cell<bool>,
}

fn name(p: &Passkey) -> String {
    let shown = [&p.name, &p.shown].into_iter().map(|n| yaho_fido::clean(n)).find(|n| !n.is_empty());
    shown.unwrap_or_else(|| "your account".into())
}

impl Ui {
    fn new(app: &gtk4::Application, request: Arc<Request>, passkeys: Vec<Passkey>) -> Rc<Self> {
        let window = gtk4::ApplicationWindow::new(app);
        let page = match (&request.kind, passkeys.is_empty()) {
            (Kind::Register { .. }, true) | (Kind::SignIn { .. }, false) => Page::Ask,
            (Kind::Register { .. }, false) => Page::Already,
            (Kind::SignIn { .. }, true) => Page::None,
        };
        let what = match (&request.kind, page) {
            (Kind::Register { name, shown, .. }, Page::Ask) => {
                let who = if name.is_empty() { shown } else { name };
                if who.is_empty() { "wants to save a passkey here".into() } else { format!("wants to save a passkey for {who}") }
            }
            (_, Page::Already) => "already has a passkey here for this account".into(),
            (_, Page::None) => "You have no passkey for this site yet".into(),
            _ if passkeys.len() > 1 => "wants to sign you in. Which account?".into(),
            _ => format!("wants to sign you in as {}", name(&passkeys[0])),
        };
        let column = |spacing| gtk4::Box::builder().orientation(Orientation::Vertical).spacing(spacing).build();
        let face = Face::default();
        let status = label("", "status");
        let words = column(3);
        words.append(&label(&request.host, "who"));
        words.append(&yaho_window::request(&what));
        let list = gtk4::ListBox::builder().css_classes(["logins"]).build();
        if page == Page::Ask && passkeys.len() > 1 {
            for p in &passkeys {
                let l = gtk4::Label::builder().label(name(p)).css_classes(["title"]).xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).build();
                list.append(&l);
            }
            list.select_row(list.row_at_index(0).as_ref());
        }
        let scroll = gtk4::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(200).hscrollbar_policy(gtk4::PolicyType::Never).build();
        scroll.set_visible(page == Page::Ask && passkeys.len() > 1);
        let go = gtk4::Button::builder().css_classes(["main"]).build();
        let link = |text: &str| gtk4::Button::builder().label(text).css_classes(["link"]).build();
        let (password, other) = (link("Use password"), link("Use another device"));
        let links = gtk4::Box::builder().halign(Align::Center).build();
        links.append(&password);
        links.append(&other);
        let content = column(10);
        content.set_width_request(320);
        content.add_css_class("content");
        content.append(&face.area);
        content.append(&words);
        content.append(&scroll);
        content.append(&status);
        content.append(&go);
        content.append(&links);
        let card = gtk4::Overlay::builder().child(&content).halign(Align::Center).valign(Align::Center).css_classes(["card"]).build();
        let close = red_dot("Cancel (Esc)");
        card.add_overlay(&close);
        cover(&window, &card, &face);

        let ui = Rc::new(Self {
            app: app.clone(),
            window,
            card,
            face,
            status,
            list,
            go,
            password,
            other,
            request,
            passkeys,
            page: Cell::new(page),
            scan: Scan::default(),
            answered: Cell::new(false),
        });
        // the closures keep `ui` alive, which is fine: the program ends with the window
        let click = |b: &gtk4::Button, f: fn(&Rc<Self>)| {
            let ui = ui.clone();
            b.connect_clicked(move |_| f(&ui));
        };
        click(&close, Self::cancel);
        click(&ui.go, Self::act);
        click(&ui.password, |ui| {
            let ui = ui.clone();
            glib::spawn_future_local(async move { ui.by_password().await });
        });
        click(&ui.other, Self::use_other);
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let pause = Pause::default();
        keys.connect_key_pressed({
            let ui = ui.clone();
            move |_, key, _, _| {
                if !pause.lets_through(key) {
                    return glib::Propagation::Stop;
                }
                match key {
                    gdk::Key::Escape => ui.cancel(),
                    gdk::Key::Up | gdk::Key::Down if ui.passkeys.len() > 1 => {
                        let at = ui.list.selected_row().map_or(0, |r| r.index());
                        let to = if key == gdk::Key::Up { at - 1 } else { at + 1 };
                        if let Some(row) = ui.list.row_at_index(to.max(0)) {
                            ui.list.select_row(Some(&row));
                            row.grab_focus(); // scrolls to it
                            ui.go.grab_focus();
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        ui.window.add_controller(keys);
        ui.show_state(State::Ask);
        ui.window.present();
        ui.go.grab_focus();
        let late = ui.clone();
        glib::timeout_add_local_once(PATIENCE, move || late.cancel());
        ui
    }

    fn show_state(&self, new: State) {
        self.face.set(new, &self.status);
        shake(&self.card, new);
        let page = self.page.get();
        self.status.set_label(match (page, new) {
            (Page::None, _) => "Sign in another way, then add one in its security settings",
            (Page::Already, _) => "You can use it to sign in",
            (_, State::Locked) => "Too many tries, use your password",
            (_, State::Password) => "No face check right now, use your password",
            (_, State::Yes) => "Done",
            (_, s) => s.status(),
        });
        self.go.set_label(match (page, new) {
            (Page::None | Page::Already, _) => "OK",
            (_, State::Waiting | State::Looking) => "Scanning",
            (_, State::Yes) => "Done",
            (_, State::Ask) => "Scan now",
            _ => "Scan again",
        });
        self.go.set_visible(page != Page::Done);
        self.go.set_sensitive(new.face_allowed());
        self.password.set_visible(page == Page::Ask);
        self.other.set_visible(matches!(page, Page::Ask | Page::None));
        let busy = matches!(new, State::Yes | State::Checking);
        self.password.set_sensitive(!busy);
        self.other.set_sensitive(!busy);
    }

    /// Sends the one answer, then closes after `rest`.
    fn finish(&self, answer: &serde_json::Value, rest: Duration) {
        if self.answered.replace(true) {
            return;
        }
        self.scan.stop();
        reply(answer);
        let app = self.app.clone();
        glib::timeout_add_local_once(rest, move || app.quit());
    }

    fn cancel(self: &Rc<Self>) {
        let why = if self.page.get() == Page::Already { Refusal::Already } else { Refusal::Cancelled };
        self.finish(&why.answer(), Duration::ZERO);
    }

    fn act(self: &Rc<Self>) {
        if self.page.get() != Page::Ask {
            return self.cancel();
        }
        if self.face.get().face_allowed() {
            let ui = self.clone();
            glib::spawn_future_local(async move {
                ui.show_state(State::Waiting);
                match ui.scan.run(|s| ui.show_state(s)).await {
                    _ if ui.answered.get() || !ui.window.is_visible() => {}
                    State::Yes => ui.confirmed().await,
                    other => ui.show_state(other),
                }
            });
        }
    }

    async fn by_password(self: &Rc<Self>) {
        self.window.set_visible(false); // two windows can't both have the keyboard
        self.scan.stop();
        let right = gio::spawn_blocking(password_is_right).await.unwrap_or(false);
        self.window.set_visible(true);
        self.show_state(State::Ask);
        self.go.grab_focus();
        if right && !self.answered.get() {
            self.confirmed().await;
        }
    }

    fn use_other(self: &Rc<Self>) {
        self.page.set(Page::Done);
        self.show_state(State::Ask);
        self.status.set_label("Try again on the site within 30 seconds. Your browser will ask.");
        self.finish(&serde_json::json!({"other": true}), Duration::from_millis(2500));
    }

    /// The user has been seen, so the chip may work.
    async fn confirmed(self: &Rc<Self>) {
        self.show_state(State::Checking);
        self.status.set_label("Just a moment");
        let chosen = self.list.selected_row().map_or(0, |r| r.index() as usize);
        let (request, passkey) = (self.request.clone(), self.passkeys.get(chosen).cloned());
        let made = gio::spawn_blocking(move || {
            let mut tpm = Tpm::open()?;
            match passkey {
                Some(p) => request.sign_in(&mut tpm, &p),
                None => request.register(&mut tpm, &Store::default()),
            }
        });
        match made.await {
            Ok(Ok(answer)) => {
                self.show_state(State::Yes);
                self.finish(&answer, Duration::from_millis(750));
            }
            other => {
                if let Ok(Err(e)) = other {
                    eprintln!("yaho-passkey: {e:#}");
                }
                self.page.set(Page::Done);
                self.show_state(State::No);
                self.status.set_label("That didn't work. Nothing was sent to the site.");
                self.finish(&Refusal::Broken.answer(), Duration::from_secs(3));
            }
        }
    }
}

fn main() -> glib::ExitCode {
    draw_on_cpu();
    let read = receive().and_then(|m| Some(Request::read(m["kind"].as_str()?, m["options"].as_str()?)));
    let request = match read {
        Some(Ok(Ok(r))) => Arc::new(r),
        Some(Ok(Err(refusal))) => {
            reply(&refusal.answer());
            return glib::ExitCode::SUCCESS;
        }
        other => {
            if let Some(Err(e)) = other {
                eprintln!("yaho-passkey: {e:#}");
            }
            reply(&Refusal::Broken.answer());
            return glib::ExitCode::FAILURE;
        }
    };
    let found = Tpm::open().and_then(|mut t| request.matching(&mut t, &Store::default()));
    let passkeys = match found {
        Ok(p) => p,
        Err(e) => {
            eprintln!("yaho-passkey: {e:#}");
            reply(&Refusal::Broken.answer());
            return glib::ExitCode::FAILURE;
        }
    };
    // the site or the browser gave up
    std::thread::spawn(|| {
        let _ = std::io::stdin().lock().read(&mut [0]);
        std::process::exit(0);
    });
    let app = gtk4::Application::builder().flags(gio::ApplicationFlags::NON_UNIQUE).build();
    let ui: RefCell<Option<Rc<Ui>>> = RefCell::default();
    app.connect_activate(move |app| _ = ui.replace(Some(Ui::new(app, request.clone(), passkeys.clone()))));
    app.run_with_args::<&str>(&[])
}
