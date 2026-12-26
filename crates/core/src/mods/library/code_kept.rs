//! What `read_files` found of each mod, kept from one start to the next:
//! `{"program":"…","mods":{"<mod folder>":{"stamp":{…},"game":N,"version":"1.7","code":{…},"made":{…},"sounds":N,"retextured":N}}}`.
//! What another build of RimStack wrote is read as empty, as it may read code otherwise.

use crate::base::atomic_file;
use crate::base::error::Error;
use crate::base::locks::Held;
use crate::base::path_text;
use crate::base::stamp::FolderStamp;
use crate::rimworld::code::Code;
use crate::rimworld::made::Made;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Stamp {
    pub stamp: FolderStamp,
    pub game: u64,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Found {
    pub code: Code,
    pub made: Option<Made>,
    pub sounds: usize,
    pub retextured: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    stamp: Stamp,
    #[serde(flatten)]
    found: Found,
}

type ByFolder = BTreeMap<String, Record>;

#[derive(Serialize)]
struct Written<'a> {
    program: &'a str,
    mods: &'a ByFolder,
}

#[derive(Deserialize)]
struct Read {
    program: String,
    mods: ByFolder,
}

#[derive(Debug, Default)]
pub struct CodeKept {
    mods: Mutex<ByFolder>,
    changed: AtomicBool,
}

fn program() -> String {
    let built = std::env::current_exe().and_then(std::fs::metadata).ok();
    let written = built.as_ref().and_then(|m| m.modified().ok());
    let written = written.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
    format!(
        "{} {} {}",
        env!("CARGO_PKG_VERSION"),
        built.map_or(0, |m| m.len()),
        written.map_or(0, |at| at.as_nanos())
    )
}

impl CodeKept {
    pub fn read(file: &Path) -> Self {
        let read = std::fs::read(file).ok();
        let read = read.and_then(|bytes| serde_json::from_slice::<Read>(&bytes).ok());
        let mods = read.filter(|read| read.program == program());
        Self {
            mods: Mutex::new(mods.map(|read| read.mods).unwrap_or_default()),
            changed: AtomicBool::new(false),
        }
    }

    pub fn is_changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed)
    }

    pub fn write(&self, file: &Path) -> Result<(), Error> {
        self.changed.store(false, Ordering::Relaxed);
        let program = program();
        let text = serde_json::to_vec(&Written {
            program: &program,
            mods: &self.mods.held(),
        });
        let text = text.map_err(|e| Error::format(format!("{}: {e}", file.display())))?;
        atomic_file::write(file, text)
    }

    pub(super) fn get(&self, folder: &Path, stamp: &Stamp) -> Option<Found> {
        let mods = self.mods.held();
        let record = mods.get(&path_text::to_text(folder))?;
        (record.stamp == *stamp).then(|| record.found.clone())
    }

    pub(super) fn put(&self, folder: &Path, stamp: Stamp, found: Found) {
        let key = path_text::to_text(folder);
        self.mods.held().insert(key, Record { stamp, found });
        self.changed.store(true, Ordering::Relaxed);
    }

    pub(super) fn keep_only<'a>(&self, folders: impl Iterator<Item = &'a Path>) {
        let folders: std::collections::HashSet<String> = folders.map(path_text::to_text).collect();
        let mut mods = self.mods.held();
        let before = mods.len();
        mods.retain(|folder, _| folders.contains(folder));
        if mods.len() != before {
            self.changed.store(true, Ordering::Relaxed);
        }
    }
}
