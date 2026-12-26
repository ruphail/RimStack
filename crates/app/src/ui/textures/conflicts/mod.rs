//! The textures the active mods share, every version of one laid out to compare: the left pane
//! finds, the rest of the window compares.

mod actions;
mod caption;
mod finished;
mod full;
mod keys;
mod mods_list;
mod overview;
mod pane;
mod reset;
pub mod surface;
mod tile;
mod tree;
pub mod two;

use crate::changes::Changes;
use crate::ui::rows::Scrolling;
use crate::ui::text_field::{Edited, TextField};
use crate::ui::theme::Theme;
use crate::workspace::textures::Row;
use crate::workspace::textures::conflict_list::{ConflictList, Counts, Filters, Mode};
use gpui::{
    AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, Styled, Window, div,
};
use rimstack_core::mods::library::ModId;
use std::collections::BTreeSet;
use std::rc::Rc;

const READS: Changes = Changes::LIBRARY
    .or(Changes::TEXTURES)
    .or(Changes::LOAD_ORDER)
    .or(Changes::LANGUAGE);

pub use crate::workspace::textures::conflict_list::Narrow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browse {
    Folders,
    Mods,
}

/// The Files pane was asked for, from the switch at the top of this one.
pub struct ShowFiles;

impl EventEmitter<ShowFiles> for ConflictsView {}

pub struct ConflictsView {
    unseen: crate::ui::section::Unseen,
    pub(crate) mode: Mode,
    pub(crate) narrow: Narrow,
    pub(crate) filters: Filters,
    pub(crate) browse: Browse,
    list: Option<std::sync::Arc<ConflictList>>,
    reading: crate::jobs::Lane,
    /// Read again once shown.
    stale: bool,
    /// By texture and version, once read: whether it is faint.
    pub(super) faint: Option<Rc<Vec<Vec<bool>>>>,
    measuring: crate::jobs::Lane,
    listed: Rc<[usize]>,
    counts: Counts,
    rows: Rc<Vec<Row>>,
    closed: BTreeSet<String>,
    /// The place in `listed` looked at.
    pub(crate) chosen: usize,
    /// The mod whose pairs the mods list shows under it.
    opened_mod: Option<ModId>,
    filter: Entity<TextField>,
    scroll: Scrolling,
    mods_scroll: Scrolling,
    thumbs: crate::ui::thumbs::Shared,
    setting_aside: bool,
    pub(crate) survey: surface::Survey,
    drawing: crate::jobs::Lane,
    caption_height: std::cell::Cell<Pixels>,
    acting: bool,
    /// Every texture listed is reviewed: said in place of the surface.
    done: bool,
    /// The entry to look at once the list is read again.
    want: Option<String>,
    last_undo: Option<crate::workspace::textures::conflict_list::Undo>,
    /// A change of many textures, waiting to be confirmed.
    asking: Option<reset::Asking>,
    pub(crate) look: two::Look,
    /// Where the wipe cuts, as a share of the width.
    cut: f32,
    difference: two::Read,
    differing: crate::jobs::Lane,
    focus: gpui::FocusHandle,
    full: bool,
    /// The side of a set full screen shows alone, opened from its tile.
    full_member: Option<usize>,
    /// Full screen shows every mod's version side by side, not the focused one alone.
    full_side_by_side: bool,
    /// Chosen by scrolling in full screen; else the largest whole zoom that fits.
    full_zoom: Option<f32>,
    full_room: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    full_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// Asked for a picture: full screen once the versions are drawn.
    full_once_drawn: bool,
    /// F held: the version in use shown in place of the focused one.
    blink: bool,
    /// The mod whose version is focused, kept across textures where it has one.
    focus_owner: Option<String>,
    /// Shown again: the keys come here once drawn.
    claim_keys: bool,
    shown: bool,
    overview: bool,
    overview_width: std::rc::Rc<std::cell::Cell<Pixels>>,
    overview_scroll: Scrolling,
}

