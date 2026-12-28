//! Reads a vault that KeePassXC itself wrote. Skipped where keepassxc-cli is missing.
use std::process::Command;
use yaho_kdbx::{Problem, Secret, Vault};

fn secret(s: &str) -> Secret {
    Secret::new(s.into())
}

#[test]
fn reads_what_keepassxc_wrote() {
    if Command::new("keepassxc-cli").arg("--version").output().is_err() {
        eprintln!("keepassxc-cli is missing, skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("yaho-kdbx-{}", std::process::id()));
    let file = dir.join("t.kdbx");
    let made = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/test-vault.sh")).arg(&file).status();
    assert!(made.unwrap().success());
    let before = std::fs::read(&file).unwrap();

    assert_eq!(Vault::open(&file, secret("wrong")).err(), Some(Problem::WrongPassword));
    assert_eq!(Vault::open(&dir.join("no.kdbx"), secret("test")).err(), Some(Problem::Missing));
    let v = Vault::open(&file, secret("test")).unwrap();
    let titles = |v: &Vault, s: &str| v.search(s).into_iter().map(|i| i.title).collect::<Vec<_>>();
    // sorted, and nothing from the recycle bin
    assert_eq!(titles(&v, ""), ["Bank", "GitHub", "GitLab", "Google", "Tokopedia"]);
    assert_eq!(titles(&v, "G")[..3], ["GitHub", "GitLab", "Google"]);
    assert_eq!(titles(&v, "work budi"), ["GitLab"]);
    assert_eq!(titles(&v, "nothing like this"), [""; 0]);
    let pass = |s: &str| v.password(v.search(s)[0].id).unwrap().to_string();
    assert_eq!(pass("google"), "fake \"quotes\" & $pace");
    assert_eq!(pass("bank"), "fake-ünïcode-4");
    assert_eq!(v.search("toko")[0].site, "tokopedia.com");
    assert!(std::fs::read(&file).unwrap() == before, "reading must not change the file");

    // another program adds an entry
    let add = format!("printf 'test\\nnew\\n' | keepassxc-cli add -q -p '{}' Fresh", file.display());
    assert!(Command::new("sh").args(["-c", &add]).status().unwrap().success());
    let (v, problem) = v.refresh();
    assert!(problem.is_none() && titles(&v, "fresh") == ["Fresh"]);
    // a half-written file keeps the last good state
    std::fs::write(&file, &before[..before.len() / 2]).unwrap();
    let (v, problem) = v.refresh();
    assert!(problem.is_some() && titles(&v, "fresh") == ["Fresh"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
