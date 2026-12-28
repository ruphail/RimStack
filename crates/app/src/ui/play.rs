//! Play: it waits until what Steam is bringing has come and the mods are read, sorts the load
//! order and saves it, and starts the game. What the player has to decide is asked in a box
//! below the button, which also says what is waited for.

use super::button::Btn;
use super::game::Told;
use super::notices;
use super::section::Section;
use super::shell::Shell;
use super::theme::{self, Theme};
use super::widgets::{TextSized, label, watched};
use crate::words::put;
use crate::workspace::load_order::Side;
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful,
    Styled, Task, div, prelude::FluentBuilder,
};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::rimworld::modsconfig;
use rimstack_core::{say, say_n};
use std::collections::HashSet;
use std::time::Duration;

const LOOK_EVERY: Duration = Duration::from_secs(1);

/// While the load order is being written.
const LOOK_WHILE_SAVING: Duration = Duration::from_millis(100);

/// After a wait, how many looks in a row find nothing more to come before the game starts: Steam
/// brings one mod after the other, and between two it is idle for a moment.
const QUIET_LOOKS: u32 = 5;

/// How many looks Play waits for Steam where nothing is known to come from it: it may be at
/// updates RimStack has not heard of, or at mods the load order does not have.
const STEAM_ALONE: u32 = 180;

/// After how many looks that found the same still to come the box says so: Steam idle, and at a
/// download that may be a large one.
const LONG_IDLE: u32 = 180;
const LONG_AT_WORK: u32 = 600;

/// After how many looks that found the same still to come an idle Steam is asked for it, and
/// after how many more it is asked again: twice as many each time.
const ASK_IDLE: u32 = 5;
const ASK_AGAIN: u32 = 60;

/// What a look off the window's thread found.
#[derive(Default)]
struct Looked {
    running: bool,
    steam_at_work: bool,
    /// The list of the last start, where the game emptied the saved one since.
    emptied: Option<Vec<String>>,
    /// ModsConfig.xml holds another list than the one last read or saved here.
    outside: bool,
    /// It was read with the mods, and cannot be read now.
    damaged: bool,
}

/// What the box said as the player chose to go on: the same is not asked once more.
#[derive(Default)]
struct Seen {
    /// The new errors, each by its own name.
    errors: HashSet<String>,
    sort: bool,
    /// The game emptied the saved list.
    emptied: bool,
    /// The mods or the list cannot be read.
    unreadable: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Waits,
    Saves,
}

/// Play was pressed, and the game is not started yet.
pub(crate) struct Readying {
    /// What is waited for, a line each, and why it does not come where that is known.
    for_what: Vec<String>,
    why: Vec<String>,
    step: Step,
    /// The player's own unsaved changes are saved as well.
    saves: bool,
    seen: Seen,
    /// The saved list is played as it is: nothing is sorted or saved, and asked only where the
    /// file is not as the player was told.
    as_saved: bool,
    /// ModsConfig.xml was found changed outside RimStack: what is asked then says so.
    outside: bool,
    /// Play now was pressed: what has not come is let go. What is here is still read, sorted,
    /// saved and asked about.
    now: bool,
    looks: u32,
    /// Those that found something still to come.
    waited: u32,
    /// Looks in a row that found the same still to come, those of them with Steam idle, and
    /// looks in a row that found nothing.
    same: u32,
    still: u32,
    quiet: u32,
    /// How many looks an idle Steam has until it is asked again.
    ask_at: u32,
    /// The box has opened to say what keeps it: once closed, it stays closed.
    told: bool,
    steam_alone: u32,
    /// Mods came while it waited: they are read once more before the game starts.
    brought: bool,
    _looking: Task<()>,
}

impl Readying {
    fn new(saves: bool, seen: Seen, looking: Task<()>) -> Self {
        Self {
            for_what: Vec::new(),
            why: Vec::new(),
            step: Step::Waits,
            saves,
            seen,
            as_saved: false,
            outside: false,
            now: false,
            looks: 0,
            waited: 0,
            same: 0,
            still: 0,
            quiet: 0,
            ask_at: ASK_IDLE,
            told: false,
            steam_alone: 0,
            brought: false,
            _looking: looking,
        }
    }

    /// It waits for longer than a moment: the button and the box say so.
    pub(crate) fn shown(&self) -> bool {
        self.looks > 1
    }

