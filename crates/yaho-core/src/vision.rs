//! Finds faces with YuNet and describes them with SFace, on the CPU.

use crate::v4l2::Picture;
use anyhow::{Context, Result, anyhow, ensure};
use rten::{Model, NodeId};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use std::path::Path;

/// Half of the camera's 640x360, rounded up to what YuNet needs (a multiple of 32).
/// Someone in front of a laptop is still large enough, and it takes a quarter of the time.
const FIND_W: usize = 320;
const FIND_H: usize = 192;
const FACE: usize = 112;
pub const NUMBERS: usize = 128;

pub type Point = (f32, f32);
/// A face as 128 numbers of length 1. Close directions mean the same person.
pub type Print = Vec<f32>;

#[derive(Clone, Debug)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
    /// Eyes, nose tip and mouth corners, from left to right in the picture.
    pub points: [Point; 5],
}

impl Face {
    /// 0 when looking straight at the camera, about 0.3 to either side at a quarter turn.
    pub fn turn(&self) -> f32 {
        let [l, r, nose, ..] = self.points;
        (nose.0 - (l.0 + r.0) / 2.0) / (r.0 - l.0).hypot(r.1 - l.1).max(1.0)
    }

    fn overlap(&self, o: &Face) -> f32 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        let both = w.max(0.0) * h.max(0.0);
        both / (self.w * self.h + o.w * o.h - both).max(1.0)
    }
}

struct Net {
    model: Model,
    input: NodeId,
    outputs: Vec<NodeId>,
}

impl Net {
    fn load(path: &Path) -> Result<Self> {
        let model = Model::load_file(path).map_err(|e| anyhow!("load {}: {e}", path.display()))?;
        let input = *model.input_ids().first().context("the model has no input")?;
        let outputs = model.output_ids().to_vec();
        Ok(Self { model, input, outputs })
    }

    /// The models expect colour, so the grey picture goes in three times.
    fn run(&self, grey: &[f32], w: usize, h: usize) -> Result<Vec<Vec<f32>>> {
        let input = NdTensor::from_data([1, 3, h, w], grey.repeat(3));
        self.model
            .run(vec![(self.input, input.view().into())], &self.outputs, None)?
            .into_iter()
            .map(|o| Ok(o.into_tensor::<f32>().context("the model returned no numbers")?.to_vec()))
            .collect()
    }
}

pub struct Vision {
    finder: Net,
    describer: Net,
}

impl Vision {
    pub fn load(dir: &Path) -> Result<Self> {
        std::thread::scope(|s| {
            let describer = s.spawn(|| Net::load(&dir.join("sface.onnx")));
            let finder = Net::load(&dir.join("yunet.onnx"))?;
            Ok(Self { finder, describer: describer.join().map_err(|_| anyhow!("loading the model crashed"))?? })
        })
    }

    /// The closest (largest) face.
    pub fn closest(&self, p: &Picture) -> Result<Option<Face>> {
        let scale = (FIND_W as f32 / p.width as f32).min(FIND_H as f32 / p.height as f32);
        let mut small = vec![0.0; FIND_W * FIND_H];
        for y in 0..((p.height as f32 * scale) as usize).min(FIND_H) {
            for x in 0..((p.width as f32 * scale) as usize).min(FIND_W) {
                small[y * FIND_W + x] = at(p, (x as f32 + 0.5) / scale - 0.5, (y as f32 + 0.5) / scale - 0.5);
            }
        }
        let out = self.finder.run(&small, FIND_W, FIND_H)?;
        ensure!(out.len() == 12, "unexpected answer from the face finder");
        let mut faces = Vec::new();
        for (i, step) in [8usize, 16, 32].into_iter().enumerate() {
            let columns = FIND_W / step;
            let cells = columns * (FIND_H / step);
            let (class, object, boxes, points) = (&out[i], &out[i + 3], &out[i + 6], &out[i + 9]);
            ensure!(
                class.len() == cells && object.len() == cells && boxes.len() == cells * 4 && points.len() == cells * 10,
                "unexpected answer from the face finder"
            );
            let to_picture = step as f32 / scale;
            for n in 0..cells {
                let score = (class[n].clamp(0.0, 1.0) * object[n].clamp(0.0, 1.0)).sqrt();
                if score < 0.7 {
                    continue;
                }
                let (cx, cy) = ((n % columns) as f32, (n / columns) as f32);
                let b = &boxes[n * 4..][..4];
                let (w, h) = (b[2].exp() * to_picture, b[3].exp() * to_picture);
                let k = &points[n * 10..][..10];
                faces.push(Face {
                    x: (cx + b[0]) * to_picture - w / 2.0,
                    y: (cy + b[1]) * to_picture - h / 2.0,
                    w,
                    h,
                    score,
                    points: std::array::from_fn(|j| ((k[j * 2] + cx) * to_picture, (k[j * 2 + 1] + cy) * to_picture)),
                });
            }
        }
        Ok(largest(faces))
    }

    pub fn describe(&self, p: &Picture, f: &Face) -> Result<Print> {
        let mut face = crop(p, &f.points);
        spread(&mut face);
        let mut v = self.describer.run(&face, FACE, FACE)?.into_iter().next().context("no answer")?;
        ensure!(v.len() == NUMBERS, "unexpected answer from the recogniser");
        let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        ensure!(length.is_finite() && length > 0.0, "the recogniser returned nothing usable");
        v.iter_mut().for_each(|x| *x /= length);
        Ok(v)
    }
}

