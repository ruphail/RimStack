use super::act::Step;
use super::{ConflictList, Mode, Narrow, Undo};
use crate::App;
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::kept::reviews::Reviews;
use rimstack_core::mods::covers::{self, Covers};
use rimstack_core::mods::hidden::{self, Hidden};
use rimstack_core::say;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Choices to take back, before anything is renamed: the files each set aside or covered, and
/// the reviews.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reset {
    /// Textures by their PNG's name.
    show: BTreeSet<PathBuf>,
    uncover: BTreeSet<PathBuf>,
    reviews: BTreeSet<String>,
    /// Each mod with textures to put back and how many, the most first.
    pub mods: Vec<(String, usize)>,
}

impl Reset {
    pub fn textures(&self) -> usize {
        self.show.len() + self.uncover.len()
    }

    pub fn reviews(&self) -> usize {
        self.reviews.len()
    }

    pub fn is_empty(&self) -> bool {
        self.textures() == 0 && self.reviews.is_empty()
    }

    fn add(&mut self, list: &ConflictList, entry: usize, recorded: &Recorded) {
        let item = &list.entries[entry].item;
        if recorded.reviews.contains_key(&item.key) {
            self.reviews.insert(item.key.clone());
        }
        for &t in &item.members {
            for version in &list.textures[t].texture.versions {
                let own = version
                    .files
                    .iter()
                    .map(|f| hidden::as_png(&hidden::original_of(f).unwrap_or_else(|| f.clone())));
                self.show
                    .extend(own.filter(|png| recorded.hidden.contains(png)));
                let target = version.packed.as_ref().and_then(covers::target_of);
                self.uncover
                    .extend(target.filter(|at| recorded.covers.contains(at)));
            }
        }
    }
}

/// What the choices made so far left on the disk and in the records.
struct Recorded {
    hidden: BTreeSet<PathBuf>,
    covers: BTreeSet<PathBuf>,
    reviews: Reviews,
}

impl App {
    fn recorded(&self) -> Recorded {
        let set_aside = Hidden::read(&self.hidden_file()).set_aside();
        Recorded {
            hidden: set_aside.iter().map(|f| hidden::as_png(f)).collect(),
            covers: Covers::read(&self.covers_file()).targets(),
            reviews: Reviews::read(&self.reviews_file()),
        }
    }

    /// Every choice made on the textures `narrow` names, in both comparisons; on `Everything`,
    /// those of mods not active too.
    pub fn reset_of(&self, narrow: Narrow) -> Reset {
        let recorded = self.recorded();
        let mut reset = Reset::default();
        if narrow == Narrow::Everything {
            reset.reviews = recorded.reviews.keys().map(str::to_string).collect();
            (reset.show, reset.uncover) = (recorded.hidden, recorded.covers);
            return self.by_mod(reset);
        }
        let lists = [Mode::Vanilla, Mode::Mods].map(|mode| self.texture_conflicts(mode));
        for list in lists.iter().flatten() {
            for entry in (0..list.entries.len()).filter(|&e| list.is_in(e, narrow)) {
                reset.add(list, entry, &recorded);
            }
        }
        self.by_mod(reset)
    }

    pub fn reset_of_entry(&self, list: &ConflictList, entry: usize) -> Reset {
        let mut reset = Reset::default();
        reset.add(list, entry, &self.recorded());
        self.by_mod(reset)
    }

    fn by_mod(&self, mut reset: Reset) -> Reset {
        let loaded = self.library();
        let Ok((library, _)) = &*loaded else {
            return reset;
        };
        let roots: BTreeMap<&Path, &str> = library
            .installed
            .iter()
            .map(|m| (m.path.as_path(), m.display_name()))
            .collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for file in reset.show.iter().chain(&reset.uncover) {
            if let Some(name) = file.ancestors().find_map(|at| roots.get(at)) {
                *counts.entry(name).or_default() += 1;
            }
        }
        reset.mods = counts
            .into_iter()
            .map(|(name, n)| (name.to_string(), n))
            .collect();
        reset.mods.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        reset
    }

