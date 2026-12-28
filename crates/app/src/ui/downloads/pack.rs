//! The Modpack card: what changed in the pack the player follows, ticked as it should be,
//! with the pack author's note beside each. Apply makes the ticked changes in the load order
//! inside RimStack only, each mod placed as one activated by hand is; Save still writes it.
//! Followed by itself (the `packApplies` setting), the ticked changes are made, saved and
//! subscribed to as soon as a look finds them, while the game is closed. What only waits for
//! Steam's download asks nothing of the player: Steam is asked again by RimStack itself.

use super::Downloads;
use super::screen::text_fill;
use crate::ui::card::Card;
use crate::ui::controls::Toggle;
use crate::ui::field::Field;
use crate::ui::navigate::{self, Go};
use crate::ui::text_field::TextField;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{Btn, Chip, TextSized, btn_width, label};
use crate::words::put;
use crate::workspace::fetch::Asker;
use crate::workspace::pack::{Applied, From, Look, Setup};
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::FluentBuilder,
};
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::kept::settings::Switch;
use rimstack_core::sources::pack::announce::MidSave;
use rimstack_core::sources::pack::plan::{self, Proposal, Why};
use rimstack_core::{say, say_n};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Mods in the pack but not in the list are shown this many at first.
const FIRST_REST: usize = 5;

/// Seconds between looks taken by themselves.
const EVERY: u64 = 30 * 60;

/// While mods subscribed to from the pack wait for Steam, how often Steam's Workshop folder is
/// looked at, and for how long; the minute's tick goes on after.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
const WATCH_LONGEST: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// How many seconds after an ask Steam is asked again for the mods that have not come, by how
/// many asks brought none; the last goes on. A refusal is most often Steam busy for a moment,
/// and a mod that never comes is not to have Steam disturbed all day.
const ASK_STEAM_AGAIN: [u64; 4] = [3 * 60, 10 * 60, 30 * 60, 60 * 60];

/// How many seconds after Steam failed to unsubscribe it is asked again.
const UNSUBSCRIBE_AGAIN: u64 = 10 * 60;

/// Seconds until it is seen again whether Steam is done with what it was at.
const STEAM_BUSY: u64 = 60;

/// What is on its way for the pack.
pub(super) struct PackComing {
    /// The pack, or what came of it, is being looked at.
    pub looking: bool,
    /// Steam is being asked to bring its mods, or to drop some.
    pub asking: bool,
    /// Its new mods, by their Workshop id.
    pub new: Vec<String>,
    /// Why they do not come, where that is known.
    pub problem: Option<Sentence>,
}

pub(super) struct PackCard {
    busy: bool,
    /// A look asked for while one ran: taken once that one is done.
    again: Option<From>,
    /// Seconds since 1970 of the last look asked of Steam.
    asked_at: u64,
    look: Option<Result<Look, Error>>,
    /// Why Steam could not be asked at the last look, while an earlier look stays shown.
    problem: Option<Sentence>,
    /// The player's own ticks, where they differ from how a proposal starts; kept from one
    /// look to the next. What is unticked is kept from one start to the next, too.
    ticks: HashMap<String, bool>,
    /// How many changes the last notice told of, so the same ones are told once.
    told: usize,
    rest_open: bool,
    outside_open: bool,
    setup_open: bool,
    collections: Entity<TextField>,
    channel: Entity<TextField>,
    token: Entity<TextField>,
    token_kept: bool,
    /// What the last thing done answered, a line each.
    said: Vec<Sentence>,
    /// Steam's Workshop folder is looked at for the mods subscribed to, or is being so.
    watching: bool,
    linking: bool,
    /// Following the pack: the mods the last change activated and deactivated, until the
    /// Mods view says it was saved.
    followed: Option<(usize, usize)>,
    /// How many the line that says what was saved counts, for as long as the card shows it.
    saved: (usize, usize),
    /// Following the pack waits, and for what: the game to be closed, or the list to be back.
    held: Option<Sentence>,
    /// Steam is being asked for the mods chosen, and brings them.
    subscribing: bool,
    /// Steam is being asked to drop what left the pack.
    unsubscribing: bool,
    /// From when on Steam is asked again for the mods that have not come. RimStack may have
    /// ended before it could ask: until this run has asked, it is due.
    subscribe_again_at: u64,
    unsubscribe_again_at: u64,
    /// How many of the mods chosen had not come at the last look, and how many asks brought
    /// none since.
    missed: usize,
    asks: usize,
    /// Why Steam could not be asked for the mods chosen, the last time.
    refused: Option<Sentence>,
    /// Why Steam's last download came to nothing, in its own words.
    stuck: Option<String>,
}

impl PackCard {
    pub(super) fn new(theme: &Theme, cx: &mut Context<Downloads>) -> Self {
        let field = |cx: &mut Context<Downloads>| {
            let made = cx.new(|cx| TextField::new(theme.body(), cx));
            cx.observe(&made, |_, _, cx| cx.notify()).detach();
            made
        };
        let token = cx.new(|cx| TextField::new(theme.body(), cx).masked());
        cx.observe(&token, |_, _, cx| cx.notify()).detach();
        let unticked = super::super::app(cx).pack_unticked();
        Self {
            busy: false,
            again: None,
            asked_at: 0,
            look: None,
            problem: None,
            ticks: unticked.into_iter().map(|id| (id, false)).collect(),
            told: 0,
            rest_open: false,
            outside_open: false,
            setup_open: false,
            collections: field(cx),
            channel: field(cx),
            token,
            token_kept: false,
            said: Vec::new(),
            watching: false,
            linking: false,
            followed: None,
            saved: (0, 0),
            held: None,
            subscribing: false,
            unsubscribing: false,
            subscribe_again_at: 0,
            unsubscribe_again_at: 0,
            missed: 0,
            asks: 0,
            refused: None,
            stuck: None,
        }
    }