impl ConflictsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let theme = cx.global::<Theme>().clone();
        let filter = cx.new(|cx| TextField::new(theme.body(), cx));
        cx.subscribe(&filter, |view, field, _: &Edited, cx| {
            let mut filters = view.filters.clone();
            filters.text = field.read(cx).text().to_string();
            view.set_filters(filters, cx);
        })
        .detach();
        let mut view = Self {
            unseen: crate::ui::section::Unseen::default(),
            mode: Mode::Mods,
            narrow: Narrow::Everything,
            filters: Filters::default(),
            browse: Browse::Folders,
            list: None,
            reading: crate::jobs::Lane::default(),
            stale: true,
            faint: None,
            measuring: crate::jobs::Lane::default(),
            listed: Rc::new([]),
            counts: Counts::default(),
            rows: Rc::default(),
            closed: BTreeSet::new(),
            chosen: 0,
            opened_mod: None,
            filter,
            scroll: Scrolling::default(),
            mods_scroll: Scrolling::default(),
            thumbs: crate::ui::thumbs::Shared::default(),
            setting_aside: false,
            survey: surface::Survey::default(),
            drawing: crate::jobs::Lane::default(),
            caption_height: std::cell::Cell::new(Pixels::ZERO),
            acting: false,
            done: false,
            want: None,
            last_undo: None,
            asking: None,
            look: two::Look::Survey,
            cut: 0.5,
            difference: None,
            differing: crate::jobs::Lane::default(),
            focus: cx.focus_handle(),
            full: false,
            full_member: None,
            full_side_by_side: false,
            full_zoom: None,
            full_room: std::rc::Rc::default(),
            full_bounds: std::rc::Rc::default(),
            full_once_drawn: false,
            blink: false,
            focus_owner: None,
            claim_keys: false,
            shown: false,
            overview: false,
            overview_width: std::rc::Rc::default(),
            overview_scroll: Scrolling::default(),
        };
        view.unseen.shown(false);
        crate::ui::hear(cx, READS, Self::heard);
        view
    }

    fn heard(&mut self, changes: Changes, cx: &mut Context<Self>) {
        let Some(changes) = self.unseen.pass(changes) else {
            return;
        };
        if changes.contains(Changes::LIBRARY | Changes::TEXTURES | Changes::LOAD_ORDER) {
            self.stale = true;
            self.read(cx);
        }
        cx.notify();
    }

    /// Shown when the Textures tab is and shows this pane.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if let Some(missed) = self.unseen.shown(shown) {
            self.heard(missed, cx);
        }
        if shown && !self.shown {
            self.claim_keys = true;
        }
        self.shown = shown;
        if shown {
            self.read(cx);
        }
    }

    pub fn show(&mut self, mode: Mode, narrow: Narrow, cx: &mut Context<Self>) {
        if mode != self.mode {
            self.stale = true;
        }
        (self.mode, self.narrow) = (mode, narrow);
        self.relist();
        self.follow(cx);
        self.read(cx);
        cx.notify();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if !self.stale {
            return;
        }
        self.stale = false;
        let (app, mode) = (crate::ui::app(cx), self.mode);
        let first = self.list.is_none();
        self.reading.run(
            "texture conflicts",
            cx,
            move |_| {
                if first {
                    app.forget_drawn();
                }
                app.texture_conflicts(mode)
            },
            |view, list, cx| {
                let renewed = view
                    .list
                    .as_ref()
                    .is_some_and(|l| Some(l.as_ref()) != list.as_ref());
                view.list = list.map(std::sync::Arc::new);
                if renewed {
                    view.faint = None;
                    crate::ui::thumbs::renew(&view.thumbs, cx);
                }
                view.relist();
                view.follow(cx);
                if view.faint.is_none() {
                    view.measure(cx);
                }
                cx.notify();
            },
        );
    }

    /// Reads how opaque every version is, for "Low opacity".
    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.list.clone() else {
            return;
        };
        self.faint = None;
        let app = crate::ui::app(cx);
        self.measuring.run(
            "texture opacity",
            cx,
            move |_| app.faint_in(&list),
            |view, faint, cx| {
                view.faint = Some(Rc::new(faint));
                view.relist();
                cx.notify();
            },
        );
    }

    fn relist(&mut self) {
        let Some(list) = self.list.clone() else {
            (self.listed, self.rows, self.counts) = (Rc::new([]), Rc::default(), Counts::default());
            return;
        };
        let faint = self.faint.clone();
        let faint = move |t: usize, v: usize| faint.as_ref().map(|f| f[t][v]);
        let was = self
            .survey
            .of
            .as_ref()
            .and_then(|(e, l)| Some(l.entries.get(*e)?.item.key.clone()));
        let looked_at = self.want.take().or(was);
        if list.brought_back.is_empty() {
            self.filters.restored = false;
        }
        self.listed = list.listed(self.narrow, &self.filters, &faint).into();
        self.counts = list.counts(self.narrow, &self.filters, &faint);
        let names: Vec<String> = self
            .listed
            .iter()
            .map(|&e| tree::name_of(&list, e))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.rows = Rc::new(crate::workspace::textures::rows_of(&names, &self.closed));
        let place = |key: &String| {
            self.listed
                .iter()
                .position(|&e| &list.entries[e].item.key == key)
        };
        self.chosen = looked_at
            .as_ref()
            .and_then(place)
            .unwrap_or(self.chosen.min(self.listed.len().saturating_sub(1)));
    }

    pub fn list(&self) -> Option<&std::sync::Arc<ConflictList>> {
        self.list.as_ref()
    }

    /// The entries listed, by their place in the list read: both views move through exactly
    /// these.
    pub fn listed(&self) -> &[usize] {
        &self.listed
    }

    pub fn set_filters(&mut self, filters: Filters, cx: &mut Context<Self>) {
        if filters == self.filters {
            return;
        }
        self.done = false;
        self.asking = None;
        self.filters = filters;
        self.relist();
        self.follow(cx);
        cx.notify();
    }

    /// Lists only the textures holding a file Steam put back, in the mode that lists them, or all
    /// again.
    pub fn show_brought_back(&mut self, cx: &mut Context<Self>) {
        self.done = false;
        self.asking = None;
        self.filters.restored = !self.filters.restored;
        let elsewhere = self.list.as_ref().is_some_and(|l| l.brought_back_here == 0);
        if self.filters.restored && elsewhere {
            let other = match self.mode {
                Mode::Vanilla => Mode::Mods,
                Mode::Mods => Mode::Vanilla,
            };
            self.show(other, Narrow::Everything, cx);
            return;
        }
        if self.filters.restored {
            self.narrow = Narrow::Everything;
        }
        self.relist();
        self.follow(cx);
        cx.notify();
    }

    pub fn narrow_to(&mut self, narrow: Narrow, cx: &mut Context<Self>) {
        self.done = false;
        self.asking = None;
        self.narrow = narrow;
        self.relist();
        self.follow(cx);
        cx.notify();
    }

    fn set_browse(&mut self, browse: Browse, cx: &mut Context<Self>) {
        self.browse = browse;
        cx.notify();
    }

    fn fold(&mut self, folder: &str, cx: &mut Context<Self>) {
        if !self.closed.remove(folder) {
            self.closed.insert(folder.to_string());
        }
        self.relist();
        cx.notify();
    }

    pub(crate) fn look_at(&mut self, place: usize, cx: &mut Context<Self>) {
        self.done = false;
        self.asking = None;
        self.chosen = place;
        self.follow(cx);
        cx.notify();
    }

    /// Sets aside again the files Steam put back.
    pub fn set_aside_again(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.list.clone() else {
            return;
        };
        if self.setting_aside || list.brought_back.is_empty() {
            return;
        }
        self.setting_aside = true;
        let app = crate::ui::app(cx);
        let files = list.brought_back.clone();
        crate::jobs::run(
            "set aside again",
            cx,
            move || {
                let done = app.set_aside_again(&files);
                app.textures_changed();
                done
            },
            |view: &mut Self, done, cx| {
                view.setting_aside = false;
                if let Err(problem) = done {
                    let said = crate::words::said_of(&problem);
                    crate::ui::notices::say(said, crate::ui::notices::Tone::Err, cx);
                }
                cx.notify();
            },
        );
    }

    fn side_width(theme: &Theme, window: &Window) -> Pixels {
        crate::ui::divider::SidePane::within(
            crate::ui::divider::SidePane::first(theme),
            window.viewport_size().width,
        )
    }
}

