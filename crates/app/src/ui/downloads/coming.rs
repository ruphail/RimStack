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
    /// Steam is being asked for it.
    pub asking: bool,
    /// Steam is being asked for something, and is to start the game: until that ends it holds
    /// the game for running already.
    pub held: bool,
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
        if said.is_empty() && (self.looking || self.asking || self.held) {
            said.push(looks());
        }
        said
    }

    /// Of that, what is waited for even with Play now.
    pub fn held_said(&self) -> Vec<String> {
        self.held.then(looks).into_iter().collect()
    }
}

fn looks() -> String {
    put(&say!("Looking for new and updated mods…"))
}

/// `why`, in Steam's own words.
pub(super) fn came_to_nothing(why: &str) -> Sentence {
    say!(
        "Steam's last download came to nothing: {}. RimStack asks it again.",
        why
    )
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
        let updates: Vec<String> = match self.updates.unreached {
            true => Vec::new(),
            false => {
                let updates = self.updates.by_steam().filter(waited);
                updates.map(|row| row.id.clone()).collect()
            }
        };
        let mut pack = self.pack_coming();
        pack.new.retain(|id| !self.let_go.contains(id));
        // An ask for mods nothing here waits for keeps only a Steam that is to start the game.
        let asking = self.steam_asking || pack.asking;
        let awaits = !(updates.is_empty() && pack.new.is_empty());
        let of_updates = !updates.is_empty() && !self.steam_asking;
        let refused = self.steam_refused.clone().filter(|_| of_updates);
        let of_pack = pack.problem.filter(|_| !pack.new.is_empty());
        let stuck = self.steam_stuck.as_deref().filter(|_| of_updates);
        Coming {
            looking: self.updates_busy || self.applying || !self.updates_restored || pack.looking,
            asking: asking && awaits,
            held: asking && crate::ui::app(cx).steam_starts_game(),
            task: self.tasks.running.then(|| self.tasks.note.clone()),
            problem: refused.or(of_pack).or(stuck.map(came_to_nothing)),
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
        // Before what is due anyway: that would be asked as RimStack's own, and Steam stay
        // closed.
        self.hurry_pack(cx);
        self.tick(cx);
        if self.by_itself(cx) && self.updates.unreached {
            // The last check reached nobody: what there is to wait for is found out now.
            self.check_updates(cx);
        }
        self.hurried = self.updates_busy;
        if self.by_itself(cx) && !self.updates_busy && !self.steam_asking {
            self.steam_asked_at = 0;
            self.apply(Asker::Player, cx);
        }
    }

    /// Steam is at work on something RimStack does not know of: it may be an update.
    pub(crate) fn hear_of_updates(&mut self, cx: &mut Context<Self>) {
        if self.by_itself(cx) {
            self.check_updates(cx);
            self.hurried |= self.updates_busy;
        }
    }

    /// What Steam has brought since is taken off what it still has to bring.
    pub(crate) fn look_again(&mut self, cx: &mut Context<Self>) {
        self.restore_updates(cx);
    }

    /// Play went on without something that has not come yet.
    pub(crate) fn goes_without(&self) -> bool {
        !self.let_go.is_empty()
    }

    /// Play goes on without what has not come, now and at its next press, also once RimStack was
    /// closed.
    pub(crate) fn go_without(&mut self, cx: &mut Context<Self>) {
        let coming = self.coming(cx);
        self.let_go.extend(coming.updates);
        self.let_go.extend(coming.new);
        crate::ui::app(cx).keep_played_without(&self.let_go);
    }
}
