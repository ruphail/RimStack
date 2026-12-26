//! What is done with the texture looked at: keep what the game uses, use another version, or
//! prefer one mod over another everywhere; each undone on its own.

use super::ConflictsView;
use super::reset::Asking;
use crate::ui::button::Btn;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, label};
use crate::words::put;
use crate::workspace::textures::conflict_list::{
    ByReview, ConflictList, Planned, State, Undo, Used,
};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::versions::{self, Owner, Refused};
use rimstack_core::{say, say_n};
use std::rc::Rc;

/// Every texture a preference would change, before anything is renamed.
pub(super) struct Preferring {
    pub winner: String,
    /// `None` when every other version gives way.
    pub loser: Option<String>,
    pub planned: Rc<Vec<Planned>>,
    /// The list the plan was made from, which its places point into.
    pub list: std::sync::Arc<ConflictList>,
}

impl ConflictsView {
    pub(super) fn looked_at(&self) -> Option<(std::sync::Arc<ConflictList>, usize)> {
        Some((self.list.clone()?, self.entry()?))
    }

    /// The next entry listed not reviewed yet, after the one looked at.
    fn next_to_review(&self, list: &ConflictList) -> Option<String> {
        let count = self.listed.len();
        (1..count)
            .map(|step| self.listed[(self.chosen + step) % count])
            .find(|&e| !list.entries[e].state.is_reviewed())
            .map(|e| list.entries[e].item.key.clone())
    }

