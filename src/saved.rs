//! What Kavach remembers between runs, in a `.kavach` folder in the project.
//!
//! A saved result is found by a key made from everything it depends on. If any
//! of that changes, the key changes and the old result is simply never found.

use crate::ast::{Function, Project};
use crate::check::Results;
use crate::solver::{Answer, Answers};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const FOLDER: &str = ".kavach";

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for part in parts {
        // The length keeps "ab" + "c" different from "a" + "bc".
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn read<T: DeserializeOwned + Default>(folder: &Path, file: &str) -> T {
    // A missing or damaged file only means that there is nothing to reuse.
    std::fs::read(folder.join(FOLDER).join(file)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Losing this file costs time and nothing else, so problems are ignored.
fn write<T: Serialize>(folder: &Path, file: &str, value: &T) {
    let folder = folder.join(FOLDER);
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(folder.join(".gitignore"), "*\n");
    // Write to one side and rename, so that a crash cannot leave half a file.
    let part = folder.join(format!("{file}.{}", std::process::id()));
    if std::fs::write(&part, serde_json::to_vec(value).expect("plain data always becomes JSON")).is_ok() {
        let _ = std::fs::rename(&part, folder.join(file));
    }
}

// ------------------------------------------------------------- saved results

#[derive(Default, Serialize, Deserialize)]
struct Store {
    /// Z3's answers. They depend on the function and on the contracts it calls.
    answers: HashMap<String, Answers>,
    /// Full results. They also depend on the code of everything it calls,
    /// because the tests run that code.
    results: HashMap<String, Results>,
}

pub struct Saved {
    folder: Option<PathBuf>,
    tools: String,
    store: Store,
}

impl Saved {
    pub fn open(folder: &Path) -> Saved {
        Saved { folder: Some(folder.into()), tools: tools(), store: read(folder, "results.json") }
    }

    /// Remember nothing and reuse nothing.
    pub fn nothing() -> Saved {
        Saved { folder: None, tools: String::new(), store: Store::default() }
    }

    /// Reuse nothing, but remember this run.
    pub fn fresh(folder: &Path) -> Saved {
        Saved { folder: Some(folder.into()), tools: tools(), store: Store::default() }
    }

    pub fn tools(&self) -> &str {
        &self.tools
    }

    pub fn empty_copy(&self) -> Saved {
        Saved { folder: self.folder.clone(), tools: self.tools.clone(), store: Store::default() }
    }

    pub fn answers(&self, keys: &Keys, f: &Function) -> Option<Answers> {
        self.store.answers.get(&keys.proof[&f.name]).cloned()
    }

    pub fn results(&self, keys: &Keys, f: &Function) -> Option<Results> {
        self.store.results.get(&keys.run[&f.name]).cloned()
    }

    pub fn keep(&mut self, keys: &Keys, f: &Function, answers: Option<Answers>, results: Option<Results>) {
        // If Z3 crashed or timed out, asking again may work.
        if let Some(answers) = answers.filter(|a| !a.all().any(|a| matches!(a, Answer::Trouble(_)))) {
            self.store.answers.insert(keys.proof[&f.name].clone(), answers);
            if let Some(results) = results {
                self.store.results.insert(keys.run[&f.name].clone(), results);
            }
        }
    }

    pub fn save(&self) {
        if let Some(folder) = &self.folder {
            write(folder, "results.json", &self.store);
        }
    }
}

/// The keys of every function in a project.
pub struct Keys {
    proof: HashMap<String, String>,
    run: HashMap<String, String>,
}

impl Keys {
    pub fn new(project: &Project, tools: &str) -> Keys {
        let mut keys = Keys { proof: HashMap::new(), run: HashMap::new() };
        // Called functions come first, so their keys are ready when needed.
        for f in &project.functions {
            let contract = f.contract();
            let contracts: Vec<String> = f.calls.iter().map(|name| project.get(name).contract()).collect();
            let types: Vec<String> = f.used_types.iter().map(|data| data.declaration()).collect();
            let mut parts = vec![tools, &f.source, &contract];
            parts.extend(contracts.iter().map(String::as_str));
            parts.extend(types.iter().map(String::as_str));
            let proof = hash(&parts);
            let mut parts = vec![proof.as_str()];
            parts.extend(f.calls.iter().map(|name| keys.run[name].as_str()));
            let run = hash(&parts);
            keys.proof.insert(f.name.clone(), proof);
            keys.run.insert(f.name.clone(), run);
        }
        keys
    }
}

/// Exactly which Kavach and which Z3 are in use. A new build of either makes
/// every saved result unusable.
fn tools() -> String {
    let digest = |path| std::fs::read(path).map(|bytes| Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>());
    let kavach = std::env::current_exe().and_then(digest);
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let z3 = std::env::split_paths(&paths).map(|p| p.join("z3")).find(|p| {
        let Ok(metadata) = p.metadata() else { return false };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        metadata.is_file()
    }).map(digest).transpose();
    match (kavach, z3) {
        (Ok(kavach), Ok(z3)) => format!("{kavach} {z3:?}"),
        // An unidentifiable tool makes the current run ineligible for reuse.
        _ => format!("unknown {:?}", std::time::SystemTime::now()),
    }
}

// ------------------------------------------------------------------ attempts

/// How many different versions of a function may fail before a person is asked.
pub const MAX_ATTEMPTS: usize = 5;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Attempt {
    failed: usize,
    /// The last version counted, so that checking the same code twice counts once.
    last: String,
}

/// Failed versions of each function since it last passed.
pub struct Attempts {
    folder: PathBuf,
    counts: BTreeMap<String, Attempt>,
}

impl Attempts {
    pub fn open(folder: &Path) -> Attempts {
        Attempts { folder: folder.into(), counts: read(folder, "attempts.json") }
    }

    pub fn failed(&self, name: &str) -> usize {
        self.counts.get(name).map_or(0, |a| a.failed)
    }

    /// Once a function is stopped, it stays stopped until a person allows more.
    pub fn stopped(&self, name: &str) -> bool {
        self.failed(name) >= MAX_ATTEMPTS
    }

    pub fn all_stopped(&self) -> Vec<String> {
        self.counts.keys().filter(|n| self.stopped(n)).cloned().collect()
    }

    pub fn record(&mut self, f: &Function, results: &Results) {
        if self.stopped(&f.name) {
            return;
        }
        match results.rank() {
            0 => {
                let version = hash(&[&f.source]);
                let a = self.counts.entry(f.name.clone()).or_default();
                if a.last != version {
                    a.failed += 1;
                    a.last = version;
                }
            }
            // "Not checked" is neither a failure nor a pass.
            1 => {}
            _ => drop(self.counts.remove(&f.name)),
        }
    }

    pub fn allow_more(&mut self, name: &str) {
        self.counts.remove(name);
    }

    pub fn save(&self) {
        write(&self.folder, "attempts.json", &self.counts);
    }
}