    /// For a picture: twelve updates and two mods to come, and Steam slow with them.
    pub(crate) fn made_up() -> Self {
        let coming = super::downloads::coming::Coming {
            looking: false,
            asking: false,
            held: false,
            updates: vec![String::new(); 12],
            new: vec![String::new(); 2],
            task: None,
            problem: None,
        };
        Self {
            for_what: coming.said(),
            why: vec![put(&slow(3))],
            looks: 2,
            ..Self::new(false, Seen::default(), Task::ready(()))
        }
    }
}

impl Shell {
    /// Starts the game once everything is ready for it. What needs the player's word first, as
    /// changes of their own that are not saved, opens the box.
    pub(crate) fn press_play(&mut self, cx: &mut Context<Self>) {
        let game = self.game.read(cx);
        if game.running() || game.starting() {
            return;
        }
        if let Some(readying) = &self.readying {
            if readying.shown() {
                self.before_play = !self.before_play;
                cx.notify();
            }
            return;
        }
        let open = self.before_play && self.box_asks(cx);
        // What is just being saved is waited for: it is asked about where it stays unsaved.
        let saving = self.sections.mods.read(cx).list.read(cx).saving();
        let around = super::around::around(cx).read(cx);
        let by_hand = self.demo || self.hunt.active;
        let asks = (around.dirty && !saving) || (by_hand && !around.in_the_way.is_empty());
        if open || asks {
            self.close_box(cx);
            self.before_play = !open;
        } else if by_hand {
            self.play(cx);
        } else {
            self.get_ready(false, Seen::default(), cx);
        }
    }

    /// There is something for the box to ask: what it opened for may be settled since.
    fn box_asks(&self, cx: &gpui::App) -> bool {
        let around = super::around::around(cx).read(cx);
        self.demo || self.emptied.is_some() || !around.in_the_way.is_empty()
    }

    /// What the box asked about may be settled elsewhere, as by a save: it closes then, and does
    /// not open by itself at the next change.
    pub(crate) fn settle_box(&mut self, cx: &mut Context<Self>) {
        if !super::around::around(cx).read(cx).dirty {
            self.written_outside = false;
        }
        if self.before_play && self.readying.is_none() && !self.box_asks(cx) {
            self.close_box(cx);
        }
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.close_box(cx);
        self.written_outside = false;
        self.readying = None;
        let round = self.hunt.active;
        self.game.update(cx, |game, cx| game.play(round, cx));
        cx.notify();
    }

    fn close_box(&mut self, cx: &mut Context<Self>) {
        self.before_play = false;
        self.emptied = None;
        cx.notify();
    }

    /// What the box says as it stands.
    fn seen(&self, cx: &gpui::App) -> Seen {
        let list = self.sections.mods.read(cx).list.read(cx);
        let (_, sort, _, _) = list.standing();
        Seen {
            errors: list.new_error_names(),
            sort,
            emptied: self.emptied.is_some(),
            unreadable: list.unreadable(),
        }
    }

    /// Steam is asked for what it has, and Play waits until it is there. `saves` the player's
    /// own changes as well; what they have `seen` in the box is not asked again.
    fn get_ready(&mut self, saves: bool, seen: Seen, cx: &mut Context<Self>) {
        self.close_box(cx);
        self.downloads(cx).update(cx, |d, cx| d.hurry(cx));
        let app = super::app(cx);
        let looking = cx.spawn(async move |shell, cx| {
            loop {
                let app = app.clone();
                let looked = crate::jobs::off_thread("before play", move || {
                    // Asked for the list, it would wait until the mods are read.
                    let mods = app.library_if_read().filter(|_| !app.reading_mods());
                    let read = mods.is_some_and(|mods| mods.is_ok());
                    let emptied = read.then(|| app.list_reset_by_game());
                    Looked {
                        running: app.game_running(),
                        steam_at_work: app.steam_at_work(),
                        emptied: emptied.flatten(),
                        outside: read && app.list_changed_outside() != 0,
                        damaged: read && app.mods_config_list().is_none(),
                    }
                });
                let looked = looked.await.unwrap_or_default();
                let next = shell.update(cx, |shell, cx| shell.look_if_ready(looked, cx));
                let Ok(Some(wait)) = next else {
                    return;
                };
                cx.background_executor().timer(wait).await;
            }
        });
        let mut readying = Readying::new(saves, seen, looking);
        // What could not be read may have been put right since.
        readying.brought = self.sections.mods.read(cx).list.read(cx).unreadable();
        self.readying = Some(readying);
        cx.notify();
    }

