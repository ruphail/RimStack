//! Every version of a texture the game could load, in load order. Within one mod a loose
//! `X.dds` shadows `X.png`, and an `Assets.zip` entry `Textures/X.png.dds` stands for `X.png`
//! whether or not the loose file is there: renaming the PNG leaves the packed copy loading
//! (read in 1.7.5028, `Waylith.Assets.ContentPack`).

mod choose;
mod sets;

pub use choose::{Change, Refused, to_use};
pub use sets::{Item, sets};

use crate::base::error::Error;
use crate::mods::hidden;
use crate::rimworld::gametextures::{self, Packed};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Png,
    Dds,
    Pack(Packed),
}

/// A mod by its place in the active load order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Game,
    Mod(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub owner: Owner,
    /// The loose files that make it, as named on disk now; empty for one only in a pack.
    pub files: Vec<PathBuf>,
    pub source: Source,
    /// Set aside, or covered over its pack's entry.
    pub hidden: bool,
    /// The game reads an `Assets.zip` entry of this name: it loads whatever is renamed, unless
    /// covered.
    pub packed: Option<Packed>,
}

impl Version {
    /// The loose file its picture is read from, set aside or not; `None` for a packed one.
    pub fn picture(&self) -> Option<&Path> {
        let wanted = match self.source {
            Source::Pack(_) => return None,
            Source::Dds => "dds",
            Source::Png => "png",
        };
        self.files.iter().map(PathBuf::as_path).find(|file| {
            let own = hidden::original_of(file).unwrap_or_else(|| file.to_path_buf());
            own.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(wanted))
        })
    }
}

