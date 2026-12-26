//! A hidden file is renamed inside its mod's folder, never edited or deleted,
//! and every rename is recorded so it can be put back.

use crate::base::error::Error;
use crate::base::path_text;
use crate::said;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const SUFFIX: &str = ".rimstack-hidden";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hidden {
    files: BTreeMap<PathBuf, u64>,
}

/// The PNG a texture is set aside by, whatever file of it is named.
pub fn as_png(file: &Path) -> PathBuf {
    match file
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("png"))
    {
        true => file.to_path_buf(),
        false => file.with_extension("png"),
    }
}

fn with_dds(png: &Path) -> impl Iterator<Item = PathBuf> {
    [png.to_path_buf(), png.with_extension("dds")].into_iter()
}

fn hidden_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(SUFFIX);
    PathBuf::from(name)
}

/// `None` for a file that is not hidden.
pub fn original_of(hidden: &Path) -> Option<PathBuf> {
    let name = hidden.file_name()?;
    let original = match name.to_str() {
        Some(text) => std::ffi::OsString::from(text.strip_suffix(SUFFIX)?),
        None => without_suffix_bytes(name)?,
    };
    Some(hidden.with_file_name(original))
}

#[cfg(unix)]
fn without_suffix_bytes(name: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = name.as_bytes().strip_suffix(SUFFIX.as_bytes())?;
    Some(std::ffi::OsStr::from_bytes(bytes).to_os_string())
}

#[cfg(not(unix))]
fn without_suffix_bytes(_name: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    None
}

