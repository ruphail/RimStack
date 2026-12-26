use super::App;
use rimstack_core::mods::bisect::{self, Bisect};
use rimstack_core::rimworld::saves;
use rimstack_core::say;
use std::path::PathBuf;

const SAVES_BEFORE_SEARCH: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hunt {
    pub active: bool,
    pub asking: bool,
    pub found: String,
    pub found_id: String,
    pub stuck: Vec<String>,
    pub rounds: u32,
    pub suspects: usize,
    pub list: Vec<String>,
    pub everything: usize,
    pub kept: Vec<String>,
    pub tests_kept_alone: bool,
    pub kept_break_alone: bool,
}

impl App {
    fn search_file(&self) -> PathBuf {
        self.data_dir().join("bisect.json")
    }

    fn shown(&self, search: Option<&Bisect>) -> Hunt {
        let Some(search) = search else {
            return Hunt::default();
        };
        let loaded = self.library();
        let library = loaded.as_ref().as_ref().ok().map(|(library, _)| library);
        let name = |id: &str| {
            let key = rimstack_core::rimworld::id::split_steam(id).0;
            library
                .and_then(|l| l.name_of(&key))
                .unwrap_or_else(|| id.to_string())
        };
        let stuck: Vec<String> = match search.is_stuck() {
            true => search
                .suspects
                .iter()
                .map(|at| name(&search.original[*at]))
                .collect(),
            false => Vec::new(),
        };
        let found = search.found();
        Hunt {
            active: true,
            asking: found.is_none() && stuck.is_empty() && !search.kept_break_alone(),
            found: found.map(name).unwrap_or_default(),
            found_id: found.unwrap_or_default().to_string(),
            stuck,
            rounds: search.rounds_left(),
            suspects: search.suspects.len(),
            list: search.list(),
            everything: search.original.len(),
            kept: search
                .kept
                .iter()
                .map(|at| name(&search.original[*at]))
                .collect(),
            tests_kept_alone: search.tests_kept_alone(),
            kept_break_alone: search.kept_break_alone(),
        }
    }

    fn keep_search(&self, search: &Bisect) {
        if let Err(problem) = search.write(&self.search_file()) {
            rimstack_core::problem!("{problem}");
        }
    }

    pub fn hunt(&self) -> Hunt {
        self.shown(Bisect::read(&self.search_file()).as_ref())
    }

    /// The mods `kept` stay active in every round.
    pub fn start_hunt(&self, records: bool, kept: &[String]) -> Hunt {
        let list = self.session().current().to_vec();
        if records {
            let before = self.snapshot("@hunt", &list);
            self.note_change(say!("Started testing for a broken mod"), before.as_deref());
        }
        let newest = self.saves_dir().and_then(|dir| saves::newest(&dir));
        if let Some(save) = newest {
            let kept = self.data_dir().join("save-before-search");
            let copied = saves::back_up(&save.path, &kept, super::now_secs(), SAVES_BEFORE_SEARCH);
            if let Err(problem) = copied {
                rimstack_core::problem!("{problem}");
            }
        }
        self.hunt_in(&list, kept)
    }

    fn hunt_in(&self, list: &[String], kept: &[String]) -> Hunt {
        let loaded = self.library();
        let Ok((library, _)) = &*loaded else {
            return Hunt::default();
        };
        let search = bisect::start(library, &library.arrange(list).active, kept);
        self.keep_search(&search);
        self.shown(Some(&search))
    }

    /// Searches the list the last search began with again, the mod it found kept active.
    pub fn hunt_with_found(&self) -> Hunt {
        let search = Bisect::read(&self.search_file());
        let Some((search, found)) = search
            .as_ref()
            .and_then(|search| Some((search, search.found()?)))
        else {
            return self.shown(search.as_ref());
        };
        self.hunt_in(&search.original, &[found.to_string()])
    }

    pub fn answer_hunt(&self, broken: bool) -> Hunt {
        let Some(mut search) = Bisect::read(&self.search_file()) else {
            return Hunt::default();
        };
        search.answer(broken);
        self.keep_search(&search);
        self.shown(Some(&search))
    }

