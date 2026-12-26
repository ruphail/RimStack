use crate::base::path_text::has_extension;
use crate::base::walk;
use roxmltree::Document;
use std::path::{Path, PathBuf};

/// The sounds and songs a file defines; none when it defines anything else.
fn defined(file: &Path) -> Option<usize> {
    let text = crate::base::xml_text::read(file)?;
    let read = Document::parse(&text).ok()?;
    let defs = read.root_element().children().filter(|n| n.is_element());
    defs.map(|def| matches!(def.tag_name().name(), "SoundDef" | "SongDef"))
        .try_fold(0, |found, is_heard| is_heard.then_some(found + 1))
}

fn held(folders: &[PathBuf], name: &str) -> usize {
    let dirs = folders.iter().filter_map(|f| walk::subfolder(f, name));
    dirs.map(|dir| walk::files(&dir).len()).sum()
}

/// 0 for a mod with a def of anything else, or with as many textures.
pub fn mostly(folders: &[PathBuf]) -> usize {
    let defs = folders.iter().filter_map(|f| walk::subfolder(f, "Defs"));
    let mut files = defs.flat_map(|defs| walk::files(&defs));
    let songs = files.try_fold(0, |found, file| match has_extension(&file, "xml") {
        true => Some(found + defined(&file)?),
        false => Some(found),
    });
    let Some(songs) = songs else {
        return 0;
    };
    let found = songs + held(folders, "Sounds");
    if found > 0 && found > held(folders, "Textures") {
        found
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(files: &[(&str, &str)]) -> usize {
        let tmp = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let file = tmp.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        mostly(&[tmp.path().to_path_buf()])
    }

    #[test]
    fn a_mod_is_of_sounds_when_it_defines_nothing_else_and_has_fewer_textures() {
        let songs = ("Defs/Songs.xml", "<Defs><SongDef/><SoundDef/></Defs>");
        let (step, art) = (("Sounds/Step.ogg", ""), ("Textures/A.png", ""));
        assert_eq!(holding(&[songs]), 2);
        assert_eq!(holding(&[songs, step, art]), 3);
        assert_eq!(holding(&[step, art]), 0);
        assert_eq!(
            holding(&[songs, step, ("Defs/Gun.xml", "<Defs><ThingDef/></Defs>")]),
            0
        );
        assert_eq!(holding(&[step, ("Defs/Torn.xml", "<Defs>")]), 0);
        assert_eq!(holding(&[]), 0);
    }
}
