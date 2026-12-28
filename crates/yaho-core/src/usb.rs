//! What sysfs tells about USB cameras, read without opening any device.

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Microsoft's camera extension, in the byte order of the USB descriptor.
/// 0f3f95dc-2632-4c4e-92c9-a04782f43bc8
const HELLO_GUID: [u8; 16] =
    [0xdc, 0x95, 0x3f, 0x0f, 0x32, 0x26, 0x4e, 0x4c, 0x92, 0xc9, 0xa0, 0x47, 0x82, 0xf4, 0x3b, 0xc8];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub dev: PathBuf,
    pub name: String,
    pub vendor: String,
    pub product: String,
    /// USB port path such as `3-9`. Stays the same across reboots, unlike `/dev/videoN`.
    pub port: String,
    /// Inside the case. A gadget can copy any name or ID, but not this.
    pub built_in: bool,
    pub interface: u8,
    /// Unit ID of Microsoft's extension on this half of the camera.
    pub hello_unit: Option<u8>,
}

fn text(p: PathBuf) -> Result<String> {
    Ok(fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?.trim().to_string())
}

fn node(sys: &Path) -> Result<Node> {
    let interface_dir = fs::canonicalize(sys.join("device"))?;
    let camera_dir = interface_dir.parent().context("no USB device above the interface")?;
    let interface = u8::from_str_radix(&text(interface_dir.join("bInterfaceNumber"))?, 16)?;
    Ok(Node {
        dev: Path::new("/dev").join(sys.file_name().context("no name")?),
        name: text(sys.join("name"))?,
        vendor: text(camera_dir.join("idVendor"))?,
        product: text(camera_dir.join("idProduct"))?,
        port: camera_dir.file_name().context("no port")?.to_string_lossy().into_owned(),
        built_in: built_in(camera_dir),
        interface,
        hello_unit: hello_unit(&fs::read(camera_dir.join("descriptors"))?, interface),
    })
}

/// Whether the firmware calls this port, and every hub before it, fixed. The root hub
/// (`usb3`) says nothing useful about itself.
fn built_in(camera_dir: &Path) -> bool {
    let is_port = |d: &&Path| d.file_name().is_some_and(|n| n.to_string_lossy().contains('-'));
    let mut ports = camera_dir.ancestors().take_while(is_port).peekable();
    ports.peek().is_some() && ports.all(|d| text(d.join("removable")).is_ok_and(|t| t == "fixed"))
}

/// Every video node that belongs to a USB camera.
pub fn nodes() -> Vec<Node> {
    let mut all: Vec<Node> = fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| node(&e.path()).ok())
        .collect();
    all.sort_by(|a, b| a.dev.cmp(&b.dev));
    all
}

/// Finds Microsoft's extension unit inside the given video control interface.
fn hello_unit(mut d: &[u8], interface: u8) -> Option<u8> {
    const INTERFACE: u8 = 0x04;
    const CLASS_SPECIFIC: u8 = 0x24;
    const EXTENSION_UNIT: u8 = 0x06;
    let mut here = false;
    while let [len, kind, ..] = *d {
        let len = len as usize;
        if len < 2 || len > d.len() {
            return None;
        }
        let one = &d[..len];
        match kind {
            INTERFACE if len >= 3 => here = one[2] == interface,
            CLASS_SPECIFIC if here && len >= 20 && one[2] == EXTENSION_UNIT && one[4..20] == HELLO_GUID => {
                return Some(one[3]);
            }
            _ => {}
        }
        d = &d[len..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(id: u8, guid: [u8; 16]) -> Vec<u8> {
        let mut v = vec![24, 0x24, 6, id];
        v.extend(guid);
        v.extend([0, 0, 0, 0]);
        v
    }

    #[test]
    fn finds_the_unit_on_the_right_interface_only() {
        let mut d = vec![9, 4, 0, 0, 0, 14, 1, 0, 0];
        d.extend(unit(8, HELLO_GUID));
        d.extend([9, 4, 2, 0, 0, 14, 1, 0, 0]);
        d.extend(unit(10, [7; 16]));
        d.extend(unit(14, HELLO_GUID));
        assert_eq!(hello_unit(&d, 0), Some(8));
        assert_eq!(hello_unit(&d, 2), Some(14));
        assert_eq!(hello_unit(&d, 3), None);
    }

    #[test]
    fn only_ports_inside_the_case_count_as_built_in() {
        let root = std::env::temp_dir().join(format!("yaho-usb-{}", std::process::id()));
        let port = |path: &str, removable: &str| {
            let d = root.join("usb3").join(path);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("removable"), format!("{removable}\n")).unwrap();
            built_in(&d)
        };
        assert!(port("3-9", "fixed"));
        assert!(!port("3-1", "removable"));
        assert!(!port("3-2", "unknown"));
        // a hub plugged in from outside may call its own ports fixed
        assert!(!port("3-1/3-1.1", "fixed"));
        assert!(port("3-9/3-9.1", "fixed"));
        assert!(!built_in(&root.join("usb3")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn broken_descriptors_do_not_hang_or_panic() {
        for d in [&[][..], &[0, 0, 0], &[9, 4], &[1, 1, 1], &[255, 4, 2, 0]] {
            assert_eq!(hello_unit(d, 2), None);
        }
    }
}
