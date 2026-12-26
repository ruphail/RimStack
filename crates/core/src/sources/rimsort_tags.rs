//! RimSort keeps an instance's tags in `aux_metadata.db` (SQLite), in the instance's folder. A row
//! of `tags_table` gives a tag (`right_id`, in `mod_tags`) to a mod's folder (`left_id`, a path
//! of `auxiliary_metadata`, which has the mod's Workshop id beside it). `settings.json` names the
//! instance in use, `current_instance`, and its folder, `current_instance_path`.

use crate::base::error::{Error, Result};
use crate::kept::notes;
use crate::mods::library::Library;
use crate::rimworld::paths::Source;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub folder: String,
    /// Empty for a mod not from the Workshop.
    pub workshop_id: String,
    /// As they were given, the first one first.
    pub tags: Vec<String>,
}

/// Of the instance in use, where it has one.
pub fn database(rimsort: &Path) -> Option<PathBuf> {
    let settings = std::fs::read_to_string(rimsort.join("settings.json")).unwrap_or_default();
    let settings: Value = serde_json::from_str(&settings).unwrap_or_default();
    let text = |key: &str| {
        let text = settings.get(key).and_then(Value::as_str);
        text.filter(|text| !text.is_empty())
    };
    let named = text("current_instance").unwrap_or("Default");
    text("current_instance_path")
        .map(PathBuf::from)
        .into_iter()
        .chain([rimsort.join("instances").join(named)])
        .map(|folder| folder.join("aux_metadata.db"))
        .find(|file| file.is_file())
}

pub fn read(database: &Path) -> Result<Vec<Tagged>> {
    crate::base::waits::slow("RimSort's tags");
    rows(database).map_err(|e| Error::format(format!("{}: {e}", database.display())))
}

fn rows(database: &Path) -> rusqlite::Result<Vec<Tagged>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let opened = Connection::open_with_flags(database, flags)?;
    let mut asked = opened.prepare(
        "SELECT given.left_id, COALESCE(about.published_file_id, ''), named.tag
         FROM tags_table given
         JOIN mod_tags named ON named.id = given.right_id
         LEFT JOIN auxiliary_metadata about ON about.path = given.left_id
         ORDER BY given.left_id, given.rowid",
    )?;
    let mut found: Vec<Tagged> = Vec::new();
    let mut rows = asked.query([])?;
    while let Some(row) = rows.next()? {
        let (folder, workshop_id, tag): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        match found.last_mut().filter(|last| last.folder == folder) {
            Some(last) => last.tags.push(tag),
            None => found.push(Tagged {
                folder,
                workshop_id,
                tags: vec![tag],
            }),
        }
    }
    Ok(found)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matched {
    /// By package id.
    pub tags: BTreeMap<String, Vec<String>>,
    /// How many of the tagged mods are not installed.
    pub missing: usize,
}