    /// How long until the next look; `None` once there is nothing left to look for.
    fn look_if_ready(&mut self, looked: Looked, cx: &mut Context<Self>) -> Option<Duration> {
        let mut readying = self.readying.take()?;
        let next = self.ready_yet(&mut readying, looked, cx);
        if next.is_some() {
            self.readying = Some(readying);
        }
        cx.notify();
        next
    }

    fn ready_yet(
        &mut self,
        readying: &mut Readying,
        looked: Looked,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        let game = self.game.read(cx);
        if looked.running || game.running() || game.starting() {
            self.close_box(cx);
            return None;
        }
        let mods = self.sections.mods.clone();
        let list = mods.read(cx).list.clone();
        if readying.step == Step::Saves {
            if list.read(cx).saving() {
                return Some(LOOK_WHILE_SAVING);
            }
            self.start_saved(&readying.seen, cx);
            return None;
        }
        let sorts = list.read(cx).sorts_itself();
        let takes_sort = (sorts || readying.saves) && !readying.as_saved;
        if takes_sort && list.read(cx).previewing() {
            // Taken as it stands and saved, as Save does it. Changes the player made before are
            // still asked about.
            let own = super::app(cx).session().is_dirty();
            mods.update(cx, |mods, cx| {
                mods.keep_sort_shown(cx);
                if !own {
                    mods.save(None, cx);
                }
            });
        }
        readying.looks += 1;
        if self.waits(readying, &looked, cx) {
            return Some(LOOK_EVERY);
        }
        readying.quiet += 1;
        if readying.looks > 1 && readying.quiet < QUIET_LOOKS && !readying.now {
            return Some(LOOK_EVERY);
        }
        let (_, _, unsaved, _) = list.read(cx).standing();
        // A save that is due says by itself what became of the file since.
        let saves = unsaved && readying.saves;
        if std::mem::take(&mut readying.brought) || (looked.damaged && !saves) {
            // What came last is read as well. Of a damaged file the list tells then.
            readying.quiet = 0;
            super::app(cx).rescan_soon();
            return Some(LOOK_EVERY);
        }
        let seen = &readying.seen;
        let emptied = looked.emptied.is_some() && !seen.emptied && !saves;
        let lost = emptied || (list.read(cx).unreadable() && !seen.unreadable);
        if readying.as_saved && !looked.outside && !lost {
            self.play(cx);
            return None;
        }
        if looked.outside && !saves {
            // From here on the file's list is the saved one, and the one shown here a change of
            // it: the next look asks. Where none is shown the file's is taken.
            let none = list.read(cx).count(Side::Active) == 0;
            mods.update(cx, |mods, cx| mods.keep_file(none, cx));
            readying.outside = true;
            readying.as_saved = false;
            readying.saves = false;
            readying.quiet = QUIET_LOOKS;
            return Some(LOOK_EVERY);
        }
        if lost || (unsaved && !readying.saves) {
            self.emptied = looked.emptied;
            self.written_outside |= readying.outside;
            self.before_play = true;
            return None;
        }
        if sorts {
            // Mods that joined since the files were read: theirs give rules as well.
            mods.update(cx, |mods, cx| mods.read_files(cx));
            if !list.read(cx).is_read() {
                return Some(LOOK_EVERY);
            }
        }
        readying.step = Step::Saves;
        mods.update(cx, |mods, cx| mods.sort_and_save(sorts, cx));
        if list.read(cx).saving() {
            return Some(LOOK_WHILE_SAVING);
        }
        self.start_saved(&readying.seen, cx);
        None
    }