    /// `said` is how the history tells it.
    pub fn reset_textures(&self, reset: &Reset, said: Sentence) -> Result<Undo, Error> {
        let mut undo = self.change_files(|hidden, covers, undo| {
            for target in &reset.uncover {
                if let Some(plan) = covers.uncover(target)? {
                    undo.covers.push(Step::Cover(plan));
                }
            }
            for png in &reset.show {
                if hidden.restore(png)? > 0 {
                    undo.hide.push(png.clone());
                }
            }
            Ok(())
        })?;
        let file = self.reviews_file();
        let mut reviews = Reviews::read(&file);
        for key in &reset.reviews {
            if let Some(was) = reviews.forget(key) {
                undo.reviews.push((key.clone(), Some(was)));
            }
        }
        let written = reviews.write(&file);
        self.note(said, self.revert_of(&undo));
        self.textures_changed();
        written.map(|()| undo)
    }
}

impl ConflictList {
    /// What is reset, as its heading and the history say it.
    pub fn reset_said(&self, narrow: Narrow) -> Sentence {
        let name = |id| {
            let owner = self.owners.iter().find(|o| o.id == Some(id));
            owner.map(|o| o.name.clone()).unwrap_or_default()
        };
        match narrow {
            Narrow::Everything => say!("Reset all texture choices"),
            Narrow::Mod(id) => say!("Reset texture choices for {}", name(id)),
            Narrow::Pair(a, b) => {
                say!("Reset texture choices for {} with {}", name(a), name(b))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ROCK, a_rock_under_an_archive, file, gathered, mods_sharing};
    use super::*;
    use crate::workspace::tests::installed;
    use std::fs;

    const TREE: &str = "Textures/Things/tree.png";

    /// `rock` in a, b and c, `tree` in a and b; a's is used for both.
    fn two_choices(tmp: &tempfile::TempDir, app: &App) {
        mods_sharing(
            tmp,
            app,
            &[
                ("a", &[(ROCK, b"rock a"), (TREE, b"tree a")]),
                ("b", &[(ROCK, b"rock b"), (TREE, b"tree b")]),
                ("c", &[(ROCK, b"rock c")]),
            ],
        );
        let list = gathered(app);
        for entry in 0..list.entries.len() {
            app.use_version(&list, entry, "ann.a").unwrap();
        }
    }

    fn id_of(app: &App, name: &str) -> rimstack_core::mods::library::ModId {
        let list = gathered(app);
        let owner = list.owners.iter().find(|o| o.name == name).unwrap();
        owner.id.unwrap()
    }

    fn there(tmp: &tempfile::TempDir) -> [bool; 3] {
        [("b", ROCK), ("b", TREE), ("c", ROCK)].map(|(at, name)| file(tmp, at, name).is_file())
    }

    #[test]
    fn everything_reset_puts_every_file_back_forgets_the_reviews_and_is_undone_at_once() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        assert_eq!(there(&tmp), [false; 3]);
        assert!(gathered(&app).chosen);
        let reset = app.reset_of(Narrow::Everything);
        assert_eq!((reset.textures(), reset.reviews()), (3, 2));
        assert_eq!(reset.mods, [("Mod b".to_string(), 2), ("Mod c".into(), 1)]);
        assert_eq!(there(&tmp), [false; 3]);
        let undo = app.reset_textures(&reset, say!("Reset")).unwrap();
        assert_eq!(there(&tmp), [true; 3]);
        let list = gathered(&app);
        assert_eq!((list.chosen, list.overrides, list.reviewed), (false, 0, 0));
        assert!(app.reset_of(Narrow::Everything).is_empty());
        app.undo_textures(&undo).unwrap();
        assert_eq!(there(&tmp), [false; 3]);
        assert_eq!(gathered(&app).reviewed, 2);
    }

    #[test]
    fn a_mod_or_a_pair_is_reset_alone() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        let (b, c) = (id_of(&app, "Mod b"), id_of(&app, "Mod c"));
        let of_c = app.reset_of(Narrow::Mod(c));
        assert_eq!((of_c.textures(), of_c.reviews()), (2, 1));
        assert_eq!(app.reset_of(Narrow::Pair(b, c)), of_c);
        app.reset_textures(&of_c, say!("Reset")).unwrap();
        assert_eq!(there(&tmp), [true, false, true]);
        let list = gathered(&app);
        assert_eq!((list.overrides, list.reviewed), (1, 1));
        assert!(app.reset_of(Narrow::Mod(c)).is_empty());
    }

