//! The few V4L2 calls needed to read grey pictures from a camera.

use anyhow::{Context, Result, bail, ensure};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr::NonNull;
use std::time::Duration;

const CAPTURE: u32 = 1; // V4L2_BUF_TYPE_VIDEO_CAPTURE
const MMAP: u32 = 1; // V4L2_MEMORY_MMAP
const GREY: u32 = u32::from_le_bytes(*b"GREY");
const BUFFERS: u32 = 4;

/// Whether the camera key or shutter has switched the camera off.
pub fn is_blocked(f: &File) -> bool {
    const G_CTRL: libc::c_ulong = 0xC008_561B; // VIDIOC_G_CTRL
    const PRIVACY: i32 = 0x009a_0910; // V4L2_CID_PRIVACY
    let mut control = [PRIVACY, 0];
    // SAFETY: `control` has the layout of `v4l2_control` and outlives the call.
    let done = unsafe { libc::ioctl(f.as_raw_fd(), G_CTRL as _, control.as_mut_ptr()) };
    done == 0 && control[1] != 0
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FmtDesc {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    pixelformat: u32,
    mbus_code: u32,
    reserved: [u32; 3],
}

/// `v4l2_format` with the `pix` member of its union. The union is 8-byte aligned.
#[repr(C)]
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    _pad: u32,
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    rest: [u32; 44],
}

#[repr(C)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    timestamp: libc::timeval,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u64,
    length: u32,
    reserved: [u32; 2],
}

const _: () = {
    assert!(size_of::<FmtDesc>() == 64);
    assert!(size_of::<Format>() == 208);
    assert!(size_of::<RequestBuffers>() == 20);
    assert!(size_of::<Buffer>() == 88);
};

const fn code(dir: u32, kind: u8, nr: u32, size: usize) -> libc::c_ulong {
    ((dir << 30) | ((size as u32) << 16) | ((kind as u32) << 8) | nr) as libc::c_ulong
}
const WRITE: u32 = 1;
const READ_WRITE: u32 = 3;
const ENUM_FMT: libc::c_ulong = code(READ_WRITE, b'V', 2, size_of::<FmtDesc>());
const G_FMT: libc::c_ulong = code(READ_WRITE, b'V', 4, size_of::<Format>());
const S_FMT: libc::c_ulong = code(READ_WRITE, b'V', 5, size_of::<Format>());
const REQBUFS: libc::c_ulong = code(READ_WRITE, b'V', 8, size_of::<RequestBuffers>());
const QUERYBUF: libc::c_ulong = code(READ_WRITE, b'V', 9, size_of::<Buffer>());
const QBUF: libc::c_ulong = code(READ_WRITE, b'V', 15, size_of::<Buffer>());
const DQBUF: libc::c_ulong = code(READ_WRITE, b'V', 17, size_of::<Buffer>());
const STREAMON: libc::c_ulong = code(WRITE, b'V', 18, size_of::<i32>());
const STREAMOFF: libc::c_ulong = code(WRITE, b'V', 19, size_of::<i32>());

/// # Safety
/// `arg` must be the type that `request` expects.
pub(crate) unsafe fn ioctl<T>(f: &File, request: libc::c_ulong, arg: &mut T) -> io::Result<()> {
    loop {
        if unsafe { libc::ioctl(f.as_raw_fd(), request, arg as *mut T) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

fn zeroed<T: Copy>() -> T {
    // SAFETY: only used for the plain C structs above, where all zeroes is valid.
    unsafe { std::mem::zeroed() }
}

/// A grey picture. Never written to disk.
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Picture {
    pub fn brightness(&self) -> f32 {
        self.pixels.iter().map(|p| *p as u64).sum::<u64>() as f32 / self.pixels.len().max(1) as f32
    }
}

pub fn open(dev: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(dev)
        .with_context(|| format!("open {}", dev.display()))
}

/// Infrared halves deliver plain grey; colour halves and metadata nodes do not.
pub fn is_grey(f: &File) -> bool {
    (0..32)
        .map_while(|index| {
            let mut d = FmtDesc { index, kind: CAPTURE, ..zeroed() };
            unsafe { ioctl(f, ENUM_FMT, &mut d) }.ok().map(|_| d.pixelformat)
        })
        .any(|p| p == GREY)
}

struct Map {
    at: NonNull<u8>,
    len: usize,
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: mapped by us with this length and not used afterwards.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.len) };
    }
}