impl Hidden {
    /// A damaged file is nothing hidden. Files already renamed stay renamed;
    /// `strays` finds them.
    pub fn read(path: &Path) -> Self {
        let Some(Value::Object(entries)) = crate::base::atomic_file::read_json(path) else {
            return Self::default();
        };
        let files = entries
            .iter()
            .filter_map(|(k, v)| Some((path_text::from_text(k), v.as_u64()?)))
            .collect();
        Self { files }
    }

    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let entries: serde_json::Map<String, Value> = self
            .files
            .iter()
            .map(|(k, len)| (path_text::to_text(k), json!(len)))
            .collect();
        crate::base::atomic_file::write(path, Value::Object(entries).to_string())
    }

    #[cfg(test)]
    fn is_hidden(&self, texture: &Path) -> bool {
        self.files.contains_key(texture)
    }

    pub fn in_mod(&self, mod_root: &Path) -> Vec<&Path> {
        let inside = |p: &&PathBuf| p.starts_with(mod_root);
        self.files
            .keys()
            .filter(inside)
            .map(PathBuf::as_path)
            .collect()
    }

    /// Sets a texture aside, its DDS with it: how many files were renamed. A recorded file whose
    /// own name is there again (Steam put it back) replaces the copy renamed before.
    pub fn hide(&mut self, png: &Path) -> Result<usize, Error> {
        let texture = png
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("png"));
        if !texture {
            return Err(Error::refused(said!("{} is not a texture", png.display())));
        }
        let to_hide: Vec<PathBuf> = with_dds(png).filter(|file| file.is_file()).collect();
        let taken = |file: &&PathBuf| !self.files.contains_key(*file) && hidden_name(file).exists();
        if let Some(taken) = to_hide.iter().find(taken) {
            return Err(Error::refused(said!(
                "A hidden copy of {} already exists. Move or delete it first.",
                taken.display()
            )));
        }
        let mut done = 0;
        for file in &to_hide {
            if !file.is_file() {
                continue;
            }
            let renamed = hidden_name(file);
            let failed = |e: std::io::Error| Error::file(file, e);
            if renamed.exists() {
                std::fs::remove_file(&renamed).map_err(failed)?;
            }
            let len = std::fs::metadata(file).map_err(failed)?.len();
            std::fs::rename(file, &renamed).map_err(failed)?;
            self.files.insert(file.clone(), len);
            done += 1;
        }
        Ok(done)
    }

    /// Puts a hidden texture back under its own name. If a file of that
    /// name exists again (Steam restored it), the hidden copy is left
    /// where it is and the record dropped: nothing is overwritten.
    pub fn unhide(&mut self, png: &Path) -> Result<(), Error> {
        for file in with_dds(png) {
            if !self.files.contains_key(&file) {
                continue;
            }
            let renamed = hidden_name(&file);
            if renamed.is_file() && !file.exists() {
                std::fs::rename(&renamed, &file).map_err(|e| Error::file(&file, e))?;
            }
            self.files.remove(&file);
        }
        Ok(())
    }

    /// Recorded files whose renamed copy is still there.
    pub fn set_aside(&self) -> Vec<PathBuf> {
        let renamed = |file: &&PathBuf| hidden_name(file).is_file();
        self.files.keys().filter(renamed).cloned().collect()
    }

    /// Puts a texture back and leaves nothing of it renamed: how many files changed. Where Steam
    /// already put a file back, the copy renamed before is removed, as `hide` does, so that the
    /// texture can be set aside again.
    pub fn restore(&mut self, png: &Path) -> Result<usize, Error> {
        let mut done = 0;
        for file in with_dds(png) {
            let renamed = hidden_name(&file);
            if !self.files.contains_key(&file) || !renamed.is_file() {
                continue;
            }
            let restored = match file.exists() {
                true => std::fs::remove_file(&renamed),
                false => std::fs::rename(&renamed, &file),
            };
            restored.map_err(|e| Error::file(&file, e))?;
            self.files.remove(&file);
            done += 1;
        }
        Ok(done)
    }

    /// Recorded files whose own name is there again beside the renamed copy: Steam put them back.
    pub fn brought_back(&self) -> Vec<PathBuf> {
        self.files
            .keys()
            .filter(|file| file.is_file() && hidden_name(file).is_file())
            .cloned()
            .collect()
    }

    /// For a texture Steam put back: the renamed copy RimStack made is replaced by the file now
    /// there, and its DDS beside it likewise.
    pub fn hide_again(&mut self, png: &Path) -> Result<(), Error> {
        if !with_dds(png).any(|file| self.files.contains_key(&file)) {
            return Err(Error::refused(said!("{} was not set aside", png.display())));
        }
        self.hide(png).map(|_| ())
    }

    pub fn unhide_all(&mut self, mod_root: &Path) -> Result<usize, Error> {
        let pngs: BTreeSet<PathBuf> = self.in_mod(mod_root).into_iter().map(as_png).collect();
        for png in &pngs {
            self.unhide(png)?;
        }
        Ok(pngs.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn textures() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("mod/Textures");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("wall.png"), "png bytes").unwrap();
        fs::write(dir.join("wall.dds"), "dds").unwrap();
        fs::write(dir.join("door.png"), "door").unwrap();
        (tmp, dir)
    }

    #[test]
    fn hiding_a_texture_steam_put_back_replaces_the_old_copy() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        assert_eq!(hidden.hide(&dir.join("wall.png")).unwrap(), 2);
        fs::write(dir.join("wall.png"), "new png").unwrap();
        assert_eq!(hidden.hide(&dir.join("wall.png")).unwrap(), 1);
        assert!(!dir.join("wall.png").exists());
        let copy = dir.join("wall.png.rimstack-hidden");
        assert_eq!(fs::read_to_string(&copy).unwrap(), "new png");
        assert_eq!(hidden.hide(&dir.join("wall.png")).unwrap(), 0);
        hidden.unhide(&dir.join("wall.png")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("wall.png")).unwrap(), "new png");
    }

    #[test]
    fn a_dds_alone_is_set_aside_again() {
        let (_tmp, dir) = textures();
        fs::remove_file(dir.join("wall.png")).unwrap();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        fs::write(dir.join("wall.dds"), "put back").unwrap();
        assert_eq!(hidden.brought_back(), [dir.join("wall.dds")]);
        hidden.hide_again(&dir.join("wall.png")).unwrap();
        assert!(!dir.join("wall.dds").exists());
        assert!(hidden.brought_back().is_empty());
    }

    #[test]
    fn hiding_renames_the_png_and_its_dds_and_unhiding_puts_them_back() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        assert!(!dir.join("wall.png").exists() && !dir.join("wall.dds").exists());
        assert_eq!(
            fs::read_to_string(dir.join("wall.png.rimstack-hidden")).unwrap(),
            "png bytes"
        );
        assert!(dir.join("wall.dds.rimstack-hidden").exists());
        assert!(hidden.is_hidden(&dir.join("wall.png")));
        assert!(dir.join("door.png").exists());

        assert_eq!(hidden.hide(&dir.join("wall.png")).unwrap(), 0);
        hidden.unhide(&dir.join("wall.png")).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("wall.png")).unwrap(),
            "png bytes"
        );
        assert_eq!(fs::read_to_string(dir.join("wall.dds")).unwrap(), "dds");
        assert!(!dir.join("wall.png.rimstack-hidden").exists());
        assert_eq!(hidden, Hidden::default());
    }

    #[test]
    fn a_whole_mod_is_unhidden_at_once_and_other_mods_are_left() {
        let (_tmp, dir) = textures();
        let (_tmp2, other) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        hidden.hide(&dir.join("door.png")).unwrap();
        hidden.hide(&other.join("door.png")).unwrap();
        assert_eq!(hidden.in_mod(dir.parent().unwrap()).len(), 3);
        assert_eq!(hidden.unhide_all(dir.parent().unwrap()).unwrap(), 2);
        assert!(dir.join("wall.png").exists() && dir.join("door.png").exists());
        assert!(hidden.is_hidden(&other.join("door.png")));
    }

    #[test]
    fn a_file_steam_restored_is_never_overwritten() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("door.png")).unwrap();
        fs::write(dir.join("door.png"), "restored by Steam").unwrap();
        hidden.unhide(&dir.join("door.png")).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("door.png")).unwrap(),
            "restored by Steam"
        );
        assert!(dir.join("door.png.rimstack-hidden").exists());
        assert!(!hidden.is_hidden(&dir.join("door.png")));
    }

    #[test]
    fn a_hidden_copy_already_there_is_never_overwritten() {
        let (_tmp, dir) = textures();
        fs::write(dir.join("wall.png.rimstack-hidden"), "older copy").unwrap();
        let mut hidden = Hidden::default();
        let refused = hidden.hide(&dir.join("wall.png")).unwrap_err();
        assert_eq!(refused.kind(), crate::base::error::Kind::Refused);
        assert_eq!(
            fs::read_to_string(dir.join("wall.png.rimstack-hidden")).unwrap(),
            "older copy"
        );
        assert_eq!(
            fs::read_to_string(dir.join("wall.png")).unwrap(),
            "png bytes"
        );
        assert_eq!(fs::read_to_string(dir.join("wall.dds")).unwrap(), "dds");
        assert_eq!(hidden, Hidden::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_texture_that_cannot_be_renamed_back_stays_recorded() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("door.png")).unwrap();
        let sealed = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode));
        sealed(0o555).unwrap();
        let result = hidden.unhide(&dir.join("door.png"));
        sealed(0o755).unwrap();
        if result.is_ok() {
            return;
        }
        assert!(hidden.is_hidden(&dir.join("door.png")));
        assert!(dir.join("door.png.rimstack-hidden").exists());
    }

    #[test]
    fn only_a_texture_is_ever_renamed() {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes.txt");
        fs::write(&notes, "mine").unwrap();
        let refused = Hidden::default().hide(&notes).unwrap_err();
        assert_eq!(refused.kind(), crate::base::error::Kind::Refused);
        assert!(notes.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_texture_with_a_name_that_is_not_utf8_comes_back() {
        use std::os::unix::ffi::OsStrExt;
        let (tmp, dir) = textures();
        let png = dir.join(std::ffi::OsStr::from_bytes(b"wall\xff.png"));
        fs::write(&png, "png").unwrap();
        let record = tmp.path().join("hidden.json");
        let mut hidden = Hidden::read(&record);
        hidden.hide(&png).unwrap();
        hidden.write(&record).unwrap();
        assert_eq!(original_of(&hidden_name(&png)), Some(png.clone()));

        let mut again = Hidden::read(&record);
        again.unhide_all(dir.parent().unwrap()).unwrap();
        assert!(png.exists());
    }

    #[test]
    fn the_record_reads_back_as_written() {
        let (tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        let file = tmp.path().join("data/hidden.json");
        hidden.write(&file).unwrap();
        assert_eq!(Hidden::read(&file), hidden);
        fs::write(&file, "x").unwrap();
        assert_eq!(Hidden::read(&file), Hidden::default());
    }

    #[test]
    fn a_file_steam_put_back_is_found() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        hidden.hide(&dir.join("door.png")).unwrap();
        assert!(hidden.brought_back().is_empty());
        fs::write(dir.join("wall.png"), "new bytes").unwrap();
        assert_eq!(hidden.brought_back(), [dir.join("wall.png")]);
    }

    #[test]
    fn hiding_again_replaces_the_stale_copy() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        hidden.hide(&dir.join("wall.png")).unwrap();
        fs::write(dir.join("wall.png"), "new bytes").unwrap();
        hidden.hide_again(&dir.join("wall.png")).unwrap();
        assert!(!dir.join("wall.png").exists());
        let kept = fs::read_to_string(dir.join("wall.png.rimstack-hidden")).unwrap();
        assert_eq!(kept, "new bytes");
        assert!(dir.join("wall.dds.rimstack-hidden").exists());
        assert!(hidden.is_hidden(&dir.join("wall.png")));
        assert!(hidden.brought_back().is_empty());
        assert!(hidden.hide_again(&dir.join("door.png")).is_err());
    }

    #[test]
    fn restoring_leaves_nothing_renamed_and_keeps_the_file_steam_put_back() {
        let (_tmp, dir) = textures();
        let mut hidden = Hidden::default();
        let (wall, door) = (dir.join("wall.png"), dir.join("door.png"));
        hidden.hide(&wall).unwrap();
        fs::write(&wall, "new bytes").unwrap();
        assert_eq!(hidden.set_aside().len(), 2);
        assert_eq!(hidden.restore(&wall).unwrap(), 2);
        assert_eq!(fs::read_to_string(&wall).unwrap(), "new bytes");
        assert!(dir.join("wall.dds").exists());
        assert_eq!(hidden, Hidden::default());
        assert_eq!(hidden.restore(&door).unwrap(), 0);
        assert_eq!(hidden.hide(&wall).unwrap(), 2);
        fs::remove_file(dir.join("wall.png.rimstack-hidden")).unwrap();
        assert_eq!(hidden.restore(&wall).unwrap(), 1);
        assert!(hidden.is_hidden(&wall));
    }
}
