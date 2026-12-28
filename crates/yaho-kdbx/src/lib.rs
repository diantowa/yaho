//! Reads a password vault in KeePass format (.kdbx). It never writes: the library is
//! built without the part that could.

use keepass::db::{Database, EntryId, EntryRef};
use keepass::error::{DatabaseKeyError, DatabaseOpenError};
use keepass::DatabaseKey;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zeroize::Zeroizing;

pub type Id = EntryId;
pub type Secret = Zeroizing<String>;

#[derive(Debug, PartialEq)]
pub enum Problem {
    Missing,
    WrongPassword,
    Unreadable(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "The vault file is not there"),
            Self::WrongPassword => write!(f, "Wrong password, try again"),
            Self::Unreadable(why) => write!(f, "Can't read the vault: {why}"),
        }
    }
}

/// What the list shows. Holds no password.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub title: String,
    pub user: String,
    /// Host only, because that is what tells a real site from a fake one.
    pub site: String,
    folder: String,
}

/// An open vault. Keeps the master password, so that changes made by another program can be
/// read without asking again.
pub struct Vault {
    path: PathBuf,
    password: Secret,
    stamp: Option<(SystemTime, u64)>,
    db: Database,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    // in `https://bank.com@evil.com` the site is evil.com
    let rest = rest.rsplit('@').next().unwrap_or("");
    rest.strip_prefix("www.").unwrap_or(rest).to_lowercase()
}

impl Vault {
    /// Slow on purpose (about a second for some vaults), so not for the window's own thread.
    pub fn open(path: &Path, password: Secret) -> Result<Self, Problem> {
        // read first: a change while we open is then noticed next time
        let stamp = stamp(path);
        let raw = std::fs::read(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Problem::Missing,
            _ => Problem::Unreadable(e.to_string()),
        })?;
        let db = Database::parse(&raw, DatabaseKey::new().with_password(&password)).map_err(|e| match e {
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => Problem::WrongPassword,
            e => Problem::Unreadable(e.to_string()),
        })?;
        Ok(Self { path: path.into(), password, stamp, db })
    }

    /// Reads the file again if another program changed it. A vault that is unreadable right
    /// now, for example halfway through a sync, leaves the last good one in place.
    pub fn refresh(self) -> (Self, Option<Problem>) {
        if stamp(&self.path) == self.stamp {
            return (self, None);
        }
        match Self::open(&self.path, self.password.clone()) {
            Ok(new) => (new, None),
            Err(why) => (self, Some(why)),
        }
    }

    fn deleted(&self, e: &EntryRef) -> bool {
        let Some(bin) = self.db.recycle_bin().map(|g| g.id()) else { return false };
        let mut at = Some(e.parent().id());
        while let Some(g) = at.and_then(|id| self.db.group(id)) {
            if g.id() == bin {
                return true;
            }
            at = g.parent().map(|p| p.id());
        }
        false
    }

    /// Every word has to occur somewhere. Titles that start with the search come first.
    pub fn search(&self, text: &str) -> Vec<Item> {
        let text = text.trim().to_lowercase();
        let mut found: Vec<Item> = self
            .db
            .iter_all_entries()
            .filter(|e| !self.deleted(e))
            .map(|e| {
                let get = |v: Option<&str>| v.unwrap_or("").to_owned();
                let site = host(e.get_url().unwrap_or(""));
                let title = Some(get(e.get_title())).filter(|t| !t.is_empty()).unwrap_or_else(|| site.clone());
                Item { id: e.id(), title, user: get(e.get_username()), site, folder: e.parent().name.clone() }
            })
            .filter(|i| {
                let all = format!("{}\n{}\n{}\n{}", i.title, i.user, i.site, i.folder).to_lowercase();
                text.split_whitespace().all(|w| all.contains(w))
            })
            .collect();
        found.sort_by_cached_key(|i| {
            let t = i.title.to_lowercase();
            (!t.starts_with(&text), !t.contains(&text), t, i.user.clone())
        });
        found
    }

    /// `None` if there is no password, or only a pointer to another entry's.
    pub fn password(&self, id: Id) -> Option<Secret> {
        let entry = self.db.entry(id)?;
        entry.get_password().filter(|p| !p.is_empty() && !p.starts_with("{REF:")).map(|p| Secret::new(p.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_real_site() {
        assert_eq!(host("https://www.GitHub.com/login?a=b"), "github.com");
        assert_eq!(host("example.org"), "example.org");
        assert_eq!(host("https://bank.com@evil.com/bank.com"), "evil.com");
        assert_eq!(host("https://evil.com#@bank.com"), "evil.com");
        assert_eq!(host("https://evil.com\\@bank.com"), "evil.com");
        assert_eq!(host(""), "");
    }
}
