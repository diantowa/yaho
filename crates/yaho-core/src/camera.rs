//! The infrared camera with its light, ready to use.

use crate::hello::Light;
use crate::usb::{self, Node};
use crate::v4l2::{self, Picture, Stream};
use anyhow::{Context, Result};
use std::time::{Duration, Instant};

/// How long a camera may take to come back, for example after sleep.
const RETURN: Duration = Duration::from_secs(2);

/// The first half of a built-in USB camera that delivers grey pictures and lets us control its light.
pub fn find() -> Result<Node> {
    usb::nodes()
        .into_iter()
        .filter(|n| n.built_in && n.hello_unit.is_some())
        .find(|n| v4l2::open(&n.dev).is_ok_and(|f| v4l2::is_grey(&f)))
        .context("no built-in infrared camera with a Windows Hello light found")
}

/// Like `find`, but gives the camera a moment to come back. `stop` ends the wait early.
pub fn wait(stop: impl Fn() -> bool) -> Result<Node> {
    let end = Instant::now() + RETURN;
    loop {
        let found = find();
        if found.is_ok() || stop() || Instant::now() >= end {
            return found;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Fields drop in order: the camera stops first, then the light mode is put back.
pub struct Camera {
    stream: Stream,
    _light: Light,
}

impl Camera {
    pub fn start(node: &Node) -> Result<Self> {
        let unit = node.hello_unit.context("this camera has no Windows Hello light control")?;
        let file = v4l2::open(&node.dev)?;
        let light = Light::blink(file.try_clone()?, unit)?;
        Ok(Self { stream: Stream::start(file)?, _light: light })
    }

    pub fn picture(&mut self) -> Result<Picture> {
        self.stream.picture(Duration::from_secs(2))
    }
}

/// The camera key also blocks infrared, so looking would be pointless.
pub fn is_blocked(node: &Node) -> bool {
    v4l2::open(&node.dev).is_ok_and(|f| v4l2::is_blocked(&f))
}