/// A mod is known by its folder, or by its Workshop id where the folder is somewhere else now.
pub fn matched(library: &Library, tagged: &[Tagged]) -> Matched {
    // Windows writes a folder in either case and with either slash.
    let alike = |folder: &str| {
        let folder = folder.replace('\\', "/").to_lowercase();
        folder.trim_end_matches('/').to_string()
    };
    let (mut by_folder, mut by_id) = (HashMap::new(), HashMap::new());
    for (_, m) in library.ids() {
        if let Some(key) = m.key() {
            by_folder.insert(alike(&m.path.to_string_lossy()), key.clone());
            if m.source == Source::Workshop {
                by_id.insert(m.folder.as_str(), key);
            }
        }
    }
    let mut found = Matched::default();
    for one in tagged {
        let key = by_folder.get(&alike(&one.folder));
        match key.or_else(|| by_id.get(one.workshop_id.as_str())) {
            Some(key) => {
                let tags = found.tags.entry(key.clone()).or_default();
                tags.extend(one.tags.iter().flat_map(|tag| notes::tags_in(tag)));
            }
            None => found.missing += 1,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tagged_folder_gives_its_tags_in_the_order_they_were_given() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("aux_metadata.db");
        write_made_up(
            &file,
            &[
                ("C:\\mods\\1000001", Some("1000001"), &["zebra", "ant"]),
                ("C:\\mods\\mine", None, &["ant"]),
                ("C:\\mods\\plain", None, &[]),
            ],
        );
        let tagged = |folder: &str, id: &str, tags: &[&str]| Tagged {
            folder: folder.into(),
            workshop_id: id.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        };
        assert_eq!(
            read(&file).unwrap(),
            [
                tagged("C:\\mods\\1000001", "1000001", &["zebra", "ant"]),
                tagged("C:\\mods\\mine", "", &["ant"]),
            ]
        );
    }

    #[test]
    fn a_mod_is_matched_by_its_folder_or_by_its_workshop_id() {
        use crate::mods::library::{build, scan};
        use crate::rimworld::paths::ModRoot;
        let tmp = tempfile::tempdir().unwrap();
        let (local, workshop) = (tmp.path().join("Mods"), tmp.path().join("294100"));
        for (folder, id) in [
            (local.join("Mine"), "ann.mine"),
            (workshop.join("1000001"), "ann.roads"),
        ] {
            std::fs::create_dir_all(folder.join("About")).unwrap();
            let about = format!("<ModMetaData><packageId>{id}</packageId></ModMetaData>");
            std::fs::write(folder.join("About/About.xml"), about).unwrap();
        }
        let root = |path: &Path, source| ModRoot {
            path: path.to_path_buf(),
            source,
        };
        let roots = [
            root(&local, Source::Local),
            root(&workshop, Source::Workshop),
        ];
        let library = build(scan(&roots), &[], "1.6");
        let tagged = |folder: String, id: &str, tag: &str| Tagged {
            folder,
            workshop_id: id.into(),
            tags: vec![tag.into()],
        };
        let mine = local.join("mine").to_string_lossy().replace('/', "\\");
        let found = matched(
            &library,
            &[
                tagged(mine, "", "a, b"),
                tagged("D:\\Steam\\294100\\1000001".into(), "1000001", "c"),
                tagged("D:\\Steam\\294100\\1000002".into(), "1000002", "c"),
                tagged("D:\\Mods\\other".into(), "", "c"),
            ],
        );
        assert_eq!(found.missing, 2);
        assert_eq!(found.tags["ann.mine"], ["a", "b"]);
        assert_eq!(found.tags["ann.roads"], ["c"]);
    }

    #[test]
    fn a_file_that_is_no_database_of_rimsort_s_is_an_error_and_is_left_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("aux_metadata.db");
        for text in ["", "not a database, but long enough to look at"] {
            std::fs::write(&file, text).unwrap();
            assert!(read(&file).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        assert!(read(&tmp.path().join("missing.db")).is_err());
    }

    #[test]
    fn the_database_is_the_one_of_the_instance_in_use() {
        let tmp = tempfile::tempdir().unwrap();
        let made = |folder: PathBuf| {
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join("aux_metadata.db");
            std::fs::write(&file, "").unwrap();
            file
        };
        assert_eq!(database(tmp.path()), None);
        let first = made(tmp.path().join("instances/Default"));
        assert_eq!(database(tmp.path()), Some(first));
        let other = made(tmp.path().join("instances/Other"));
        let elsewhere = tmp.path().join("elsewhere");
        let settings =
            serde_json::json!({"current_instance": "Other", "current_instance_path": elsewhere});
        std::fs::write(tmp.path().join("settings.json"), settings.to_string()).unwrap();
        assert_eq!(database(tmp.path()), Some(other));
        let moved = made(elsewhere);
        assert_eq!(database(tmp.path()), Some(moved));
    }

    /// A made-up database as RimSort writes one: each mod's folder, Workshop id and tags.
    fn write_made_up(database: &Path, mods: &[(&str, Option<&str>, &[&str])]) {
        let made = Connection::open(database).unwrap();
        made.execute_batch(
            "CREATE TABLE mod_tags (id INTEGER NOT NULL, tag VARCHAR NOT NULL, PRIMARY KEY (id), UNIQUE (tag));
             CREATE TABLE auxiliary_metadata (path VARCHAR NOT NULL, published_file_id VARCHAR, PRIMARY KEY (path));
             CREATE TABLE tags_table (left_id INTEGER, right_id INTEGER);",
        )
        .unwrap();
        for (folder, id, tags) in mods {
            let about = "INSERT INTO auxiliary_metadata VALUES (?1, ?2)";
            made.execute(about, (folder, id)).unwrap();
            for tag in *tags {
                let name = "INSERT OR IGNORE INTO mod_tags (tag) VALUES (?1)";
                made.execute(name, [tag]).unwrap();
                let give = "INSERT INTO tags_table SELECT ?1, id FROM mod_tags WHERE tag = ?2";
                made.execute(give, (folder, tag)).unwrap();
            }
        }
    }
}