    /// Whether something is still to come or to be read, noted for the box to say. The box opens
    /// where that lasts, and again where something keeps it.
    fn waits(&mut self, readying: &mut Readying, looked: &Looked, cx: &mut Context<Self>) -> bool {
        let downloads = self.downloads(cx);
        let now = readying.now;
        let mut coming = downloads.update(cx, |d, cx| d.coming(cx));
        // A look that does not end keeps nobody.
        coming.looking &= readying.same < LONG_IDLE;
        // Steam may be at what Play went on without: others are waited for once heard of.
        let most = match downloads.read(cx).goes_without() {
            true => QUIET_LOOKS,
            false => STEAM_ALONE,
        };
        let steam = looked.steam_at_work && !now && readying.steam_alone < most;
        let mut for_what = match now {
            true => coming.held_said(),
            false => coming.said(),
        };
        {
            let list = self.sections.mods.read(cx).list.read(cx);
            for_what.extend(list.work_said());
            // While a sort is on show the changes on the disk wait, and Play does not.
            let changed = !now && self.game.read(cx).mods_changed() && !list.previewing();
            let reads = changed || !list.is_read() || super::app(cx).reading_mods();
            if for_what.is_empty() && (reads || list.saving()) {
                for_what.push(put(&say!("Reading the mod folders…")));
            }
        }
        if for_what.is_empty() && steam {
            readying.steam_alone += 1;
            if readying.steam_alone == 1 {
                // An update RimStack has not heard of yet is waited for by name once it has.
                downloads.update(cx, |d, cx| d.hear_of_updates(cx));
            }
            for_what.push(put(&say!("Steam is downloading for RimWorld…")));
        }
        readying.brought |= !now && (coming.brings() || steam);
        if for_what.is_empty() {
            return false;
        }
        readying.quiet = 0;
        readying.waited += 1;
        readying.same = match readying.for_what == for_what {
            true => readying.same + 1,
            false => 0,
        };
        readying.still = match readying.same == 0 || looked.steam_at_work {
            true => 0,
            false => readying.still + 1,
        };
        readying.for_what = for_what;
        let from_steam = !now && !(coming.updates.is_empty() && coming.new.is_empty());
        let mut why: Vec<String> = Vec::new();
        if from_steam {
            why.extend(coming.problem.iter().map(put));
            let nothing = match readying.still >= LONG_IDLE {
                true => Some(readying.still),
                false => (readying.same >= LONG_AT_WORK).then_some(readying.same),
            };
            why.extend(nothing.map(|looks| put(&slow((looks / 60) as usize))));
        }
        let stuck = !readying.told && !why.is_empty();
        readying.told |= stuck;
        readying.why = why;
        if readying.waited == 2 || stuck {
            self.before_play = true;
        }
        if readying.looks.is_multiple_of(5) {
            downloads.update(cx, |d, cx| d.look_again(cx));
        }
        if readying.same == 0 {
            readying.ask_at = ASK_IDLE;
        }
        let at_it = looked.steam_at_work || coming.looking || coming.asking;
        let idle = !at_it && coming.task.is_none();
        if from_steam && idle && readying.still >= readying.ask_at {
            readying.ask_at = (readying.still * 2).max(ASK_AGAIN);
            downloads.update(cx, |d, cx| d.hurry(cx));
        }
        true
    }

    /// The load order is as the game is to have it, or could not be saved: the Mods tab then says
    /// why. Changed again while it was written, it is asked about as any change.
    fn start_saved(&mut self, seen: &Seen, cx: &mut Context<Self>) {
        let mods = self.sections.mods.read(cx);
        let list = mods.list.read(cx);
        let (_, sort_pending, unsaved, _) = list.standing();
        let failed = unsaved && mods.save_failed();
        let new = !list.new_error_names().is_subset(&seen.errors);
        if failed {
            self.close_box(cx);
            self.go(Section::Mods, cx);
        } else if unsaved || new || (sort_pending && !seen.sort) {
            self.before_play = true;
        } else {
            self.play(cx);
        }
    }

    /// Goes on without what has not come: mods that are being read are still waited for. Pressed
    /// once more it starts the game at once, with the list as it is saved.
    fn play_now(&mut self, cx: &mut Context<Self>) {
        self.downloads(cx).update(cx, |d, cx| d.go_without(cx));
        if self.readying.as_ref().is_none_or(|readying| readying.now) {
            return self.play(cx);
        }
        self.close_box(cx);
        if let Some(readying) = &mut self.readying {
            readying.now = true;
        }
    }

    /// The list in ModsConfig.xml, the saved one by now, in place of the one shown here: sorted
    /// and played as any other.
    fn play_file(&mut self, cx: &mut Context<Self>) {
        let seen = self.seen(cx);
        let mods = self.sections.mods.clone();
        mods.update(cx, |mods, cx| mods.discard_changes(cx));
        self.get_ready(false, seen, cx);
    }