    /// Less the mod found if `without_found`.
    pub fn end_hunt(&self, without_found: bool) -> Vec<String> {
        let search = Bisect::read(&self.search_file());
        let _ = std::fs::remove_file(self.search_file());
        let Some(search) = search else {
            return Vec::new();
        };
        let found = search.found().filter(|_| without_found).map(String::from);
        search
            .original
            .into_iter()
            .filter(|id| Some(id) != found.as_ref())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::workspace::tests::installed;
    use rimstack_core::kept::journal;

    #[test]
    fn a_search_that_found_a_mod_goes_on_to_the_one_it_conflicts_with() {
        let (tmp, app) = installed();
        for at in 0..6 {
            let about = tmp.path().join(format!("game/Mods/m{at}/About"));
            std::fs::create_dir_all(&about).unwrap();
            let xml = format!(
                "<ModMetaData><packageId>a.m{at}</packageId><name>M{at}</name></ModMetaData>"
            );
            std::fs::write(about.join("About.xml"), xml).unwrap();
        }
        app.rescan();
        let mut list = vec!["ludeon.rimworld".to_string()];
        list.extend((0..6).map(|at| format!("a.m{at}")));
        app.session().record(list.clone());
        let on = |hunt: &super::Hunt, id: &str| hunt.list.iter().any(|one| one == id);
        let to_the_end = |mut now: super::Hunt| {
            for _ in 0..20 {
                if !now.asking {
                    break;
                }
                now = app.answer_hunt(on(&now, "a.m1") && on(&now, "a.m4"));
            }
            now
        };

        let first = to_the_end(app.start_hunt(false, &[]));
        assert!(["M1", "M4"].contains(&first.found.as_str()));
        let again = app.hunt_with_found();
        assert_eq!(again.kept, std::slice::from_ref(&first.found));
        assert!(again.asking && again.tests_kept_alone);
        assert_eq!(again.list, ["ludeon.rimworld", first.found_id.as_str()]);
        let second = to_the_end(again);
        assert!(["M1", "M4"].contains(&second.found.as_str()));
        assert_ne!(second.found, first.found);
        assert_eq!(app.end_hunt(false), list);

        app.start_hunt(false, &["a.m1".to_string()]);
        let alone = app.answer_hunt(true);
        assert!(alone.kept_break_alone && !alone.asking && alone.found.is_empty());
        assert_eq!(app.end_hunt(true), list);
    }

    #[test]
    fn a_search_narrows_to_one_mod_keeps_its_state_and_gives_the_list_back() {
        let (tmp, app) = installed();
        for at in 0..6 {
            let about = tmp.path().join(format!("game/Mods/m{at}/About"));
            std::fs::create_dir_all(&about).unwrap();
            std::fs::write(
                about.join("About.xml"),
                format!(
                    "<ModMetaData><packageId>a.m{at}</packageId><name>M{at}</name></ModMetaData>"
                ),
            )
            .unwrap();
        }
        app.rescan();
        let mut list = vec!["ludeon.rimworld".to_string()];
        list.extend((0..6).map(|at| format!("a.m{at}")));
        app.session().record(list.clone());

        let first = app.start_hunt(true, &[]);
        assert!(first.active && first.asking);
        assert!(first.list.len() < first.everything);
        assert_eq!(first.everything, 7);
        app.settle_writes();
        assert_eq!(journal::read(&app.journal_file()).len(), 1);
        let mut now = first;
        let mut rounds = 0;
        while now.asking && rounds < 20 {
            now = app.answer_hunt(rounds % 2 == 0);
            rounds += 1;
        }
        assert!(!now.found.is_empty() || !now.stuck.is_empty());
        assert_eq!(app.hunt(), now);
        let back = app.end_hunt(true);
        assert_eq!(
            back.len(),
            list.len() - usize::from(!now.found_id.is_empty())
        );
        assert!(!app.hunt().active);
        assert!(app.end_hunt(false).is_empty());
    }
}