    fn ticked(&self, p: &Proposal) -> bool {
        self.ticks.get(&p.workshop_id).copied().unwrap_or(p.chosen)
    }

    fn chosen(&self, look: &Look) -> HashSet<String> {
        let ticked = look.proposals.iter().filter(|p| self.ticked(p));
        ticked.map(|p| p.workshop_id.clone()).collect()
    }

    /// The mods chosen that are not installed yet: Steam brings them, or SteamCMD.
    fn missing(&self) -> Vec<String> {
        let Some(Ok(look)) = &self.look else {
            return Vec::new();
        };
        let waits = |p: &&Proposal| p.awaited && !p.installed && self.ticked(p);
        let missing = look.proposals.iter().filter(waits);
        missing.map(|p| p.workshop_id.clone()).collect()
    }

    /// Whether Apply would do anything with `p`: a mod that only waits for its download joins
    /// the list by itself, with nothing to apply.
    fn applies(&self, p: &Proposal) -> bool {
        match self.ticked(p) {
            true => !p.awaited,
            false => p.asked() || p.awaited,
        }
    }

    /// How many of the pack's changes wait for the player. Followed by itself (`follows`), those
    /// that are ticked wait for nobody.
    fn asks_player(&self, look: &Look, follows: bool) -> usize {
        let makes = follows && !look.short;
        let waits = |p: &&Proposal| p.asked() && self.applies(p) && !(makes && self.ticked(p));
        look.proposals.iter().filter(waits).count()
    }
}

impl Downloads {
    /// The first look: at Steam, or only at what was kept of the last look where the program
    /// does not ask the network by itself.
    pub(super) fn start_pack(&mut self, cx: &mut Context<Self>) {
        let from = match super::super::app(cx).pack_by_itself() {
            true => From::Steam,
            false => From::Kept,
        };
        self.check_pack(from, cx);
    }

