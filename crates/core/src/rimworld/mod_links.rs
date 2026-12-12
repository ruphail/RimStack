//! A copy of the game played outside Steam reads only its own Mods folder, which links into
//! Steam's Workshop folder and other folders of mods. RimStack keeps those links in step, as
//! the player's launch script did: each mod folder with an About.xml gets a link named as its
//! folder, and a link that leads nowhere is set aside. Nothing is ever deleted, and a folder
//! of the Mods folder's own is never touched.

use crate::base::links;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// More changes than this at once are not made: a folder named wrongly, or a drive that is
/// not there, would otherwise link again, or set aside, every mod.
pub const MOST: usize = 100;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Synced {
    /// Links made where nothing of that name was.
    pub made: Vec<String>,
    /// Links that led elsewhere, set aside and made again to the folder wanted.
    pub pointed_again: Vec<String>,
    /// Links that led nowhere, set aside.
    pub set_aside: Vec<String>,
    /// What could not be done, by name, and why.
    pub failed: Vec<(String, String)>,
    /// More changes were due than `MOST`, and none was made.
    pub too_many: Option<usize>,
}

impl Synced {
    pub fn changed(&self) -> bool {
        !(self.made.is_empty() && self.pointed_again.is_empty() && self.set_aside.is_empty())
    }
}

