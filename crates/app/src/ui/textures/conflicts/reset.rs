//! What is asked before many choices change at once: every one taken back, or a mod's textures
//! used wherever another's are.

use super::ConflictsView;
use super::actions::{Preferring, failed, wrapped};
use crate::ui::button::Btn;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::put;
use crate::workspace::textures::conflict_list::{Narrow, Reset};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::library::ModId;
use rimstack_core::{say, say_n};
use std::rc::Rc;
use std::sync::Arc;

pub(super) enum Asking {
    Prefer(Preferring),
    Reset(Arc<Reset>, Sentence),
}

impl ConflictsView {
    pub fn start_resetting(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.list.clone().filter(|_| !self.acting) else {
            return;
        };
        let narrow = self.narrow;
        self.acting = true;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "texture choices to reset",
            cx,
            move || app.reset_of(narrow),
            move |view: &mut Self, reset, cx| {
                view.acting = false;
                if view.narrow == narrow {
                    view.done = false;
                    view.asking = Some(Asking::Reset(Arc::new(reset), list.reset_said(narrow)));
                }
                cx.notify();
            },
        );
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        let Some(Asking::Reset(reset, said)) = self.asking.take() else {
            return;
        };
        self.acting = true;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "reset texture choices",
            cx,
            move || app.reset_textures(&reset, said),
            |view: &mut Self, done, cx| {
                view.acting = false;
                match done {
                    Ok(undo) => view.offer_undo(say!("Reset texture choices"), undo, cx),
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    /// The texture looked at follows the load order again, and is not reviewed.
    pub fn reset_looked_at(&mut self, cx: &mut Context<Self>) {
        let Some((list, entry)) = self.looked_at().filter(|_| !self.acting) else {
            return;
        };
        self.acting = true;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "reset a texture choice",
            cx,
            move || {
                let key = list.entries[entry].item.key.clone();
                let reset = app.reset_of_entry(&list, entry);
                app.reset_textures(&reset, say!("Reset choice for texture {}", key))
            },
            |view: &mut Self, done, cx| {
                view.acting = false;
                match done {
                    Ok(undo) => view.offer_undo(say!("Reset texture choice"), undo, cx),
                    Err(problem) => failed(&problem, cx),
                }
                cx.notify();
            },
        );
    }

    /// Asks before `id`'s version is used for every texture it has one of.
    pub fn start_preferring_everywhere(&mut self, id: ModId, cx: &mut Context<Self>) {
        let Some(list) = self.list.clone().filter(|_| !self.acting) else {
            return;
        };
        let Some(winner) = list.owners.iter().find(|o| o.id == Some(id)) else {
            return;
        };
        let winner = winner.key.clone();
        let planned = crate::ui::app(cx).preference(&list, &winner, None);
        self.done = false;
        self.asking = Some(Asking::Prefer(Preferring {
            winner,
            loser: None,
            planned: Rc::new(planned),
            list,
        }));
        cx.notify();
    }

    /// In place of the surface while it waits to be confirmed.
    pub(super) fn asked(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.asking.as_ref()? {
            Asking::Prefer(preferring) => Some(self.preferring(theme, preferring, cx)),
            Asking::Reset(reset, said) => Some(self.resetting(theme, reset, said, cx)),
        }
    }

    pub(super) fn cancel_asked(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        cx.notify();
    }

    fn resetting(
        &self,
        theme: &Theme,
        reset: &Reset,
        said: &Sentence,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let (textures, reviews) = (reset.textures(), reset.reviews());
        let line = |said: Sentence| wrapped(theme, theme.body(), c.ink, put(&said)).flex_none();
        let mods = reset.mods.iter().map(|(name, n)| {
            div()
                .flex()
                .flex_none()
                .gap(theme::GAP_LARGE)
                .child(label(theme, theme.small(), c.ink2, name.clone()))
                .child(label(theme, theme.small(), c.ink3, crate::words::count(*n)))
        });
        div()
            .id("conflicts-resetting")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(theme::GAP)
            .p(theme::GAP_WIDE)
            .overflow_y_scroll()
            .child(line(said.clone()).font_weight(theme.semibold))
            .when(reset.is_empty(), |d| {
                d.child(line(say!("No choices to reset")))
            })
            .when(textures > 0, |d| {
                d.child(line(say_n!(
                    textures,
                    "Restores {} hidden texture. The load order decides which one RimWorld uses.",
                    "Restores {} hidden textures. The load order decides which ones RimWorld uses."
                )))
            })
            .when(reviews > 0, |d| {
                d.child(line(say_n!(
                    reviews,
                    "Marks {} texture as not reviewed.",
                    "Marks {} textures as not reviewed."
                )))
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(theme::GAP_LARGE)
                    .py(theme::GAP)
                    .child(
                        Btn::new("conflicts-reset-yes", put(&say!("Reset")))
                            .primary()
                            .enabled(!reset.is_empty())
                            .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                    )
                    .child(
                        Btn::new("conflicts-reset-no", put(&say!("Cancel")))
                            .on_click(cx.listener(|view, _, _, cx| view.cancel_asked(cx))),
                    ),
            )
            .children(mods)
            .into_any_element()
    }

    /// On the row of the mod the list is narrowed to.
    pub(super) fn everywhere_button(&self, cx: &mut Context<Self>) -> Option<Btn> {
        let Narrow::Mod(id) = self.narrow else {
            return None;
        };
        Some(
            Btn::new("conflicts-everywhere", put(&say!("Use for all…")))
                .enabled(!self.acting)
                .tip(put(&say!(
                    "Preview using this mod's version of every texture"
                )))
                .on_click(
                    cx.listener(move |view, _, _, cx| view.start_preferring_everywhere(id, cx)),
                ),
        )
    }
}
