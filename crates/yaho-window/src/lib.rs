//! What yaho's windows share: the face, its states and the style.

use gtk4::prelude::*;
use gtk4::{Align, cairo, gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::f64::consts::{PI, TAU};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

/// Changed only for tests, and only when building.
const RUN: &str = match option_env!("YAHO_TEST_DIR") {
    Some(dir) => dir,
    None => "/run/yaho",
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Ask,
    /// The camera is not there yet, for example right after sleep.
    Waiting,
    Looking,
    Yes,
    No,
    Nobody,
    Locked,
    WrongPassword,
    /// The camera key is off.
    Blocked,
    /// The camera did not come back.
    Lost,
    /// No face for this request, only a password.
    Password,
    Checking,
}

impl State {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "waiting" => Self::Waiting,
            "looking" => Self::Looking,
            "yes" => Self::Yes,
            "no" => Self::No,
            "nobody" => Self::Nobody,
            "locked" => Self::Locked,
            "wrong-password" => Self::WrongPassword,
            "lost" => Self::Lost,
            "blocked" => Self::Blocked,
            "password" => Self::Password,
            "checking" => Self::Checking,
            _ => return None,
        })
    }

    pub fn status(self) -> &'static str {
        match self {
            Self::Ask => "Ready when you are",
            Self::Waiting => "Waiting for the camera",
            Self::Looking => "Camera on, looking for you",
            Self::Yes => "Welcome back",
            Self::No => "Face not recognised",
            Self::Nobody => "No face seen, camera off",
            Self::Locked => "Too many tries, use your password",
            Self::WrongPassword => "Wrong password, try again",
            Self::Blocked => "Camera is off, press the camera key",
            Self::Lost => "Camera not found, try again",
            Self::Password => "Enter your password",
            Self::Checking => "Checking your password",
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Self::Ask | Self::Waiting | Self::Nobody | Self::Blocked | Self::Lost | Self::Password | Self::Checking => "",
            Self::Looking => "busy",
            Self::Yes => "ok",
            Self::No | Self::Locked | Self::WrongPassword => "error",
        }
    }

    /// Whether this state is about a password, so that the field has to be there.
    pub fn needs_password(self) -> bool {
        matches!(self, Self::Locked | Self::WrongPassword | Self::Password | Self::Checking)
    }

    pub fn face_allowed(self) -> bool {
        matches!(self, Self::Ask | Self::No | Self::Nobody | Self::WrongPassword | Self::Blocked | Self::Lost)
    }
}

/// `t` counts seconds since the state began.
fn draw_face(c: &cairo::Context, size: f64, colour: gdk::RGBA, state: State, t: f64) {
    let rgb = |c: &cairo::Context, alpha: f64| {
        c.set_source_rgba(colour.red() as f64, colour.green() as f64, colour.blue() as f64, alpha);
    };
    c.scale(size / 100.0, size / 100.0);
    c.set_line_cap(cairo::LineCap::Round);
    c.set_line_join(cairo::LineJoin::Round);
    c.set_line_width(5.0);
    let _ = (|| -> Result<(), cairo::Error> {
        if state == State::Yes {
            // the frame closes into a ring, then the tick is drawn
            let ring = (t / 0.22).min(1.0);
            rgb(c, 1.0);
            c.arc(50.0, 50.0, 42.0, -PI / 2.0, -PI / 2.0 + TAU * ring);
            c.stroke()?;
            let tick = ((t - 0.16) / 0.2).clamp(0.0, 1.0);
            if tick > 0.0 {
                let (a, b, d) = ((32.0, 52.0), (45.0, 65.0), (69.0, 38.0));
                let first = (tick / 0.35).min(1.0);
                let second = ((tick - 0.35) / 0.65).max(0.0);
                c.move_to(a.0, a.1);
                c.line_to(a.0 + (b.0 - a.0) * first, a.1 + (b.1 - a.1) * first);
                if second > 0.0 {
                    c.line_to(b.0 + (d.0 - b.0) * second, b.1 + (d.1 - b.1) * second);
                }
                c.stroke()?;
            }
            return Ok(());
        }
        // four corners; they breathe while the camera is on
        let grow = if state == State::Looking { (t * TAU * 0.9).sin() * 2.0 } else { 0.0 };
        let (lo, hi, r, arm) = (10.0 - grow, 90.0 + grow, 15.0, 10.0);
        rgb(c, 1.0);
        for (x, y, sx, sy) in [(lo, lo, 1.0, 1.0), (hi, lo, -1.0, 1.0), (hi, hi, -1.0, -1.0), (lo, hi, 1.0, -1.0)] {
            c.move_to(x, y + sy * (r + arm));
            c.line_to(x, y + sy * r);
            c.curve_to(x, y + sy * r * 0.45, x + sx * r * 0.45, y, x + sx * r, y);
            c.line_to(x + sx * (r + arm), y);
            c.stroke()?;
        }
        // eyes blink now and then, nose, mouth
        let blink = if state == State::Looking && (t % 2.4) > 2.25 { 0.15 } else { 1.0 };
        for x in [35.0, 65.0] {
            c.move_to(x, 40.0 - 4.0 * blink);
            c.line_to(x, 40.0 + 4.0 * blink);
            c.stroke()?;
        }
        c.move_to(51.0, 38.0);
        c.line_to(51.0, 53.0);
        c.curve_to(51.0, 56.0, 49.0, 57.0, 46.0, 57.0);
        c.stroke()?;
        let sad = matches!(state, State::No | State::Locked | State::WrongPassword);
        if sad {
            c.arc(50.0, 82.0, 17.0, PI * 1.25, PI * 1.75);
        } else {
            c.arc(50.0, 54.0, 19.0, PI * 0.25, PI * 0.75);
        }
        c.stroke()?;
        if state == State::Looking {
            let y = 50.0 - (t * TAU * 0.55).cos() * 34.0;
            let g = cairo::LinearGradient::new(8.0, 0.0, 92.0, 0.0);
            let (r, gr, b) = (colour.red() as f64, colour.green() as f64, colour.blue() as f64);
            g.add_color_stop_rgba(0.0, r, gr, b, 0.0);
            g.add_color_stop_rgba(0.5, r, gr, b, 0.9);
            g.add_color_stop_rgba(1.0, r, gr, b, 0.0);
            c.set_source(&g)?;
            c.set_line_width(2.5);
            c.move_to(8.0, y);
            c.line_to(92.0, y);
            c.stroke()?;
        }
        Ok(())
    })();
}

