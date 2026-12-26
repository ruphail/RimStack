use super::App;
use crate::changes::Changes;
use rimstack_core::base::error::Error;
use rimstack_core::base::locks::Shared;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::community;
use rimstack_core::sources::rimsort_tags;
use rimstack_core::{say, say_n};
use std::path::PathBuf;

impl App {
    fn rimsort_rules_file(&self) -> PathBuf {
        self.rimsort_dir().join("dbs").join("userRules.json")
    }

    pub(super) fn rimsort_found(&self) -> bool {
        self.rimsort_rules_file().is_file() || rimsort_tags::database(&self.rimsort_dir()).is_some()
    }

    /// RimSort's files are only read.
    pub fn import_rimsort(&self) -> Sentence {
        let mut all = Vec::new();
        if self.rimsort_rules_file().is_file() {
            all.push(self.import_rimsort_rules());
        }
        all.extend(self.import_rimsort_tags());
        Sentence::joined(" ", all)
    }

    /// Added after the tags a mod has here; `None` where RimSort has no tags.
    fn import_rimsort_tags(&self) -> Option<Sentence> {
        let database = rimsort_tags::database(&self.rimsort_dir())?;
        let tagged = match rimsort_tags::read(&database) {
            Ok(tagged) if tagged.is_empty() => return None,
            Ok(tagged) => tagged,
            Err(problem) => return Some(say!("Tags not imported: {}", problem.within())),
        };
        let matched = match &*self.library() {
            Ok((library, _)) => rimsort_tags::matched(library, &tagged),
            Err(problem) => return Some(say!("Tags not imported: {}", problem.within())),
        };
        let mods = matched.tags.len();
        self.add_tags_of(matched.tags);
        let imported = say_n!(
            mods,
            "Imported tags for {} mod from RimSort.",
            "Imported tags for {} mods from RimSort."
        );
        Some(match matched.missing {
            0 => imported,
            missing => Sentence::joined(
                " ",
                vec![
                    imported,
                    say_n!(
                        missing,
                        "{} tagged mod is not installed.",
                        "{} tagged mods are not installed."
                    ),
                ],
            ),
        })
    }

    fn import_rimsort_rules(&self) -> Sentence {
        let path = self.rimsort_rules_file();
        let read = std::fs::read_to_string(&path).map_err(|e| Error::file(&path, e));
        let pairs = match read.and_then(|text| Ok(community::parse(&text)?.pairs())) {
            Ok(pairs) => pairs,
            Err(problem) => return problem.sentence().clone(),
        };
        let mut yours = self.user_rules().writing();
        let added = yours.import(&pairs);
        self.write_user_rules(yours.clone());
        drop(yours);
        if pairs.is_empty() {
            return say!("No custom rules found in RimSort.");
        }
        self.publish(Changes::RULES | Changes::PROBLEMS);
        say_n!(
            pairs.len(),
            "Found {} rule in RimSort. Imported {}.",
            "Found {} rules in RimSort. Imported {}.",
            added
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::tests::installed;
    use rimstack_core::kept::notes::Note;

    #[test]
    fn tags_of_rimsort_s_join_those_of_the_mods_installed() {
        let (tmp, app) = installed();
        assert!(!app.rimsort_found());
        let roads = tmp.path().join("game/Mods/roads");
        let instance = app.rimsort_dir().join("instances/Default");
        std::fs::create_dir_all(&instance).unwrap();
        let made = rusqlite::Connection::open(instance.join("aux_metadata.db")).unwrap();
        made.execute_batch(&format!(
            "CREATE TABLE mod_tags (id INTEGER PRIMARY KEY, tag VARCHAR);
             CREATE TABLE auxiliary_metadata (path VARCHAR PRIMARY KEY, published_file_id VARCHAR);
             CREATE TABLE tags_table (left_id INTEGER, right_id INTEGER);
             INSERT INTO mod_tags VALUES (1, 'travel'), (2, 'KEEP');
             INSERT INTO auxiliary_metadata VALUES ('{0}', NULL), ('/gone', '1000001');
             INSERT INTO tags_table VALUES ('{0}', 1), ('{0}', 2), ('/gone', 1);",
            roads.display()
        ))
        .unwrap();
        drop(made);
        let mine = Note {
            tags: vec!["keep".into()],
            text: "mine".into(),
            ..Note::default()
        };
        app.notes().writing().set("ann.roads", mine);

        assert!(app.settings_report().rimsort);
        let before = app.session().current().to_vec();
        let said = app.import_rimsort().to_string();
        assert_eq!(
            said,
            "Imported tags for 1 mod from RimSort. 1 tagged mod is not installed."
        );
        let note = app.notes().reading().get("ann.roads").cloned().unwrap();
        assert_eq!(note.tags, ["keep", "travel"]);
        assert_eq!(note.text, "mine");
        assert_eq!(app.session().current(), before);
        app.import_rimsort();
        let again = app.notes().reading().get("ann.roads").cloned().unwrap();
        assert_eq!(again, note);
    }
}
