//! The few TPM commands needed to make a key inside the chip and sign with it.
//!
//! The format is that of virt-fido2 (`VFD1`), so both can use each other's passkeys. A key
//! leaves the chip only encrypted, as part of the passkey's ID. Its parent is derived from the
//! website, so a key made for one site cannot even be loaded for another.

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha512};
use std::fs::File;
use std::io::{Read, Write};

const MAGIC: &[u8] = b"VFD1";
const SEED: usize = 20;
const OWNER: u32 = 0x4000_0001;
const CREATE_PRIMARY: u32 = 0x131;
const CREATE: u32 = 0x153;
const LOAD: u32 = 0x157;
const SIGN: u32 = 0x15d;
const FLUSH: u32 = 0x165;
/// One session: the empty password.
const NO_PASSWORD: [u8; 13] = [0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0];
/// TPM2B_PUBLIC of a P-256 storage key; the two halves of its `unique` field follow.
const PARENT: [u8; 24] = [
    0, 0x5a, 0, 0x23, 0, 0x0b, 0, 3, 0, 0x72, 0, 0, 0, 6, 0, 0x80, 0, 0x43, 0, 0x10, 0, 3, 0, 0x10,
];
/// TPM2B_PUBLIC of a P-256 signing key that can never leave this chip.
const CHILD: [u8; 26] = [
    0, 0x18, 0, 0x23, 0, 0x0b, 0, 4, 0, 0x72, 0, 0, 0, 0x10, 0, 0x18, 0, 0x0b, 0, 3, 0, 0x10, 0, 0, 0, 0,
];

pub struct Tpm(File);

/// Reads the pieces of a TPM answer in order.
struct Answer<'a>(&'a [u8]);

impl<'a> Answer<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (one, rest) = self.0.split_at_checked(n).context("the TPM answer is too short")?;
        self.0 = rest;
        Ok(one)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn sized(&mut self) -> Result<&'a [u8]> {
        let n = self.u16()?;
        self.take(n.into())
    }
}

fn sized(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u16).to_be_bytes(), b].concat()
}

fn to_32(b: &[u8]) -> Result<[u8; 32]> {
    let mut out = [0; 32];
    out.get_mut(32usize.checked_sub(b.len()).context("a key part is too long")?..).context("key part")?.copy_from_slice(b);
    Ok(out)
}

fn der_number(b: &[u8]) -> Vec<u8> {
    let start = b.iter().position(|x| *x != 0).unwrap_or(b.len().saturating_sub(1));
    let b = &b[start..];
    let pad: &[u8] = if b.first().is_some_and(|x| x & 0x80 != 0) { &[0] } else { &[] };
    [&[2, (b.len() + pad.len()) as u8], pad, b].concat()
}

impl Tpm {
    pub fn open() -> Result<Self> {
        let f = File::options().read(true).write(true).open("/dev/tpmrm0").context("open the TPM chip")?;
        Ok(Self(f))
    }

    fn call(&mut self, code: u32, handles: &[u32], authorised: bool, body: &[u8]) -> Result<Vec<u8>> {
        let mut c = vec![0x80, if authorised { 2 } else { 1 }, 0, 0, 0, 0];
        c.extend(code.to_be_bytes());
        handles.iter().for_each(|h| c.extend(h.to_be_bytes()));
        if authorised {
            c.extend(NO_PASSWORD);
        }
        c.extend(body);
        let len = (c.len() as u32).to_be_bytes();
        c[2..6].copy_from_slice(&len);
        self.0.write_all(&c).context("ask the TPM chip")?;
        let mut raw = vec![0; 4096];
        let n = self.0.read(&mut raw).context("hear from the TPM chip")?;
        let mut a = Answer(&raw[..n]);
        a.take(6)?;
        let error = a.u32()?;
        ensure!(error == 0, "the TPM chip refused command {code:#x} with {error:#x}");
        Ok(a.0.to_vec())
    }

    fn flush(&mut self, handle: u32) {
        let _ = self.call(FLUSH, &[], false, &handle.to_be_bytes());
    }

