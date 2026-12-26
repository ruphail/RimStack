use super::chosen::DetailsView;
use crate::ui::card::Card;
use crate::ui::navigate::{Go, go};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{Btn, TextSized, btn_width, label};
use crate::words::put;
use crate::workspace::load_order::Details;
use crate::workspace::logs::{day, moment};
use gpui::prelude::FluentBuilder;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use rimstack_core::mods::library::ModId;
use rimstack_core::say;
use rimstack_core::sources::changes::Note;
use rimstack_core::sources::git::{Commit, History, short};

impl DetailsView {
    pub(super) fn latest(
        &self,
        theme: &Theme,
        details: &Details,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = &theme.colours;
        let workshop = details.workshop;
        let git = !workshop && !details.repository.is_empty();
        if self.shown.demo || !(workshop || git) {
            return None;
        }
        let listed = crate::ui::listed::read(cx);
        let notes: Vec<Note> = match workshop {
            true => listed
                .notes
                .get(&details.folder)
                .map(|asked| asked.notes.clone())
                .unwrap_or_default(),
            false => Vec::new(),
        };
        let history = self.shown.commits.as_deref().filter(|_| git);
        let mut actions = Vec::new();
        let mut actions_width = gpui::px(0.);
        if workshop {
            let busy = listed.notes_busy;
            let said = match (busy, notes.is_empty()) {
                (true, _) => listed.notes_label.clone(),
                (false, true) => put(&say!("Fetch")),
                (false, false) => put(&say!("Fetch again")),
            };
            actions_width += btn_width(window, theme, &said, true, false) + theme::GAP_SMALL;
            let id = self.shown.chosen_id;
            actions.push(
                Btn::new("fetch-latest", said)
                    .icon("download")
                    .enabled(!busy)
                    .tip(put(&say!(
                        "Fetch Workshop change notes. Steam only receives the Workshop ID."
                    )))
                    .on_click(move |_, _, cx| {
                        let Some(id) = id else {
                            return;
                        };
                        crate::ui::navigate::go(crate::ui::navigate::Go::FetchNotes(id), cx);
                    })
                    .into_any_element(),
            );
            let page = crate::ui::change_notes(&details.folder);
            actions_width += btn_width(window, theme, "", true, false);
            actions.push(
                Btn::new("latest-page", "")
                    .icon("external-link")
                    .spoken(put(&say!("Change notes for {}", details.name.clone())))
                    .tip(put(&say!("Workshop change notes")))
                    .on_click(move |_, _, cx| crate::ui::open_page(&page, cx))
                    .into_any_element(),
            );
        }
        let mut body: Vec<AnyElement> = Vec::new();
        if let (Some(id), Some(history)) = (self.shown.chosen_id, history)
            && !history.at.is_empty()
        {
            let frozen = !details.frozen.is_empty();
            let (said, shown, tip, to) = match frozen {
                true => (
                    put(&say!("Unfreeze")),
                    "play",
                    put(&say!("Resume updates for this mod.")),
                    Go::FollowUpdates(id),
                ),
                false => (
                    put(&say!("Freeze")),
                    "pause",
                    put(&say!("Skip updates until you unfreeze this mod.")),
                    Go::Freeze(id, None),
                ),
            };
            actions_width += btn_width(window, theme, &said, true, false);
            actions.push(
                Btn::new("freeze", said)
                    .icon(shown)
                    .tip(tip)
                    .on_click(move |_, _, cx| go(to.clone(), cx))
                    .into_any_element(),
            );
            if frozen {
                body.push(
                    div()
                        .w_full()
                        .sized_text(theme, theme.body())
                        .text_color(c.ink2)
                        .child(put(&say!(
                            "Frozen at {}. Updates skip it.",
                            short(&details.frozen)
                        )))
                        .into_any_element(),
                );
            }
            body.extend(
                history
                    .commits
                    .iter()
                    .enumerate()
                    .map(|(at, commit)| commit_row(theme, id, at, commit, history, details)),
            );
        }
        if notes.is_empty() && body.is_empty() {
            let said = match (workshop, details.updated) {
                (false, _) => put(&say!("No commits")),
                (true, Some(at)) => put(&say!("Updated {}. No change notes loaded.", day(at))),
                (true, None) => put(&say!("Not fetched")),
            };
            body.push(
                div()
                    .w_full()
                    .sized_text(theme, theme.body())
                    .text_color(c.ink3)
                    .child(said)
                    .into_any_element(),
            );
        }
        for note in notes {
            let text = match note.text.is_empty() {
                true => put(&say!("No note")),
                false => note.text.clone(),
            };
            let mut one = div().flex().flex_col().gap(theme::GAP_HAIR);
            if note.time > 0 {
                one = one.child(label(theme, theme.small(), c.ink3, moment(note.time)));
            }
            one = one.child(
                div()
                    .w_full()
                    .line_clamp(14)
                    .spaced_text(theme, theme.body(), theme::LEADING_TIGHT)
                    .text_color(if note.time > 0 { c.ink } else { c.err })
                    .child(text),
            );
            body.push(one.into_any_element());
        }
        let (folded, fold) = self.fold("about-changes", false, cx);
        let card = Card::new("about-changes", put(&say!("Latest changes")))
            .actions(actions, actions_width)
            .spacing(theme::GAP)
            .folds(folded, fold)
            .body(body);
        Some(card.render(theme, None).into_any_element())
    }
}

fn commit_row(
    theme: &Theme,
    id: ModId,
    at: usize,
    commit: &Commit,
    history: &History,
    details: &Details,
) -> AnyElement {
    let c = &theme.colours;
    let here = commit.hash == history.at;
    let said = match here {
        true => put(&say!("{}, installed", moment(commit.time))),
        false => moment(commit.time),
    };
    let hash = commit.hash.clone();
    div()
        .flex()
        .items_center()
        .gap(theme::GAP)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme::GAP_HAIR)
                .child(label(
                    theme,
                    theme.small(),
                    if here { c.ok } else { c.ink3 },
                    said,
                ))
                .child(
                    div()
                        .w_full()
                        .line_clamp(3)
                        .spaced_text(theme, theme.body(), theme::LEADING_TIGHT)
                        .text_color(c.ink)
                        .child(commit.text.clone()),
                ),
        )
        .when(!here || details.frozen.is_empty(), |d| {
            d.child(
                Btn::new(("freeze-at", at), "")
                    .icon("pause")
                    .spoken(put(&say!("Freeze at {}", short(&commit.hash))))
                    .tip(put(&say!(
                        "Locks this mod to the selected commit. Your local changes stay intact."
                    )))
                    .on_click(move |_, _, cx| go(Go::Freeze(id, Some(hash.clone())), cx)),
            )
        })
        .into_any_element()
}