/// The drawn face with its state.
#[derive(Clone)]
pub struct Face {
    pub area: gtk4::DrawingArea,
    state: Rc<Cell<State>>,
    since: Rc<Cell<i64>>,
    ticking: Rc<Cell<bool>>,
}

impl Default for Face {
    fn default() -> Self {
        let area = gtk4::DrawingArea::builder()
            .content_width(76)
            .content_height(76)
            .halign(Align::Center)
            .margin_bottom(6)
            .css_classes(["face"])
            .build();
        let state = Rc::new(Cell::new(State::Ask));
        let since = Rc::new(Cell::new(glib::monotonic_time()));
        area.set_draw_func({
            let (state, since) = (state.clone(), since.clone());
            move |a, c, w, _| {
                let t = (glib::monotonic_time() - since.get()) as f64 / 1e6;
                draw_face(c, w as f64, a.color(), state.get(), t);
            }
        });
        Self { area, state, since, ticking: Rc::default() }
    }
}

impl Face {
    pub fn get(&self) -> State {
        self.state.get()
    }

    /// Colours the face and `status` too.
    pub fn set(&self, new: State, status: &gtk4::Label) {
        self.state.set(new);
        self.since.set(glib::monotonic_time());
        for w in [self.area.upcast_ref::<gtk4::Widget>(), status.upcast_ref()] {
            for c in ["busy", "ok", "error"] {
                w.remove_css_class(c);
            }
            if !new.class().is_empty() {
                w.add_css_class(new.class());
            }
        }
        self.area.queue_draw();
        // draw at screen speed only while something moves
        if matches!(new, State::Looking | State::Yes) && !self.ticking.replace(true) {
            let (state, ticking) = (self.state.clone(), self.ticking.clone());
            self.area.add_tick_callback(move |f, _| {
                f.queue_draw();
                let on = matches!(state.get(), State::Looking | State::Yes);
                ticking.set(on);
                if on { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
            });
        }
    }
}

/// Shakes the card for a mistake.
pub fn shake(card: &gtk4::Overlay, new: State) {
    card.remove_css_class("shake");
    if matches!(new, State::No | State::WrongPassword) {
        // a frame later, so that a second mistake shakes again
        let card = card.clone();
        glib::idle_add_local_once(move || card.add_css_class("shake"));
    }
}

/// Looks like the Mac's red dot; the button around it is larger, so it is easy to hit.
pub fn red_dot(tip: &str) -> gtk4::Button {
    let dot = gtk4::Image::builder().icon_name("window-close-symbolic").pixel_size(10).halign(Align::Center).valign(Align::Center).css_classes(["dot"]).build();
    let b = gtk4::Button::builder().child(&dot).css_classes(["close"]).tooltip_text(tip).halign(Align::Start).valign(Align::Start).build();
    b.update_property(&[gtk4::accessible::Property::Label(tip)]);
    b
}

/// Covers the screen, dims it and takes the keyboard.
pub fn cover(window: &gtk4::ApplicationWindow, card: &gtk4::Overlay) {
    use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
    load_css(window);
    window.init_layer_shell();
    window.set_namespace(Some("yaho"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.set_exclusive_zone(-1);
    for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(e, true);
    }
    let backdrop = gtk4::Box::builder().css_classes(["backdrop"]).build();
    card.set_hexpand(true);
    backdrop.append(card);
    window.set_child(Some(&backdrop));
}

/// Colours for themes that don't name theirs, such as GTK's own. The names are libadwaita's.
const LIGHT: &str = "
@define-color window_bg_color #fafafb; @define-color window_fg_color #2f2f34;
@define-color accent_color #0461be; @define-color accent_bg_color #2a72cf; @define-color accent_fg_color #ffffff;
@define-color success_color #1a7340; @define-color error_color #c30000;";
const DARK: &str = "
@define-color window_bg_color #1d1d20; @define-color window_fg_color #f4f4f5;
@define-color accent_color #81d0ff; @define-color accent_bg_color #2a72cf; @define-color accent_fg_color #ffffff;
@define-color success_color #78e9ab; @define-color error_color #ff938c;";

/// What the desktop asks for, or else the older GTK setting.
fn is_dark(settings: &gtk4::Settings) -> bool {
    // GTK 4.20 and later
    if settings.find_property("gtk-interface-color-scheme").is_some() {
        let scheme = settings.property_value("gtk-interface-color-scheme");
        match glib::EnumValue::from_value(&scheme).map(|(_, v)| v.nick().to_owned()).as_deref() {
            Some("dark") => return true,
            Some("light") => return false,
            _ => {}
        }
    }
    settings.is_gtk_application_prefer_dark_theme()
}

fn load_css(window: &gtk4::ApplicationWindow) {
    let display = &WidgetExt::display(window);
    // GTK's own theme has a red that is hard to read on dark. Only a theme that names the rest too
    // knows better than us. GTK gives themes the rank "settings".
    #[allow(deprecated)] // there is no other way to ask
    let named = window.style_context().lookup_color("window_bg_color").is_some();
    let rank = if named { gtk4::STYLE_PROVIDER_PRIORITY_FALLBACK } else { gtk4::STYLE_PROVIDER_PRIORITY_SETTINGS + 1 };
    let spare = gtk4::CssProvider::new();
    spare.load_from_string(if is_dark(&gtk4::Settings::for_display(display)) { DARK } else { LIGHT });
    gtk4::style_context_add_provider_for_display(display, &spare, rank);
    let base = gtk4::CssProvider::new();
    let mut css = String::from(include_str!("style.css"));
    let own = glib::user_config_dir().join("yaho/theme.css");
    // GTK uses the last definition of a colour, everywhere
    css.push_str(&std::fs::read_to_string(own).unwrap_or_default());
    base.load_from_string(&css);
    gtk4::style_context_add_provider_for_display(display, &base, gtk4::STYLE_PROVIDER_PRIORITY_USER + 1);
}

pub fn label(text: &str, class: &str) -> gtk4::Label {
    gtk4::Label::builder()
        .label(text)
        .css_classes([class])
        .justify(gtk4::Justification::Center)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(30)
        .lines(4)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .build()
}

/// Drawing on the CPU starts twice as fast and needs half the memory for one small window.
/// Call it first in `main`, before any other thread exists.
pub fn draw_on_cpu() {
    if std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: see above.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
}

/// One face check at a time by yaho-oni, for windows that ask it directly.
#[derive(Default)]
pub struct Scan(RefCell<Option<UnixStream>>);

impl Scan {
    /// Hangs up, which switches the camera off.
    pub fn stop(&self) {
        if let Some(s) = self.0.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    /// Reports `Waiting` and `Looking` on the way. Ends with `Yes`, a reason to try again, or
    /// `Password` if faces can't be used now. After `stop` the end means nothing.
    pub async fn run(&self, on_the_way: impl Fn(State)) -> State {
        self.stop();
        let ask = || -> std::io::Result<UnixStream> {
            let mut s = UnixStream::connect(format!("{RUN}/oni.sock"))?;
            s.set_read_timeout(Some(Duration::from_secs(15)))?;
            // SAFETY: only reads a number.
            writeln!(s, "look {}", unsafe { libc::getuid() })?;
            Ok(s)
        };
        let Ok(stream) = ask() else { return State::Password };
        self.0.replace(stream.try_clone().ok());
        let mut lines = BufReader::new(stream);
        loop {
            let read = gio::spawn_blocking(move || {
                let mut line = String::new();
                let _ = lines.read_line(&mut line);
                (lines, line)
            });
            let Ok((rest, line)) = read.await else { return State::Password };
            lines = rest;
            match State::parse(line.trim()) {
                Some(s @ (State::Waiting | State::Looking)) => on_the_way(s),
                Some(s @ (State::Yes | State::No | State::Nobody | State::Blocked | State::Lost | State::Locked)) => return s,
                _ => return State::Password,
            }
        }
    }
}

/// A window may appear while someone is typing elsewhere. Those keys, above all Enter, must
/// not approve anything: a key only counts after a short pause.
pub struct Pause(Cell<i64>);

impl Default for Pause {
    fn default() -> Self {
        Self(Cell::new(glib::monotonic_time()))
    }
}

impl Pause {
    pub fn lets_through(&self, key: gdk::Key) -> bool {
        use gdk::Key;
        let paused = glib::monotonic_time() - self.0.replace(glib::monotonic_time()) > 500_000;
        paused || matches!(key, Key::Escape | Key::Tab | Key::ISO_Left_Tab | Key::Left | Key::Right | Key::Up | Key::Down)
    }
}
