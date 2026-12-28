//! Turns the camera's pictures into faces that our own light has reached.
//!
//! Each lit picture has the dark one before it subtracted. What remains is only the
//! infrared light that came back from close by. Daylight and glowing things such as
//! phone screens are in both pictures, so they cancel out before we look for a face.

use crate::camera::{self, Camera};
use crate::faces::{Faces, SAME};
use crate::usb::Node;
use crate::v4l2::Picture;
use crate::vision::{Face, Print, Vision};
use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::time::{Duration, Instant};

/// How much brighter our light makes a face, at least. Below this it is noise.
const REACHED: f32 = 12.0;
/// Pixels; a smaller face is too far away to belong to the user.
const SMALLEST: f32 = 60.0;

pub struct Seen {
    pub face: Face,
    pub print: Print,
    /// How much brighter our light made this face.
    pub reached: f32,
}

pub enum Glance {
    /// No lit and dark pair yet.
    Waiting,
    Nobody,
    TooFar,
    /// There is a face in the lit picture, but our light did not come back from it.
    NotReal,
    Face(Seen),
}

pub struct Looker {
    camera: Camera,
    last: Option<Picture>,
}

pub fn subtract(lit: &Picture, dark: &Picture) -> Picture {
    let pixels = lit.pixels.iter().zip(&dark.pixels).map(|(a, b)| a.saturating_sub(*b)).collect();
    Picture { width: lit.width, height: lit.height, pixels }
}

fn brightness_in(p: &Picture, f: &Face) -> f32 {
    // the middle of the box, without hair and background
    let clamp = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
    let (x0, x1) = (clamp(f.x + f.w * 0.2, p.width), clamp(f.x + f.w * 0.8, p.width));
    let (y0, y1) = (clamp(f.y + f.h * 0.2, p.height), clamp(f.y + f.h * 0.8, p.height));
    let (mut sum, mut n) = (0u64, 0u64);
    for y in y0..y1 {
        for x in x0..x1 {
            sum += p.pixels[y * p.width + x] as u64;
            n += 1;
        }
    }
    sum as f32 / n.max(1) as f32
}

impl Looker {
    pub fn new(camera: Camera) -> Self {
        Self { camera, last: None }
    }

    /// Reads one picture and says what can be seen.
    pub fn glance(&mut self, vision: &Vision) -> Result<Glance> {
        let now = self.camera.picture()?;
        let Some(before) = self.last.replace(now.clone()) else { return Ok(Glance::Waiting) };
        if now.brightness() < before.brightness() + 1.5 {
            return Ok(Glance::Waiting);
        }
        judge(vision, &now, &before)
    }
}

pub fn judge(vision: &Vision, lit: &Picture, dark: &Picture) -> Result<Glance> {
    let ours = subtract(lit, dark);
    let Some(face) = vision.closest(&ours)? else {
        return Ok(if vision.closest(lit)?.is_some_and(|f| f.w >= SMALLEST) { Glance::NotReal } else { Glance::Nobody });
    };
    if face.w < SMALLEST {
        return Ok(Glance::TooFar);
    }
    let reached = brightness_in(&ours, &face);
    if reached < REACHED {
        return Ok(Glance::NotReal);
    }
    let print = vision.describe(&ours, &face)?;
    Ok(Glance::Face(Seen { face, print, reached }))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Yes,
    No,
    Nobody,
    TooFar,
    NotReal,
}

pub struct Outcome {
    pub answer: Answer,
    pub best: f32,
    pub reached: f32,
}

/// Lit pictures in a row that have to match.
const IN_A_ROW: usize = 2;
const PATIENCE: Duration = Duration::from_secs(3);

/// Switches the camera on and looks for one of `faces` until it is sure, `PATIENCE` is over
/// or `stop` says so. The camera is off again when this returns.
pub fn search(node: &Node, models: &Path, faces: &Faces, stop: impl Fn() -> bool) -> Result<Outcome> {
    ensure!(!faces.0.is_empty(), "no face to look for");
    // the camera needs a moment anyway, so the models load meanwhile
    let (vision, camera) = std::thread::scope(|s| {
        let v = s.spawn(|| Vision::load(models));
        // it may vanish between being found and being started; look for it once more
        let c = Camera::start(node).or_else(|_| Camera::start(&camera::wait(&stop)?));
        (v.join(), c)
    });
    let vision = vision.ok().context("loading the models crashed")??;
    let mut eye = Looker::new(camera?);
    let end = Instant::now() + PATIENCE;
    let mut out = Outcome { answer: Answer::Nobody, best: -1.0, reached: 0.0 };
    let mut row = 0;
    while Instant::now() < end && !stop() {
        let seen = match eye.glance(&vision)? {
            Glance::Waiting => continue,
            Glance::Face(seen) => seen,
            other => {
                row = 0;
                // a real face seen earlier counts for more
                if out.answer != Answer::No {
                    match other {
                        Glance::TooFar => out.answer = Answer::TooFar,
                        Glance::NotReal => out.answer = Answer::NotReal,
                        _ => {}
                    }
                }
                continue;
            }
        };
        let score = faces.best(&seen.print);
        out.best = out.best.max(score);
        out.reached = seen.reached;
        out.answer = Answer::No;
        row = if score >= SAME { row + 1 } else { 0 };
        if row == IN_A_ROW {
            out.answer = Answer::Yes;
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glowing_screen_cancels_out_and_a_lit_face_stays() {
        let dark = Picture { width: 2, height: 1, pixels: vec![200, 10] };
        let lit = Picture { width: 2, height: 1, pixels: vec![200, 90] };
        assert_eq!(subtract(&lit, &dark).pixels, [0, 80]);
        assert_eq!(subtract(&dark, &lit).pixels, [0, 0]);
    }
}
