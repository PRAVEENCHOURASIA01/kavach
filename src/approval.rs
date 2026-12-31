//! Locked contracts.
//!
//! `kavach.lock` holds the approved contracts and a signature over all of them.
//! Signing needs a key that is encrypted with the person's passphrase, so
//! editing the lock file, or running `approve` without the passphrase, cannot
//! approve anything.

use crate::ast::Function;
use minisign::{KeyPair, PublicKey, SecretKey, SecretKeyBox, SignatureBox};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCK_FILE: &str = "kavach.lock";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approved {
    pub contract: String,
    pub approved_on: String,
}

pub type Contracts = BTreeMap<String, Approved>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockFile {
    version: u32,
    functions: Contracts,
    signature: String,
}

/// What `kavach.lock` says, if it can be believed.
pub enum Lock {
    /// Nothing has been approved in this folder yet.
    Missing,
    Trusted(Contracts),
    /// The file is there but proves nothing, and why.
    Untrusted(String),
}

/// How one function's contract compares with what was approved.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Approved { on: String },
    New,
    Changed { approved: String, now: String },
}

impl Lock {
    pub fn contracts(&self) -> Contracts {
        if let Lock::Trusted(contracts) = self { contracts.clone() } else { Contracts::new() }
    }
}

pub fn status(contracts: &Contracts, f: &Function) -> Status {
    let now = f.contract();
    match contracts.get(&f.name) {
        None => Status::New,
        Some(a) if a.contract == now => Status::Approved { on: a.approved_on.clone() },
        Some(a) => Status::Changed { approved: a.contract.clone(), now },
    }
}

/// Approved functions that are no longer in the code.
pub fn missing<'a>(contracts: &'a Contracts, functions: &[Function]) -> Vec<(&'a String, &'a Approved)> {
    contracts.iter().filter(|(name, _)| !functions.iter().any(|f| f.name == **name)).collect()
}

fn signed_text(functions: &Contracts) -> Vec<u8> {
    let json = serde_json::to_string(functions).expect("plain text always becomes JSON");
    format!("kavach lock version 1\n{json}").into_bytes()
}

pub fn read_lock(folder: &Path, keys: &Keys) -> Lock {
    let text = match std::fs::read_to_string(folder.join(LOCK_FILE)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Lock::Missing,
        Err(e) => return Lock::Untrusted(format!("{LOCK_FILE} could not be read: {e}")),
    };
    let lock: LockFile = match serde_json::from_str(&text) {
        Ok(lock) => lock,
        Err(e) => return Lock::Untrusted(format!("{LOCK_FILE} is damaged: {e}")),
    };
    if lock.version != 1 {
        return Lock::Untrusted(format!("{LOCK_FILE} has version {}, and this Kavach reads version 1", lock.version));
    }
    let Some(public) = keys.public() else {
        return Lock::Untrusted("this computer has no approval key, so it cannot tell who approved these contracts".into());
    };
    let Ok(signature) = SignatureBox::from_string(&lock.signature) else {
        return Lock::Untrusted(format!("the signature in {LOCK_FILE} is damaged"));
    };
    match minisign::verify(&public, &signature, Cursor::new(signed_text(&lock.functions)), true, false, false) {
        Ok(()) => Lock::Trusted(lock.functions),
        Err(_) => Lock::Untrusted(format!("{LOCK_FILE} was not signed by your approval key, or it was edited after you signed it")),
    }
}

pub fn write_lock(folder: &Path, functions: Contracts, key: &SecretKey) -> Result<(), String> {
    let signature = minisign::sign(None, key, Cursor::new(signed_text(&functions)), None, Some("approved with kavach"))
        .map_err(|e| format!("Could not sign: {e}"))?;
    let lock = LockFile { version: 1, functions, signature: signature.into_string() };
    let text = serde_json::to_string_pretty(&lock).expect("plain text always becomes JSON") + "\n";
    let path = folder.join(LOCK_FILE);
    std::fs::write(&path, text).map_err(|e| format!("Could not write `{}`: {e}", path.display()))
}

/// The person's approval key, kept in their home folder and not in the project.
pub struct Keys {
    folder: PathBuf,
}

impl Keys {
    pub fn at(folder: PathBuf) -> Keys {
        Keys { folder }
    }

    pub fn of_this_person() -> Result<Keys, String> {
        let home = std::env::home_dir().filter(|h| h.is_absolute()).ok_or("Could not find your home folder")?;
        Ok(Keys::at(home.join(".config").join("kavach")))
    }

    fn secret_file(&self) -> PathBuf {
        self.folder.join("approval.key")
    }

    fn public_file(&self) -> PathBuf {
        self.folder.join("approval.pub")
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn exist(&self) -> bool {
        self.secret_file().exists() || self.public_file().exists()
    }

    pub fn public(&self) -> Option<PublicKey> {
        PublicKey::from_file(self.public_file()).ok()
    }

    /// A short code for the key, so a person can notice if it was swapped.
    pub fn code(&self) -> Option<String> {
        let public = self.public()?;
        let id: String = public.to_bytes().iter().rev().take(4).map(|b| format!("{b:02X}")).collect();
        Some(format!("{}-{}", &id[..4], &id[4..]))
    }

    pub fn create(&self, passphrase: String) -> Result<SecretKey, String> {
        if self.exist() {
            return Err(format!("There is already an approval key in `{}`", self.folder.display()));
        }
        let fail = |e: &dyn std::fmt::Display| format!("Could not create the approval key: {e}");
        let pair = KeyPair::generate_encrypted_keypair(minisign::KeyAlgorithm::Ed25519, Some(passphrase.clone())).map_err(|e| fail(&e))?;
        let secret = pair.sk.to_box(None).map_err(|e| fail(&e))?.into_string();
        let public = pair.pk.to_box().map_err(|e| fail(&e))?.into_string();
        std::fs::create_dir_all(&self.folder).map_err(|e| fail(&e))?;
        write_private(&self.secret_file(), &secret).map_err(|e| fail(&e))?;
        std::fs::write(self.public_file(), public).map_err(|e| fail(&e))?;
        self.unlock(passphrase)
    }

    pub fn unlock(&self, passphrase: String) -> Result<SecretKey, String> {
        let text = std::fs::read_to_string(self.secret_file()).map_err(|e| format!("Could not read your approval key: {e}"))?;
        let stored = SecretKeyBox::from_string(&text).map_err(|_| "Your approval key file is damaged".to_string())?;
        let secret = stored.into_secret_key(Some(passphrase)).map_err(|_| "That is not the right passphrase".to_string())?;
        // Never sign with a key that `check` would then refuse.
        if PublicKey::from_secret_key(&secret).ok() != self.public() {
            return Err(format!("The two key files in `{}` do not belong together, so one of them was replaced", self.folder.display()));
        }
        Ok(secret)
    }
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// Today's date (UTC), as year-month-day.
pub fn today() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    date((seconds / 86_400) as i64)
}

/// Turn a count of days since 1970-01-01 into a calendar date.
fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        for (days, text) in [(0, "1970-01-01"), (59, "1970-03-01"), (11_016, "2000-02-29"), (20_818, "2026-12-31")] {
            assert_eq!(super::date(days), text);
        }
    }
}
