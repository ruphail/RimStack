//! A texture a later mod packs in its `Assets.zip` is covered: a copy of the chosen PNG is put at
//! the entry's own path in that mod, and `Assets.zip.stamps` is given a line for the entry that no
//! file matches. The game uses a pack's entry only while the stamps file has no line for it or the
//! loose file's `length:ticks` is that line's; otherwise it encodes the loose file itself, as it
//! does any loose PNG (`ContentPack.IsCurrent`, 1.7.5028; seen in game 2026-12-16). The mod's own
//! loose files there are renamed aside, and all of it is recorded to be put back.

use crate::base::error::Error;
use crate::base::{atomic_file, path_text};
use crate::rimworld::gametextures::Packed;
use crate::said;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const SUFFIX: &str = ".rimstack-covered";
const NEVER: &str = "0:0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub target: PathBuf,
    pub from: PathBuf,
    /// The entry's source path under its load folder, `Textures/<path>.png`, as the pack names it.
    pub relative: String,
    pub stamps: PathBuf,
    /// The covered mod's own loose files of the texture, in any of its load folders.
    pub set_aside: Vec<PathBuf>,
}

/// Each stamps line RimStack set, by entry, with what it held before: `None` for no line.
type Were = Vec<(String, Option<String>)>;

struct Laid {
    len: u64,
    modified: u64,
    were: Were,
    made: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Cover {
    plan: Plan,
    len: u64,
    modified: u64,
    renamed: Vec<PathBuf>,
    stamps_were: Were,
    stamps_made: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covers {
    covers: BTreeMap<PathBuf, Cover>,
}

/// An entry is `<source>.dds` or `<source>-premul.dds`, either with `.split` after it.
fn source_of(entry: &str) -> Option<&str> {
    let entry = entry.strip_suffix(".split").unwrap_or(entry);
    entry
        .strip_suffix("-premul.dds")
        .or_else(|| entry.strip_suffix(".dds"))
}

fn stamp_keys(relative: &str) -> [String; 4] {
    ["dds", "dds.split", "-premul.dds", "-premul.dds.split"].map(|end| match end {
        "dds" | "dds.split" => format!("{relative}.{end}"),
        _ => format!("{relative}{end}"),
    })
}

/// Where a copy covers the entry; `None` for one of the game's packs, which are never covered.
pub fn target_of(packed: &Packed) -> Option<PathBuf> {
    let relative = source_of(&packed.entry.name)?;
    if !relative.starts_with("Textures/") {
        return None;
    }
    let mut target = packed.pack.parent()?.to_path_buf();
    target.extend(relative.split('/'));
    Some(target)
}

pub fn plan(packed: &Packed, from: PathBuf, set_aside: Vec<PathBuf>) -> Option<Plan> {
    let mut stamps = packed.pack.clone().into_os_string();
    stamps.push(".stamps");
    Some(Plan {
        target: target_of(packed)?,
        from,
        relative: source_of(&packed.entry.name)?.to_string(),
        stamps: PathBuf::from(stamps),
        set_aside,
    })
}

fn aside_name(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(SUFFIX);
    PathBuf::from(name)
}

fn stamp(file: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(file).ok()?;
    let ticks = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), ticks.as_nanos() as u64))
}

/// The stamps file's lines, `<entry> <stamp>`; `None` when there is none.
fn read_stamps(path: &Path) -> Result<Option<Vec<String>>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(
            text.split('\n')
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect(),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::file(path, e)),
    }
}

fn value_of(lines: &[String], key: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        let (k, v) = line.rsplit_once(' ')?;
        (k == key).then(|| v.to_string())
    })
}

fn set_value(lines: &mut Vec<String>, key: &str, value: Option<&str>) {
    let at = lines
        .iter()
        .position(|line| line.rsplit_once(' ').is_some_and(|(k, _)| k == key));
    match (at, value) {
        (Some(at), Some(v)) => lines[at] = format!("{key} {v}"),
        (Some(at), None) => {
            lines.remove(at);
        }
        (None, Some(v)) => lines.push(format!("{key} {v}")),
        (None, None) => {}
    }
}

fn write_stamps(path: &Path, lines: &[String]) -> Result<(), Error> {
    let mut text = lines.join("\n");
    text.push('\n');
    atomic_file::write(path, text)
}

impl Cover {
    fn intact(&self) -> bool {
        let copy = stamp(&self.plan.target) == Some((self.len, self.modified));
        let marked = matches!(read_stamps(&self.plan.stamps), Ok(Some(lines))
            if stamp_keys(&self.plan.relative)
                .iter()
                .any(|key| value_of(&lines, key).as_deref() == Some(NEVER)));
        copy && marked
    }

    fn copy_is_ours(&self) -> bool {
        stamp(&self.plan.target) == Some((self.len, self.modified))
    }
}

fn paths(value: Option<&Value>) -> Vec<PathBuf> {
    let listed = value.and_then(Value::as_array).into_iter().flatten();
    listed
        .filter_map(|p| Some(path_text::from_text(p.as_str()?)))
        .collect()
}