    pub(super) fn check_pack(&mut self, from: From, cx: &mut Context<Self>) {
        if self.demo {
            return;
        }
        if self.pack.busy {
            // Steam asked for while only the disk is looked at must not be lost.
            if self.pack.again != Some(From::Steam) {
                self.pack.again = Some(from);
            }
            return;
        }
        self.pack.busy = true;
        if from == From::Steam {
            self.pack.asked_at = crate::workspace::now_secs();
            self.pack.said.clear();
        }
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack",
            cx,
            move || app.look_at_pack(from),
            move |downloads, look, cx| {
                downloads.pack.busy = false;
                downloads.pack_looked(from, look, cx);
                if let Some(from) = downloads.pack.again.take() {
                    downloads.check_pack(from, cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    fn pack_looked(&mut self, from: From, look: Result<Look, Error>, cx: &mut Context<Self>) {
        let look = match (look, from) {
            // A look at the disk alone that fails says nothing new: what Steam last said stays.
            (Err(_), From::Kept) => return,
            // Steam could not be asked: what was last found stays, and the first time the
            // pack as last read is looked at instead.
            (Err(e), From::Steam) => {
                self.pack.problem = Some(e.sentence().clone());
                if !matches!(self.pack.look, Some(Ok(_))) {
                    if self.pack.look.is_none() {
                        self.pack.again.get_or_insert(From::Kept);
                    }
                    self.pack.look = Some(Err(e));
                }
                return;
            }
            (look, From::Steam) => {
                self.pack.problem = None;
                look
            }
            (look, From::Kept) => look,
        };
        let follows = self.follows_pack(cx);
        if let Ok(look) = &look {
            let proposed = |id: &String| look.proposals.iter().any(|p| p.workshop_id == *id);
            let ticks = &mut self.pack.ticks;
            ticks.retain(|id, _| proposed(id) || look.waiting.contains(id));
            self.keep_unticked(cx);
            if !look.arrived.is_empty() && !follows {
                let count = look.arrived.len();
                navigate::go(Go::TakePack(Vec::new(), look.arrived.clone(), false), cx);
                self.pack.said = vec![say_n!(
                    count,
                    "{} mod you chose is installed now and joined the load order; Save writes it to the game.",
                    "{} mods you chose are installed now and joined the load order; Save writes it to the game."
                )];
            }
        }
        let arrived = match (&look, follows) {
            (Ok(look), true) => look.arrived.clone(),
            _ => Vec::new(),
        };
        self.pack.look = Some(look);
        let missed = self.pack.missing().len();
        if missed < self.pack.missed {
            // Steam brings them: the rest are not long in coming either.
            let soon = crate::workspace::now_secs() + ASK_STEAM_AGAIN[0];
            self.pack.subscribe_again_at = self.pack.subscribe_again_at.min(soon);
            self.pack.asks = 0;
        }
        self.pack.missed = missed;
        self.tell_pack(cx);
        match follows {
            true => self.follow_pack(arrived, cx),
            false => self.pack.held = None,
        }
        // Following the pack may be about to choose more: one visit then brings them all.
        if !self.pack.busy {
            self.ask_for_missing(cx);
        }
    }

    /// The pack is followed by itself.
    fn follows_pack(&self, cx: &Context<Self>) -> bool {
        super::super::app(cx).settings().switch(Switch::PackApplies)
    }

    /// Following the pack by itself, once a look is back, while the game is closed and the
    /// saved list is the player's whole one: the changes ticked are made in the load order and
    /// saved, a new mod that is not installed is subscribed to in Steam, and Steam is asked to
    /// drop the mods that left the pack once the saved list let go of them. A change left
    /// unticked, as one the pack's author says is not safe mid-save starts, waits on the card. A
    /// mod that arrived while the game ran is proposed again at the next look, and taken then.
    fn follow_pack(&mut self, arrived: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(Ok(look)) = &self.pack.look else {
            return;
        };
        // One that waits for its download is asked for by `ask_for_missing`.
        let makes = |p: &&Proposal| p.asked() && self.pack.ticked(p) && !p.awaited;
        let ticked: Vec<Proposal> = look.proposals.iter().filter(makes).cloned().collect();
        let waits = !ticked.is_empty() || !arrived.is_empty() || !look.unsubscribe.is_empty();
        self.pack.held = match (look.game_running, look.short) {
            _ if !waits => None,
            (true, _) => Some(say!(
                "The modpack's changes are made once the game is closed."
            )),
            (_, true) => Some(say!(
                "The modpack's changes wait until your whole list of mods is back; Apply makes them now."
            )),
            _ => None,
        };
        if look.game_running || look.short {
            return;
        }
        let made = Look {
            proposals: ticked.into_iter().filter(|p| !p.gone).collect(),
            ..look.clone()
        };
        self.drop_left(cx);
        if made.proposals.is_empty() || self.pack.busy {
            if !arrived.is_empty() {
                let applied = Applied {
                    on: arrived,
                    ..Applied::default()
                };
                self.pack_applied(applied, &HashSet::new(), true, cx);
            }
            return;
        }
        let chosen: HashSet<String> = made
            .proposals
            .iter()
            .map(|p| p.workshop_id.clone())
            .collect();
        self.pack.busy = true;
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack followed",
            cx,
            move || (app.apply_pack(&made, &chosen), chosen),
            move |downloads, (applied, chosen), cx| {
                downloads.pack.busy = false;
                match applied {
                    Ok(mut applied) => {
                        applied.on.extend(arrived);
                        downloads.pack_applied(applied, &chosen, true, cx);
                    }
                    Err(e) => downloads.pack.said.push(e.sentence().clone()),
                }
                downloads.ask_for_missing(cx);
                if let Some(from) = downloads.pack.again.take() {
                    downloads.check_pack(from, cx);
                }
                cx.notify();
            },
        );
    }

    /// Following the pack, Steam is asked to drop the mods that left it and that the saved list
    /// let go of, once it is done with what it is at; what it answered is said on the card.
    fn drop_left(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(look)) = &self.pack.look else {
            return;
        };
        let waits = look.unsubscribe.is_empty() || look.game_running || look.short;
        let early = crate::workspace::now_secs() < self.pack.unsubscribe_again_at;
        if self.demo || waits || early || self.pack.unsubscribing || !self.follows_pack(cx) {
            return;
        }
        self.pack.unsubscribing = true;
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack unsubscribed",
            cx,
            move || match app.steam_at_work() {
                true => None,
                false => Some(app.unsubscribe_left()),
            },
            |downloads, done, cx| {
                let now = crate::workspace::now_secs();
                let pack = &mut downloads.pack;
                pack.unsubscribing = false;
                let Some(done) = done else {
                    pack.unsubscribe_again_at = now + STEAM_BUSY;
                    return;
                };
                let line = match &done.note {
                    Ok(said) => {
                        // Until the next look says otherwise, nothing is left to drop.
                        if let Some(Ok(look)) = &mut pack.look {
                            look.unsubscribe.clear();
                        }
                        said.clone()
                    }
                    Err(problem) => {
                        pack.unsubscribe_again_at = now + UNSUBSCRIBE_AGAIN;
                        problem.sentence().clone()
                    }
                };
                if !line.is_empty() && !pack.said.contains(&line) {
                    pack.said.push(line);
                }
                if done.wrote {
                    super::super::app(cx).rescan_soon();
                }
                cx.notify();
            },
        );
    }

    /// The Mods view saved a change made by following the pack: the card says so, and the disk
    /// is looked at again so that what the saved list let go of is dropped in Steam.
    pub(crate) fn pack_saved(&mut self, cx: &mut Context<Self>) {
        if let Some((on, off)) = self.pack.followed.take() {
            let unsaved = say!(
                "{} activated, {} deactivated; Save writes it to the game.",
                on,
                off
            );
            let saved = |(on, off): (usize, usize)| {
                say!(
                    "Followed by itself and saved: {} activated, {} deactivated.",
                    on,
                    off
                )
            };
            // Steam brings one mod after another: a single line counts them.
            let pack = &mut self.pack;
            let told = [saved(pack.saved), unsaved];
            pack.saved = match pack.said.contains(&told[0]) {
                true => (pack.saved.0 + on, pack.saved.1 + off),
                false => (on, off),
            };
            pack.said.retain(|line| !told.contains(line));
            pack.said.push(saved(pack.saved));
        }
        self.check_pack(From::Kept, cx);
        cx.notify();
    }

    /// The changes that wait for the player, counted where the other tabs show them, and told
    /// once in a notice when there are more than were told before.
    fn tell_pack(&mut self, cx: &mut Context<Self>) {
        let asked = match &self.pack.look {
            Some(Ok(look)) => self.pack.asks_player(look, self.follows_pack(cx)),
            _ => 0,
        };
        crate::ui::counts::change(cx, |counts| counts.pack = asked);
        if asked > self.pack.told {
            let said = say_n!(
                asked,
                "The modpack changed: {} change to look over",
                "The modpack changed: {} changes to look over"
            );
            crate::ui::notices::offer(
                put(&said),
                put(&say!("Show")),
                |_, cx| navigate::go(Go::Section(crate::ui::section::Section::Downloads), cx),
                cx,
            );
        }
        self.pack.told = asked;
    }

    /// Looks again every half hour. The player's ticks are kept from one look to the next.
    /// Mods subscribed to from the pack are looked for in Steam's Workshop folder each time.
    pub(super) fn pack_tick(&mut self, cx: &mut Context<Self>) {
        let due = crate::workspace::now_secs().saturating_sub(self.pack.asked_at) >= EVERY;
        let by_itself = super::super::app(cx).pack_by_itself();
        if by_itself && due && !self.pack.busy && !self.pack.setup_open {
            self.check_pack(From::Steam, cx);
        } else if self.pack.held.is_some() && !self.pack.busy {
            // Following waits for the game, or for the list: the disk alone is looked at, and
            // the game with it.
            self.check_pack(From::Kept, cx);
        }
        if self.pack_awaits() {
            self.link_from_steam(cx);
        }
        self.ask_for_missing(cx);
        self.drop_left(cx);
    }

    /// A mod chosen from the pack is not installed yet.
    fn pack_awaits(&self) -> bool {
        let Some(Ok(look)) = &self.pack.look else {
            return false;
        };
        look.proposals.iter().any(|p| p.awaited && !p.installed)
    }

    /// Links into the game's Mods folder what Steam has downloaded of the mods chosen from the
    /// pack, off the window's thread; the mod folders are then read again, and the look that
    /// follows adds them to the load order.
    fn link_from_steam(&mut self, cx: &mut Context<Self>) {
        if self.demo || self.pack.linking {
            return;
        }
        self.pack.linking = true;
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack links",
            cx,
            move || {
                app.link_awaited();
                app.steam_problem()
            },
            |downloads, stuck, cx| {
                let pack = &mut downloads.pack;
                pack.linking = false;
                if pack.stuck != stuck {
                    if let Some(why) = &stuck {
                        rimstack_core::note!("Steam's last download came to nothing: {why}");
                    }
                    pack.stuck = stuck;
                    cx.notify();
                }
            },
        );
    }

