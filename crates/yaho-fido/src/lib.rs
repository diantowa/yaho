//! Passkeys: understands what a website asks, and makes the answer. Knows nothing of windows.
//!
//! The browser has already checked that the site may use the name it asks for (`rpId`).
//! Whoever calls `register` or `sign_in` must have seen the user first: the answer says so.

pub mod store;
pub mod tpm;

use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use store::{Passkey, Store};
use tpm::Tpm;

/// Tells sites which kind of passkey this is. Ours alone, made up once.
const MODEL: [u8; 16] = *b"yaho\x9d\x1c\x4e\x0b\xa3\x57\x2f\xc6\x81\x6a\xd0\x3e";
const ES256: i64 = -7;
const SEEN: u8 = 0b101; // the user was there, and it was the right one
const NEW_KEY: u8 = 0b100_0000;

#[derive(Debug, PartialEq)]
pub enum Kind {
    Register { user_id: Vec<u8>, name: String, shown: String, avoid: Vec<Vec<u8>> },
    /// Empty `allowed` means: any passkey for this site.
    SignIn { allowed: Vec<Vec<u8>> },
}

#[derive(Debug, PartialEq)]
pub struct Request {
    pub kind: Kind,
    /// The site in the address bar, for the user.
    pub host: String,
    /// The name the passkey belongs to. The same, or a part of it such as `example.com`.
    pub site: String,
    client: Vec<u8>,
    extensions: Value,
}

/// An error in the words of the WebAuthn standard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    Cancelled,
    Already,
    Unsupported,
    Broken,
}

impl Refusal {
    pub fn answer(self) -> Value {
        let (name, message) = match self {
            Self::Cancelled => ("NotAllowedError", "Not confirmed in yaho"),
            Self::Already => ("InvalidStateError", "This laptop already has a passkey for this account"),
            Self::Unsupported => ("NotSupportedError", "yaho can't make the kind of passkey this site wants"),
            Self::Broken => ("UnknownError", "yaho could not finish this"),
        };
        json!({"error": {"name": name, "message": message}})
    }
}

/// Names come from websites: nothing invisible, nothing that turns text around, no novels.
pub fn clean(text: &str) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let kept: String = text.chars().filter(|c| !odd(*c)).take(80).collect();
    kept.trim().to_owned()
}

fn b64(v: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(v)
}

fn hash(v: &[u8]) -> [u8; 32] {
    Sha256::digest(v).into()
}

impl Request {
    /// `kind` is `create` or `get`; `options` is what the browser hands to the extension.
    pub fn read(kind: &str, options: &str) -> Result<Result<Self, Refusal>> {
        let o: Value = serde_json::from_str(options).context("the request is not JSON")?;
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let bytes = |v: &Value| BASE64_URL_SAFE_NO_PAD.decode(v.as_str()?.trim_end_matches('=')).ok();
        let ids = |v: &Value| -> Vec<Vec<u8>> { v.as_array().into_iter().flatten().filter_map(|c| bytes(&c["id"])).collect() };
        let from = &o["extensions"]["remoteDesktopClientOverride"];
        let origin = text(&from["origin"]).context("the request does not say which site it is from")?;
        let host = origin.split_once("://").context("a strange origin")?.1;
        let host = host.rsplit_once(':').map_or(host, |(h, _)| h).to_owned();
        let challenge = text(&o["challenge"]).context("no challenge")?;
        let (kind_text, site) = match kind {
            "create" => ("webauthn.create", text(&o["rp"]["id"])),
            "get" => ("webauthn.get", text(&o["rpId"])),
            _ => anyhow::bail!("unknown kind of request"),
        };
        let site = site.unwrap_or_else(|| host.clone());
        ensure!(!host.is_empty() && !site.is_empty(), "the request names no site");
        // this order is part of the standard, so it is written by hand
        let client = format!(
            r#"{{"type":"{kind_text}","challenge":{},"origin":{},"crossOrigin":{}}}"#,
            json!(challenge),
            json!(origin),
            from["sameOriginWithAncestors"] != true
        );
        let kind = if kind == "create" {
            let kinds = o["pubKeyCredParams"].as_array().context("no key types")?;
            if !kinds.is_empty() && !kinds.iter().any(|k| k["alg"] == ES256) {
                return Ok(Err(Refusal::Unsupported));
            }
            let user = &o["user"];
            let user_id = bytes(&user["id"]).filter(|u| !u.is_empty() && u.len() <= 64).context("no valid account ID")?;
            let name = |v: &Value| clean(v.as_str().unwrap_or(""));
            Kind::Register { user_id, name: name(&user["name"]), shown: name(&user["displayName"]), avoid: ids(&o["excludeCredentials"]) }
        } else {
            Kind::SignIn { allowed: ids(&o["allowCredentials"]) }
        };
        Ok(Ok(Self { kind, host, site, client: client.into_bytes(), extensions: o["extensions"].clone() }))
    }