impl Render for ConflictsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let c = &theme.colours;
        if std::mem::take(&mut self.claim_keys) {
            cx.defer_in(window, |view, window, cx| view.take_keys(window, cx));
        }
        let full = self.full(&theme, cx);
        let root = div()
            .id("texture-conflicts")
            .track_focus(&self.focus)
            .key_context("TextureConflicts")
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    if !view.filter.read(cx).is_focused(window) {
                        window.focus(&view.focus, cx);
                    }
                }),
            )
            .relative()
            .flex()
            .size_full();
        if let Some(full) = full {
            return root.child(full);
        }
        root.child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(Self::side_width(&theme, window))
                .h_full()
                .bg(c.panel)
                .border_r_1()
                .border_color(c.edge)
                .child(self.finding(&theme, window, cx))
                .child(match self.browse {
                    Browse::Folders => self.tree(&theme, cx),
                    Browse::Mods => self.mods_list(&theme, window, cx),
                }),
        )
        .child(self.surface(&theme, window, cx))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod actions_tests;
#[cfg(all(test, target_os = "linux"))]
mod focus_tests;
#[cfg(all(test, target_os = "linux"))]
mod keys_tests;
#[cfg(all(test, target_os = "linux"))]
mod scenes_tests;
#[cfg(all(test, target_os = "linux"))]
mod surface_tests;
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests;
