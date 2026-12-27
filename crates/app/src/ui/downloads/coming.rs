//! What Steam and RimStack are still bringing for the load order: Play waits for it.

use super::Downloads;
use crate::words::put;
use crate::workspace::fetch::Asker;
use gpui::Context;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::sources::downloads::Behind;
use rimstack_core::{say, say_n};

pub(crate) struct Coming {
    /// RimStack is still finding out what there is to bring.
    pub looking: bool,
    /// Steam is being asked for it: until that ends it holds the game for running.
    pub asking: bool,
    /// Active mods with a newer version, and new mods of the pack, by their Workshop id.
    pub updates: Vec<String>,
    pub new: Vec<String>,
    /// The download RimStack is at, in its own words.
    pub task: Option<String>,
    /// Why they do not come, where that is known.
    pub problem: Option<Sentence>,
}

impl Coming {
    /// Something changes the mods on the disk before the game may start.
    pub fn brings(&self) -> bool {
        !self.updates.is_empty() || !self.new.is_empty() || self.task.is_some()
    }

    /// A line for each thing still to come; none where nothing is.
    pub fn said(&self) -> Vec<String> {
        let mut said = Vec::new();
        if !self.new.is_empty() {
            said.push(put(&say_n!(
                self.new.len(),
                "{} new mod of the modpack is on its way from Steam",
                "{} new mods of the modpack are on their way from Steam"
            )));
        }
        if !self.updates.is_empty() {
            said.push(put(&say_n!(
                self.updates.len(),
                "{} update is on its way from Steam",
                "{} updates are on their way from Steam"
            )));
        }
        said.extend(self.task.clone());
        if said.is_empty() && (self.looking || self.asking) {
            said.push(put(&say!("Looking for new and updated mods…")));
        }
        said
    }
}

impl Downloads {
    /// An update is waited for where RimStack asks Steam for it by itself, or the player did.
    /// With Steam out of reach nothing comes, and nothing is waited for.
    pub(crate) fn coming(&self, cx: &Context<Self>) -> Coming {
        let by_itself = self.by_itself(cx);
        let waited = |row: &&Behind| {
            let asked = by_itself || self.asked_of_steam.contains(&row.id);
            row.active && asked && !self.let_go.contains(&row.id)
        };
        let updates: Vec<String> = match &self.updates.problem {
            Some(_) => Vec::new(),
            None => {
                let updates = self.updates.by_steam().filter(waited);
                updates.map(|row| row.id.clone()).collect()
            }
        };
        let mut pack = self.pack_coming();
        pack.new.retain(|id| !self.let_go.contains(id));
        let refused = self.steam_refused.clone();
        let refused = refused.filter(|_| !updates.is_empty() && !self.steam_asking);
        let of_pack = pack.problem.filter(|_| !pack.new.is_empty());
        Coming {
            looking: self.updates_busy || !self.updates_restored || pack.looking,
            asking: self.steam_asking || pack.asking,
            task: self.tasks.running.then(|| self.tasks.note.clone()),
            problem: refused.or(of_pack),
            new: pack.new,
            updates,
        }
    }

    /// Play was pressed: what is due is checked, and Steam is asked for what is behind now, not
    /// at its next turn.
    pub(crate) fn hurry(&mut self, cx: &mut Context<Self>) {
        if self.demo {
            return;
        }
        self.tick(cx);
        self.hurry_pack(cx);
        if self.by_itself(cx) && !self.updates_busy && !self.steam_asking {
            self.steam_asked_at = 0;
            self.apply(Asker::Player, cx);
        }
    }

    /// What Steam has brought since is taken off what it still has to bring.
    pub(crate) fn look_again(&mut self, cx: &mut Context<Self>) {
        self.restore_updates(cx);
    }

    /// Play goes on without what has not come, now and at its next press.
    pub(crate) fn go_without(&mut self, cx: &mut Context<Self>) {
        let coming = self.coming(cx);
        self.let_go.extend(coming.updates);
        self.let_go.extend(coming.new);
    }
}