    /// Steam takes its time to download what was subscribed to: the mods chosen are looked for
    /// every few seconds while they wait, for a quarter of an hour at most.
    fn watch_steam(&mut self, cx: &mut Context<Self>) {
        if self.demo || self.pack.watching {
            return;
        }
        self.pack.watching = true;
        let started = std::time::Instant::now();
        cx.spawn(async move |downloads, cx| {
            loop {
                cx.background_executor().timer(WATCH_EVERY).await;
                let going = downloads.update(cx, |downloads, cx| {
                    let waits = downloads.pack_awaits() && started.elapsed() < WATCH_LONGEST;
                    match waits {
                        true => downloads.link_from_steam(cx),
                        false => downloads.pack.watching = false,
                    }
                    waits
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Steam is asked for the mods chosen from the pack that have not come: once RimStack has
    /// started, and again for as long as some are missing. It is let finish what it is at.
    pub(super) fn ask_for_missing(&mut self, cx: &mut Context<Self>) {
        self.ask_missing(Asker::RimStack, cx);
    }

    /// Play waits for them: Steam is asked now, not at its next turn. Not for what Play went on
    /// without.
    pub(super) fn hurry_pack(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.pack.look, Some(Ok(look)) if look.game_running) {
            // It may have been closed since: the look that follows tells, and asks.
            self.check_pack(From::Kept, cx);
        }
        let missing = self.pack.missing();
        if missing.iter().all(|id| self.let_go.contains(id)) {
            return;
        }
        self.pack.subscribe_again_at = 0;
        self.ask_missing(Asker::Player, cx);
    }

    fn ask_missing(&mut self, asker: Asker, cx: &mut Context<Self>) {
        let holds = |look: &Look| look.game_running || look.short;
        let held = !matches!(&self.pack.look, Some(Ok(look)) if !holds(look));
        let early = crate::workspace::now_secs() < self.pack.subscribe_again_at;
        if held || early || !self.list.action.subscribe {
            return;
        }
        self.subscribe_from_pack(asker, true, cx);
    }

    /// The pack's mods chosen that are not installed are subscribed to in Steam, in one visit
    /// that lasts while Steam brings them, in a job of its own: nothing else has to wait for it.
    /// `again` leaves it for later while Steam is at work, as a visit stops it for a moment, or
    /// while the game runs.
    fn subscribe_from_pack(&mut self, asker: Asker, again: bool, cx: &mut Context<Self>) {
        let ids = self.pack.missing();
        if self.demo || self.pack.subscribing || ids.is_empty() {
            return;
        }
        self.pack.subscribing = true;
        // What has come is linked while Steam brings the rest.
        self.watch_steam(cx);
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack subscribed",
            cx,
            move || match again && (app.steam_at_work() || app.game_running()) {
                true => (None, ids),
                false => (Some(app.subscribe_pack(&ids, asker).note), ids),
            },
            |downloads, (answer, asked), cx| {
                let now = crate::workspace::now_secs();
                let pack = &mut downloads.pack;
                pack.subscribing = false;
                let Some(answer) = answer else {
                    pack.subscribe_again_at = now + STEAM_BUSY;
                    return;
                };
                pack.refused = answer.err().map(|problem| problem.sentence().clone());
                let waits = ASK_STEAM_AGAIN[pack.asks.min(ASK_STEAM_AGAIN.len() - 1)];
                pack.asks += 1;
                // One chosen meanwhile was not asked for yet.
                pack.subscribe_again_at = match pack.missing().iter().all(|id| asked.contains(id)) {
                    true => now + waits,
                    false => 0,
                };
                cx.notify();
            },
        );
        cx.notify();
    }

    /// The mod folders changed: what is installed is looked at again, without asking Steam,
    /// so a mod chosen earlier joins the list as soon as it is there.
    pub(super) fn pack_disk_changed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.pack.look, Some(Ok(_))) {
            self.check_pack(From::Kept, cx);
        }
    }

    fn choose_in_pack(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.pack.ticks.insert(id.to_string(), on);
        if on {
            // One that waits for its download is asked for at the next minute's tick.
            self.pack.subscribe_again_at = 0;
        }
        self.keep_unticked(cx);
        cx.notify();
    }

    fn keep_unticked(&self, cx: &Context<Self>) {
        let unticked = self.pack.ticks.iter().filter(|(_, on)| !**on);
        let ids = unticked.map(|(id, _)| id.clone()).collect();
        super::super::app(cx).keep_pack_unticked(ids);
    }

    /// Settles what is shown: what is kept of it is written off the window's thread, and the
    /// load order is changed once that is done.
    pub(super) fn apply_pack(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(look)) = &self.pack.look else {
            return;
        };
        if self.pack.busy {
            return;
        }
        let chosen = self.pack.chosen(look);
        let look = look.clone();
        self.pack.busy = true;
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack applied",
            cx,
            move || (app.apply_pack(&look, &chosen), chosen),
            |downloads, (applied, chosen), cx| {
                downloads.pack.busy = false;
                match applied {
                    Ok(applied) => downloads.pack_applied(applied, &chosen, false, cx),
                    Err(e) => downloads.pack.said = vec![e.sentence().clone()],
                }
                if let Some(from) = downloads.pack.again.take() {
                    downloads.check_pack(from, cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// `followed`: made by following the pack, which saves the change and asks nothing; the
    /// changes it did not make stay on the card as they were.
    fn pack_applied(
        &mut self,
        applied: Applied,
        chosen: &HashSet<String>,
        followed: bool,
        cx: &mut Context<Self>,
    ) {
        let (on, off) = (applied.on.len(), applied.off.len());
        // What waited for its download before goes on waiting.
        let waited: HashSet<String> = self.pack.missing().into_iter().collect();
        let new = |(id, _): &&(String, String)| !waited.contains(id);
        let to_download = applied.to_download.iter().filter(new).count();
        let declined = applied.declined;
        // Steam, where it is there, gets the mods that are not installed: it keeps them up to
        // date. Elsewhere SteamCMD does, as the download list asks.
        let action = self.list.action.clone();
        let by_steam = action.subscribe;
        if on + off > 0 {
            navigate::go(Go::TakePack(applied.off, applied.on, followed), cx);
        }
        let mut said = Vec::new();
        if on + off > 0 {
            said.push(say!(
                "{} activated, {} deactivated; Save writes it to the game.",
                on,
                off
            ));
            if followed {
                self.pack.followed = Some((on, off));
            }
        }
        if to_download > 0 && !by_steam {
            said.push(say_n!(
                to_download,
                "{} mod put on the download list: it joins the load order once it is installed.",
                "{} mods put on the download list: they join the load order once they are installed."
            ));
        }
        if declined > 0 {
            said.push(say_n!(
                declined,
                "{} change declined: it is not asked again.",
                "{} changes declined: they are not asked again."
            ));
        }
        match followed {
            true => self.pack.said.extend(said),
            false => self.pack.said = said,
        }
        if let Some(Ok(look)) = &mut self.pack.look {
            let proposals = std::mem::take(&mut look.proposals);
            look.proposals = match followed {
                false => plan::after(proposals, chosen),
                true => {
                    let (made, rest): (Vec<Proposal>, Vec<Proposal>) = proposals
                        .into_iter()
                        .partition(|p| chosen.contains(&p.workshop_id));
                    let mut proposals = plan::after(made, chosen);
                    proposals.extend(rest);
                    proposals.sort_by(plan::in_order);
                    proposals
                }
            };
        }
        match followed {
            true => self.pack.ticks.retain(|id, _| !chosen.contains(id)),
            false => self.pack.ticks.clear(),
        }
        self.keep_unticked(cx);
        self.pack.missed = self.pack.missing().len();
        self.tell_pack(cx);
        if to_download > 0 && by_steam {
            let asker = match followed {
                true => Asker::RimStack,
                false => Asker::Player,
            };
            self.pack.asks = 0;
            self.pack.subscribe_again_at = 0;
            self.subscribe_from_pack(asker, false, cx);
        } else if to_download > 0 && !followed {
            // Each step is asked first, as the download list asks it.
            if action.download {
                navigate::go(Go::DownloadListed, cx);
            } else if action.install_steamcmd {
                navigate::go(Go::InstallSteamcmd, cx);
            }
        }
    }

    /// The setup and whether a token is kept are read off the window's thread: the system's
    /// credential store can take its time.
    fn open_pack_setup(&mut self, cx: &mut Context<Self>) {
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack setup read",
            cx,
            move || (app.pack_setup(), app.discord_token_kept()),
            |downloads, (setup, token_kept), cx| {
                let pack = &mut downloads.pack;
                pack.token_kept = token_kept;
                let (collections, channel) = (setup.collections.join(" "), setup.discord_channel);
                pack.collections
                    .update(cx, |f, cx| f.set_text(&collections, cx));
                pack.channel.update(cx, |f, cx| f.set_text(&channel, cx));
                pack.token.update(cx, |f, cx| f.set_text("", cx));
                pack.setup_open = true;
                cx.notify();
            },
        );
    }

    fn save_pack_setup(&mut self, cx: &mut Context<Self>) {
        let app = super::super::app(cx);
        let collections: Vec<String> = self
            .pack
            .collections
            .read(cx)
            .text()
            .split_whitespace()
            .map(String::from)
            .collect();
        let setup = Setup {
            collections,
            discord_channel: self.pack.channel.read(cx).text().trim().to_string(),
        };
        let token = self.pack.token.read(cx).text().trim().to_string();
        self.pack.token.update(cx, |f, cx| f.set_text("", cx));
        let forget = setup.discord_channel.is_empty() && self.pack.token_kept;
        crate::jobs::run(
            "modpack setup written",
            cx,
            move || {
                let written = app.set_pack_setup(&setup);
                let mut problem = written.err().map(|e| e.sentence().clone());
                if !token.is_empty() {
                    problem = problem.or(app.set_discord_token(&token).err());
                } else if forget {
                    problem = problem.or(app.set_discord_token("").err());
                }
                problem
            },
            |downloads, problem, cx| {
                match problem {
                    Some(problem) => downloads.pack.said = vec![problem],
                    None => {
                        downloads.pack.setup_open = false;
                        downloads.check_pack(From::Steam, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    fn pack_row(
        &self,
        theme: &Theme,
        at: usize,
        p: &Proposal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let id = p.workshop_id.clone();
        let on = self.pack.ticked(p);
        let title = p.title.clone().unwrap_or_else(|| id.clone());
        let link = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
        let mid_save = match p.mid_save() {
            MidSave::Safe => Some((say!("Safe mid-save"), c.ok)),
            MidSave::Unsafe => Some((say!("Not safe mid-save"), c.err)),
            MidSave::NotSaid => None,
        };
        let note = p
            .announcement
            .as_ref()
            .map(|a| a.note.clone())
            .filter(|n| !n.is_empty());
        let flip = cx.listener(move |d, on: &bool, _, cx| d.choose_in_pack(&id, *on, cx));
        let missing = p.adds() && !p.installed;
        let head = div()
            .flex()
            .items_center()
            .gap(theme::GAP_LARGE)
            .child(
                Toggle::new(("pack-pick", at), on, title.clone())
                    .silent()
                    .on_flip(move |on, window, cx| flip(&on, window, cx)),
            )
            .child(text_fill(theme, theme.body(), c.ink, title.clone()))
            .when(!p.collection.is_empty(), |d| {
                d.child(Chip::new(p.collection.clone()))
            })
            .when(missing && p.awaited, |d| {
                d.child(
                    Chip::new(put(&say!("Waiting for its download")))
                        .tone(c.ok)
                        .icon("clock")
                        .tip(put(&say!(
                            "It joins the load order by itself once it is installed, whether SteamCMD downloads it from the download list or Steam does."
                        ))),
                )
            })
            .when(missing && !p.awaited && !p.gone, |d| {
                d.child(
                    Chip::new(put(&say!("Not installed")))
                        .tone(c.warn)
                        .icon("download"),
                )
            })
            .when(p.gone, |d| {
                d.child(
                    Chip::new(put(&say!("Not on the Workshop")))
                        .tone(c.warn)
                        .icon("circle-alert")
                        .tip(put(&say!(
                            "A collection of the pack still lists it, but Steam tells nothing of it: it was removed, hidden or made private, so it cannot be downloaded."
                        ))),
                )
            })
            .when_some(mid_save, |d, (said, tone)| {
                d.child(Chip::new(put(&said)).tone(tone))
            })
            .child(
                Btn::new(("pack-link", at), "")
                    .spoken(put(&say!("Show {}", title)))
                    .tip(put(&say!("The mod's page on the Workshop.")))
                    .icon("external-link")
                    .on_click(move |_, _, cx| cx.open_url(&link)),
            );
        div()
            .flex()
            .flex_col()
            .gap(theme::GAP_HAIR)
            .child(head)
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .pl(theme.sized(38.) + theme::GAP_LARGE)
                        .sized_text(theme, theme.small())
                        .text_color(c.ink2)
                        .child(note),
                )
            })
            .into_any_element()
    }

    /// A group's heading with how many it holds, then the first `shown` of its rows.
    fn pack_group(
        &self,
        theme: &Theme,
        heading: Sentence,
        rows: &[(usize, &Proposal)],
        shown: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = &theme.colours;
        if rows.is_empty() {
            return Vec::new();
        }
        let mut body = vec![
            div()
                .flex()
                .gap(theme::GAP)
                .pt(theme::GAP)
                .child(
                    label(theme, theme.small(), c.ink2, put(&heading)).font_weight(theme.semibold),
                )
                .child(label(theme, theme.small(), c.ink3, rows.len().to_string()))
                .into_any_element(),
        ];
        let shown = rows.iter().take(shown);
        body.extend(shown.map(|(at, p)| self.pack_row(theme, *at, p, cx)));
        body
    }

    pub(super) fn pack_missing(&self) -> Vec<String> {
        self.pack.missing()
    }

    /// Whether `pack_missing` tells anything yet.
    pub(super) fn pack_known(&self) -> bool {
        matches!(self.pack.look, Some(Ok(_)))
    }

    /// What Play waits for of the pack.
    pub(super) fn pack_coming(&self) -> PackComing {
        let pack = &self.pack;
        // A look that failed calls nothing off, unless Steam cannot be reached at all.
        let offline = pack.problem.is_some() && self.updates.unreached;
        let look = match &pack.look {
            Some(Ok(look)) if !look.short && !offline => Some(look),
            _ => None,
        };
        let gone = |id: &String| {
            let mut proposals = look.iter().flat_map(|look| &look.proposals);
            proposals.any(|p| p.workshop_id == *id && p.gone)
        };
        let comes = look.is_some() && self.list.action.subscribe;
        let new = pack.missing().into_iter();
        let new: Vec<String> = new.filter(|id| comes && !gone(id)).collect();
        let stuck = pack.stuck.as_deref().map(super::coming::came_to_nothing);
        PackComing {
            looking: pack.busy,
            asking: pack.subscribing || pack.unsubscribing,
            problem: pack.refused.clone().or(stuck).filter(|_| !pack.subscribing),
            new,
        }
    }

    /// What the card says of the mods that wait for Steam: that they come by themselves, or why
    /// they do not.
    fn pack_from_steam(&self) -> Vec<Sentence> {
        let missing = self.pack.missing().len();
        if missing == 0 || !self.list.action.subscribe {
            return Vec::new();
        }
        if let (Some(refused), false) = (&self.pack.refused, self.pack.subscribing) {
            return vec![refused.clone()];
        }
        let mut said = vec![say_n!(
            missing,
            "{} mod is on its way from Steam: it joins your list by itself, with nothing to press.",
            "{} mods are on their way from Steam: they join your list by themselves, with nothing to press."
        )];
        if let (Some(why), false) = (&self.pack.stuck, self.pack.subscribing) {
            said.push(super::coming::came_to_nothing(why));
        }
        said
    }

    fn pack_setup_body(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = &theme.colours;
        let line = |text: Sentence| {
            div()
                .sized_text(theme, theme.small())
                .text_color(c.ink2)
                .child(put(&text))
                .into_any_element()
        };
        let token_placeholder = match self.pack.token_kept {
            true => put(&say!("A token is kept; type a new one to replace it")),
            false => put(&say!("Your own bot's token")),
        };
        vec![
            line(say!(
                "The pack's Workshop collections, by link or id; collections inside them are read too."
            )),
            Field {
                id: "pack-collections",
                text: &self.pack.collections,
                icon: "link",
                placeholder: put(&say!("Collection links or ids")),
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            line(say!(
                "Optional: the author's notes, such as whether a change is safe mid-save, from Discord. Follow the pack's announcement channel into a server of your own, add your own bot there, then give the channel's id and the bot's token. Leave the channel empty to read the collections only."
            )),
            Field {
                id: "pack-channel",
                text: &self.pack.channel,
                icon: "list",
                placeholder: put(&say!("Discord channel id")),
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            Field {
                id: "pack-token",
                text: &self.pack.token,
                icon: "plug",
                placeholder: token_placeholder,
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            line(say!(
                "The token is kept in the system's credential store, never in a file."
            )),
            div()
                .flex()
                .gap(theme::GAP)
                .child(
                    Btn::new("pack-setup-save", put(&say!("Save")))
                        .primary()
                        .on_click(cx.listener(|d, _, _, cx| d.save_pack_setup(cx))),
                )
                .child(
                    Btn::new("pack-setup-cancel", put(&say!("Cancel"))).on_click(cx.listener(
                        |d, _, _, cx| {
                            d.pack.setup_open = false;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        ]
    }

    pub(super) fn pack_card(
        &self,
        theme: &Theme,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let line = |text: String| {
            div()
                .sized_text(theme, theme.small())
                .text_color(c.ink2)
                .child(text)
                .into_any_element()
        };
        let mut actions: (Vec<AnyElement>, Pixels) = (Vec::new(), Pixels::ZERO);
        let mut body: Vec<AnyElement> = Vec::new();
        let mut note = match self.pack.said.is_empty() {
            false => String::new(),
            true => put(&say!("Never checked")),
        };
        body.extend(self.pack.said.iter().map(|said| line(put(said))));
        body.extend(self.pack.held.iter().map(|held| line(put(held))));
        let from_steam = self.pack_from_steam();
        body.extend(from_steam.iter().map(|said| line(put(said))));
        if self.pack.setup_open {
            body.extend(self.pack_setup_body(theme, window, cx));
        } else {
            match &self.pack.look {
                None if self.pack.busy => note = put(&say!("Contacting Steam…")),
                None => {}
                Some(Err(e)) => {
                    note = put(&say!("Not checked"));
                    body.push(
                        Chip::new(put(e.sentence()))
                            .tone(c.err)
                            .icon("circle-alert")
                            .into_any_element(),
                    );
                }
                Some(Ok(look)) => {
                    let asked = self.pack.asks_player(look, self.follows_pack(cx));
                    let missing = self.pack.missing().len();
                    if let Some(problem) = &self.pack.problem {
                        body.push(
                            Chip::new(put(problem))
                                .tone(c.err)
                                .icon("circle-alert")
                                .into_any_element(),
                        );
                    }
                    note = match (self.pack.busy, asked) {
                        (true, _) => put(&say!("Contacting Steam…")),
                        (false, 0) if missing > 0 => put(&say!("{} on the way", missing)),
                        (false, 0) => put(&say_n!(
                            look.members,
                            "Up to date: {} mod in the pack",
                            "Up to date: {} mods in the pack"
                        )),
                        (false, n) => put(&say_n!(n, "{} change", "{} changes")),
                    };
                    if let Some(problem) = &look.discord_problem {
                        body.push(
                            Chip::new(put(&say!("Discord: {}", put(problem))))
                                .tone(c.warn)
                                .icon("circle-alert")
                                .into_any_element(),
                        );
                    }
                    if look.first {
                        body.push(line(put(&say!(
                            "A first look: the pack as it is now is where you start from. What it adds or drops from here on is ticked for you; what your list already differs by is only shown below."
                        ))));
                    }
                    let of = |why: Why| -> Vec<(usize, &Proposal)> {
                        look.proposals
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| p.why == why)
                            .collect()
                    };
                    let (left, new) = (of(Why::LeftThePack), of(Why::NewInPack));
                    body.extend(self.pack_group(
                        theme,
                        say!("Left the pack"),
                        &left,
                        left.len(),
                        cx,
                    ));
                    body.extend(self.pack_group(
                        theme,
                        say!("New in the pack"),
                        &new,
                        new.len(),
                        cx,
                    ));
                    let rest = of(Why::NotInYourList);
                    let shown = match self.pack.rest_open {
                        true => rest.len(),
                        false => FIRST_REST.min(rest.len()),
                    };
                    body.extend(self.pack_group(
                        theme,
                        say!("In the pack, not in your list"),
                        &rest,
                        shown,
                        cx,
                    ));
                    if rest.len() > FIRST_REST {
                        body.push(super::more(
                            "pack-rest-more",
                            self.pack.rest_open,
                            rest.len(),
                            FIRST_REST,
                            cx,
                            |d, cx| {
                                d.pack.rest_open = !d.pack.rest_open;
                                cx.notify();
                            },
                        ));
                    }
                    // The player's own Workshop mods: folded until asked for, never ticked.
                    let outside = of(Why::NotInPack);
                    let shown = match self.pack.outside_open {
                        true => outside.len(),
                        false => 0,
                    };
                    body.extend(self.pack_group(
                        theme,
                        say!("In your list, not in the pack"),
                        &outside,
                        shown,
                        cx,
                    ));
                    if !outside.is_empty() {
                        if self.pack.outside_open {
                            body.push(line(put(&say!(
                                "Workshop mods in your list that the pack does not hold: your own additions, or mods that left the pack before RimStack looked. They stay unless you tick them."
                            ))));
                        }
                        let said = match self.pack.outside_open {
                            true => put(&say!("Hide")),
                            false => put(&say!("Show")),
                        };
                        let toggle = cx.listener(|d, _, _, cx| {
                            d.pack.outside_open = !d.pack.outside_open;
                            cx.notify();
                        });
                        let button = Btn::new("pack-outside-more", said).on_click(toggle);
                        body.push(div().flex().child(button).into_any_element());
                    }
                    let applies = |p: &&Proposal| self.pack.applies(p);
                    let mut changes = look.proposals.iter().filter(applies).peekable();
                    if changes.peek().is_some() {
                        let makes = changes.any(|p| self.pack.ticked(p));
                        let apply = put(&say!("Apply"));
                        let tip = match self.list.action.subscribe {
                            true => say!(
                                "Makes the ticked changes in the load order, each mod placed where its category and rules put it, and subscribes in Steam to a ticked mod that is not installed. Changes left unticked are not asked again. Nothing reaches the game before Save."
                            ),
                            false => say!(
                                "Makes the ticked changes in the load order, each mod placed where its category and rules put it, and puts a ticked mod that is not installed on the download list. Changes left unticked are not asked again. Nothing reaches the game before Save."
                            ),
                        };
                        actions.1 += btn_width(window, theme, &apply, true, false);
                        actions.0.push(
                            Btn::new("pack-apply", apply)
                                .icon("check")
                                .tip(put(&tip))
                                .primary_if(makes)
                                .enabled(!self.pack.busy)
                                .on_click(cx.listener(|d, _, _, cx| d.apply_pack(cx)))
                                .into_any_element(),
                        );
                    }
                }
            }
            let check = put(&say!("Check now"));
            actions.1 += btn_width(window, theme, &check, true, false);
            actions.0.push(
                Btn::new("pack-check", check)
                    .icon("refresh-cw")
                    .primary_if(self.pack.look.is_none())
                    .enabled(!self.pack.busy)
                    .on_click(cx.listener(|d, _, _, cx| {
                        // What has not come is asked for again as well.
                        d.pack.subscribe_again_at = 0;
                        d.check_pack(From::Steam, cx);
                    }))
                    .into_any_element(),
            );
            let setup = put(&say!("Set up"));
            actions.1 += btn_width(window, theme, &setup, true, false) + theme::GAP * 2.;
            actions.0.push(
                Btn::new("pack-setup", setup)
                    .icon("settings")
                    .on_click(cx.listener(|d, _, _, cx| d.open_pack_setup(cx)))
                    .into_any_element(),
            );
        }
        let fold = cx.listener(|d, _, _, cx| d.fold("downloads-pack", cx));
        Card::new("pack", put(&say!("Modpack")))
            .note(note)
            .folds(self.is_folded("downloads-pack", false), fold)
            .actions(actions.0, actions.1)
            .body(body)
            .render(theme, Some((width, window)))
            .into_any_element()
    }
}

#[cfg(test)]
impl Downloads {
    /// Each proposal shown: its Workshop id, why, whether it is ticked and awaited. `None`
    /// until a look has come back.
    pub(super) fn pack_shown(&self) -> Option<Vec<(String, Why, bool, bool)>> {
        let Some(Ok(look)) = &self.pack.look else {
            return None;
        };
        let shown = |p: &Proposal| (p.workshop_id.clone(), p.why, self.pack.ticked(p), p.awaited);
        Some(look.proposals.iter().map(shown).collect())
    }

    pub(super) fn tick_in_pack(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.choose_in_pack(id, on, cx);
    }

    /// The wait after Steam was asked is over.
    pub(super) fn steam_may_be_asked_again(&mut self) {
        assert!(self.pack.subscribe_again_at > crate::workspace::now_secs());
        self.pack.subscribe_again_at = 0;
    }

    /// The lines the card says under its title, and whether it says it waits.
    pub(super) fn pack_said(&self) -> (Vec<String>, bool) {
        let from_steam = self.pack_from_steam();
        let said = self.pack.said.iter().chain(&from_steam);
        let said = said.map(|line| line.to_string()).collect();
        (said, self.pack.held.is_some())
    }

    /// Whether the card has an Apply button.
    pub(super) fn pack_applies(&self) -> bool {
        let Some(Ok(look)) = &self.pack.look else {
            return false;
        };
        look.proposals.iter().any(|p| self.pack.applies(p))
    }
}
