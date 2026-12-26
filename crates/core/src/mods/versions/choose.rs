use super::{Owner, Source, Texture, Version};
use crate::mods::{covers, hidden};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Its version is in a pack, and the one chosen has no PNG to cover it with.
    Packed(Owner),
}

/// Files by their own names: those to set aside, and those set aside to put back; pack entries
/// to cover with the chosen PNG, and covers to take away, by the copy's place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub hide: Vec<PathBuf>,
    pub show: Vec<PathBuf>,
    pub cover: Vec<covers::Plan>,
    pub uncover: Vec<PathBuf>,
}

fn own_name(file: &Path) -> PathBuf {
    hidden::original_of(file).unwrap_or_else(|| file.to_path_buf())
}

/// The PNG the game reads the version from, by its own name; for one in its pack, the PNG it was
/// made from. `None` for a DDS or a version covered.
fn png_of(version: &Version) -> Option<PathBuf> {
    let covered = version.hidden && version.packed.is_some();
    if covered || matches!(version.source, Source::Dds) {
        return None;
    }
    let png = |f: &PathBuf| f.extension().is_some_and(|x| x.eq_ignore_ascii_case("png"));
    version.files.iter().map(|f| own_name(f)).find(png)
}

/// `chosen` loads: every version that would win over it is set aside, or covered when it is in
/// its pack, and it and those before it are put back.
pub fn to_use(texture: &Texture, chosen: usize) -> Result<Change, Refused> {
    let mut change = Change::default();
    let from = texture.versions.get(chosen).and_then(png_of);
    for (at, version) in texture.versions.iter().enumerate() {
        let covered = version.hidden && version.packed.is_some();
        if at <= chosen {
            match (&version.packed, version.hidden) {
                (Some(packed), true) => change.uncover.extend(covers::target_of(packed)),
                (None, true) => change
                    .show
                    .extend(version.files.iter().filter_map(|f| hidden::original_of(f))),
                (_, false) => {}
            }
            continue;
        }
        if version.hidden && !covered {
            continue;
        }
        let loose = version
            .files
            .iter()
            .filter(|f| hidden::original_of(f).is_none());
        match &version.packed {
            Some(packed) if version.owner != Owner::Game => {
                let plan = from
                    .clone()
                    .and_then(|from| covers::plan(packed, from, loose.cloned().collect()))
                    .ok_or(Refused::Packed(version.owner))?;
                change.cover.push(plan);
            }
            Some(_) => return Err(Refused::Packed(version.owner)),
            None => change.hide.extend(loose.cloned()),
        }
    }
    Ok(change)
}
