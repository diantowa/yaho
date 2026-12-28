//! Microsoft's documented "face authentication" camera control, which switches the
//! infrared light. Nothing else is ever written to the camera, and only modes that the
//! camera lists itself: guessed vendor commands have erased camera firmware.
//!
//! <https://learn.microsoft.com/windows-hardware/drivers/stream/uvc-extensions-1-5>

use crate::v4l2::ioctl;
use anyhow::{Context, Result, bail, ensure};
use std::fs::File;

const SELECTOR: u8 = 6;
const SET_CUR: u8 = 0x01;
const GET_CUR: u8 = 0x81;
const GET_MAX: u8 = 0x83;
const GET_LEN: u8 = 0x85;

/// The light is on in every other picture.
pub const BLINKING: u8 = 0b010;

#[repr(C)]
struct Query {
    unit: u8,
    selector: u8,
    query: u8,
    size: u16,
    data: *mut u8,
}
// UVCIOC_CTRL_QUERY
const QUERY: libc::c_ulong = (3 << 30) | ((size_of::<Query>() as libc::c_ulong) << 16) | ((b'u' as libc::c_ulong) << 8) | 0x21;

fn query(f: &File, unit: u8, query: u8, data: &mut [u8]) -> Result<()> {
    let mut q = Query { unit, selector: SELECTOR, query, size: data.len() as u16, data: data.as_mut_ptr() };
    // SAFETY: `data` outlives the call and `size` is its length.
    unsafe { ioctl(f, QUERY, &mut q) }.with_context(|| format!("camera control request {query:#x}"))
}

/// Pairs of streaming interface and mode bits, as the control stores them.
fn entries(raw: &[u8]) -> Vec<(u8, u8)> {
    let n = raw.first().copied().unwrap_or(0) as usize;
    raw.get(1..).unwrap_or(&[]).as_chunks::<2>().0.iter().take(n).map(|e| (e[0], e[1])).collect()
}

/// The value that sets `mode` on every interface that lists it.
fn value(listed: &[(u8, u8)], mode: u8, len: usize) -> Option<Vec<u8>> {
    let able: Vec<u8> = listed.iter().filter(|e| e.1 & mode != 0).map(|e| e.0).collect();
    if able.is_empty() || 1 + able.len() * 2 > len {
        return None;
    }
    let mut v = vec![0; len];
    v[0] = able.len() as u8;
    for (i, interface) in able.iter().enumerate() {
        v[1 + i * 2] = *interface;
        v[2 + i * 2] = mode;
    }
    Some(v)
}

/// The light control in blinking mode. Puts the old mode back when dropped.
pub struct Light {
    file: File,
    unit: u8,
    before: Vec<u8>,
}

impl Light {
    /// Must happen before the camera starts.
    pub fn blink(file: File, unit: u8) -> Result<Self> {
        let mut len = [0; 2];
        query(&file, unit, GET_LEN, &mut len)?;
        let len = u16::from_le_bytes(len) as usize;
        ensure!((3..=64).contains(&len), "unexpected control size {len}");
        let mut listed = vec![0; len];
        query(&file, unit, GET_MAX, &mut listed)?;
        let mut before = vec![0; len];
        query(&file, unit, GET_CUR, &mut before)?;
        let Some(mut new) = value(&entries(&listed), BLINKING, len) else {
            bail!("this camera does not list the blinking light mode");
        };
        query(&file, unit, SET_CUR, &mut new)?;
        let light = Self { file, unit, before };
        let mut now = vec![0; len];
        query(&light.file, unit, GET_CUR, &mut now)?;
        ensure!(now == new, "the camera did not accept the blinking light mode");
        Ok(light)
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        let _ = query(&self.file, self.unit, SET_CUR, &mut self.before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_modes_are_ever_built() {
        // what the UX5304MA reports: one entry, interface 3, modes 1 and 2
        let listed = entries(&[1, 3, 3, 0, 0, 0, 0, 0, 0]);
        assert_eq!(listed, [(3, 3)]);
        assert_eq!(value(&listed, BLINKING, 9), Some(vec![1, 3, 2, 0, 0, 0, 0, 0, 0]));
        assert_eq!(value(&[(3, 1)], BLINKING, 9), None);
        assert_eq!(value(&[], BLINKING, 9), None);
        assert_eq!(value(&[(1, 2), (2, 2)], BLINKING, 3), None);
    }

    #[test]
    fn a_wrong_entry_count_is_harmless() {
        assert_eq!(entries(&[200, 3, 3]), [(3, 3)]);
        assert_eq!(entries(&[]), []);
    }
}