    #[test]
    fn one_texture_is_reset_and_the_history_undoes_it() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        let list = gathered(&app);
        let tree = list
            .entries
            .iter()
            .position(|e| e.item.key == "things/tree");
        let reset = app.reset_of_entry(&list, tree.unwrap());
        app.reset_textures(&reset, say!("Reset")).unwrap();
        assert_eq!(there(&tmp), [false, true, false]);
        app.settle_writes();
        app.undo_kept_textures(&app.history()[0].undo).unwrap();
        assert_eq!(there(&tmp), [false; 3]);
    }

    #[test]
    fn everything_reset_reaches_mods_no_longer_active() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        app.session()
            .record(vec!["ludeon.rimworld".into(), "ann.a".into()]);
        let list = gathered(&app);
        assert!(list.entries.is_empty() && list.chosen);
        let reset = app.reset_of(Narrow::Everything);
        assert_eq!(reset.textures(), 3);
        app.reset_textures(&reset, say!("Reset")).unwrap();
        assert_eq!(there(&tmp), [true; 3]);
    }

    #[test]
    fn a_file_steam_put_back_keeps_its_new_contents_and_can_be_set_aside_again() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        let rock = file(&tmp, "c", ROCK);
        fs::write(&rock, b"rock c, updated").unwrap();
        app.reset_textures(&app.reset_of(Narrow::Everything), say!("Reset"))
            .unwrap();
        assert_eq!(fs::read(&rock).unwrap(), b"rock c, updated");
        let list = gathered(&app);
        assert!(list.brought_back.is_empty());
        let entry = list
            .entries
            .iter()
            .position(|e| e.item.key == "things/rock");
        app.use_version(&list, entry.unwrap(), "ann.a").unwrap();
        assert!(!rock.exists());
    }

    #[test]
    fn a_mod_is_preferred_over_every_other() {
        let (tmp, app) = installed();
        two_choices(&tmp, &app);
        let list = gathered(&app);
        assert!(app.preference(&list, "ann.a", None).is_empty());
        let planned = app.preference(&list, "ann.b", None);
        assert_eq!(planned.len(), 2);
        app.prefer(&list, &planned).unwrap();
        assert_eq!(there(&tmp), [true, true, false]);
    }

    #[test]
    fn a_copy_put_over_an_archive_is_taken_away_and_undo_puts_it_back() {
        let (tmp, app) = installed();
        a_rock_under_an_archive(&tmp, &app);
        app.use_version(&gathered(&app), 0, "ann.a").unwrap();
        let in_b = || fs::read(file(&tmp, "b", ROCK)).unwrap();
        assert_eq!(in_b(), b"rock a");
        let reset = app.reset_of(Narrow::Mod(id_of(&app, "Mod b")));
        assert_eq!(reset, app.reset_of(Narrow::Everything));
        assert_eq!(reset.mods, [("Mod b".to_string(), 1)]);
        let undo = app.reset_textures(&reset, say!("Reset")).unwrap();
        assert_eq!(in_b(), b"rock b");
        assert!(!gathered(&app).chosen);
        app.undo_textures(&undo).unwrap();
        assert_eq!(in_b(), b"rock a");
    }
}
