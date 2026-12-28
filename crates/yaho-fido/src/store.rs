//! Which passkeys exist, for sites that do not name one. Shared with virt-fido2, in its format.
//! The keys themselves are useless without this laptop's TPM chip.

use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Passkey {
    pub id: Vec<u8>,
    pub site: String,
    pub user_id: Vec<u8>,
    pub name: String,
    pub shown: String,
}

pub struct Store(PathBuf);

impl Default for Store {
    fn default() -> Self {
        let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share");
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        Self::at(base.unwrap_or_else(home).join("virt-fido2"))
    }
}

impl Store {
    pub fn at(folder: PathBuf) -> Self {
        Self(folder)
    }

    /// `None` if the file is not there. Anything unreadable is an error, so that it is never
    /// overwritten as if it were empty.
    fn read(&self, file: &str, list: &str) -> Result<Option<Vec<Value>>> {
        let raw = match fs::read(self.0.join(file)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            r => r.with_context(|| format!("read {file}"))?,
        };
        let v: Value = serde_json::from_slice(&raw).with_context(|| format!("{file} is damaged"))?;
        ensure!(v["version"] == 1, "{file} has an unknown version");
        Ok(Some(v[list].as_array().with_context(|| format!("{file} is damaged"))?.clone()))
    }

    pub fn all(&self) -> Result<Vec<Passkey>> {
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        let bytes = |v: &Value| BASE64_URL_SAFE.decode(v.as_str().context("a passkey entry is damaged")?).context("a passkey entry is damaged");
        let list = self.read("credentials.json", "credentials")?.unwrap_or_default();
        list.iter()
            .map(|v| {
                Ok(Passkey {
                    id: bytes(&v["credential_id"])?,
                    site: text(&v["rp_id"]),
                    user_id: bytes(&v["user_id"])?,
                    name: text(&v["user_name"]),
                    shown: text(&v["display_name"]),
                })
            })
            .collect()
    }

    /// Deleted with `virt-fido2 delete`.
    pub fn deleted(&self, id: &[u8]) -> Result<bool> {
        let print: String = Sha256::digest(id).iter().map(|b| format!("{b:02x}")).collect();
        Ok(self.read("revocations.json", "revocations")?.unwrap_or_default().iter().any(|v| *v == print))
    }

    /// Replaces an older passkey of the same account, as sites expect.
    pub fn add(&self, new: Passkey) -> Result<()> {
        let mut all = self.all()?;
        all.retain(|p| p.id != new.id && (&p.site, &p.user_id) != (&new.site, &new.user_id));
        all.push(new);
        let b64 = |b: &[u8]| BASE64_URL_SAFE.encode(b);
        let list: Vec<Value> = all
            .iter()
            .map(|p| json!({"credential_id": b64(&p.id), "rp_id": p.site, "user_id": b64(&p.user_id), "user_name": p.name, "display_name": p.shown}))
            .collect();
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.0)?;
        let new = self.0.join(format!(".credentials-{}", std::process::id()));
        let _ = fs::remove_file(&new);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        f.write_all(json!({"version": 1, "credentials": list}).to_string().as_bytes())?;
        f.sync_all()?;
        Ok(fs::rename(new, self.0.join("credentials.json"))?)
    }
}
