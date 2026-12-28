//! The creature of yaho.diantowa.com and its moods. Each mood has a felt picture and, for the
//! comic panels, a drawing. Both are in `art/`.

use crate::State;
use gtk4::{cairo, gsk};
use std::f64::consts::{PI, TAU};

pub const HEIGHT: i32 = 148;
const SUN: u32 = 0xffc91f;
/// How long the creature hops after a change. After that nothing moves while it waits.
const HOP: f64 = 0.4;

/// One shape of a drawing.
struct Shape {
    path: gsk::Path,
    fill: Option<u32>,
    stroke: Option<(u32, f64)>,
    eyes: bool,
}

pub struct Mood {
    pub says: &'static str,
    pub felt: &'static [u8],
    drawing: &'static str,
    sky: u32,
    far: u32,
    near: u32,
}

const ASLEEP: Mood = Mood { says: "zzz", felt: include_bytes!("../art/asleep.png"), drawing: include_str!("../art/asleep.svg"), sky: 0x1533a8, far: 0x1f49d6, near: 0x0c1f73 };
const LOOK: Mood = Mood { says: "Hm, let me see", felt: include_bytes!("../art/look.png"), drawing: include_str!("../art/look.svg"), sky: 0x9fd8ff, far: 0xff6a4d, near: 0x1f49d6 };
const YAHO: Mood = Mood { says: "Yaho!", felt: include_bytes!("../art/yaho.png"), drawing: include_str!("../art/yaho.svg"), sky: SUN, far: 0xff6a4d, near: 0x1f49d6 };
const PUZZLED: Mood = Mood { says: "Have we met?", felt: include_bytes!("../art/puzzled.png"), drawing: include_str!("../art/puzzled.svg"), sky: 0xa9d99a, far: 0x7fb56e, near: 0x4c8a3f };
const SEARCHING: Mood = Mood { says: "Hello? Anyone?", felt: include_bytes!("../art/searching.png"), drawing: include_str!("../art/searching.svg"), sky: 0xff6a4d, far: 0xffc91f, near: 0x1533a8 };

pub fn mood(state: State) -> Mood {
    match state {
        State::Ask | State::Password | State::Checking => ASLEEP,
        State::Waiting | State::Looking => LOOK,
        State::Yes => YAHO,
        State::No => PUZZLED,
        State::Locked | State::WrongPassword => Mood { says: "Password, please", ..PUZZLED },
        State::Nobody => SEARCHING,
        State::Blocked | State::Lost => Mood { says: "I can't see", ..SEARCHING },
    }
}

fn asleep(state: State) -> bool {
    matches!(state, State::Ask | State::Password | State::Checking)
}

pub fn moves(state: State, t: f64) -> bool {
    (t < HOP && !asleep(state)) || matches!(state, State::Looking | State::Yes)
}

/// Reads our own drawings: only paths, one per line. Not for other SVG files.
fn shapes(svg: &str) -> Vec<Shape> {
    let colour = |s: &str| u32::from_str_radix(s.trim_start_matches('#'), 16).ok();
    svg.lines()
        .filter(|l| l.starts_with("<path"))
        .filter_map(|l| {
            let get = |name: &str| l.split_once(&format!(" {name}=\"")).and_then(|(_, r)| r.split_once('"')).map(|(v, _)| v);
            let width = get("stroke-width").and_then(|w| w.parse().ok()).unwrap_or(1.0);
            Some(Shape {
                path: gsk::Path::parse(get("d")?).ok()?,
                fill: get("fill").and_then(colour),
                stroke: get("stroke").and_then(colour).map(|c| (c, width)),
                eyes: get("class") == Some("eyes"),
            })
        })
        .collect()
}

fn paint(c: &cairo::Context, rgb: u32) {
    let part = |shift: u32| f64::from(rgb >> shift & 0xff) / 255.0;
    c.set_source_rgb(part(16), part(8), part(0));
}

