//! What is said in place of the versions once every texture listed is reviewed.

use super::ConflictsView;
use crate::ui::button::Btn;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::put;
use crate::workspace::textures::conflict_list::{ByReview, ConflictList, Filters};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::{say, say_n};

/// A check still with textures once the list is done: its title, its count, and how it is set.
type NextFilter = (Sentence, usize, fn(&mut Filters));

impl ConflictsView {
    /// In place of the surface once every texture listed is reviewed.
    pub(super) fn finished(
        &self,
        theme: &Theme,
        list: &ConflictList,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let f = &self.filters;
        let faint = self.faint.clone();
        let faint = move |t: usize, v: usize| faint.as_ref().map(|f| f[t][v]);
        let shown_too = Filters {
            by_review: ByReview::All,
            ..f.clone()
        };
        let n = list.listed(self.narrow, &shown_too, &faint).len();
        let said = if list.entries.is_empty() {
            say!("No textures to review")
        } else if n == 0 || f.by_review == ByReview::Reviewed {
            say!("No texture matches these filters")
        } else if f.sizes {
            say_n!(
                n,
                "Reviewed {} texture with different sizes.",
                "Reviewed all {} textures with different sizes."
            )
        } else if f.faint {
            say_n!(
                n,
                "Reviewed {} low-opacity texture.",
                "Reviewed all {} low-opacity textures."
            )
        } else if f.many {
            say_n!(
                n,
                "Reviewed {} texture with 3+ versions.",
                "Reviewed all {} textures with 3+ versions."
            )
        } else if f.changed {
            say_n!(
                n,
                "Reviewed {} changed texture.",
                "Reviewed all {} changed textures."
            )
        } else {
            say_n!(n, "Reviewed {} texture.", "Reviewed all {} textures.")
        };
        let counts = &self.counts;
        let next: Option<NextFilter> = [
            (
                say!("Different sizes"),
                counts.sizes,
                !f.sizes,
                (|f: &mut Filters| f.sizes = true) as fn(&mut Filters),
            ),
            (
                say!("Low opacity"),
                counts.faint.unwrap_or(0),
                !f.faint,
                |f| f.faint = true,
            ),
            (say!("3+ versions"), counts.many, !f.many, |f| f.many = true),
            (
                say!("Changed since last review"),
                counts.changed,
                !f.changed,
                |f| f.changed = true,
            ),
        ]
        .into_iter()
        .find(|(_, count, off, _)| *off && *count > 0)
        .map(|(title, count, _, set)| (title, count, set));
        let filtered = *f
            != Filters {
                text: f.text.clone(),
                ..Filters::default()
            };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(theme::GAP_LARGE)
            .child(label(theme, theme.title(), c.ink, put(&said)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(theme::GAP_LARGE)
                    .when_some(next, |d, (title, count, set)| {
                        d.child(
                            Btn::new(
                                "conflicts-next-filter",
                                put(&say!("Next: {}, {}", title.inside(), count)),
                            )
                            .primary()
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    let mut filters = Filters {
                                        text: view.filters.text.clone(),
                                        by_review: view.filters.by_review,
                                        ..Filters::default()
                                    };
                                    set(&mut filters);
                                    view.set_filters(filters, cx);
                                },
                            )),
                        )
                    })
                    .when(f.by_review == ByReview::ToReview, |d| {
                        d.child(
                            Btn::new("conflicts-show-reviewed", put(&say!("Show reviewed")))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let filters = Filters {
                                        by_review: ByReview::All,
                                        ..view.filters.clone()
                                    };
                                    view.set_filters(filters, cx);
                                })),
                        )
                    })
                    .when(filtered, |d| {
                        d.child(
                            Btn::new("conflicts-clear-filters", put(&say!("Clear filters")))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let filters = Filters {
                                        text: view.filters.text.clone(),
                                        ..Filters::default()
                                    };
                                    view.set_filters(filters, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