fn texts(files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|f| path_text::to_text(f)).collect()
}

impl Plan {
    pub fn to_value(&self) -> Value {
        json!({
            "target": path_text::to_text(&self.target),
            "from": path_text::to_text(&self.from),
            "relative": self.relative,
            "stamps": path_text::to_text(&self.stamps),
            "setAside": texts(&self.set_aside),
        })
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        let path = |key: &str| Some(path_text::from_text(value.get(key)?.as_str()?));
        Some(Plan {
            target: path("target")?,
            from: path("from")?,
            relative: value.get("relative")?.as_str()?.to_string(),
            stamps: path("stamps")?,
            set_aside: paths(value.get("setAside")),
        })
    }
}

impl Covers {
    /// A damaged file is nothing covered; the copies stay where they are.
    pub fn read(path: &Path) -> Self {
        let Some(Value::Array(entries)) = atomic_file::read_json(path) else {
            return Self::default();
        };
        let covers = entries
            .iter()
            .filter_map(|v| {
                let plan = Plan::from_value(v.get("plan")?)?;
                let were = v.get("stampsWere")?.as_array()?.iter().filter_map(|pair| {
                    let pair = pair.as_array()?;
                    let key = pair.first()?.as_str()?.to_string();
                    Some((key, pair.get(1)?.as_str().map(str::to_string)))
                });
                let cover = Cover {
                    len: v.get("len")?.as_u64()?,
                    modified: v.get("modified")?.as_u64()?,
                    renamed: paths(v.get("renamed")),
                    stamps_were: were.collect(),
                    stamps_made: v.get("stampsMade")?.as_bool()?,
                    plan,
                };
                Some((cover.plan.target.clone(), cover))
            })
            .collect();
        Self { covers }
    }

    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let entries: Vec<Value> = self
            .covers
            .values()
            .map(|c| {
                json!({
                    "plan": c.plan.to_value(),
                    "len": c.len,
                    "modified": c.modified,
                    "renamed": texts(&c.renamed),
                    "stampsWere": c.stamps_were.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                    "stampsMade": c.stamps_made,
                })
            })
            .collect();
        atomic_file::write(path, Value::Array(entries).to_string())
    }

    /// The copies still as they were written, with their stamps line: the textures they cover.
    pub fn intact(&self) -> BTreeSet<PathBuf> {
        let intact = self.covers.values().filter(|c| c.intact());
        intact.map(|c| c.plan.target.clone()).collect()
    }

    pub fn targets(&self) -> BTreeSet<PathBuf> {
        self.covers.keys().cloned().collect()
    }

    pub fn in_mod(&self, mod_root: &Path) -> Vec<&Path> {
        let inside = self.covers.keys().filter(|t| t.starts_with(mod_root));
        inside.map(PathBuf::as_path).collect()
    }

    /// Covers the entry with `plan.from`, in place of any cover there before, which is given back.
    /// A file the mod has there again since (Steam put it back) is set aside in place of the copy
    /// renamed before.
    pub fn cover(&mut self, plan: Plan) -> Result<Option<Plan>, Error> {
        if !plan.from.is_file() {
            return Err(Error::refused(said!(
                "{} is not a file",
                plan.from.display()
            )));
        }
        let prior = self.covers.remove(&plan.target);
        let renamed_before: Vec<PathBuf> = prior.iter().flat_map(|p| p.renamed.clone()).collect();
        let mut to_rename: Vec<PathBuf> = plan.set_aside.clone();
        to_rename.extend(renamed_before.iter().cloned());
        to_rename.push(plan.target.clone());
        to_rename.push(plan.target.with_extension("dds"));
        to_rename.sort();
        to_rename.dedup();
        if let Some(prior) = prior.as_ref().filter(|p| p.copy_is_ours()) {
            to_rename.retain(|f| *f != prior.plan.target);
        }
        to_rename.retain(|f| f.is_file());
        let taken = |f: &&PathBuf| aside_name(f).exists() && !renamed_before.contains(f);
        let refused = to_rename.iter().find(taken).map(|taken| {
            Error::refused(said!(
                "A set-aside copy of {} already exists. Move or delete it first.",
                taken.display()
            ))
        });
        let (result, moved, copied) = match refused {
            Some(refused) => (Err(refused), Vec::new(), false),
            None => Self::put_over(&plan, prior.as_ref(), &to_rename),
        };
        match result {
            Ok(laid) => {
                let mut renamed = renamed_before;
                renamed.extend(moved);
                renamed.sort();
                renamed.dedup();
                let cover = Cover {
                    plan: plan.clone(),
                    len: laid.len,
                    modified: laid.modified,
                    renamed,
                    stamps_were: laid.were,
                    stamps_made: laid.made,
                };
                self.covers.insert(plan.target, cover);
                Ok(prior.map(|p| p.plan))
            }
            Err(problem) => {
                if copied {
                    let _ = std::fs::remove_file(&plan.target);
                }
                for file in moved.iter().rev() {
                    let _ = std::fs::rename(aside_name(file), file);
                }
                if let Some(prior) = prior {
                    self.covers.insert(prior.plan.target.clone(), prior);
                }
                Err(problem)
            }
        }
    }

    /// What was renamed and whether the copy was made are given back whatever happened, to be
    /// undone on a failure.
    fn put_over(
        plan: &Plan,
        prior: Option<&Cover>,
        to_rename: &[PathBuf],
    ) -> (Result<Laid, Error>, Vec<PathBuf>, bool) {
        let mut moved = Vec::new();
        let mut renaming = || -> Result<(), Error> {
            if let Some(prior) = prior.filter(|p| p.copy_is_ours()) {
                let target = &prior.plan.target;
                std::fs::remove_file(target).map_err(|e| Error::file(target, e))?;
            }
            for file in to_rename {
                let aside = aside_name(file);
                if aside.exists() {
                    std::fs::remove_file(&aside).map_err(|e| Error::file(&aside, e))?;
                }
                std::fs::rename(file, &aside).map_err(|e| Error::file(file, e))?;
                moved.push(file.clone());
            }
            Ok(())
        };
        if let Err(problem) = renaming() {
            return (Err(problem), moved, false);
        }
        let failed = |e: std::io::Error| Error::file(&plan.target, e);
        let copy = plan.target.parent().map_or(Ok(()), std::fs::create_dir_all);
        if let Err(problem) = copy.and_then(|()| std::fs::copy(&plan.from, &plan.target)) {
            return (Err(failed(problem)), moved, false);
        }
        let result = Self::mark(plan, prior).and_then(|(were, made)| {
            let (len, modified) = stamp(&plan.target)
                .ok_or_else(|| failed(std::io::Error::other("the copy could not be read back")))?;
            Ok(Laid {
                len,
                modified,
                were,
                made,
            })
        });
        (result, moved, true)
    }

    /// Sets the entry's stamps lines so no file matches them: what each was before is given back,
    /// a line already RimStack's keeping what it was before that.
    fn mark(plan: &Plan, prior: Option<&Cover>) -> Result<(Were, bool), Error> {
        let lines = read_stamps(&plan.stamps)?;
        let made = lines.is_none() || prior.is_some_and(|p| p.stamps_made);
        let mut lines = lines.unwrap_or_default();
        let was_before = |key: &str| {
            let were = prior.into_iter().flat_map(|p| p.stamps_were.iter());
            were.filter(|(k, _)| k == key).find_map(|(_, v)| v.clone())
        };
        let were = stamp_keys(&plan.relative)
            .into_iter()
            .map(|key| {
                let now = value_of(&lines, &key);
                let was = match now.as_deref() {
                    Some(NEVER) => was_before(&key),
                    _ => now,
                };
                set_value(&mut lines, &key, Some(NEVER));
                (key, was)
            })
            .collect();
        write_stamps(&plan.stamps, &lines)?;
        Ok((were, made))
    }

    /// Takes the cover away: the copy, if it is still the one written, the stamps lines, if still
    /// RimStack's, and the mod's own files back under their names where nothing took them since.
    pub fn uncover(&mut self, target: &Path) -> Result<Option<Plan>, Error> {
        let Some(cover) = self.covers.get(target) else {
            return Ok(None);
        };
        if cover.copy_is_ours() {
            std::fs::remove_file(target).map_err(|e| Error::file(target, e))?;
        }
        for file in &cover.renamed {
            let aside = aside_name(file);
            if aside.is_file() && !file.exists() {
                std::fs::rename(&aside, file).map_err(|e| Error::file(file, e))?;
            }
        }
        if let Some(mut lines) = read_stamps(&cover.plan.stamps)? {
            for (key, was) in &cover.stamps_were {
                if value_of(&lines, key).as_deref() == Some(NEVER) {
                    set_value(&mut lines, key, was.as_deref());
                }
            }
            let stamps = &cover.plan.stamps;
            match lines.is_empty() && cover.stamps_made {
                true => std::fs::remove_file(stamps).map_err(|e| Error::file(stamps, e))?,
                false => write_stamps(stamps, &lines)?,
            }
        }
        let cover = self.covers.remove(target);
        if let Some(made) = cover.as_ref().filter(|c| c.stamps_made) {
            let same = |c: &&mut Cover| c.plan.stamps == made.plan.stamps;
            if let Some(heir) = self.covers.values_mut().find(same) {
                heir.stamps_made = true;
            }
        }
        Ok(cover.map(|c| c.plan))
    }

    pub fn uncover_all(&mut self, mod_root: &Path) -> Result<usize, Error> {
        let targets: Vec<PathBuf> = self
            .in_mod(mod_root)
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        for target in &targets {
            self.uncover(target)?;
        }
        Ok(targets.len())
    }
}

#[cfg(test)]
mod tests;
