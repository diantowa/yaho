//! The learned face: numbers only, never pictures.

use crate::vision::{NUMBERS, Print, similarity};
use anyhow::{Context, Result, ensure};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

/// First value to test with. About 1 in a million strangers passed at 0.58 in Sapa's
/// measurements on public photos; ours on infrared pictures are still to come.
pub const SAME: f32 = 0.58;

/// Only root may write here, otherwise any program could add a face.
pub const FOLDER: &str = "/var/lib/yaho";
pub const MODELS: &str = "/usr/local/share/yaho";

pub fn file_of(uid: u32) -> std::path::PathBuf {
    Path::new(FOLDER).join(uid.to_string())
}

const HEAD: &[u8; 8] = b"yahofac1";

#[derive(Default)]
pub struct Faces(pub Vec<Print>);

impl Faces {
    pub fn best(&self, p: &Print) -> f32 {
        self.0.iter().map(|f| similarity(f, p)).fold(-1.0, f32::max)
    }

    fn encode(&self) -> Vec<u8> {
        HEAD.iter().copied().chain(self.0.iter().flatten().flat_map(|n| n.to_le_bytes())).collect()
    }

    fn decode(raw: &[u8]) -> Result<Self> {
        let body = raw.strip_prefix(HEAD).context("not a yaho face file")?;
        ensure!(!body.is_empty() && body.len() % (NUMBERS * 4) == 0, "the face file is damaged");
        let numbers: Vec<f32> = body.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        ensure!(numbers.iter().all(|n| n.is_finite()), "the face file is damaged");
        let prints: Vec<Print> = numbers.chunks(NUMBERS).map(<[f32]>::to_vec).collect();
        // a longer vector would match more easily than it should
        ensure!(prints.iter().all(|p| (similarity(p, p) - 1.0).abs() < 0.01), "the face file is damaged");
        Ok(Self(prints))
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::decode(&fs::read(path).with_context(|| format!("read {}", path.display()))?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("no folder")?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let new = path.with_extension("new");
        let _ = fs::remove_file(&new);
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        f.write_all(&self.encode())?;
        f.sync_all()?;
        Ok(fs::rename(new, path)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(at: usize) -> Print {
        (0..NUMBERS).map(|i| (i == at) as u8 as f32).collect()
    }

    #[test]
    fn faces_survive_saving() {
        let f = Faces(vec![one(3), one(9)]);
        assert_eq!(Faces::decode(&f.encode()).unwrap().0, f.0);
        assert_eq!(f.best(&one(9)), 1.0);
        assert_eq!(f.best(&one(1)), 0.0);
        assert_eq!(Faces::default().best(&one(1)), -1.0);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = Faces(vec![one(3)]).encode();
        assert!(Faces::decode(&good[..good.len() - 1]).is_err());
        assert!(Faces::decode(HEAD).is_err());
        assert!(Faces::decode(b"").is_err());
        let long = Faces(vec![one(3).iter().map(|n| n * 5.0).collect()]).encode();
        assert!(Faces::decode(&long).is_err());
    }
}