/// A mountain with its top at `x`, `y`.
fn mountain(c: &cairo::Context, x: f64, y: f64, half: f64, ground: f64) {
    c.move_to(x - half, ground);
    c.curve_to(x - half * 0.5, ground - 8.0, x - half * 0.3, y, x, y);
    c.curve_to(x + half * 0.3, y, x + half * 0.5, ground - 8.0, x + half, ground);
    c.close_path();
}

/// `t` counts seconds since the state began.
pub fn draw(c: &cairo::Context, w: f64, h: f64, state: State, t: f64) -> Result<(), cairo::Error> {
    let mood = mood(state);
    // the panel, with round corners
    let r = 14.0;
    for (x, y, from) in [(w - r, r, -PI / 2.0), (w - r, h - r, 0.0), (r, h - r, PI / 2.0), (r, r, PI)] {
        c.arc(x, y, r, from, from + PI / 2.0);
    }
    c.close_path();
    c.clip();
    paint(c, mood.sky);
    c.paint()?;
    // left of the middle, so that there is room for what it says
    let middle = w * 0.36;
    match state {
        State::Yes => {
            paint(c, 0xffdc6b);
            for i in 0..18 {
                let a = TAU * f64::from(i) / 18.0 + t * 0.25;
                c.move_to(middle, h * 0.7);
                c.arc(middle, h * 0.7, w, a, a + TAU / 36.0);
                c.close_path();
            }
            c.fill()?;
        }
        State::Ask | State::Password | State::Checking => {
            paint(c, SUN);
            for (x, y, size) in [(0.1, 0.2, 1.6), (0.24, 0.42, 1.1), (0.33, 0.14, 1.2), (0.9, 0.5, 1.5), (0.8, 0.62, 1.0)] {
                c.new_sub_path();
                c.arc(w * x, h * y, size, 0.0, TAU);
            }
            c.fill()?;
        }
        _ => {}
    }
    paint(c, mood.far);
    mountain(c, w * 0.02, h * 0.62, 74.0, h + 6.0);
    mountain(c, w * 0.78, h * 0.5, 104.0, h + 6.0);
    c.fill()?;

    // felt moves by hand: few frames, no gliding
    let step = |t: f64, frames: f64| (t * frames).floor() / frames;
    let hop = if t < HOP && !asleep(state) { (step(t / HOP, 5.0) * PI).sin() } else { 0.0 };
    let (lift, stretch) = match state {
        State::Yes => (hop * 12.0, 1.0 + hop * 0.06),
        _ => (0.0, 1.0 - hop * 0.05),
    };
    let blink = if state == State::Looking && (t % 2.4) > 2.25 { 0.15 } else { 1.0 };
    let scale = (h - 24.0) / 52.0;
    c.save()?;
    c.translate(middle, h + 2.0 - lift);
    c.scale(scale / stretch, scale * stretch);
    c.translate(-32.0, -64.0);
    c.set_line_cap(cairo::LineCap::Round);
    c.set_line_join(cairo::LineJoin::Round);
    for s in shapes(mood.drawing) {
        c.save()?;
        if s.eyes {
            c.translate(0.0, 38.0);
            c.scale(1.0, blink);
            c.translate(0.0, -38.0);
        }
        c.new_path();
        s.path.to_cairo(c);
        if let Some(rgb) = s.fill {
            paint(c, rgb);
            c.fill()?;
        } else if let Some((rgb, width)) = s.stroke {
            paint(c, rgb);
            c.set_line_width(width);
            c.stroke()?;
        }
        c.restore()?;
    }
    c.restore()?;

    // the hill in front
    paint(c, mood.near);
    c.move_to(0.0, h);
    c.line_to(0.0, h - 16.0);
    c.curve_to(w * 0.3, h - 2.0, w * 0.6, h - 4.0, w, h - 20.0);
    c.line_to(w, h);
    c.close_path();
    c.fill()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_can_be_read() {
        for m in [ASLEEP, LOOK, YAHO, PUZZLED, SEARCHING] {
            assert_eq!(shapes(m.drawing).len(), m.drawing.matches("<path").count(), "{}", m.says);
        }
    }
}
