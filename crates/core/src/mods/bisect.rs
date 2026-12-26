//! Assumes one mod is at fault. Of two that only break together it finds one; a search that keeps
//! that one active finds the other.

use crate::base::error::Error;
use crate::mods::library::Library;
use crate::mods::list::Mod;
use crate::rimworld::paths::Source;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Whether the kept mods break with every suspect off, which the first round asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Alone {
    #[default]
    Works,
    Asked,
    Breaks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bisect {
    pub original: Vec<String>,
    pub suspects: Vec<usize>,
    requires: Vec<Vec<usize>>,
    /// Absent, as `alone`, from a search written before mods could be kept active.
    #[serde(default)]
    pub kept: Vec<usize>,
    #[serde(default)]
    alone: Alone,
}

impl Bisect {
    pub fn new(original: Vec<String>, fixed: &[bool], requires: Vec<Vec<usize>>) -> Self {
        let suspect = |at: &usize| !fixed.get(*at).copied().unwrap_or(false);
        Self {
            suspects: (0..original.len()).filter(suspect).collect(),
            original,
            requires,
            kept: Vec::new(),
            alone: Alone::Works,
        }
    }

    /// `kept` stay active in every round, with all they require.
    pub fn keeping(mut self, kept: Vec<usize>) -> Self {
        let mut on = vec![false; self.original.len()];
        let mut next = kept.clone();
        while let Some(at) = next.pop() {
            if !std::mem::replace(&mut on[at], true) {
                next.extend(&self.requires[at]);
            }
        }
        self.suspects.retain(|at| !on[*at]);
        if !kept.is_empty() {
            self.alone = Alone::Asked;
        }
        self.kept = kept;
        self
    }

    fn with_dependents(&self, mut off: Vec<bool>) -> Vec<bool> {
        loop {
            let needs_one = |at: usize| self.requires[at].iter().any(|r| off[*r]);
            let more: Vec<usize> = (0..off.len())
                .filter(|at| !off[*at] && needs_one(*at))
                .collect();
            if more.is_empty() {
                return off;
            }
            more.into_iter().for_each(|at| off[at] = true);
        }
    }

    /// All `false` when the suspects need each other and cannot be told apart.
    pub fn off(&self) -> Vec<bool> {
        let none = vec![false; self.original.len()];
        if self.tests_kept_alone() {
            let mut off = none;
            self.suspects.iter().for_each(|at| off[*at] = true);
            return self.with_dependents(off);
        }
        let suspected = |off: &[bool]| self.suspects.iter().filter(|at| off[**at]).count();
        let half = self.suspects.len() / 2;
        let mut off = none.clone();
        let mut smallest: Option<Vec<bool>> = None;
        for at in self.suspects.iter().rev() {
            let mut with = off.clone();
            with[*at] = true;
            let with = self.with_dependents(with);
            let count = suspected(&with);
            if count <= half {
                off = with;
            } else if count < self.suspects.len()
                && smallest.as_ref().is_none_or(|s| count < suspected(s))
            {
                smallest = Some(with);
            }
            if suspected(&off) == half {
                break;
            }
        }
        match suspected(&off) {
            0 => smallest.unwrap_or(none),
            _ => off,
        }
    }

    pub fn is_stuck(&self) -> bool {
        !self.kept_break_alone() && self.suspects.len() > 1 && self.off().iter().all(|off| !off)
    }

    pub fn tests_kept_alone(&self) -> bool {
        self.alone == Alone::Asked
    }

    /// The search is over: no suspect is needed for the kept mods to break.
    pub fn kept_break_alone(&self) -> bool {
        self.alone == Alone::Breaks
    }

    pub fn list(&self) -> Vec<String> {
        let off = self.off();
        let kept = self.original.iter().zip(off).filter(|(_, off)| !off);
        kept.map(|(id, _)| id.clone()).collect()
    }

    /// The mod at fault was on if it broke, and off if it did not.
    pub fn answer(&mut self, broken: bool) {
        if self.tests_kept_alone() {
            self.alone = if broken { Alone::Breaks } else { Alone::Works };
            return;
        }
        let off = self.off();
        self.suspects.retain(|at| off[*at] != broken);
    }

    pub fn found(&self) -> Option<&str> {
        match self.suspects.as_slice() {
            [one] if self.alone == Alone::Works => Some(self.original[*one].as_str()),
            _ => None,
        }
    }

    pub fn rounds_left(&self) -> u32 {
        let halvings = self.suspects.len().max(1).next_power_of_two();
        halvings.trailing_zeros() + u32::from(self.tests_kept_alone())
    }

    /// A file that cannot be read is no search under way.
    pub fn read(file: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
    }

    pub fn write(&self, file: &Path) -> Result<(), Error> {
        let text = serde_json::to_string(self).map_err(|e| Error::format(e.to_string()))?;
        crate::base::atomic_file::write(file, text)
    }
}

/// `kept` are ids of the list, as it writes them or without their `_steam`.
pub fn start(library: &Library, mods: &[Mod], kept: &[String]) -> Bisect {
    let abouts = library.abouts(mods);
    let position = crate::mods::rules::positions(&abouts);
    let installed = |m: &Mod| library.get(m.installed?);
    let fixed: Vec<bool> = mods
        .iter()
        .map(|m| installed(m).is_some_and(|i| i.source == Source::Official))
        .collect();
    let requires = abouts
        .iter()
        .map(|about| {
            let needed = about.map(|a| a.dependencies.for_version(&library.game_version));
            let keys = needed.unwrap_or_default().iter();
            keys.filter_map(|id| {
                position
                    .get(&crate::rimworld::id::split_steam(id).0)
                    .copied()
            })
            .collect()
        })
        .collect();
    let key = |id: &str| crate::rimworld::id::split_steam(id).0;
    let kept: Vec<String> = kept.iter().map(|id| key(id)).collect();
    let kept = (0..mods.len()).filter(|at| kept.contains(&key(&mods[*at].id)));
    let kept = kept.collect();
    Bisect::new(
        mods.iter().map(|m| m.id.clone()).collect(),
        &fixed,
        requires,
    )
    .keeping(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_knows_what_each_listed_mod_requires() {
        use crate::mods::library::{build, scan};
        use crate::rimworld::paths::ModRoot;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Mods");
        let abouts = [
            (
                "lib",
                "<ModMetaData><packageId>a.lib</packageId><name>Lib</name></ModMetaData>",
            ),
            (
                "user",
                "<ModMetaData><packageId>a.user</packageId><name>User</name><modDependencies><li><packageId>A.Lib</packageId></li><li><packageId>not.listed</packageId></li></modDependencies></ModMetaData>",
            ),
        ];
        for (folder, about) in abouts {
            std::fs::create_dir_all(root.join(folder).join("About")).unwrap();
            std::fs::write(root.join(folder).join("About/About.xml"), about).unwrap();
        }
        let roots = [ModRoot {
            path: root,
            source: Source::Local,
        }];
        let active = ["a.user".to_string(), "a.lib".to_string()];
        let library = build(scan(&roots), &active, "1.6");
        let search = start(&library, &library.active, &[]);
        assert_eq!(search.original, active);
        assert_eq!(search.suspects, [0, 1]);
        assert_eq!(search.requires, [vec![1], vec![]]);
        assert_eq!(search.list(), ["a.lib"]);
        let keeping = start(&library, &library.active, &["A.Lib_steam".to_string()]);
        assert_eq!(keeping.kept, [1]);
        assert_eq!(keeping.suspects, [0]);
    }

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("mod.{i}")).collect()
    }

    fn hunt(mut search: Bisect, culprit: &str) -> (String, u32) {
        let mut rounds = 0;
        while search.found().is_none() {
            let broken = search.list().iter().any(|id| id == culprit);
            search.answer(broken);
            rounds += 1;
            assert!(rounds < 64, "the search does not end");
        }
        (search.found().unwrap().to_string(), rounds)
    }

    #[test]
    fn every_mod_is_found_in_as_many_rounds_as_promised() {
        for n in [1, 2, 3, 8, 13, 100] {
            for culprit in 0..n {
                let search = Bisect::new(ids(n), &[], vec![Vec::new(); n]);
                let promised = search.rounds_left();
                let (found, rounds) = hunt(search, &format!("mod.{culprit}"));
                assert_eq!(found, format!("mod.{culprit}"));
                assert!(
                    rounds <= promised,
                    "{n} mods: {rounds} rounds, {promised} promised"
                );
            }
        }
    }

    #[test]
    fn the_game_and_its_expansions_are_never_suspected_or_switched_off() {
        let fixed = [true, true, false, false, false];
        let search = Bisect::new(ids(5), &fixed, vec![Vec::new(); 5]);
        assert_eq!(search.suspects, [2, 3, 4]);
        assert_eq!(search.list(), ["mod.0", "mod.1", "mod.2", "mod.3"]);
        let (found, _) = hunt(search, "mod.4");
        assert_eq!(found, "mod.4");
    }

    #[test]
    fn a_mod_goes_off_with_the_mod_it_needs() {
        let requires = vec![vec![1], vec![3], vec![], vec![]];
        let search = Bisect::new(ids(4), &[], requires.clone());
        assert_eq!(search.off(), [true, false, true, false]);
        assert_eq!(search.list(), ["mod.1", "mod.3"]);
        for culprit in 0..4 {
            let (found, _) = hunt(
                Bisect::new(ids(4), &[], requires.clone()),
                &format!("mod.{culprit}"),
            );
            assert_eq!(found, format!("mod.{culprit}"));
        }
    }

    #[test]
    fn a_mod_everything_needs_is_still_told_from_the_rest() {
        let requires = vec![vec![], vec![0], vec![0], vec![0]];
        for culprit in 0..4 {
            let (found, _) = hunt(
                Bisect::new(ids(4), &[], requires.clone()),
                &format!("mod.{culprit}"),
            );
            assert_eq!(found, format!("mod.{culprit}"));
        }
    }

    #[test]
    fn mods_that_need_each_other_cannot_be_told_apart() {
        let search = Bisect::new(ids(2), &[], vec![vec![1], vec![0]]);
        assert!(search.is_stuck());
        assert_eq!(search.found(), None);
        assert_eq!(search.list(), ids(2));
        assert!(!Bisect::new(ids(2), &[], vec![vec![], vec![]]).is_stuck());
    }

    fn conflict_with(mut search: Bisect, kept: &str, other: &str) -> (Option<String>, u32) {
        let mut rounds = 0;
        while search.found().is_none() && !search.kept_break_alone() {
            let list = search.list();
            assert!(list.iter().any(|id| id == kept), "{kept} went off");
            search.answer(list.iter().any(|id| id == other));
            rounds += 1;
            assert!(rounds < 64, "the search does not end");
        }
        (search.found().map(String::from), rounds)
    }

    #[test]
    fn a_mod_kept_active_leads_to_the_one_it_conflicts_with() {
        for n in [2, 3, 8, 13, 100] {
            for kept in [0, n / 2, n - 1] {
                for other in (0..n).filter(|at| *at != kept) {
                    let search = Bisect::new(ids(n), &[], vec![vec![]; n]).keeping(vec![kept]);
                    let promised = search.rounds_left();
                    let other = format!("mod.{other}");
                    let (found, rounds) = conflict_with(search, &format!("mod.{kept}"), &other);
                    assert_eq!(found, Some(other));
                    assert!(rounds <= promised, "{n}: {rounds} of {promised}");
                }
            }
        }
    }

    #[test]
    fn what_a_kept_mod_requires_stays_active_with_it() {
        let requires = vec![vec![], vec![0], vec![1], vec![0], vec![]];
        let search = Bisect::new(ids(5), &[], requires).keeping(vec![2]);
        assert_eq!(search.suspects, [3, 4]);
        assert_eq!(search.list(), ["mod.0", "mod.1", "mod.2"]);
        let (found, _) = conflict_with(search, "mod.2", "mod.3");
        assert_eq!(found.as_deref(), Some("mod.3"));
    }

    #[test]
    fn a_kept_mod_broken_by_itself_blames_no_other() {
        for n in [2, 6] {
            let mut search = Bisect::new(ids(n), &[], vec![vec![]; n]).keeping(vec![0]);
            assert!(search.tests_kept_alone());
            assert_eq!(search.found(), None);
            assert_eq!(search.list(), ["mod.0"]);
            search.answer(true);
            assert!(search.kept_break_alone() && !search.is_stuck());
            assert_eq!(search.found(), None);
        }
    }

    #[test]
    fn a_search_written_before_mods_could_be_kept_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bisect.json");
        let old = r#"{"original":["a","b"],"suspects":[0,1],"requires":[[],[]]}"#;
        std::fs::write(&file, old).unwrap();
        let search = Bisect::read(&file).unwrap();
        assert_eq!(
            search,
            Bisect::new(vec!["a".into(), "b".into()], &[], vec![vec![]; 2])
        );
    }

    #[test]
    fn a_search_survives_being_written_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kept/bisect.json");
        assert_eq!(Bisect::read(&file), None);
        let mut search = Bisect::new(ids(6), &[true], vec![vec![]; 6]);
        search.answer(false);
        search.write(&file).unwrap();
        assert_eq!(Bisect::read(&file), Some(search.clone()));
        let keeping = search.keeping(vec![1]);
        keeping.write(&file).unwrap();
        assert_eq!(Bisect::read(&file), Some(keeping));
    }
}