    /// After an action: the next entry to review, or the list is done; after one decided again,
    /// or among the reviewed, the next listed.
    fn move_on(&mut self, list: &ConflictList, again: bool) {
        if again || self.filters.by_review == ByReview::Reviewed {
            let next = self.listed.get(self.chosen + 1);
            self.want = next.map(|&e| list.entries[e].item.key.clone());
            return;
        }
        match self.next_to_review(list) {
            Some(key) => self.want = Some(key),
            None => self.done = true,
        }
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn undo_ready(&self) -> bool {
        self.last_undo.is_some()
    }

    pub(crate) fn focus_on(&mut self, owner: &str, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at() else {
            return;
        };
        let column = Self::columns(&list, entry)
            .into_iter()
            .find(|&o| list.owner(o).key == owner);
        if let Some(column) = column {
            self.focus_mod(column, cx);
        }
    }

    pub fn keep_current(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.entry() {
            self.keep(vec![entry], say!("Kept current version"), cx);
        }
    }

    /// Every texture listed and not yet reviewed, as it is now.
    pub(super) fn to_keep(&self) -> Vec<usize> {
        let Some(list) = &self.list else {
            return Vec::new();
        };
        let listed = self.listed.iter().copied();
        listed
            .filter(|&e| !list.entries[e].state.is_reviewed())
            .collect()
    }

    pub fn keep_listed(&mut self, cx: &mut Context<Self>) {
        let entries = self.to_keep();
        let said = say_n!(
            entries.len(),
            "Kept current version of {} texture",
            "Kept current versions of {} textures"
        );
        self.keep(entries, said, cx);
    }

    fn keep(&mut self, entries: Vec<usize>, said: Sentence, cx: &mut Context<Self>) {
        let Some(list) = self
            .list
            .clone()
            .filter(|_| !self.acting && !entries.is_empty())
        else {
            return;
        };
        self.acting = true;
        let again = entries.len() == 1 && list.entries[entries[0]].state.is_reviewed();
        let app = crate::ui::app(cx);
        let held = list.clone();
        let keys: Vec<String> = entries
            .iter()
            .map(|&e| list.entries[e].item.key.clone())
            .collect();
        crate::jobs::run(
            "keep textures",
            cx,
            move || app.keep_current(&held, &entries),
            move |view: &mut Self, kept, cx| {
                view.acting = false;
                match kept {
                    Ok((undo, marked)) => {
                        let mut list = view.list.clone().unwrap_or(list);
                        let changed = std::sync::Arc::make_mut(&mut list);
                        for now in changed.entries.iter_mut() {
                            let Some(at) = keys.iter().position(|k| *k == now.item.key) else {
                                continue;
                            };
                            if !now.state.is_reviewed() {
                                changed.reviewed += 1;
                            }
                            now.state = State::Reviewed(marked[at].clone());
                        }
                        view.list = Some(list.clone());
                        view.move_on(&list, again);
                        view.relist();
                        view.follow(cx);
                        view.offer_undo(said, undo, cx);
                    }
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    /// Marks the texture looked at not reviewed, and stays on it while it is listed.
    pub fn review_again(&mut self, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at().filter(|_| !self.acting) else {
            return;
        };
        if !list.entries[entry].state.is_reviewed() {
            return;
        }
        self.acting = true;
        let app = crate::ui::app(cx);
        let held = list.clone();
        let key = list.entries[entry].item.key.clone();
        crate::jobs::run(
            "review texture again",
            cx,
            move || app.forget_reviews(&held, &[entry]),
            move |view: &mut Self, forgot, cx| {
                view.acting = false;
                match forgot {
                    Ok(undo) => {
                        let mut list = view.list.clone().unwrap_or(list);
                        let changed = std::sync::Arc::make_mut(&mut list);
                        let now = changed.entries.iter_mut().find(|e| e.item.key == key);
                        if let Some(now) = now.filter(|e| e.state.is_reviewed()) {
                            now.state = State::New;
                            changed.reviewed = changed.reviewed.saturating_sub(1);
                        }
                        view.list = Some(list);
                        view.done = false;
                        view.relist();
                        view.follow(cx);
                        view.offer_undo(say!("Marked to review again"), undo, cx);
                    }
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    /// The version focused for every side of the texture looked at.
    pub fn use_focused(&mut self, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at().filter(|_| !self.acting) else {
            return;
        };
        let owner = list.owner(self.survey.focus).key.clone();
        self.acting = true;
        self.move_on(&list, list.entries[entry].state.is_reviewed());
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "use texture",
            cx,
            move || app.use_version(&list, entry, &owner),
            |view: &mut Self, used, cx| {
                view.acting = false;
                match used {
                    Ok(undo) => view.offer_undo(say!("Used the version chosen"), undo, cx),
                    Err(problem) => {
                        (view.want, view.done) = (None, false);
                        failed(&problem, cx)
                    }
                }
                cx.notify();
            },
        );
    }

    /// `owner`'s version of one side of the set looked at, the others left as they are; stays on
    /// the set.
    pub fn use_member(&mut self, member: usize, owner: Owner, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at().filter(|_| !self.acting) else {
            return;
        };
        let Some(&texture) = list.entries[entry].item.members.get(member) else {
            return;
        };
        let owner = list.owner(owner).key.clone();
        self.acting = true;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "use one texture",
            cx,
            move || app.use_one(&list, entry, texture, &owner),
            |view: &mut Self, used, cx| {
                view.acting = false;
                match used {
                    Ok(undo) => view.offer_undo(say!("Used the version chosen"), undo, cx),
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    pub(super) fn offer_undo(&mut self, said: Sentence, undo: Undo, cx: &mut Context<Self>) {
        self.last_undo = Some(undo.clone());
        let me = cx.entity().downgrade();
        crate::ui::notices::offer(
            put(&said),
            put(&say!("Undo")),
            move |_, cx| {
                let undo = undo.clone();
                let _ = me.update(cx, |view, cx| view.undo(undo, cx));
            },
            cx,
        );
    }

    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if let Some(undo) = self.last_undo.clone() {
            self.undo(undo, cx);
        }
    }

    fn undo(&mut self, undo: Undo, cx: &mut Context<Self>) {
        if self.last_undo.as_ref() == Some(&undo) {
            self.last_undo = None;
        }
        self.done = false;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "undo texture choice",
            cx,
            move || {
                let done = app.undo_textures(&undo);
                app.textures_changed();
                done
            },
            |_: &mut Self, done, cx| {
                if let Err(problem) = done {
                    failed(&problem, cx);
                }
            },
        );
    }

    pub(super) fn start_preferring(&mut self, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at() else {
            return;
        };
        let first = list.entries[entry].item.members[0];
        let texture = &list.textures[first].texture;
        let winner = list.owner(self.survey.focus).key.clone();
        let loser = list
            .owner(texture.versions[texture.in_use].owner)
            .key
            .clone();
        let planned = crate::ui::app(cx).preference(&list, &winner, Some(&loser));
        self.asking = Some(Asking::Prefer(Preferring {
            winner,
            loser: Some(loser),
            planned: Rc::new(planned),
            list: list.clone(),
        }));
        cx.notify();
    }

    pub(super) fn prefer(&mut self, cx: &mut Context<Self>) {
        let Some(Asking::Prefer(preferring)) = self.asking.take() else {
            return;
        };
        let list = preferring.list.clone();
        self.acting = true;
        let app = crate::ui::app(cx);
        let planned = preferring.planned.clone();
        let planned = planned.as_ref().clone();
        crate::jobs::run(
            "prefer a mod's textures",
            cx,
            move || app.prefer(&list, &planned),
            |view: &mut Self, done, cx| {
                view.acting = false;
                match done {
                    Ok(undo) => view.offer_undo(say!("Set preferred mod textures"), undo, cx),
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    /// What using the focused version would set aside or cover, or why it cannot be used.
    fn use_said(&self, list: &ConflictList, entry: usize) -> Result<Option<Sentence>, Sentence> {
        let (mut aside, mut covered) = (Vec::new(), Vec::new());
        for &t in &list.entries[entry].item.members {
            let texture = &list.textures[t].texture;
            let Some(focus) = self.focused_in(texture) else {
                continue;
            };
            match versions::to_use(texture, focus) {
                Ok(_) => {
                    let later = texture.versions.iter().skip(focus + 1);
                    for v in later.filter(|v| !v.hidden) {
                        let name = list.owner(v.owner).name.clone();
                        let into = match v.packed {
                            Some(_) => &mut covered,
                            None => &mut aside,
                        };
                        if !into.contains(&name) {
                            into.push(name);
                        }
                    }
                }
                Err(Refused::Packed(owner)) => {
                    let name = list.owner(owner).name.clone();
                    return Err(say!(
                        "{} has this texture in its archive. Only a version in a PNG file can replace it.",
                        name
                    ));
                }
            }
        }
        let names =
            |all: Vec<String>| Sentence::listed(all.into_iter().map(Sentence::from).collect());
        let mut said = Vec::new();
        if !aside.is_empty() {
            said.push(say!("Hides files from {}", names(aside).inside()));
        }
        if !covered.is_empty() {
            said.push(say!(
                "Copies it into {} to replace the archived version",
                names(covered).inside()
            ));
        }
        Ok((!said.is_empty()).then(|| Sentence::joined(". ", said)))
    }

    pub(super) fn action_bar(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let first = list.entries[entry].item.members[0];
        let texture = &list.textures[first].texture;
        let in_use = list.used_by(entry, self.survey.focus) == Used::All;
        let focused = list.owner(self.survey.focus).name.clone();
        let used = list
            .owner(texture.versions[texture.in_use].owner)
            .name
            .clone();
        let owners = list.in_use_owners(entry);
        let keep = match owners.as_slice() {
            [only] => say!("Keep {}", list.owner(*only).name.clone()),
            _ => say!("Keep current"),
        };
        let mixed = (owners.len() > 1).then(|| {
            let names = owners
                .iter()
                .map(|&o| Sentence::from(list.owner(o).name.clone()));
            say!(
                "Uses versions from {}",
                Sentence::listed(names.collect()).inside()
            )
        });
        let said = self.use_said(list, entry);
        let refused = said.is_err();
        let to_keep = self.to_keep().len();
        let note = match said {
            Ok(Some(said)) if !in_use => Some((put(&said), c.ink2)),
            Err(said) => Some((put(&said), c.warn)),
            _ => None,
        };
        let mods_differ = !in_use;
        let side_only = self
            .full
            .then(|| self.use_shown_side(list, entry, cx))
            .flatten();
        let review = match &list.entries[entry].state {
            State::Reviewed(review) => Some(say!(
                "You chose {} on {}.",
                chosen_name(list, &review.chose),
                crate::workspace::logs::day(review.at)
            )),
            _ => None,
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(theme::GAP_LARGE)
            .px(theme::GAP_LARGE)
            .py(theme::GAP)
            .border_t_1()
            .border_color(c.edge)
            .child(
                Btn::new("conflicts-keep", put(&keep))
                    .primary()
                    .enabled(!self.acting)
                    .tip(put(&say!("Mark as reviewed and continue (Space)")))
                    .on_click(cx.listener(|view, _, _, cx| view.keep_current(cx))),
            )
            .when(to_keep > 1, |d| {
                let said = say!("Keep current for all {}", crate::words::count(to_keep));
                d.child(
                    Btn::new("conflicts-keep-listed", put(&said))
                        .enabled(!self.acting)
                        .tip(put(&say!(
                            "Mark all listed textures as reviewed (Shift + Space)"
                        )))
                        .on_click(cx.listener(|view, _, _, cx| view.keep_listed(cx))),
                )
            })
            .child(
                Btn::new("conflicts-use", put(&say!("Use {}", focused)))
                    .enabled(!self.acting && !in_use && !refused)
                    .on_click(cx.listener(|view, _, _, cx| view.use_focused(cx))),
            )
            .children(side_only)
            .when(mods_differ && !refused, |d| {
                d.child(
                    Btn::new(
                        "conflicts-prefer",
                        put(&say!("Prefer {} over {}…", focused, used)),
                    )
                    .enabled(!self.acting)
                    .tip(put(&say!("Preview all affected textures")))
                    .on_click(cx.listener(|view, _, _, cx| view.start_preferring(cx))),
                )
            })
            .when(review.is_some(), |d| {
                d.child(
                    Btn::new("conflicts-review-again", put(&say!("Review again")))
                        .enabled(!self.acting)
                        .on_click(cx.listener(|view, _, _, cx| view.review_again(cx))),
                )
            })
            .when(list.entries[entry].overridden, |d| {
                d.child(
                    Btn::new("conflicts-reset-one", put(&say!("Reset")))
                        .enabled(!self.acting)
                        .tip(put(&say!(
                            "Restore hidden textures and follow the load order"
                        )))
                        .on_click(cx.listener(|view, _, _, cx| view.reset_looked_at(cx))),
                )
            })
            .when_some(mixed, |d, mixed| {
                d.child(wrapped(theme, theme.small(), c.ink2, put(&mixed)))
            })
            .when_some(review, |d, review| {
                d.child(wrapped(theme, theme.small(), c.ink2, put(&review)))
            })
            .when_some(note, |d, (note, colour)| {
                d.child(wrapped(theme, theme.small(), colour, note))
            })
            .into_any_element()
    }

    /// Why a reviewed texture is flagged again.
    pub(super) fn flag(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let State::Changed(was) = &list.entries[entry].state else {
            return None;
        };
        let c = &theme.colours;
        let first = list.entries[entry].item.members[0];
        let texture = &list.textures[first].texture;
        let chose = chosen_name(list, &was.chose);
        let now = list
            .owner(texture.versions[texture.in_use].owner)
            .name
            .clone();
        let day = crate::workspace::logs::day(was.at);
        let said = match chose == now {
            true => say!(
                "You chose {} on {}. The files have since changed.",
                chose,
                day
            ),
            false => say!("You chose {} on {}. RimWorld now uses {}.", chose, day, now),
        };
        let again = texture
            .versions
            .iter()
            .position(|v| list.owner(v.owner).key == was.chose)
            .filter(|&at| at != texture.in_use);
        let key = was.chose.clone();
        Some(
            crate::ui::widgets::notice(c.warn)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::GAP_LARGE)
                .px(theme::GAP_LARGE)
                .py(theme::GAP)
                .mx(theme::GAP_LARGE)
                .mt(theme::GAP)
                .child(wrapped(theme, theme.body(), c.ink, put(&said)))
                .when(again.is_some(), |d| {
                    d.child(
                        Btn::new("conflicts-again", put(&say!("Use {} again", chose)))
                            .enabled(!self.acting)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.focus_on(&key, cx);
                                view.use_focused(cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn preferring(
        &self,
        theme: &Theme,
        preferring: &Preferring,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = preferring.list.as_ref();
        let c = &theme.colours;
        let named = |key: &str| {
            list.owners
                .iter()
                .find(|o| o.key == key)
                .map_or_else(|| list.game.name.clone(), |o| o.name.clone())
        };
        let winner = named(&preferring.winner);
        let count = preferring.planned.len();
        let said = match &preferring.loser {
            Some(loser) => say_n!(
                count,
                "{} texture would use {} instead of {}",
                "{} textures would use {} instead of {}",
                winner,
                named(loser)
            ),
            None => say_n!(
                count,
                "{} texture would change to use {}",
                "{} textures would change to use {}",
                winner
            ),
        };
        let names = preferring.planned.iter().map(|p| {
            let key = list.entries[p.entry]
                .item
                .key
                .trim_end_matches('*')
                .to_string();
            label(theme, theme.small(), c.ink2, key)
        });
        div()
            .id("conflicts-preferring")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(theme::GAP)
            .p(theme::GAP_WIDE)
            .overflow_y_scroll()
            .child(wrapped(theme, theme.body(), c.ink, put(&said)))
            .children(names)
            .child(
                div()
                    .flex()
                    .gap(theme::GAP_LARGE)
                    .pt(theme::GAP)
                    .child(
                        Btn::new("conflicts-prefer-yes", put(&say!("Prefer {}", winner)))
                            .primary()
                            .enabled(count > 0)
                            .on_click(cx.listener(|view, _, _, cx| view.prefer(cx))),
                    )
                    .child(
                        Btn::new("conflicts-prefer-no", put(&say!("Cancel")))
                            .on_click(cx.listener(|view, _, _, cx| view.cancel_asked(cx))),
                    ),
            )
            .into_any_element()
    }
}

/// The name of the mod a review chose, by its key: the game's when empty.
fn chosen_name(list: &ConflictList, key: &str) -> String {
    if key.is_empty() {
        return list.game.name.clone();
    }
    let owner = list.owners.iter().find(|o| o.key == key);
    owner.map_or_else(|| key.to_string(), |o| o.name.clone())
}

/// A text that wraps: the layout checks measure a text on one line, so only its overlaps count.
pub(super) fn wrapped(
    theme: &Theme,
    size: gpui::Pixels,
    colour: gpui::Hsla,
    text: String,
) -> gpui::Div {
    let text: gpui::SharedString = text.into();
    crate::ui::widgets::watched(
        div()
            .flex_1()
            .min_w_0()
            .spaced_text(theme, size, theme::LEADING)
            .text_color(colour),
        text.clone(),
        text,
        true,
    )
}

pub(super) fn failed(problem: &rimstack_core::base::error::Error, cx: &mut gpui::App) {
    let said = crate::words::said_of(problem);
    crate::ui::notices::say(said, crate::ui::notices::Tone::Err, cx);
}
