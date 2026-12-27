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
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful,
    Styled, Task, div, prelude::FluentBuilder,
};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::{say, say_n};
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
/// every how many it is asked again.
const ASK_IDLE: u32 = 5;
const ASK_AGAIN: u32 = 60;

/// What a look off the window's thread found.
#[derive(Default)]
struct Looked {
    running: bool,
    steam_at_work: bool,
    /// The list of the last start, where the game emptied the saved one since.
    emptied: Option<Vec<String>>,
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
    /// The player saw that mods will cause errors, and plays all the same.
    warned: bool,
    looks: u32,
    /// Looks in a row that found the same still to come, and that found nothing.
    same: u32,
    quiet: u32,
    steam_alone: u32,
    /// Mods came while it waited: they are read once more before the game starts.
    brought: bool,
    _looking: Task<()>,
}

impl Readying {
    fn new(step: Step, saves: bool, warned: bool, looking: Task<()>) -> Self {
        Self {
            for_what: Vec::new(),
            why: Vec::new(),
            step,
            saves,
            warned,
            looks: 0,
            same: 0,
            quiet: 0,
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
            updates: vec![String::new(); 12],
            new: vec![String::new(); 2],
            task: None,
            problem: None,
        };
        Self {
            for_what: coming.said(),
            why: vec![put(&slow(3))],
            looks: 2,
            ..Self::new(Step::Waits, false, false, Task::ready(()))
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
        let around = super::around::around(cx).read(cx);
        let by_hand = self.demo || self.hunt.active;
        if self.before_play || around.dirty || (by_hand && !around.in_the_way.is_empty()) {
            self.before_play = !self.before_play;
            self.emptied = None;
            cx.notify();
        } else if by_hand {
            self.play(cx);
        } else {
            self.get_ready(false, false, cx);
        }
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.close_box(cx);
        self.readying = None;
        self.game.update(cx, |game, cx| game.play(false, cx));
        cx.notify();
    }

    fn close_box(&mut self, cx: &mut Context<Self>) {
        self.before_play = false;
        self.emptied = None;
        cx.notify();
    }

    /// Steam is asked for what it has, and Play waits until it is there. `saves` the player's
    /// own changes as well; `warned` starts the game with mods that will cause errors.
    fn get_ready(&mut self, saves: bool, warned: bool, cx: &mut Context<Self>) {
        self.close_box(cx);
        self.downloads(cx).update(cx, |d, cx| d.hurry(cx));
        self.keep_looking(Step::Waits, saves, warned, cx);
    }

    fn keep_looking(&mut self, step: Step, saves: bool, warned: bool, cx: &mut Context<Self>) {
        let app = super::app(cx);
        let looking = cx.spawn(async move |shell, cx| {
            loop {
                let app = app.clone();
                let looked = crate::jobs::off_thread("before play", move || {
                    // Asked for the list, it would wait until the mods are read.
                    let read = app.library_if_read().is_some() && !app.reading_mods();
                    let emptied = (read && !saves).then(|| app.list_reset_by_game());
                    Looked {
                        running: app.game_running(),
                        steam_at_work: app.steam_at_work(),
                        emptied: emptied.flatten(),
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
        self.readying = Some(Readying::new(step, saves, warned, looking));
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
            self.start_saved(readying.warned, cx);
            return None;
        }
        let sorts = list.read(cx).sorts_itself();
        if sorts && list.read(cx).previewing() {
            // Taken as it stands, as Save takes it.
            mods.update(cx, |mods, cx| mods.keep_sort_shown(cx));
            readying.saves = true;
        }
        readying.looks += 1;
        if self.waits(readying, &looked, cx) {
            return Some(LOOK_EVERY);
        }
        readying.quiet += 1;
        if readying.looks > 1 && readying.quiet < QUIET_LOOKS {
            return Some(LOOK_EVERY);
        }
        if std::mem::take(&mut readying.brought) {
            // What came last is read as well.
            readying.quiet = 0;
            super::app(cx).rescan_soon();
            return Some(LOOK_EVERY);
        }
        let (_, _, unsaved, _) = list.read(cx).standing();
        if looked.emptied.is_some() || (unsaved && !readying.saves) {
            self.emptied = looked.emptied;
            self.before_play = true;
            return None;
        }
        readying.step = Step::Saves;
        mods.update(cx, |mods, cx| mods.sort_and_save(sorts, cx));
        if list.read(cx).saving() {
            return Some(LOOK_WHILE_SAVING);
        }
        self.start_saved(readying.warned, cx);
        None
    }

    /// Whether something is still to come or to be read, noted for the box to say. The box opens
    /// where that lasts, and again where something keeps it.
    fn waits(&mut self, readying: &mut Readying, looked: &Looked, cx: &mut Context<Self>) -> bool {
        let downloads = self.downloads(cx);
        let coming = downloads.update(cx, |d, cx| d.coming(cx));
        let steam = looked.steam_at_work && readying.steam_alone < STEAM_ALONE;
        let mut for_what = coming.said();
        {
            let list = self.sections.mods.read(cx).list.read(cx);
            for_what.extend(list.work_said());
            // While a sort is on show the changes on the disk wait, and Play does not.
            let changed = self.game.read(cx).mods_changed() && !list.previewing();
            let reads = changed || !list.is_read() || super::app(cx).reading_mods();
            if for_what.is_empty() && (reads || list.saving()) {
                for_what.push(put(&say!("Reading the mod folders…")));
            }
        }
        if for_what.is_empty() && steam {
            readying.steam_alone += 1;
            for_what.push(put(&say!("Steam is downloading for RimWorld…")));
        }
        readying.brought |= coming.brings() || steam;
        if for_what.is_empty() {
            return false;
        }
        readying.quiet = 0;
        readying.same = match readying.for_what == for_what {
            true => readying.same + 1,
            false => 0,
        };
        readying.for_what = for_what;
        let idle = !(looked.steam_at_work || coming.looking || coming.asking);
        let mut why: Vec<String> = coming.problem.iter().map(put).collect();
        let long = if idle { LONG_IDLE } else { LONG_AT_WORK };
        if coming.brings() && readying.same >= long {
            why.push(put(&slow((readying.same / 60) as usize)));
        }
        let stuck = readying.why.is_empty() && !why.is_empty();
        readying.why = why;
        if readying.looks == 2 || stuck {
            self.before_play = true;
        }
        if readying.looks.is_multiple_of(5) {
            downloads.update(cx, |d, cx| d.look_again(cx));
        }
        let asks = readying.same == ASK_IDLE || readying.same.is_multiple_of(ASK_AGAIN);
        if idle && coming.brings() && readying.same > 0 && asks {
            downloads.update(cx, |d, cx| d.hurry(cx));
        }
        true
    }

    /// The load order is as the game is to have it, or could not be saved: the Mods tab then says
    /// why.
    fn start_saved(&mut self, warned: bool, cx: &mut Context<Self>) {
        let unsaved = super::app(cx).session().is_dirty();
        let list = self.sections.mods.read(cx).list.read(cx);
        let (errors, sort_pending, _, _) = list.standing();
        if unsaved {
            self.close_box(cx);
            self.go(Section::Mods, cx);
        } else if warned || !(errors || sort_pending) {
            self.play(cx);
        } else {
            self.before_play = true;
        }
    }

    /// Goes on without what has not come. A list that is just being read, or that has changes of
    /// the player's own, is played as it is saved.
    fn play_now(&mut self, cx: &mut Context<Self>) {
        self.downloads(cx).update(cx, |d, cx| d.go_without(cx));
        self.close_box(cx);
        let mods = self.sections.mods.clone();
        let list = mods.read(cx).list.read(cx);
        let (sorts, free) = (list.sorts_itself(), !list.held() && list.files_read());
        let (_, _, unsaved, _) = list.standing();
        if sorts && free && !unsaved {
            mods.update(cx, |mods, cx| mods.sort_and_save(sorts, cx));
            self.keep_looking(Step::Saves, true, false, cx);
        } else {
            self.play(cx);
        }
    }

    pub(crate) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self.readying = None;
        self.close_box(cx);
    }

    fn save_and_play(&mut self, cx: &mut Context<Self>) {
        if !self.hunt.active {
            let warned = super::around::read(cx).errors;
            return self.get_ready(true, warned, cx);
        }
        self.close_box(cx);
        let game = self.game.downgrade();
        self.sections.mods.update(cx, |mods, cx| {
            mods.save(
                Some(Box::new(move |_, cx| {
                    let _ = game.update(cx, |game, cx| game.play(false, cx));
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
                    .count(crate::workspace::load_order::Side::Active);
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
            None => self.warning_box(cx),
        };
        Some(
            div()
                .id("before-play-scrim")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|shell, _, _, cx| shell.close_box(cx)),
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
        let ways: Vec<String> = cleared.into_iter().chain(around.in_the_way).collect();
        let demo = self.demo;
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
                .on_click(cx.listener(|shell, _, _, cx| shell.play(cx))),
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
