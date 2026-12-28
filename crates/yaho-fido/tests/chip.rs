//! With the real TPM chip. Skipped where there is none. Leaves nothing behind.
use base64::prelude::*;
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use p256::pkcs8::DecodePublicKey;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use yaho_fido::{Request, store::Store, tpm::Tpm};

fn options(site: &str, more: Value) -> String {
    let mut o = json!({"challenge": "YWJj", "rpId": site, "rp": {"id": site}, "pubKeyCredParams": [{"alg": -7}],
        "extensions": {"remoteDesktopClientOverride": {"origin": format!("https://{site}"), "sameOriginWithAncestors": true}}});
    o.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    o.to_string()
}

fn part(v: &Value, name: &str) -> Vec<u8> {
    BASE64_URL_SAFE_NO_PAD.decode(v["response"]["response"][name].as_str().unwrap()).unwrap()
}

#[test]
fn registers_and_signs_in() {
    let Ok(mut tpm) = Tpm::open() else { return eprintln!("no TPM chip here, skipped") };
    let folder = std::env::temp_dir().join(format!("yaho-fido-{}", std::process::id()));
    let store = Store::at(folder.clone());
    let read = |kind: &str, o: String| Request::read(kind, &o).unwrap().unwrap();
    let get = |more| read("get", options("example.com", more));

    assert!(get(json!({})).matching(&mut tpm, &store).unwrap().is_empty());
    let user = |id: &str, name: &str| json!({"user": {"id": id, "name": name, "displayName": name}});
    let made = read("create", options("example.com", user("AQ", "budi"))).register(&mut tpm, &store).unwrap();
    read("create", options("example.com", user("Ag", "sari"))).register(&mut tpm, &store).unwrap();

    let found = get(json!({})).matching(&mut tpm, &store).unwrap();
    assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["budi", "sari"]);
    let answer = get(json!({})).sign_in(&mut tpm, &found[0]).unwrap();
    let key = VerifyingKey::from_public_key_der(&part(&made, "publicKey")).unwrap();
    let signed = [part(&answer, "authenticatorData"), Sha256::digest(part(&answer, "clientDataJSON")).to_vec()].concat();
    key.verify(&signed, &Signature::from_der(&part(&answer, "signature")).unwrap()).unwrap();

    // named by the site: found; and registering again is noticed
    let named = json!([{"id": made["response"]["id"], "type": "public-key"}, {"id": "AAAA", "type": "public-key"}]);
    assert_eq!(get(json!({"allowCredentials": named})).matching(&mut tpm, &store).unwrap().len(), 1);
    let mut again = user("AQ", "budi");
    again["excludeCredentials"] = named.clone();
    assert_eq!(read("create", options("example.com", again)).matching(&mut tpm, &store).unwrap().len(), 1);

    // another site gets nothing, even if it knows the ID
    let evil = |more| read("get", options("evil.com", more));
    assert!(evil(json!({})).matching(&mut tpm, &store).unwrap().is_empty());
    assert!(evil(json!({"allowCredentials": named})).matching(&mut tpm, &store).unwrap().is_empty());
    assert!(evil(json!({})).sign_in(&mut tpm, &found[0]).is_err());

    // a damaged list is not mistaken for an empty one
    std::fs::write(folder.join("credentials.json"), "{").unwrap();
    assert!(read("create", options("example.com", user("Aw", "x"))).register(&mut tpm, &store).is_err());
    assert_eq!(std::fs::read(folder.join("credentials.json")).unwrap(), b"{");
    std::fs::remove_dir_all(folder).unwrap();
}
