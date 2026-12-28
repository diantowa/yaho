//! The password window: search, then copy or type. It only reads the vault.
//!
//!   yaho-vault [FILE.kdbx]     default: ~/.local/share/yaho/vault.kdbx
//!
//! The first start asks for the master password and stays in the background with the vault
//! open. Starting it again shows the window, which then opens with a face. Closing it locks.
//! The face check guards against someone at the keyboard. It does not guard against harmful
//! programs running as the same user.

use gtk4::prelude::*;
use gtk4::{Align, Orientation, gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;
use yaho_kdbx::{Item, Problem, Secret, Vault};
use yaho_window::{Face, Scan, State, cover, draw_on_cpu, label, red_dot, shake};

const WTYPE: &str = match option_env!("YAHO_WTYPE") {
    Some(path) => path,
    None => "wtype",
};
/// Milliseconds. Every wtype is a new keyboard; programs need a moment to notice it, or the
/// first letter gets lost.
const PAUSE: &str = "80";
/// An open window that nobody uses locks itself.
const IDLE: Duration = Duration::from_secs(60);
const CLIPBOARD: Duration = Duration::from_secs(30);
const HINT: &str = "Enter  copy password\nCtrl+Enter  type login    Ctrl+U  copy username";

struct Ui {
    app: gtk4::Application,
    window: gtk4::ApplicationWindow,
    card: gtk4::Overlay,
    face: Face,
    status: gtk4::Label,
    password: gtk4::PasswordEntry,
    go: gtk4::Button,
    other: gtk4::Button,
    lock: gtk4::Box,
    find: gtk4::Box,
    search: gtk4::Entry,
    list: gtk4::ListBox,
    empty: gtk4::Label,
    hint: gtk4::Label,
    path: PathBuf,
    vault: RefCell<Option<Vault>>,
    found: RefCell<Vec<Item>>,
    /// The master password is being asked for instead of a face.
    typing: Cell<bool>,
    /// Counts openings, so that an answer to an earlier one is dropped.
    turn: Cell<u32>,
    scan: Scan,
    idle: RefCell<Option<glib::SourceId>>,
    copies: Cell<u32>,
}

/// Presses keys in the window that has the focus. The text goes through a pipe, because
/// arguments can be read by every user.
fn type_login(user: &str, password: &str) -> std::io::Result<()> {
    let run = |args: &[&str], text: &str| -> std::io::Result<()> {
        let mut c = Command::new(WTYPE).args(args).stdin(Stdio::piped()).spawn()?;
        if let Some(mut i) = c.stdin.take() {
            i.write_all(text.as_bytes())?;
        }
        if c.wait()?.success() { Ok(()) } else { Err(std::io::Error::other("wtype failed")) }
    };
    if !user.is_empty() {
        run(&["-s", PAUSE, "-"], user)?;
        run(&["-s", PAUSE, "-k", "Tab"], "")?;
    }
    run(&["-s", PAUSE, "-"], password)
}

fn notify(text: &str) {
    let _ = Command::new("notify-send").args(["-a", "yaho", "yaho", text]).spawn().map(|mut c| std::thread::spawn(move || c.wait()));
}

impl Ui {
    fn new(app: &gtk4::Application, path: PathBuf) -> Rc<Self> {
        let window = gtk4::ApplicationWindow::new(app);
        let column = |spacing| gtk4::Box::builder().orientation(Orientation::Vertical).spacing(spacing).build();
        let face = Face::default();
        let status = label("", "status");
        let password = gtk4::PasswordEntry::builder().placeholder_text("Master password").show_peek_icon(true).build();
        let go = gtk4::Button::builder().css_classes(["main"]).build();
        let other = gtk4::Button::builder().css_classes(["link"]).halign(Align::Center).build();
        let lock = column(10);
        lock.append(&face.area);
        lock.append(&label("Passwords", "who"));
        lock.append(&status);
        lock.append(&password);
        lock.append(&go);
        lock.append(&other);

        let search = gtk4::Entry::builder().placeholder_text("Search passwords").margin_top(14).build();
        search.update_property(&[gtk4::accessible::Property::Label("Search passwords")]);
        let list = gtk4::ListBox::builder().css_classes(["logins"]).activate_on_single_click(false).build();
        let empty = label("", "status");
        list.set_placeholder(Some(&empty));
        let scroll = gtk4::ScrolledWindow::builder().child(&list).height_request(300).hscrollbar_policy(gtk4::PolicyType::Never).build();
        let hint = label(HINT, "status");
        hint.set_max_width_chars(60);
        let find = column(10);
        find.append(&search);
        find.append(&scroll);
        find.append(&hint);

        let content = column(0);
        content.set_width_request(320);
        content.add_css_class("content");
        content.append(&lock);
        content.append(&find);
        let card = gtk4::Overlay::builder().child(&content).halign(Align::Center).valign(Align::Center).css_classes(["card"]).build();
        let close = red_dot("Close (Esc)");
        card.add_overlay(&close);
        cover(&window, &card, &face);

        let ui = Rc::new(Self {
            app: app.clone(),
            window,
            card,
            face,
            status,
            password,
            go,
            other,
            lock,
            find,
            search,
            list,
            empty,
            hint,
            path,
            vault: RefCell::default(),
            found: RefCell::default(),
            typing: Cell::new(true),
            turn: Cell::default(),
            scan: Scan::default(),
            idle: RefCell::default(),
            copies: Cell::default(),
        });
        let on = |f: fn(&Rc<Self>)| {
            let ui = Rc::downgrade(&ui);
            move || _ = ui.upgrade().map(|ui| f(&ui))
        };
        close.connect_clicked({
            let f = on(Self::hide);
            move |_| f()
        });
        ui.go.connect_clicked({
            let f = on(Self::unlock);
            move |_| f()
        });
        ui.password.connect_activate({
            let f = on(Self::unlock);
            move |_| f()
        });
        ui.password.connect_changed({
            let f = on(|ui| ui.refresh());
            move |_| f()
        });
        ui.other.connect_clicked({
            let f = on(|ui| {
                ui.scan.stop();
                ui.password.set_text("");
                ui.typing.set(!ui.typing.get());
                ui.show_state(State::Ask);
            });
            move |_| f()
        });
        ui.search.connect_changed({
            let f = on(Self::fill);
            move |_| f()
        });
        ui.search.connect_activate({
            let f = on(Self::copy_password);
            move |_| f()
        });
        ui.list.connect_row_activated({
            let f = on(Self::copy_password);
            move |_, _| f()
        });
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let ui = Rc::downgrade(&ui);
            move |_, key, _, held| ui.upgrade().map_or(glib::Propagation::Proceed, |ui| ui.key(key, held))
        });
        ui.window.add_controller(keys);
        ui
    }

    // ------------------------------------------------------------ opening and closing

    fn show(self: &Rc<Self>) {
        if self.window.is_visible() {
            return;
        }
        self.turn.set(self.turn.get() + 1);
        self.typing.set(self.vault.borrow().is_none());
        self.find.set_visible(false);
        self.lock.set_visible(true);
        self.show_state(State::Ask);
        self.touch();
        self.window.present();
        self.focus();
    }

    /// Locks. The vault stays in memory, out of sight until the next face or password.
    fn hide(self: &Rc<Self>) {
        self.turn.set(self.turn.get() + 1);
        self.scan.stop();
        if let Some(timer) = self.idle.take() {
            timer.remove();
        }
        self.window.set_visible(false);
        self.password.set_text("");
        self.search.set_text("");
        self.found.take();
        self.list.remove_all();
        // without an open vault there is nothing to stay for
        if self.vault.borrow().is_none() {
            self.app.quit();
        }
    }

    fn touch(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(IDLE, move || {
            if let Some(ui) = ui.upgrade() {
                ui.idle.take();
                ui.hide();
            }
        });
        if let Some(old) = self.idle.replace(Some(timer)) {
            old.remove();
        }
    }

    // ------------------------------------------------------------ the locked side

    fn show_state(&self, new: State) {
        self.face.set(new, &self.status);
        shake(&self.card, new);
        if new.needs_password() {
            self.typing.set(true);
        }
        self.status.set_label(match new {
            State::Ask if self.typing.get() => "Enter your master password",
            State::WrongPassword => "Wrong master password, try again",
            State::Locked => "Too many tries, use your master password",
            State::Password => "No face check right now, use your master password",
            State::Checking => "Opening the vault",
            other => other.status(),
        });
        self.refresh();
        self.focus();
    }

    fn refresh(&self) {
        let (state, typing) = (self.face.get(), self.typing.get());
        let busy = matches!(state, State::Checking | State::Yes);
        self.password.set_visible(typing);
        self.password.set_editable(!busy);
        self.go.set_label(match (typing, state) {
            (true, _) => "Open",
            (_, State::Waiting | State::Looking) => "Scanning",
            (_, State::Yes) => "Done",
            (_, State::Ask) => "Scan now",
            _ => "Scan again",
        });
        self.go.set_sensitive(!busy && if typing { !self.password.text().is_empty() } else { state.face_allowed() });
        self.other.set_label(if typing { "Use face instead" } else { "Use master password instead" });
        self.other.set_visible(self.vault.borrow().is_some() && !matches!(state, State::Locked | State::Password));
        self.other.set_sensitive(!busy);
    }

    fn focus(&self) {
        let w: &gtk4::Widget = if self.find.is_visible() {
            self.search.upcast_ref()
        } else if self.typing.get() {
            self.password.upcast_ref()
        } else {
            self.go.upcast_ref()
        };
        w.grab_focus();
    }

    fn unlock(self: &Rc<Self>) {
        if matches!(self.face.get(), State::Checking | State::Yes) {
            return;
        }
        let ui = self.clone();
        if !self.typing.get() {
            if self.face.get().face_allowed() {
                glib::spawn_future_local(async move { ui.by_face().await });
            }
        } else if !self.password.text().is_empty() {
            glib::spawn_future_local(async move { ui.by_password().await });
        }
    }

    async fn by_password(self: &Rc<Self>) {
        let turn = self.turn.get();
        let (path, typed) = (self.path.clone(), Secret::new(self.password.text().into()));
        self.show_state(State::Checking);
        let opened = gio::spawn_blocking(move || Vault::open(&path, typed)).await;
        if turn != self.turn.get() {
            return;
        }
        self.password.set_text("");
        match opened {
            Ok(Ok(vault)) => {
                self.vault.replace(Some(vault));
                self.enter().await;
            }
            Ok(Err(Problem::WrongPassword)) => self.show_state(State::WrongPassword),
            Ok(Err(why)) => {
                self.show_state(State::Password);
                self.status.set_label(&why.to_string());
            }
            Err(_) => {
                self.show_state(State::Password);
                self.status.set_label("Can't read the vault");
            }
        }
    }

    async fn by_face(self: &Rc<Self>) {
        let turn = self.turn.get();
        // closed, or the password was chosen instead
        let gone = || turn != self.turn.get() || self.typing.get();
        // counts as busy at once, so that a second Enter does not start a second scan
        self.show_state(State::Waiting);
        let on_the_way = |s| {
            if !gone() {
                self.show_state(s);
            }
        };
        match self.scan.run(on_the_way).await {
            _ if gone() => {}
            State::Yes => self.enter().await,
            other => self.show_state(other),
        }
    }

    // ------------------------------------------------------------ the open side

    async fn enter(self: &Rc<Self>) {
        let turn = self.turn.get();
        self.show_state(State::Yes);
        let Some(vault) = self.vault.take() else { return };
        let tick = glib::timeout_future(Duration::from_millis(450));
        let read = gio::spawn_blocking(move || vault.refresh()).await;
        let problem = match read {
            Ok((vault, problem)) => {
                self.vault.replace(Some(vault));
                problem
            }
            Err(_) => None,
        };
        tick.await;
        if turn != self.turn.get() {
            return;
        }
        self.hint.set_label(&problem.map_or(HINT.into(), |p| format!("{p}. Showing the last version.")));
        self.lock.set_visible(false);
        self.find.set_visible(true);
        self.fill();
        self.focus();
    }

    fn fill(self: &Rc<Self>) {
        // the list is locked too while the window is
        if !self.find.is_visible() {
            return;
        }
        let text = self.search.text();
        let found = self.vault.borrow().as_ref().map(|v| v.search(&text)).unwrap_or_default();
        self.empty.set_label(if text.is_empty() { "This vault is empty" } else { "Nothing found" });
        self.list.remove_all();
        for i in &found {
            let line = |text: &str, class: &str| {
                gtk4::Label::builder().label(text).css_classes([class]).xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).build()
            };
            let row = gtk4::Box::builder().orientation(Orientation::Vertical).spacing(1).build();
            row.append(&line(if i.title.is_empty() { "No title" } else { &i.title }, "title"));
            let below = [i.user.as_str(), i.site.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            row.append(&line(&below, "detail"));
            self.list.append(&row);
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        self.found.replace(found);
    }

    fn chosen(&self) -> Option<Item> {
        let n = self.list.selected_row()?.index();
        self.found.borrow().get(usize::try_from(n).ok()?).cloned()
    }

    fn move_by(&self, step: i32) {
        let n = self.list.selected_row().map_or(0, |r| r.index() + step);
        if let Some(row) = self.list.row_at_index(n.max(0)) {
            self.list.select_row(Some(&row));
            // scroll to it, but keep typing in the search field
            row.grab_focus();
            self.search.grab_focus_without_selecting();
        }
    }

    fn key(self: &Rc<Self>, key: gdk::Key, held: gdk::ModifierType) -> glib::Propagation {
        self.touch();
        let ctrl = held.contains(gdk::ModifierType::CONTROL_MASK);
        let open = self.find.is_visible();
        match key {
            gdk::Key::Escape => self.hide(),
            gdk::Key::Down if open => self.move_by(1),
            gdk::Key::Up if open => self.move_by(-1),
            gdk::Key::Return | gdk::Key::KP_Enter if open && ctrl => self.type_chosen(),
            gdk::Key::Return | gdk::Key::KP_Enter if open => self.copy_password(),
            gdk::Key::u if open && ctrl => {
                if let Some(i) = self.chosen().filter(|i| !i.user.is_empty()) {
                    self.window.clipboard().set_text(&i.user);
                    self.hint.set_label(&format!("Username of {} copied", i.title));
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn chosen_password(&self) -> Option<(Item, Secret)> {
        let item = self.chosen()?;
        let password = self.vault.borrow().as_ref()?.password(item.id);
        if password.is_none() {
            self.hint.set_label(&format!("{} has no password of its own", item.title));
        }
        Some((item, password?))
    }

    fn copy_password(self: &Rc<Self>) {
        let Some((item, password)) = self.chosen_password() else { return };
        // the second part tells clipboard managers not to keep it
        let text = gdk::ContentProvider::for_bytes("text/plain;charset=utf-8", &glib::Bytes::from(password.as_bytes()));
        let hint = gdk::ContentProvider::for_bytes("x-kde-passwordManagerHint", &glib::Bytes::from_static(b"secret"));
        let clipboard = self.window.clipboard();
        if clipboard.set_content(Some(&gdk::ContentProvider::new_union(&[text, hint]))).is_err() {
            self.hint.set_label("Couldn't copy the password");
            return;
        }
        let copy = self.copies.get() + 1;
        self.copies.set(copy);
        let ui = self.clone();
        glib::timeout_add_local_once(CLIPBOARD, move || {
            // something copied later, here or elsewhere, stays
            if ui.copies.get() == copy && clipboard.is_local() {
                let _ = clipboard.set_content(None::<&gdk::ContentProvider>);
            }
        });
        notify(&format!("Password of {} copied. It clears in 30 seconds.", item.title));
        self.hide();
    }

    fn type_chosen(self: &Rc<Self>) {
        let Some((item, password)) = self.chosen_password() else { return };
        self.hide();
        // time for the focus to go back, and for Ctrl to be let go
        glib::timeout_add_local_once(Duration::from_millis(350), move || {
            std::thread::spawn(move || {
                if let Err(e) = type_login(&item.user, &password) {
                    notify(&format!("Couldn't type the login: {e}"));
                }
            });
        });
    }
}

fn main() -> glib::ExitCode {
    draw_on_cpu();
    // the vault is in our memory: no core dumps, and no other program may look inside
    // SAFETY: plain numbers.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let path = std::env::args_os().nth(1).map_or_else(|| glib::user_data_dir().join("yaho/vault.kdbx"), PathBuf::from);
    let app = gtk4::Application::builder().application_id("org.yaho.Vault").build();
    let ui: Rc<RefCell<Option<Rc<Ui>>>> = Rc::default();
    // a second start only reaches this, in the first one
    app.connect_activate(move |app| ui.borrow_mut().get_or_insert_with(|| Ui::new(app, path.clone())).show());
    app.run_with_args::<&str>(&[])
}
