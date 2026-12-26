use super::{LoadOrder, Side, rules};
use crate::App;
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::kept::activated;
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::list::{Category, Mod, Row, edge_of_run};
use rimstack_core::mods::rules::Rule;
use rimstack_core::rimworld::id::fold;
use rimstack_core::say_n;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

impl LoadOrder {
    pub fn move_mod(&mut self, app: &App, side: Side, from: usize, to: usize) {
        let list = self.list(side);
        if from >= list.mods().len() || from == to {
            return;
        }
        self.end_preview();
        self.list_mut(side).move_mod(from, to);
        self.settle(app);
    }

    /// The active mod written as `id` in the game's list, which holds ids alone: another mod of
    /// that id activated would only write it twice.
    fn written_as(&self, id: &str) -> Option<&Mod> {
        let id = fold(id);
        let mut active = self.active.mods().iter();
        active.find(|m| !id.is_empty() && fold(&m.id) == id)
    }

    /// Of inactive mods, those kept from being activated, each with the active mod of its id.
    pub fn kept_out(&self, ids: &[ModId]) -> Vec<(ModId, &Mod, &Mod)> {
        let inactive = |id| Some(&self.inactive.mods()[self.inactive.position_of(id)?]);
        let ids = ids.iter();
        ids.filter_map(|&id| {
            let m = inactive(id)?;
            Some((id, m, self.written_as(&m.id)?))
        })
        .collect()
    }

    /// `None` for `to`: where its category and rules put it. A mod `kept_out` stays.
    pub fn take(&mut self, app: &App, from: Side, index: usize, to: Option<usize>) {
        self.end_preview();
        let taken = self.list(from).mods().get(index);
        if from == Side::Inactive && taken.is_some_and(|m| self.written_as(&m.id).is_some()) {
            return;
        }
        let Some(m) = self.list_mut(from).remove(index) else {
            return;
        };
        if m.installed.is_some() {
            self.put(app, from.other(), m, to);
        }
        self.settle(app);
    }