/// A running camera. Stops when dropped.
pub struct Stream {
    maps: Vec<Map>,
    width: usize,
    height: usize,
    stride: usize,
    file: File,
}

impl Stream {
    pub fn start(file: File) -> Result<Self> {
        let mut fmt = Format { kind: CAPTURE, ..zeroed() };
        unsafe { ioctl(&file, G_FMT, &mut fmt) }.context("read the picture format")?;
        fmt.pixelformat = GREY;
        unsafe { ioctl(&file, S_FMT, &mut fmt) }.context("set the picture format")?;
        ensure!(fmt.pixelformat == GREY, "the camera does not deliver grey pictures");
        let (width, height) = (fmt.width as usize, fmt.height as usize);
        let stride = (fmt.bytesperline as usize).max(width);

        let mut req = RequestBuffers { count: BUFFERS, kind: CAPTURE, memory: MMAP, capabilities: 0, flags: 0 };
        unsafe { ioctl(&file, REQBUFS, &mut req) }.context("reserve picture memory")?;
        ensure!(req.count >= 2, "not enough picture memory");
        let mut maps = Vec::new();
        for index in 0..req.count {
            let mut b = Buffer { index, kind: CAPTURE, memory: MMAP, ..zeroed() };
            unsafe { ioctl(&file, QUERYBUF, &mut b) }.context("look up picture memory")?;
            // SAFETY: offset and length come from the driver for this very file.
            let at = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    b.length as usize,
                    libc::PROT_READ,
                    libc::MAP_SHARED,
                    file.as_raw_fd(),
                    // the kernel uses the low 32 bits of the union
                    (b.offset & 0xffff_ffff) as libc::off_t,
                )
            };
            if at == libc::MAP_FAILED {
                return Err(io::Error::last_os_error()).context("map picture memory");
            }
            maps.push(Map { at: NonNull::new(at.cast()).context("null mapping")?, len: b.length as usize });
            unsafe { ioctl(&file, QBUF, &mut b) }.context("queue picture memory")?;
        }
        let mut kind = CAPTURE as i32;
        unsafe { ioctl(&file, STREAMON, &mut kind) }.context("start the camera")?;
        Ok(Self { maps, width, height, stride, file })
    }

    /// The next complete picture.
    pub fn picture(&mut self, wait: Duration) -> Result<Picture> {
        let end = std::time::Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            let mut p = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let n = unsafe { libc::poll(&mut p, 1, left.as_millis() as i32) };
            if n == 0 {
                bail!("the camera sent no picture for {} ms", wait.as_millis());
            }
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e.into());
            }
            let mut b = Buffer { kind: CAPTURE, memory: MMAP, ..zeroed() };
            match unsafe { ioctl(&self.file, DQBUF, &mut b) } {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                r => r.context("read a picture")?,
            }
            let map = self.maps.get(b.index as usize).context("unknown picture memory")?;
            let used = (b.bytesused as usize).min(map.len);
            const ERROR: u32 = 0x40;
            let whole = b.flags & ERROR == 0 && used >= self.stride * self.height;
            let picture = whole.then(|| {
                // SAFETY: the driver filled `used` bytes and does not touch them until QBUF.
                let raw = unsafe { std::slice::from_raw_parts(map.at.as_ptr(), used) };
                let mut pixels = Vec::with_capacity(self.width * self.height);
                for row in raw.chunks(self.stride).take(self.height) {
                    pixels.extend_from_slice(&row[..self.width]);
                }
                Picture { width: self.width, height: self.height, pixels }
            });
            unsafe { ioctl(&self.file, QBUF, &mut b) }.context("return picture memory")?;
            if let Some(p) = picture {
                return Ok(p);
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let mut kind = CAPTURE as i32;
        let _ = unsafe { ioctl(&self.file, STREAMOFF, &mut kind) };
    }
}
