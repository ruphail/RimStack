use super::walk;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::ops::ControlFlow;
use std::path::Path;

/// The modification times of a folder and all its subfolders, which change
/// when a file or folder is added, removed or renamed inside one, and not when
/// a file is edited in place. So it vouches for lists of names, never contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderStamp {
    folders: usize,
    sum: u64,
}

impl FolderStamp {
    /// For a folder whose version is told by whoever writes it: equal as long as `version` is,
    /// and never equal to one that was walked, which counts at least the folder itself.
    pub fn told(version: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        version.hash(&mut hasher);
        Self {
            folders: 0,
            sum: hasher.finish(),
        }
    }

    /// Whatever cannot be read counts as nothing.
    pub fn of(root: &Path, skip: impl Fn(&OsStr) -> bool) -> Self {
        Self::walked(root, skip, |_| false)
    }

    /// Also the time and size of each file, except within folders `listed_only` names: there
    /// only files added, removed or renamed count. So it vouches for contents outside them.
    pub fn with_files(
        root: &Path,
        skip: impl Fn(&OsStr) -> bool,
        listed_only: impl Fn(&OsStr) -> bool,
    ) -> Self {
        let counted = |file: &Path| {
            let within = file.strip_prefix(root).unwrap_or(file);
            !within
                .components()
                .any(|part| listed_only(part.as_os_str()))
        };
        Self::walked(root, skip, counted)
    }

    fn walked(root: &Path, skip: impl Fn(&OsStr) -> bool, counted: impl Fn(&Path) -> bool) -> Self {
        let mut stamp = Self { folders: 0, sum: 0 };
        walk::visit(root, skip, |seen| {
            let at = match seen {
                walk::Seen::Folder(folder) => {
                    stamp.folders += 1;
                    folder
                }
                walk::Seen::Item(file, _) if counted(file) => file,
                walk::Seen::Item(..) => return ControlFlow::Continue(()),
            };
            let mut hasher = DefaultHasher::new();
            at.hash(&mut hasher);
            if let Ok(meta) = std::fs::metadata(at) {
                meta.modified().ok().hash(&mut hasher);
                if meta.is_file() {
                    meta.len().hash(&mut hasher);
                }
            }
            stamp.sum = stamp.sum.wrapping_add(hasher.finish());
            ControlFlow::Continue(())
        });
        stamp
    }
}

/// Sets a folder's modification time `later` seconds ahead, for tests.
/// Windows needs FILE_FLAG_BACKUP_SEMANTICS to open a folder at all.
#[cfg(test)]
pub(crate) fn touch_dir(dir: &Path, later: u64) {
    use std::time::{Duration, SystemTime};
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0x0200_0000)
            .open(dir)
            .unwrap()
    };
    #[cfg(not(windows))]
    let file = std::fs::File::open(dir).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(later))
        .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_in_a_subfolder_changes_the_stamp_and_a_skipped_one_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Textures")).unwrap();
        let skip = |name: &OsStr| name == "Textures";
        let first = FolderStamp::of(tmp.path(), skip);
        assert_eq!(first, FolderStamp::of(tmp.path(), skip));
        touch_dir(&tmp.path().join("Textures"), 100);
        assert_eq!(first, FolderStamp::of(tmp.path(), skip));
        touch_dir(&tmp.path().join("a/b"), 200);
        assert_ne!(first, FolderStamp::of(tmp.path(), skip));
    }

    #[test]
    fn with_files_a_file_rewritten_counts_except_within_a_folder_only_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let (defs, textures) = (tmp.path().join("Defs"), tmp.path().join("Textures"));
        std::fs::create_dir_all(&defs).unwrap();
        std::fs::create_dir_all(&textures).unwrap();
        std::fs::write(defs.join("a.xml"), "a").unwrap();
        std::fs::write(textures.join("a.png"), "a").unwrap();
        let stamp = || FolderStamp::with_files(tmp.path(), |_| false, |name| name == "Textures");
        let first = stamp();
        std::fs::write(textures.join("a.png"), "longer").unwrap();
        assert_eq!(first, stamp());
        std::fs::write(defs.join("a.xml"), "longer").unwrap();
        assert_ne!(first, stamp());
    }

    #[test]
    fn a_folder_told_of_is_the_same_as_long_as_its_version_is_and_never_as_one_walked() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(FolderStamp::told((7, "a")), FolderStamp::told((7, "a")));
        assert_ne!(FolderStamp::told((7, "a")), FolderStamp::told((8, "a")));
        assert_eq!(FolderStamp::told(7).folders, 0);
        assert_eq!(FolderStamp::of(tmp.path(), |_| false).folders, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_change_inside_a_linked_folder_changes_the_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, elsewhere) = (tmp.path().join("mod"), tmp.path().join("shared/Defs"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(elsewhere.join("Inner")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("Defs")).unwrap();
        let first = FolderStamp::of(&root, |_| false);
        touch_dir(&elsewhere.join("Inner"), 300);
        assert_ne!(first, FolderStamp::of(&root, |_| false));
    }
}