    /// Of Workshop ids, the mods installed and not active, and the ids not installed.
    pub fn to_activate(&self, app: &App, ids: &[String]) -> (Vec<ModId>, Vec<String>) {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return (Vec::new(), ids.to_vec());
        };
        let linked = app.linked_into_steam(library);
        let mut installed = library.workshop_mods();
        for (&id, workshop) in linked.iter() {
            installed.entry(workshop.as_str()).or_insert(id);
        }
        let key = |id: ModId| library.get(id).and_then(|m| m.key());
        let mods = self.active.mods().iter();
        let active: HashSet<String> = mods.filter_map(|m| key(m.installed?)).collect();
        let here = ids
            .iter()
            .filter_map(|id| installed.get(id.as_str()).copied());
        let absent = ids
            .iter()
            .filter(|id| !installed.contains_key(id.as_str()))
            .cloned();
        (
            here.filter(|&id| key(id).is_some_and(|key| !active.contains(&key)))
                .collect(),
            absent.collect(),
        )
    }

    fn put(&mut self, app: &App, into: Side, mut m: Mod, to: Option<usize>) {
        if into == Side::Inactive {
            let still_active = |id| self.active.position_of(id).is_some();
            if m.installed.is_some_and(still_active) {
                return;
            }
            m.category = m.filed;
            m.held_by.clear();
        }
        let at = self.list_mut(into).insert_in_category(m);
        match (into, to) {
            (_, Some(to)) => {
                let last = self.list(into).mods().len() - 1;
                self.list_mut(into).move_mod(at, to.min(last));
            }
            (Side::Active, None) => self.settle_one(app, at),
            (Side::Inactive, None) => {
                let order = self.inactive_by;
                self.inactive.arrange(order);
            }
        }
    }

    fn settle_one(&mut self, app: &App, at: usize) {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return;
        };
        let found = rules::all_rules(app, &mut self.detected, library, self.active.mods());
        let to = rimstack_core::mods::ordering::place(&found, at, self.active.mods().len());
        self.active.move_mod(at, to);
    }

    /// `None` for `to`: each where its category and rules put it; else side by side from `to`.
    pub fn take_all(&mut self, app: &App, from: Side, ids: &[ModId], to: Option<usize>) {
        self.end_preview();
        let mut ids: Vec<ModId> = ids.to_vec();
        ids.sort_by_key(|&id| self.list(from).position_of(id));
        let into = from.other();
        self.batching = true;
        self.list_mut(from).hold();
        self.list_mut(into).hold();
        let mut placed = Vec::new();
        let mut put = 0;
        for id in ids {
            let Some(at) = self.list(from).position_of(id) else {
                continue;
            };
            let written = &self.list(from).mods()[at].id;
            if from == Side::Inactive && self.written_as(written).is_some() {
                continue;
            }
            let Some(m) = self.list_mut(from).remove(at) else {
                continue;
            };
            match (into, to) {
                (Side::Active, None) => {
                    self.active.insert_in_category(m);
                    placed.push(id);
                }
                _ => self.put(app, into, m, to.map(|to| to + put)),
            }
            put += 1;
        }
        self.settle_all(app, &placed);
        self.list_mut(from).let_go();
        self.list_mut(into).let_go();
        self.batching = false;
        self.settle(app);
    }

    /// The mods of `side` whose folders are among `folders`, in the list's order.
    pub fn in_folders(&self, app: &App, side: Side, folders: &[PathBuf]) -> Vec<(ModId, PathBuf)> {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return Vec::new();
        };
        let wanted: HashSet<&Path> = folders.iter().map(PathBuf::as_path).collect();
        let mods = self.list(side).mods().iter().filter_map(|m| m.installed);
        mods.filter_map(|id| {
            let path = &library.get(id)?.path;
            wanted.contains(path.as_path()).then(|| (id, path.clone()))
        })
        .collect()
    }

    /// One change that one undo takes back: `off` leave the load order and `on` join it, each
    /// where its category and rules put it, as a mod activated by hand is placed. Nothing else
    /// moves. One whose package id a mod that stays has is left out, as `take` leaves it.
    pub fn exchange(&mut self, app: &App, off: &[ModId], on: &[ModId]) {
        self.end_preview();
        self.batching = true;
        self.active.hold();
        self.inactive.hold();
        for &id in off {
            let Some(at) = self.active.position_of(id) else {
                continue;
            };
            if let Some(m) = self.active.remove(at) {
                self.put(app, Side::Inactive, m, None);
            }
        }
        let mut on: Vec<ModId> = on.to_vec();
        on.sort_by_key(|&id| self.inactive.position_of(id));
        let mut placed = Vec::new();
        for id in on {
            let Some(at) = self.inactive.position_of(id) else {
                continue;
            };
            if self.written_as(&self.inactive.mods()[at].id).is_some() {
                continue;
            }
            if let Some(m) = self.inactive.remove(at) {
                self.active.insert_in_category(m);
                placed.push(id);
            }
        }
        self.settle_all(app, &placed);
        self.active.let_go();
        self.inactive.let_go();
        self.batching = false;
        self.settle(app);
    }

    /// Each of `placed`, in turn, where the rules put it: the rules are found once, for the
    /// whole list, which a mod at a time took 1 s for 1,862 mods (2026-11-13).
    fn settle_all(&mut self, app: &App, placed: &[ModId]) {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return;
        };
        let mods = self.active.mods();
        let found = rules::all_rules(app, &mut self.detected, library, mods);
        let mut partners: HashMap<ModId, Vec<(ModId, bool, Rule)>> = HashMap::new();
        for rule in found {
            let (Some(first), Some(then)) = (mods[rule.first].installed, mods[rule.then].installed)
            else {
                continue;
            };
            partners.entry(first).or_default().push((then, true, rule));
            partners.entry(then).or_default().push((first, false, rule));
        }
        for &id in placed {
            let Some(at) = self.active.position_of(id) else {
                continue;
            };
            let rules: Vec<Rule> = partners
                .get(&id)
                .into_iter()
                .flatten()
                .filter_map(|(other, mine_first, rule)| {
                    let other = self.active.position_of(*other)?;
                    let (first, then) = match mine_first {
                        true => (at, other),
                        false => (other, at),
                    };
                    Some(Rule {
                        first,
                        then,
                        ..*rule
                    })
                })
                .collect();
            let to = rimstack_core::mods::ordering::place(&rules, at, self.active.mods().len());
            self.active.move_mod(at, to);
        }
    }

    /// Whether the order changed.
    pub fn move_mods(&mut self, app: &App, side: Side, ids: &[ModId], to: usize) -> bool {
        let list = self.list(side);
        let positions: Vec<usize> = ids.iter().filter_map(|&id| list.position_of(id)).collect();
        self.end_preview();
        let moved = self.list_mut(side).move_mods(&positions, to);
        if moved {
            self.settle(app);
        }
        moved
    }

    pub fn to_edge(&mut self, app: &App, ids: &[ModId], top: bool) {
        self.end_preview();
        let mut ids: Vec<ModId> = ids.to_vec();
        ids.sort_by_key(|&id| self.active.position_of(id));
        // The last one moved ends up outermost.
        if top {
            ids.reverse();
        }
        for id in ids {
            if let Some(at) = self.active.position_of(id) {
                let to = edge_of_run(self.active.mods(), at, top);
                self.active.move_mod(at, to);
            }
        }
        self.settle(app);
    }

    /// Files the mods under the category (none: RimStack's own choice), each active one moved to
    /// it where the list is in categories. What to tell of those a rule keeps in an earlier one.
    pub fn file_under(&mut self, app: &App, ids: &[ModId], label: &str) -> Option<Sentence> {
        let category_of = |order: &Self, id: ModId| {
            let at = order.active.position_of(id)?;
            Some(order.active.mods()[at].category)
        };
        let before: Vec<_> = ids.iter().map(|&id| (id, category_of(self, id))).collect();
        app.set_category(ids, label);
        self.sync(app);
        if self.active.is_grouped() {
            let mut moved: Vec<(usize, ModId)> = before
                .into_iter()
                .filter(|(id, was)| was.is_some() && category_of(self, *id) != *was)
                .filter_map(|(id, _)| Some((self.active.position_of(id)?, id)))
                .collect();
            moved.sort_unstable_by_key(|(at, _)| *at);
            let moved: Vec<ModId> = moved.into_iter().map(|(_, id)| id).collect();
            self.active.hold();
            for &id in &moved {
                if let Some(m) = self
                    .active
                    .position_of(id)
                    .and_then(|at| self.active.remove(at))
                {
                    self.active.insert_in_category(m);
                }
            }
            self.settle_all(app, &moved);
            self.active.let_go();
            self.settle(app);
        }
        let mods = self.active.mods();
        let held: Vec<&Mod> = mods
            .iter()
            .filter(|m| !m.held_by.is_empty() && m.installed.is_some_and(|id| ids.contains(&id)))
            .collect();
        match held.as_slice() {
            [] => None,
            [one] => Some(one.held_said()),
            many => Some(say_n!(
                many.len(),
                "Load rules place {} mod outside its category.",
                "Load rules place {} mods outside their categories."
            )),
        }
    }

    pub fn toggle_category(&mut self, app: &App, side: Side, category: Category) {
        self.list_mut(side).toggle(category);
        self.settle(app);
    }

    /// `GroupedList::unfolded_row`, of a mod by its package id where it is not installed.
    pub fn unfolded_row(
        &mut self,
        app: &App,
        side: Side,
        mod_id: Option<ModId>,
        package: &str,
    ) -> Option<usize> {
        let mods = self.list(side).mods();
        let index = match mod_id {
            Some(_) => mods.iter().position(|m| m.installed == mod_id)?,
            None => mods
                .iter()
                .position(|m| m.installed.is_none() && m.id == package)?,
        };
        let row = self.list_mut(side).unfolded_row(index);
        self.settle(app);
        row
    }

    pub fn lists(&self, side: Side, mod_id: Option<ModId>, package: &str) -> bool {
        let mods = self.list(side).mods();
        mods.iter().any(|m| match mod_id {
            Some(_) => m.installed == mod_id,
            None => m.installed.is_none() && m.id == package,
        })
    }

    pub fn keep_folds_of(&mut self, earlier: &LoadOrder) {
        self.active.keep_folds_of(&earlier.active);
        self.inactive.keep_folds_of(&earlier.inactive);
    }

    fn sub_on(&self, side: Side, row: usize) -> Option<usize> {
        match self.list(side).rows().get(row)? {
            Row::Sub { first, .. } => Some(*first),
            _ => None,
        }
    }

    pub fn toggle_sub(&mut self, app: &App, side: Side, row: usize) {
        if let Some(first) = self.sub_on(side, row) {
            self.list_mut(side).toggle_sub(first);
            self.settle(app);
        }
    }

    pub fn group_on(&self, side: Side, row: usize) -> Option<(String, Vec<ModId>)> {
        let first = self.sub_on(side, row)?;
        let list = self.list(side);
        let tag = list.mods().get(first)?.sub.clone();
        let members = list.in_sub_of(first).into_iter();
        let ids = members
            .filter_map(|at| list.mods().get(at)?.installed)
            .collect();
        Some((tag, ids))
    }

    pub fn undo(&mut self, app: &App) -> bool {
        let stepped = app.session().undo().is_some();
        if stepped {
            self.sync(app);
        }
        stepped
    }

    pub fn redo(&mut self, app: &App) -> bool {
        let stepped = app.session().redo().is_some();
        if stepped {
            self.sync(app);
        }
        stepped
    }

    pub fn discard_changes(&mut self, app: &App) {
        let saved = app.session().saved().to_vec();
        app.session().record(saved);
        self.sync(app);
    }

    pub fn use_list(&mut self, app: &App, ids: Vec<String>) {
        app.session().record(ids);
        self.sync(app);
    }

    pub fn save(&mut self, app: &App) -> Result<(), Error> {
        let saving = self.to_save(app)?;
        app.write_list(&saving.file, &saving.written, &saving.expected)?;
        let activated = app.dated(&saving.list, crate::workspace::now_secs());
        self.saved(app, saving.list, activated);
        Ok(())
    }

    pub fn to_save(&mut self, app: &App) -> Result<Saving, Error> {
        if app.game_running() {
            return Err(Error::refused(rimstack_core::said!(
                "RimWorld is running. Close the game before saving the load order."
            )));
        }
        self.keep_sort(app);
        let file = app.paths().mods_config().ok_or_else(|| {
            Error::refused(rimstack_core::said!("RimWorld settings folder not found."))
        })?;
        let list = app.session().current().to_vec();
        // An id is empty for a folder that is not a readable mod.
        let written = list.iter().filter(|id| !id.is_empty()).cloned().collect();
        let expected = app.session().saved().to_vec();
        Ok(Saving {
            file,
            list,
            written,
            expected,
        })
    }

    /// The file's list becomes the one last read, so the next save is not refused.
    pub fn keep_file(&mut self, app: &App, take: bool, on_disk: Option<OnDisk>) {
        let Some(OnDisk { list, activated }) = on_disk else {
            return;
        };
        app.session().mark_saved_as(list.clone());
        if let Some(activated) = activated {
            self.activated = activated;
        }
        if take {
            app.session().record(list);
        }
        app.forget_list_on_disk();
        self.sync(app);
    }

    /// `activated`: `App::dated` for `list`, asked once it was written.
    pub fn saved(&mut self, app: &App, list: Vec<String>, activated: Option<activated::Since>) {
        if let Some(activated) = activated {
            self.activated = activated;
        }
        app.session().mark_saved_as(list);
        let mut mods = self.active.mods().to_vec();
        super::date(&mut mods, &self.activated);
        self.active.set_mods(mods);
        self.settle(app);
    }
}

/// The list in ModsConfig.xml and when its mods were activated, read off the window's thread.
pub struct OnDisk {
    list: Vec<String>,
    activated: Option<activated::Since>,
}

impl App {
    pub fn list_on_disk(&self) -> Option<OnDisk> {
        let list = self.mods_config_list()?;
        let activated = self.dated(&list, self.list_written_at());
        Some(OnDisk { list, activated })
    }

    /// When each mod of `saved` was activated, once the mods are read; reads files.
    pub fn dated(&self, saved: &[String], at: u64) -> Option<activated::Since> {
        let loaded = self.library();
        let (library, _) = loaded.as_ref().as_ref().ok()?;
        Some(self.activated_since(library, saved, at))
    }
}

pub struct Saving {
    pub file: std::path::PathBuf,
    pub list: Vec<String>,
    pub written: Vec<String>,
    pub expected: Vec<String>,
}