fn names_in(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// The mod folders wanted in the Mods folder, by name: each folder of `sources` that holds an
/// About.xml, the first source that holds a name winning.
pub fn wanted(sources: &[PathBuf], mods: &Path) -> BTreeMap<String, PathBuf> {
    let mut wanted = BTreeMap::new();
    for source in sources.iter().filter(|source| source.as_path() != mods) {
        for name in names_in(source) {
            let folder = source.join(&name);
            if !wanted.contains_key(&name) && crate::rimworld::about::locate(&folder).is_some() {
                wanted.insert(name, folder);
            }
        }
    }
    wanted
}

/// Moves `link` into `aside`, under its own name, or with `-2`, `-3`… after it where that
/// name is taken: where it went.
fn put_aside(link: &Path, aside: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(aside)?;
    let name = link
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let free = (1..1000)
        .map(|n| match n {
            1 => aside.join(&name),
            n => aside.join(format!("{name}-{n}")),
        })
        .find(|at| at.symlink_metadata().is_err())
        .ok_or_else(|| std::io::Error::other("no free name to set it aside under"))?;
    std::fs::rename(link, &free)?;
    Ok(free)
}

/// Links `at` to `folder`, and takes the link away again unless the mod's About.xml is read
/// through it.
fn link(folder: &Path, at: &Path) -> Result<(), String> {
    links::make(folder, at).map_err(|e| e.to_string())?;
    if crate::rimworld::about::locate(at).is_none() {
        let _ = links::unmake(at, folder);
        return Err("its About.xml is not read through the link".to_string());
    }
    Ok(())
}

/// Keeps the links in `mods` in step with the mod folders of `sources`, setting aside into
/// `aside` the links it replaces or that lead nowhere.
pub fn sync(sources: &[PathBuf], mods: &Path, aside: &Path) -> Synced {
    let mut synced = Synced::default();
    if !mods.is_dir() {
        return synced;
    }
    let wanted = wanted(sources, mods);
    let broken: Vec<String> = names_in(mods)
        .into_iter()
        .filter(|name| links::leads_nowhere(&mods.join(name)))
        .collect();
    let missing = |name: &String| mods.join(name).symlink_metadata().is_err();
    let make: Vec<&String> = wanted
        .keys()
        .filter(|name| missing(name) || broken.contains(name))
        .collect();
    let elsewhere: Vec<&String> = wanted
        .iter()
        .filter(|(name, folder)| {
            let at = mods.join(name);
            !broken.contains(name) && links::is_link(&at) && !links::leads_to(&at, folder)
        })
        .map(|(name, _)| name)
        .collect();
    let due = broken.len() + make.len() + elsewhere.len();
    if due > MOST {
        synced.too_many = Some(due);
        return synced;
    }
    for name in &broken {
        match put_aside(&mods.join(name), aside) {
            Ok(_) => synced.set_aside.push(name.clone()),
            Err(e) => synced.failed.push((name.clone(), e.to_string())),
        }
    }
    for name in make {
        if mods.join(name).symlink_metadata().is_ok() {
            continue;
        }
        match link(&wanted[name], &mods.join(name)) {
            Ok(()) => synced.made.push(name.clone()),
            Err(e) => synced.failed.push((name.clone(), e)),
        }
    }
    for name in elsewhere {
        let at = mods.join(name);
        let old = match put_aside(&at, aside) {
            Ok(old) => old,
            Err(e) => {
                synced.failed.push((name.clone(), e.to_string()));
                continue;
            }
        };
        match link(&wanted[name], &at) {
            Ok(()) => synced.pointed_again.push(name.clone()),
            Err(e) => {
                let _ = std::fs::rename(&old, &at);
                synced.failed.push((name.clone(), e));
            }
        }
    }
    synced
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn a_mod(folder: &Path) {
        fs::create_dir_all(folder.join("About")).unwrap();
        fs::write(folder.join("About/About.xml"), "<ModMetaData/>").unwrap();
    }

    struct Place {
        _tmp: tempfile::TempDir,
        steam: PathBuf,
        local: PathBuf,
        mods: PathBuf,
        aside: PathBuf,
    }

    fn place() -> Place {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let place = Place {
            steam: root.join("workshop/content/294100"),
            local: root.join("game/LocalMods"),
            mods: root.join("game/Mods"),
            aside: root.join("game/LinkBackup-RimStack"),
            _tmp: tmp,
        };
        for folder in [&place.steam, &place.local, &place.mods] {
            fs::create_dir_all(folder).unwrap();
        }
        place
    }

    #[test]
    fn a_mod_folder_with_no_link_gets_one_and_the_rest_is_left_as_it_is() {
        let p = place();
        a_mod(&p.steam.join("100"));
        a_mod(&p.steam.join("200"));
        fs::create_dir_all(p.steam.join("300")).unwrap(); // no About.xml: a leftover
        a_mod(&p.local.join("MyPatch"));
        a_mod(&p.local.join("100")); // Steam's copy comes first
        a_mod(&p.mods.join("200")); // a folder of the Mods folder's own
        links::make(&p.steam.join("100"), &p.mods.join("100")).unwrap();
        let sources = [p.steam.clone(), p.local.clone()];
        let synced = sync(&sources, &p.mods, &p.aside);
        assert_eq!(synced.made, ["MyPatch"]);
        assert!(synced.set_aside.is_empty() && synced.pointed_again.is_empty());
        assert!(synced.failed.is_empty() && synced.too_many.is_none());
        assert!(links::leads_to(
            &p.mods.join("MyPatch"),
            &p.local.join("MyPatch")
        ));
        assert!(
            !links::is_link(&p.mods.join("200")),
            "its own folder is never touched"
        );
        assert!(p.mods.join("300").symlink_metadata().is_err());
        assert!(!p.aside.exists());
        // Kept in step, a second time changes nothing.
        assert!(!sync(&sources, &p.mods, &p.aside).changed());
    }

    #[test]
    fn a_link_that_leads_nowhere_is_set_aside_and_one_wanted_elsewhere_is_made_again() {
        let p = place();
        a_mod(&p.steam.join("100"));
        a_mod(&p.local.join("100"));
        a_mod(&p.steam.join("400"));
        // Linked to the local copy, where Steam's is wanted; and a mod Steam dropped.
        links::make(&p.local.join("100"), &p.mods.join("100")).unwrap();
        let gone = p.steam.join("900");
        a_mod(&gone);
        links::make(&gone, &p.mods.join("900")).unwrap();
        fs::remove_dir_all(&gone).unwrap();
        // One that leads nowhere and is wanted again: Steam downloaded it anew elsewhere.
        let old = p.local.join("400-old");
        a_mod(&old);
        links::make(&old, &p.mods.join("400")).unwrap();
        fs::remove_dir_all(&old).unwrap();
        let synced = sync(&[p.steam.clone(), p.local.clone()], &p.mods, &p.aside);
        assert_eq!(synced.set_aside, ["400", "900"]);
        assert_eq!(synced.made, ["400"]);
        assert_eq!(synced.pointed_again, ["100"]);
        assert!(synced.failed.is_empty());
        assert!(links::leads_to(&p.mods.join("100"), &p.steam.join("100")));
        assert!(links::leads_to(&p.mods.join("400"), &p.steam.join("400")));
        assert!(p.mods.join("900").symlink_metadata().is_err());
        // Set aside, never deleted: the links are kept beside the Mods folder.
        assert!(links::leads_to(&p.aside.join("900"), &gone));
        assert!(links::leads_to(&p.aside.join("100"), &p.local.join("100")));
        assert!(links::is_link(&p.aside.join("400")));
        assert!(
            p.local.join("100/About/About.xml").is_file(),
            "what a link led to stays"
        );
    }

    #[test]
    fn more_changes_than_the_most_at_once_are_none_made() {
        let p = place();
        for n in 0..=MOST {
            a_mod(&p.steam.join(format!("{}", 1000 + n)));
        }
        let synced = sync(std::slice::from_ref(&p.steam), &p.mods, &p.aside);
        assert_eq!(synced.too_many, Some(MOST + 1));
        assert!(!synced.changed());
        assert_eq!(fs::read_dir(&p.mods).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_whose_about_xml_is_no_file_is_not_linked() {
        let p = place();
        fs::create_dir_all(p.steam.join("500/About/About.xml")).unwrap();
        let synced = sync(std::slice::from_ref(&p.steam), &p.mods, &p.aside);
        assert!(synced.made.is_empty() && synced.failed.is_empty());
        assert!(p.mods.join("500").symlink_metadata().is_err());
    }
}