    /// The passkeys that could answer. When registering: those the site already knows.
    pub fn matching(&self, tpm: &mut Tpm, store: &Store) -> Result<Vec<Passkey>> {
        let site = hash(self.site.as_bytes());
        let stored: Vec<Passkey> = store.all()?.into_iter().filter(|p| p.site == self.site).collect();
        let (named, any) = match &self.kind {
            Kind::Register { avoid, .. } => (avoid, false),
            Kind::SignIn { allowed } => (allowed, allowed.is_empty()),
        };
        let named = named.iter().map(|id| {
            let known = stored.iter().find(|p| p.id == *id).cloned();
            known.unwrap_or_else(|| Passkey { id: id.clone(), site: self.site.clone(), user_id: vec![], name: String::new(), shown: String::new() })
        });
        let mut out = Vec::new();
        for p in if any { stored.clone() } else { named.collect() } {
            if !store.deleted(&p.id)? && tpm.knows(&p.id, &site) {
                out.push(p);
            }
        }
        Ok(out)
    }

    fn answer(&self, id: &[u8], extensions: Value, response: Value) -> Value {
        json!({"response": {
            "id": b64(id), "rawId": b64(id), "type": "public-key", "authenticatorAttachment": "platform",
            "clientExtensionResults": extensions, "response": response,
        }})
    }

    /// Makes and saves a new passkey.
    pub fn register(&self, tpm: &mut Tpm, store: &Store) -> Result<Value> {
        let Kind::Register { user_id, name, shown, .. } = &self.kind else { anyhow::bail!("not a registration") };
        let (id, x, y) = tpm.create(&hash(self.site.as_bytes()))?;
        store.add(Passkey { id: id.clone(), site: self.site.clone(), user_id: user_id.clone(), name: name.clone(), shown: shown.clone() })?;
        let key = [&[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32][..], &x, &[0x22, 0x58, 32], &y].concat();
        let data = [&hash(self.site.as_bytes())[..], &[SEEN | NEW_KEY, 0, 0, 0, 0], &MODEL, &(id.len() as u16).to_be_bytes(), &id, &key].concat();
        let attestation = [b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x59", &(data.len() as u16).to_be_bytes()[..], &data].concat();
        // the public key once more, as browsers want it (SubjectPublicKeyInfo)
        let public = [b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\x00\x04", &x[..], &y].concat();
        let mut extensions = json!({});
        if self.extensions["credProps"] == true {
            extensions["credProps"] = json!({"rk": true});
        }
        if self.extensions["prf"].is_object() {
            extensions["prf"] = json!({"enabled": false});
        }
        let response = json!({
            "clientDataJSON": b64(&self.client), "attestationObject": b64(&attestation), "authenticatorData": b64(&data),
            "publicKey": b64(&public), "publicKeyAlgorithm": ES256, "transports": ["internal"],
        });
        Ok(self.answer(&id, extensions, response))
    }

    /// Proves to the site that this laptop has `passkey`.
    pub fn sign_in(&self, tpm: &mut Tpm, passkey: &Passkey) -> Result<Value> {
        ensure!(matches!(self.kind, Kind::SignIn { .. }) && passkey.site == self.site, "this passkey is for another site");
        let site = hash(self.site.as_bytes());
        let data = [&site[..], &[SEEN, 0, 0, 0, 0]].concat();
        let signature = tpm.sign(&passkey.id, &site, &hash(&[&data[..], &hash(&self.client)].concat()))?;
        let mut response = json!({"clientDataJSON": b64(&self.client), "authenticatorData": b64(&data), "signature": b64(&signature)});
        if !passkey.user_id.is_empty() {
            response["userHandle"] = json!(b64(&passkey.user_id));
        }
        Ok(self.answer(&passkey.id, json!({}), response))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(more: Value) -> String {
        let mut o = json!({"challenge": "YWJj", "extensions": {"remoteDesktopClientOverride": {"origin": "https://login.example.com:8443", "sameOriginWithAncestors": true}}});
        o.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        o.to_string()
    }

    #[test]
    fn reads_who_asks() {
        let r = Request::read("get", &options(json!({"rpId": "example.com"}))).unwrap().unwrap();
        assert_eq!((r.host.as_str(), r.site.as_str()), ("login.example.com", "example.com"));
        assert_eq!(r.client, br#"{"type":"webauthn.get","challenge":"YWJj","origin":"https://login.example.com:8443","crossOrigin":false}"#);
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        let user = json!({"id": "AQ", "name": "a\u{202e}b\n", "displayName": ""});
        let only_rsa = options(json!({"rp": {"id": "example.com"}, "user": user, "pubKeyCredParams": [{"alg": -257}]}));
        assert_eq!(Request::read("create", &only_rsa).unwrap(), Err(Refusal::Unsupported));
        let fine = only_rsa.replace("-257", "-7");
        let Kind::Register { name, .. } = Request::read("create", &fine).unwrap().unwrap().kind else { panic!() };
        assert_eq!(name, "ab");
        assert!(Request::read("get", "{}").is_err());
        assert!(Request::read("steal", &fine).is_err());
    }
}