/// 1 for the same picture, around 0 for strangers.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Many cells report the same face. The best report of each face counts, then the size.
fn largest(mut faces: Vec<Face>) -> Option<Face> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for f in faces {
        if kept.iter().all(|k| k.overlap(&f) < 0.3) {
            kept.push(f);
        }
    }
    kept.into_iter().max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
}

/// Brightness between pixels; black outside the picture.
fn at(p: &Picture, x: f32, y: f32) -> f32 {
    let pixel = |x: i32, y: i32| {
        let inside = x >= 0 && y >= 0 && (x as usize) < p.width && (y as usize) < p.height;
        if inside { p.pixels[y as usize * p.width + x as usize] as f32 } else { 0.0 }
    };
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let (l, t) = (left as i32, top as i32);
    let upper = pixel(l, t) * (1.0 - fx) + pixel(l + 1, t) * fx;
    let lower = pixel(l, t + 1) * (1.0 - fx) + pixel(l + 1, t + 1) * fx;
    upper * (1.0 - fy) + lower * fy
}

/// Where SFace was trained to see the five points.
const PLACES: [Point; 5] =
    [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];

/// Turns and scales the face so that its points land on `PLACES` as closely as possible.
fn crop(p: &Picture, points: &[Point; 5]) -> Vec<f32> {
    let centre = |v: &[Point; 5]| (v.iter().map(|q| q.0).sum::<f32>() / 5.0, v.iter().map(|q| q.1).sum::<f32>() / 5.0);
    let (from, to) = (centre(&PLACES), centre(points));
    // least squares: one complex factor (scale and turn) from PLACES to the picture
    let (mut re, mut im, mut size) = (0.0, 0.0, 0.0);
    for (a, b) in PLACES.iter().zip(points) {
        let (ax, ay, bx, by) = (a.0 - from.0, a.1 - from.1, b.0 - to.0, b.1 - to.1);
        re += ax * bx + ay * by;
        im += ax * by - ay * bx;
        size += ax * ax + ay * ay;
    }
    let (re, im) = (re / size, im / size);
    (0..FACE * FACE)
        .map(|i| {
            let (x, y) = ((i % FACE) as f32 - from.0, (i / FACE) as f32 - from.1);
            at(p, to.0 + re * x - im * y, to.1 + im * x + re * y)
        })
        .collect()
}

/// Uses the full range from black to white, without the most extreme 1% on each side.
fn spread(face: &mut [f32]) {
    let mut sorted = face.to_vec();
    sorted.sort_by(f32::total_cmp);
    let (low, high) = (sorted[sorted.len() / 100], sorted[sorted.len() * 99 / 100]);
    let factor = 255.0 / (high - low).max(8.0);
    face.iter_mut().for_each(|p| *p = ((*p - low) * factor).clamp(0.0, 255.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_already_in_place_is_not_moved() {
        let p = Picture { width: 112, height: 112, pixels: (0..112 * 112).map(|i| (i * 7 % 251) as u8).collect() };
        let c = crop(&p, &PLACES);
        for i in (0..112 * 112).filter(|i| i % 112 < 111 && i / 112 < 111 && i % 112 > 0 && i / 112 > 0) {
            assert!((c[i] - p.pixels[i] as f32).abs() < 1.0);
        }
    }

    #[test]
    fn a_turned_and_scaled_face_is_straightened() {
        // twice as large and turned by 90 degrees
        let turned = PLACES.map(|(x, y)| (300.0 - 2.0 * y, 20.0 + 2.0 * x));
        let mut p = Picture { width: 320, height: 300, pixels: vec![0; 320 * 300] };
        let (x, y) = turned[2];
        for dy in -3i32..=3 {
            for dx in -3i32..=3 {
                p.pixels[(y as i32 + dy) as usize * 320 + (x as i32 + dx) as usize] = 200;
            }
        }
        let c = crop(&p, &turned);
        assert!(c[72 * 112 + 56] > 150.0, "the nose is not where it belongs");
        assert_eq!(c[20 * 112 + 20], 0.0);
    }

    /// Needs scripts/fetch-models.sh.
    #[test]
    fn the_real_models_load_and_answer() {
        let v = Vision::load(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"))).unwrap();
        let p = Picture { width: 640, height: 360, pixels: (0..640 * 360).map(|i| (i * 31 % 253) as u8).collect() };
        assert!(v.closest(&p).unwrap().is_none(), "noise is not a face");
        let points = PLACES.map(|(x, y)| (x + 200.0, y + 100.0));
        let f = Face { x: 200.0, y: 100.0, w: 112.0, h: 112.0, score: 1.0, points };
        let print = v.describe(&p, &f).unwrap();
        assert!((similarity(&print, &print) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn the_largest_face_wins_not_the_surest() {
        let f = |x, w, score| Face { x, y: 0.0, w, h: w, score, points: [(0.0, 0.0); 5] };
        let best = largest(vec![f(0.0, 40.0, 0.99), f(100.0, 90.0, 0.8), f(102.0, 95.0, 0.75)]).unwrap();
        assert_eq!((best.x, best.score), (100.0, 0.8));
        assert!(largest(vec![]).is_none());
    }
}
