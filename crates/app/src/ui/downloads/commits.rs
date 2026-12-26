use super::Downloads;
use super::changed::note_lines;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{Btn, label};
use crate::words::put;
use crate::workspace::downloads::Checkout;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use rimstack_core::mods::library::ModId;
use rimstack_core::sources::changes::Note;
use rimstack_core::{say, say_n};
use std::collections::HashMap;

/// The Git mods whose commits are shown, with what was read of them.
pub(super) type Opened = HashMap<ModId, Vec<Note>>;

impl Downloads {
    pub fn first_behind(&self) -> Option<ModId> {
        let mut checkouts = self.updates.checkouts.iter();
        Some(checkouts.find(|checkout| checkout.due())?.mod_id)
    }

    pub fn toggle_commits(&mut self, id: ModId, cx: &mut Context<Self>) {
        if self.commits.remove(&id).is_none() {
            self.read_commits(id, cx);
        }
        cx.notify();
    }

    pub(super) fn reread_commits(&mut self, cx: &mut Context<Self>) {
        let opened: Vec<ModId> = self.commits.keys().copied().collect();
        for id in opened {
            self.read_commits(id, cx);
        }
    }

    fn read_commits(&mut self, id: ModId, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "commits ahead",
            cx,
            move || app.commits_ahead(id),
            move |downloads, read, cx| {
                let notes = read.unwrap_or_else(|problem| {
                    let text = crate::words::said_of(&problem);
                    vec![Note { time: 0, text }]
                });
                downloads.commits.insert(id, notes);
                cx.notify();
            },
        );
    }

    pub(super) fn commits_button(
        &self,
        key: (&'static str, usize),
        row: &Checkout,
        cx: &mut Context<Self>,
    ) -> Btn {
        let id = row.mod_id;
        let icon = match self.commits.contains_key(&id) {
            true => "chevron-down",
            false => "chevron-right",
        };
        Btn::new(key, put(&say!("Commits")))
            .spoken(put(&say!("What changed in {}", row.name.clone())))
            .icon(icon)
            .on_click(cx.listener(move |d, _, _, cx| d.toggle_commits(id, cx)))
    }

    pub(super) fn commits_shown(&self, theme: &Theme, row: &Checkout) -> Option<AnyElement> {
        let notes = self.commits.get(&row.mod_id)?;
        let behind = usize::try_from(row.behind.unwrap_or(0)).unwrap_or(usize::MAX);
        let read = notes.iter().filter(|note| note.time > 0).count();
        let older = match read {
            0 => 0,
            read => behind.saturating_sub(read),
        };
        let more = (older > 0).then(|| {
            let said = put(&say_n!(older, "{} older commit", "{} older commits"));
            label(theme, theme.small(), theme.colours.ink3, said).pl(theme.sized(22.) + theme::GAP)
        });
        let shown = div()
            .flex()
            .flex_col()
            .gap(theme::GAP_TINY)
            .children(note_lines(theme, notes))
            .children(more);
        Some(shown.into_any_element())
    }
}