/// A loose DDS is stored upside down, as the game reads it; a pack's entry is not.
pub fn picture_of(version: &Version) -> Result<image::RgbaImage, Error> {
    if let Source::Pack(packed) = &version.source {
        return gametextures::picture(packed);
    }
    let file = version
        .picture()
        .ok_or_else(|| Error::format("a version with no picture".to_string()))?;
    let bytes = std::fs::read(file).map_err(|e| Error::file(file, e))?;
    let failed = |e: String| Error::format(format!("{}: {e}", file.display()));
    match version.source {
        Source::Dds => {
            let read =
                image_dds::ddsfile::Dds::read(&bytes[..]).map_err(|e| failed(e.to_string()))?;
            let picture = image_dds::image_from_dds(&read, 0).map_err(|e| failed(e.to_string()))?;
            Ok(image::imageops::flip_vertical(&picture))
        }
        _ => Ok(image::load_from_memory(&bytes)
            .map_err(|e| failed(e.to_string()))?
            .to_rgba8()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    pub name: String,
    pub versions: Vec<Version>,
    pub in_use: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Vanilla,
    Mods,
}

#[derive(Default)]
struct Loose {
    png: Option<PathBuf>,
    dds: Option<PathBuf>,
    hidden: Vec<PathBuf>,
    packed: Option<Packed>,
    /// An earlier load folder's files the later one's replace: the game loads them once those
    /// are renamed.
    shadowed: Vec<PathBuf>,
    /// Its PNG is a copy put over the pack's entry.
    covered: bool,
}

fn textures_folder(folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && crate::mods::textures::is_textures(p))
}

fn named(dir: &Path, file: &Path) -> Option<String> {
    let parts = file.strip_prefix(dir).ok()?.components();
    let parts: Vec<String> = parts
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    Some(parts.join("/"))
}

fn read_folder(
    folder: &Path,
    packs: bool,
    covered: &BTreeSet<PathBuf>,
    into: &mut BTreeMap<String, Loose>,
) {
    if let Some(dir) = textures_folder(folder) {
        for file in crate::base::walk::files(&dir) {
            let Some(name) = named(&dir, &file) else {
                continue;
            };
            if let Some(texture) = name.strip_suffix(".png") {
                let loose = into.entry(texture.to_string()).or_default();
                match covered.contains(&file) {
                    true => loose.covered = true,
                    false => loose.png = Some(file),
                }
            } else if let Some(texture) = name.strip_suffix(".dds") {
                into.entry(texture.to_string()).or_default().dds = Some(file);
            } else if let Some(original) = name.strip_suffix(hidden::SUFFIX) {
                let texture = original
                    .strip_suffix(".png")
                    .or_else(|| original.strip_suffix(".dds"));
                let restored = hidden::original_of(&file).is_some_and(|own| own.exists());
                if let Some(texture) = texture.filter(|_| !restored) {
                    into.entry(texture.to_string())
                        .or_default()
                        .hidden
                        .push(file);
                }
            }
        }
    }
    if !packs {
        return;
    }
    for (texture, packed) in gametextures::packed_in(&folder.join("Assets.zip")) {
        into.entry(texture).or_default().packed = Some(packed);
    }
}

fn is_hidden_dds(file: &Path) -> bool {
    let name = file.to_string_lossy().to_lowercase();
    name.ends_with(&format!(".dds{}", hidden::SUFFIX))
}

impl Loose {
    fn version(self, owner: Owner) -> Version {
        let source = match (&self.dds, &self.packed, &self.png) {
            (Some(_), _, _) => Source::Dds,
            (None, Some(packed), _) => Source::Pack(packed.clone()),
            (None, None, Some(_)) => Source::Png,
            (None, None, None) if self.hidden.iter().any(|f| is_hidden_dds(f)) => Source::Dds,
            (None, None, None) => Source::Png,
        };
        let covered = self.covered && self.dds.is_none() && self.packed.is_some();
        let hidden = covered || self.dds.is_none() && self.png.is_none() && self.packed.is_none();
        let packed = self.packed.clone();
        let loose = [self.dds, self.png].into_iter().flatten();
        Version {
            owner,
            files: loose.chain(self.shadowed).chain(self.hidden).collect(),
            source,
            hidden,
            packed,
        }
    }
}

/// One mod's textures, its load folders given first to last: a later folder's file wins.
/// `packs` from 1.7, where the game reads a folder's `Assets.zip`; `covered`, the copies
/// `covers::Covers::intact` gives.
pub fn provided(
    load_folders: &[PathBuf],
    owner: Owner,
    packs: bool,
    covered: &BTreeSet<PathBuf>,
) -> BTreeMap<String, Version> {
    let mut found: BTreeMap<String, Loose> = BTreeMap::new();
    for folder in load_folders {
        let mut own = BTreeMap::new();
        read_folder(folder, packs, covered, &mut own);
        for (texture, loose) in own {
            let held = found.entry(texture).or_default();
            for (later, earlier) in [(&loose.png, &mut held.png), (&loose.dds, &mut held.dds)] {
                if later.is_some() {
                    held.shadowed.extend(earlier.take());
                }
            }
            held.png = loose.png.or(held.png.take());
            held.dds = loose.dds.or(held.dds.take());
            held.packed = loose.packed.or(held.packed.take());
            held.hidden.extend(loose.hidden);
            held.covered |= loose.covered;
        }
    }
    found
        .into_iter()
        .map(|(texture, loose)| (texture, loose.version(owner)))
        .collect()
}

/// `mods` in load order, each read by `provided`; the game's version comes first.
pub fn gather(
    game: &BTreeMap<String, Packed>,
    mods: &[BTreeMap<String, Version>],
    wanted: Wanted,
) -> Vec<Texture> {
    let mut by_name: BTreeMap<&str, Vec<&Version>> = BTreeMap::new();
    for provided in mods {
        for (name, version) in provided {
            by_name.entry(name).or_default().push(version);
        }
    }
    by_name
        .into_iter()
        .filter_map(|(name, of_mods)| {
            let of_game = game.get(name);
            let enough = match wanted {
                Wanted::Vanilla => of_game.is_some(),
                Wanted::Mods => of_mods.len() > 1,
            };
            if !enough {
                return None;
            }
            let game_version = of_game.map(|packed| Version {
                owner: Owner::Game,
                files: Vec::new(),
                source: Source::Pack(packed.clone()),
                hidden: false,
                packed: Some(packed.clone()),
            });
            let versions: Vec<Version> = game_version
                .into_iter()
                .chain(of_mods.into_iter().cloned())
                .collect();
            let in_use = versions
                .iter()
                .rposition(|v| !v.hidden)
                .unwrap_or(versions.len() - 1);
            Some(Texture {
                name: name.to_string(),
                versions,
                in_use,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
