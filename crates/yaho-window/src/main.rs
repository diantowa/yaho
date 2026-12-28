//! The one window yaho asks in. It decides nothing: it shows a request, reports what the
//! user did on stdout, and changes its state on orders from stdin.
//!
//!   in:   waiting | looking | yes | no | nobody | blocked | lost | locked | wrong-password | password | checking
//!   out:  start | password TEXT | cancel

use gtk4::prelude::*;
use gtk4::{Align, Orientation, gdk, glib};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, Write};
use std::rc::Rc;
use yaho_window::{Face, Pause, State, cover, draw_on_cpu, label, request, red_dot, shake};

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|_| out.flush());
}

fn build(app: &gtk4::Application, first: State, who: &str, what: &str) {
    let window = gtk4::ApplicationWindow::new(app);

    // stays set: a wrong password must not bring the face back
    let locked = Rc::new(Cell::new(false));

    let face = Face::default();
    let status = label("", "status");
    let password = gtk4::PasswordEntry::builder().placeholder_text("Password").show_peek_icon(true).build();
    let cancel = red_dot("Cancel (Esc)");
    let go = gtk4::Button::builder().css_classes(["main"]).build();
    let other = gtk4::Button::builder().css_classes(["link"]).halign(Align::Center).build();
    let content = gtk4::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(320)
        .css_classes(["content"])
        .build();
    let words = gtk4::Box::builder().orientation(Orientation::Vertical).spacing(3).build();
    words.append(&label(who, "who"));
    words.append(&request(what));
    content.append(&face.area);
    content.append(&words);
    content.append(&status);
    content.append(&password);
    content.append(&go);
    content.append(&other);
    let card = gtk4::Overlay::builder().child(&content).halign(Align::Center).valign(Align::Center).css_classes(["card"]).build();
    card.add_overlay(&cancel);
    cover(&window, &card, &face);

    // the password field only shows once it is wanted: the face comes first
    let typing = Rc::new(Cell::new(false));
    let refresh = Rc::new({
        let (face, password, go, locked) = (face.clone(), password.clone(), go.clone(), locked.clone());
        let (typing, other) = (typing.clone(), other.clone());
        move || {
            let typed = !password.text().is_empty();
            let by_password = typing.get();
            let busy = matches!(face.get(), State::Checking | State::Yes);
            password.set_visible(by_password);
            password.set_editable(!busy);
            go.set_label(match (by_password, face.get()) {
                (true, _) => "Unlock",
                (_, State::Waiting | State::Looking) => "Scanning",
                (_, State::Yes) => "Done",
                (_, State::Ask) => "Scan now",
                _ => "Scan again",
            });
            go.set_sensitive(!busy && if by_password { typed } else { face.get().face_allowed() });
            other.set_label(if by_password { "Use face instead" } else { "Use password instead" });
            other.set_visible(!locked.get());
            other.set_sensitive(!busy);
        }
    });
    let focus = Rc::new({
        let (typing, password, go) = (typing.clone(), password.clone(), go.clone());
        move || _ = if typing.get() { password.grab_focus() } else { go.grab_focus() }
    });
    let set = Rc::new({
        let (face, status, card) = (face.clone(), status.clone(), card.clone());
        let (password, refresh, app) = (password.clone(), refresh.clone(), app.clone());
        let (locked, typing, focus) = (locked.clone(), typing.clone(), focus.clone());
        move |new: State| {
            face.set(new, &status);
            if new.needs_password() {
                typing.set(true);
            }
            locked.set(locked.get() || matches!(new, State::Locked | State::Password));
            status.set_label(new.status());
            shake(&card, new);
            if new == State::WrongPassword {
                password.set_text("");
            }
            if new == State::Yes {
                password.set_sensitive(false);
                let app = app.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(750), move || app.quit());
            }
            refresh();
            focus();
        }
    });
    set(first);

    password.connect_changed({
        let refresh = refresh.clone();
        move |_| refresh()
    });
    let act = Rc::new({
        let (face, password, typing) = (face.clone(), password.clone(), typing.clone());
        move || {
            if matches!(face.get(), State::Checking | State::Yes) {
                return;
            }
            let text = password.text();
            if typing.get() {
                if !text.is_empty() {
                    say(&format!("password {text}"));
                }
            } else if face.get().face_allowed() {
                say("start");
            }
        }
    });
    password.connect_activate({
        let act = act.clone();
        move |_| act()
    });
    go.connect_clicked(move |_| act());
    other.connect_clicked({
        let (typing, refresh, focus, password) = (typing.clone(), refresh.clone(), focus.clone(), password.clone());
        move |_| {
            typing.set(!typing.get());
            password.set_text("");
            refresh();
            focus();
        }
    });
    let stop = {
        let app = app.clone();
        move || {
            say("cancel");
            app.quit();
        }
    };
    cancel.connect_clicked({
        let stop = stop.clone();
        move |_| stop()
    });
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let pause = Pause::default();
    keys.connect_key_pressed(move |_, key, _, _| {
        if !typing.get() && !pause.lets_through(key) {
            return glib::Propagation::Stop;
        }
        if key == gdk::Key::Escape {
            stop();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);

    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(Some(line));
        }
        let _ = tx.send(None);
    });
    let rx = RefCell::new(rx);
    let app = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(15), move || {
        while let Ok(line) = rx.borrow_mut().try_recv() {
            match line {
                Some(l) => {
                    if let Some(s) = State::parse(l.trim()) {
                        set(s);
                    }
                }
                // whoever asked is gone; a finished animation may still play
                None if face.get() != State::Yes => app.quit(),
                None => {}
            }
        }
        glib::ControlFlow::Continue
    });
    window.present();
    focus();
}

fn main() -> glib::ExitCode {
    draw_on_cpu();
    let args: Vec<String> = std::env::args().collect();
    // yaho-window STATE WHO WHAT
    let first = args.get(1).and_then(|s| State::parse(s)).unwrap_or(State::Ask);
    let who = args.get(2).cloned().unwrap_or_else(|| "yaho".into());
    let what = args.get(3).cloned().unwrap_or_else(|| "wants to check that it is you".into());
    let app = gtk4::Application::builder().flags(gtk4::gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(move |a| build(a, first, &who, &what));
    app.run_with_args::<&str>(&[])
}