    /// Goes on with what the box says; what came up since is waited for and asked about all the
    /// same. `as_saved` plays the saved list, whatever the player changed since.
    fn play_anyway(&mut self, as_saved: bool, cx: &mut Context<Self>) {
        let seen = self.seen(cx);
        self.get_ready(false, seen, cx);
        if let Some(readying) = &mut self.readying {
            readying.as_saved = as_saved;
        }
    }

    pub(crate) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self.readying = None;
        self.close_box(cx);
    }

    fn save_and_play(&mut self, cx: &mut Context<Self>) {
        if !self.hunt.active {
            let seen = self.seen(cx);
            return self.get_ready(true, seen, cx);
        }
        self.close_box(cx);
        let game = self.game.downgrade();
        self.sections.mods.update(cx, |mods, cx| {
            mods.save(
                Some(Box::new(move |_, cx| {
                    let _ = game.update(cx, |game, cx| game.play(true, cx));
                })),
                cx,
            )
        });
    }

    pub(crate) fn heard_game(&mut self, told: &Told, cx: &mut Context<Self>) {
        match told {
            Told::ResetByGame(ids) => {
                let said = cleared_said(ids.len());
                let (ids, mods) = (ids.clone(), self.sections.mods.downgrade());
                notices::offer(
                    put(&said),
                    put(&say!("Restore last list")),
                    move |_, cx| {
                        let ids = ids.clone();
                        let _ = mods.update(cx, |mods, cx| mods.use_list(ids, cx));
                    },
                    cx,
                );
            }
            Told::WrittenOutside(ids) => {
                let here = self
                    .sections
                    .mods
                    .read(cx)
                    .list
                    .read(cx)
                    .count(Side::Active);
                let said = say_n!(
                    ids.len(),
                    "ModsConfig.xml changed outside RimStack. It now lists {} mod. Your list has {}.",
                    "ModsConfig.xml changed outside RimStack. It now lists {} mods. Your list has {}.",
                    here
                );
                let mods = self.sections.mods.downgrade();
                notices::offer(
                    put(&said),
                    put(&say!("Use file version")),
                    move |_, cx| {
                        let _ = mods.update(cx, |mods, cx| mods.keep_file(true, cx));
                    },
                    cx,
                );
            }
            Told::NotStarted(why) => notices::say(why.clone(), notices::Tone::Err, cx),
        }
    }

    /// The box below Play: what it waits for, or what it asks before the game starts.
    pub(crate) fn before_play_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.before_play {
            return None;
        }
        let popup = match &self.readying {
            Some(readying) => Self::waiting_box(readying, cx),
            None if !self.box_asks(cx) => return None,
            None => self.warning_box(cx),
        };
        Some(
            div()
                .id("before-play-scrim")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|shell, _, _, cx| {
                        // Play's button lies below: the same press is not to open the box again.
                        cx.stop_propagation();
                        shell.close_box(cx);
                    }),
                )
                .child(popup)
                .into_any_element(),
        )
    }

    fn waiting_box(readying: &Readying, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.global::<Theme>().clone();
        let c = theme.colours;
        let coming = readying.for_what.iter().map(|said| (c.accent, said));
        let kept = readying.why.iter().map(|said| (c.warn, said));
        popup(&theme, put(&say!("RimWorld starts once this is done")))
            .children(coming.chain(kept).map(|(dot, said)| way(&theme, dot, said)))
            .child(
                Btn::new("play-now", put(&say!("Play now")))
                    .fill()
                    .tip(put(&say!("Starts RimWorld without what has not come yet.")))
                    .on_click(cx.listener(|shell, _, _, cx| shell.play_now(cx))),
            )
            .child(
                Btn::new("stop-waiting", put(&say!("Stop waiting")))
                    .fill()
                    .on_click(cx.listener(|shell, _, _, cx| shell.stop_waiting(cx))),
            )
    }

    fn warning_box(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.global::<Theme>().clone();
        let c = theme.colours;
        let around = super::around::read(cx);
        let (errors, sort_pending, dirty) = (around.errors, around.sort_pending, around.dirty);
        let emptied = self.emptied.clone();
        let cleared = emptied.as_ref().map(|ids| put(&cleared_said(ids.len())));
        let demo = self.demo;
        let by_hand = demo || self.hunt.active;
        // A round of the search is played with its own list.
        let offers_file = self.written_outside && dirty && emptied.is_none() && !by_hand;
        let changed = offers_file.then(|| crate::words::said_of(&modsconfig::changed_outside()));
        let asked = cleared.into_iter().chain(changed);
        let ways: Vec<String> = asked.chain(around.in_the_way).collect();
        popup(&theme, put(&say!("Before you play")))
            .children(ways.iter().map(|said| way(&theme, c.warn, said)))
            .when_some(emptied, |d, ids| {
                d.child(
                    Btn::new("restore-last-list", put(&say!("Restore last list")))
                        .primary()
                        .fill()
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.close_box(cx);
                            let ids = ids.clone();
                            shell.sections.mods.update(cx, |mods, cx| mods.use_list(ids, cx));
                        })),
                )
            })
            .when(dirty, |d| {
                d.child(
                    Btn::new("save-and-play", put(&say!("Save and play")))
                        .primary()
                        .fill()
                        .on_click(cx.listener(|shell, _, _, cx| shell.save_and_play(cx))),
                )
            })
            .when(offers_file, |d| {
                d.child(
                    Btn::new("play-file", put(&say!("Use file version")))
                        .fill()
                        .on_click(cx.listener(|shell, _, _, cx| shell.play_file(cx))),
                )
            })
            .when(sort_pending && !demo, |d| {
                d.child(
                    Btn::new("sort-first", put(&say!("Sort first")))
                        .icon("arrow-up-down")
                        .fill()
                        .tip(put(&say!("Preview the new load order. Click Apply to reorder mods, then Save to update RimWorld.")))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.close_box(cx);
                            shell.go(Section::Mods, cx);
                            shell.sections.mods.update(cx, |mods, cx| mods.preview_sort(cx));
                        })),
                )
            })
            .when(errors, |d| {
                d.child(
                    Btn::new("show-problems", put(&say!("Show problems")))
                        .fill()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.close_box(cx);
                            shell.go(Section::Mods, cx);
                            shell.sections.mods.update(cx, |mods, cx| mods.open_problems(cx));
                        })),
                )
            })
            .when(!demo && !self.hunt.active, |d| {
                d.child(
                    Btn::new("find-broken-play", put(&say!("Find the broken mod")))
                        .icon("search")
                        .fill()
                        .on_click(cx.listener(|shell, _, _, cx| shell.start_hunt(Vec::new(), cx))),
                )
            })
            .child(
                Btn::new(
                    "play-anyway",
                    match dirty {
                        true => put(&say!("Play with the saved list")),
                        false => put(&say!("Play anyway")),
                    },
                )
                .fill()
                .on_click(cx.listener(move |shell, _, _, cx| match by_hand {
                    true => shell.play(cx),
                    false => shell.play_anyway(dirty, cx),
                })),
            )
    }
}