    fn parent(&mut self, seed: &[u8], site: &[u8; 32]) -> Result<u32> {
        let unique = Sha512::new().chain_update(b"Virt-FIDO2 parent v1").chain_update(site).chain_update(seed).finalize();
        let body = [&[0, 4, 0, 0, 0, 0], &PARENT[..], &sized(&unique[..32]), &sized(&unique[32..]), &[0; 6]].concat();
        Answer(&self.call(CREATE_PRIMARY, &[OWNER], true, &body)?).u32()
    }

    /// Runs `f` with the parent key for this site loaded.
    fn with_parent<T>(&mut self, seed: &[u8], site: &[u8; 32], f: impl FnOnce(&mut Self, u32) -> Result<T>) -> Result<T> {
        let parent = self.parent(seed, site)?;
        let out = f(self, parent);
        self.flush(parent);
        out
    }

    fn with_key<T>(&mut self, id: &[u8], site: &[u8; 32], f: impl FnOnce(&mut Self, u32) -> Result<T>) -> Result<T> {
        let mut a = Answer(id.strip_prefix(MAGIC).context("not one of our passkeys")?);
        let seed = a.take(SEED)?;
        let sizes = (a.u16()? as usize, a.u16()? as usize);
        ensure!(sizes.0 + sizes.1 == a.0.len() && id.len() <= 1024, "a damaged passkey ID");
        let blobs = a.0;
        self.with_parent(seed, site, |t, parent| {
            let key = Answer(&t.call(LOAD, &[parent], true, blobs)?).u32()?;
            let out = f(t, key);
            t.flush(key);
            out
        })
    }

    /// Makes a passkey. Returns its ID and the two halves of the public key.
    pub fn create(&mut self, site: &[u8; 32]) -> Result<(Vec<u8>, [u8; 32], [u8; 32])> {
        let mut seed = [0; SEED];
        File::open("/dev/urandom")?.read_exact(&mut seed)?;
        self.with_parent(&seed, site, |t, parent| {
            let body = [&[0, 4, 0, 0, 0, 0], &CHILD[..], &[0; 6]].concat();
            let raw = t.call(CREATE, &[parent], true, &body)?;
            let mut a = Answer(&raw);
            a.u32()?;
            let (private, public) = (a.sized()?, a.sized()?);
            // type, name, attributes, policy, symmetric, scheme with hash, curve, kdf
            let mut p = Answer(public);
            p.take(8)?;
            p.sized()?;
            p.take(10)?;
            let (x, y) = (to_32(p.sized()?)?, to_32(p.sized()?)?);
            let (private, public) = (sized(private), sized(public));
            let sizes = [(private.len() as u16).to_be_bytes(), (public.len() as u16).to_be_bytes()].concat();
            Ok(([MAGIC, &seed, &sizes, &private, &public].concat(), x, y))
        })
    }

    /// Whether this chip made the passkey, for this site.
    pub fn knows(&mut self, id: &[u8], site: &[u8; 32]) -> bool {
        id.starts_with(MAGIC) && self.with_key(id, site, |_, _| Ok(())).is_ok()
    }

    pub fn sign(&mut self, id: &[u8], site: &[u8; 32], digest: &[u8; 32]) -> Result<Vec<u8>> {
        self.with_key(id, site, |t, key| {
            // the key's own scheme, and proof that the digest was not made by the chip
            let body = [&sized(digest)[..], &[0, 0x10, 0x80, 0x24, 0x40, 0, 0, 7, 0, 0]].concat();
            let raw = t.call(SIGN, &[key], true, &body)?;
            let mut a = Answer(&raw);
            a.u32()?;
            let kind = a.u16()?;
            a.u16()?;
            match kind {
                0x18 => {
                    let both = [der_number(a.sized()?), der_number(a.sized()?)].concat();
                    Ok([&[0x30, both.len() as u8], &both[..]].concat())
                }
                // virt-fido2 can also make RSA keys
                0x14 => Ok(a.sized()?.to_vec()),
                _ => bail!("the TPM chip signed in an unknown way"),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_valid_der() {
        assert_eq!(der_number(&[0, 0, 5]), [2, 1, 5]);
        assert_eq!(der_number(&[0x80]), [2, 2, 0, 0x80]);
        assert_eq!(der_number(&[0, 0]), [2, 1, 0]);
    }

    #[test]
    fn short_or_long_key_parts() {
        assert_eq!(to_32(&[7]).unwrap()[31], 7);
        assert!(to_32(&[0; 33]).is_err());
    }
}