fn slow(minutes: usize) -> Sentence {
    say_n!(
        minutes,
        "Steam has brought nothing for {} minute",
        "Steam has brought nothing for {} minutes"
    )
}

fn cleared_said(mods: usize) -> Sentence {
    say_n!(
        mods,
        "RimWorld cleared the mod list. The last launch from RimStack used {} mod.",
        "RimWorld cleared the mod list. The last launch from RimStack used {} mods."
    )
}

fn popup(theme: &Theme, title: String) -> Stateful<Div> {
    let c = theme.colours;
    div()
        .id("before-play")
        .absolute()
        .top(theme.top_bar() - theme::GAP_SMALL)
        .right(theme::GAP_CARD)
        .w(theme.sized(320.))
        .flex()
        .flex_col()
        .gap(theme::GAP)
        .p(theme::GAP_LARGE)
        .rounded(theme::CORNER_LARGE)
        .bg(c.bar)
        .border_1()
        .border_color(c.line)
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label(theme, theme.title(), c.ink, title).font_weight(theme.semibold))
}

/// A line of the box, behind a dot of the colour `dot`.
fn way(theme: &Theme, dot: Hsla, said: &str) -> Div {
    div()
        .flex()
        .items_start()
        .gap(theme::GAP)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(theme.line(theme.body()))
                .child(div().size(theme.dot()).rounded_full().bg(dot)),
        )
        .child(watched(
            div()
                .flex_1()
                .min_w_0()
                .sized_text(theme, theme.body())
                .text_color(theme.colours.ink2),
            said.to_string().into(),
            said.to_string(),
            true,
        ))
}
