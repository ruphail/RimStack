use super::{Browse, ConflictsView, ShowFiles};
use crate::ui::button::Btn;
use crate::ui::controls::Choice;
use crate::ui::field::Field;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, icon, label, watched};
use crate::words::put;
use crate::workspace::textures::conflict_list::{ByReview, ConflictList, Filters, Mode, Narrow};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Toggled, Window, div, prelude::FluentBuilder,
};
use rimstack_core::{say, say_n};

/// Its id, title, whether it is on, its count, and how it flips.
type Check = (&'static str, String, bool, String, fn(&mut Filters));

impl ConflictsView {
    pub(super) fn finding(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let list = self.list.clone();
        let panes = [say!("Conflicts"), say!("Files")].map(|s| SharedString::from(put(&s)));
        let pane = Choice::new("conflicts-pane", panes.to_vec(), 0)
            .title(put(&say!("Show")))
            .on_pick(crate::ui::act(cx, |_: &mut Self, at: usize, _, cx| {
                if at == 1 {
                    cx.emit(ShowFiles);
                }
            }));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(theme::GAP)
            .p(theme::GAP_LARGE)
            .child(pane)
            .child(self.modes(theme, list.as_deref(), cx))
            .children(list.as_deref().map(|list| self.progress(theme, list, cx)))
            .children(list.as_deref().and_then(|list| self.steam(theme, list, cx)))
            .children(
                list.as_deref()
                    .and_then(|list| self.narrowed(theme, list, cx)),
            )
            .child(
                Field {
                    id: "conflicts-filter",
                    text: &self.filter,
                    icon: "search",
                    placeholder: put(&say!("Filter textures or mods")),
                    found: None,
                    keys: None,
                }
                .render(theme, window, cx),
            )
            .child(self.browse_switch(cx))
            .child(self.review_switch(cx))
            .child(self.checks(theme, cx))
            .child(div().h(theme::GAP_HAIR).bg(c.edge))
            .into_any_element()
    }

    fn modes(
        &self,
        theme: &Theme,
        list: Option<&ConflictList>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if list.is_some_and(|l| !l.vanilla_possible) {
            let why = put(&say!(
                "Vanilla texture comparison requires RimWorld 1.7 or later"
            ));
            return div()
                .sized_text(theme, theme.small())
                .text_color(theme.colours.ink3)
                .child(why)
                .into_any_element();
        }
        let modes = [say!("Vanilla"), say!("Mod conflicts")].map(|s| SharedString::from(put(&s)));
        let at = usize::from(self.mode == Mode::Mods);
        Choice::new("conflicts-mode", modes.to_vec(), at)
            .title(put(&say!("Compare")))
            .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                let mode = [Mode::Vanilla, Mode::Mods][at.min(1)];
                if mode != view.mode {
                    view.show(mode, Narrow::Everything, cx);
                }
            }))
            .into_any_element()
    }

    fn progress(&self, theme: &Theme, list: &ConflictList, cx: &mut Context<Self>) -> AnyElement {
        let c = &theme.colours;
        let counts = &self.counts;
        let reviewed = put(&say!("Reviewed {} of {}", counts.reviewed, counts.found));
        let overrides = list.overrides;
        let on = self.filters.overrides;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(theme::GAP_LARGE)
            .gap_y(theme::GAP)
            .child(label(theme, theme.body(), c.ink, reviewed))
            .when(overrides > 0, |d| {
                let said = put(&say_n!(overrides, "{} override", "{} overrides"));
                d.child(
                    Btn::new("conflicts-overrides", said)
                        .icon("pencil")
                        .primary_if(on)
                        .tip(put(&say!("Textures that override the load order")))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let filters = Filters {
                                overrides: !view.filters.overrides,
                                ..view.filters.clone()
                            };
                            view.set_filters(filters, cx);
                        })),
                )
            })
            .when(list.chosen, |d| {
                d.child(
                    Btn::new("conflicts-reset", put(&say!("Reset choices…")))
                        .icon("undo-2")
                        .enabled(!self.acting)
                        .tip(put(&list.reset_said(self.narrow)))
                        .on_click(cx.listener(|view, _, _, cx| view.start_resetting(cx))),
                )
            })
            .into_any_element()
    }

    fn steam(
        &self,
        theme: &Theme,
        list: &ConflictList,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let files = list.brought_back.len();
        if files == 0 {
            return None;
        }
        let c = &theme.colours;
        let said = put(&say_n!(
            files,
            "Steam restored {} file you set aside",
            "Steam restored {} files you set aside"
        ));
        let notice = crate::ui::widgets::notice(c.warn)
            .flex()
            .flex_col()
            .gap(theme::GAP)
            .px(theme::GAP_LARGE)
            .py(theme::GAP)
            .child(
                div()
                    .spaced_text(theme, theme.body(), theme::LEADING)
                    .text_color(c.ink)
                    .child(said),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::GAP)
                    .child(
                        Btn::new("conflicts-show-restored", put(&say!("Show")))
                            .icon("funnel")
                            .primary_if(self.filters.restored)
                            .on_click(cx.listener(|view, _, _, cx| view.show_brought_back(cx))),
                    )
                    .child(
                        Btn::new("conflicts-set-aside", put(&say!("Set aside again")))
                            .enabled(!self.setting_aside)
                            .on_click(cx.listener(|view, _, _, cx| view.set_aside_again(cx))),
                    ),
            );
        Some(notice.into_any_element())
    }

    fn narrowed(
        &self,
        theme: &Theme,
        list: &ConflictList,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let name = |id| {
            let found = list
                .mods
                .iter()
                .find(|m| m.id == id)
                .map(|m| m.name.clone());
            let owned = || {
                list.owners
                    .iter()
                    .find(|o| o.id == Some(id))
                    .map(|o| o.name.clone())
            };
            found.or_else(owned).unwrap_or_default()
        };
        let said = match self.narrow {
            Narrow::Everything => return None,
            Narrow::Mod(id) => say!("Only {}", name(id)),
            Narrow::Pair(a, b) => say!("{} with {}", name(a), name(b)),
        };
        let c = &theme.colours;
        let shown = put(&said);
        Some(
            div()
                .flex()
                .items_center()
                .gap(theme::GAP_SMALL)
                .child(watched(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .sized_text(theme, theme.body())
                        .font_weight(theme.semibold)
                        .text_color(c.ink),
                    shown.clone().into(),
                    shown,
                    true,
                ))
                .children(self.everywhere_button(cx))
                .child(
                    Btn::new("conflicts-widen", "")
                        .icon("x")
                        .spoken(put(&say!("Show every texture")))
                        .tip(put(&say!("Show every texture")))
                        .on_click(
                            cx.listener(|view, _, _, cx| view.narrow_to(Narrow::Everything, cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    fn browse_switch(&self, cx: &mut Context<Self>) -> Choice {
        let ways = [say!("Folders"), say!("Mods")].map(|s| SharedString::from(put(&s)));
        let at = usize::from(self.browse == Browse::Mods);
        Choice::new("conflicts-browse", ways.to_vec(), at)
            .title(put(&say!("Browse")))
            .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                view.set_browse([Browse::Folders, Browse::Mods][at.min(1)], cx)
            }))
    }

    fn review_switch(&self, cx: &mut Context<Self>) -> Choice {
        const WAYS: [ByReview; 3] = [ByReview::All, ByReview::ToReview, ByReview::Reviewed];
        let ways =
            [say!("All"), say!("To review"), say!("Reviewed")].map(|s| SharedString::from(put(&s)));
        let at = WAYS.iter().position(|&w| w == self.filters.by_review);
        Choice::new("conflicts-by-review", ways.to_vec(), at.unwrap_or(0))
            .title(put(&say!("Show")))
            .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                let filters = Filters {
                    by_review: WAYS[at.min(2)],
                    ..view.filters.clone()
                };
                view.set_filters(filters, cx);
            }))
    }

    fn checks(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let counts = &self.counts;
        let f = &self.filters;
        let read = self.list.is_some();
        let counted = |n: Option<usize>| match n.filter(|_| read) {
            Some(n) => crate::words::count(n),
            None => put(&say!("Measuring…")),
        };
        let checks: [Check; 4] = [
            (
                "sizes",
                put(&say!("Different sizes")),
                f.sizes,
                counted(Some(counts.sizes)),
                |f| f.sizes = !f.sizes,
            ),
            (
                "faint",
                put(&say!("Low opacity")),
                f.faint,
                counted(counts.faint),
                |f| f.faint = !f.faint,
            ),
            (
                "many",
                put(&say!("3+ versions")),
                f.many,
                counted(Some(counts.many)),
                |f| f.many = !f.many,
            ),
            (
                "changed",
                put(&say!("Changed since last review")),
                f.changed,
                counted(Some(counts.changed)),
                |f| f.changed = !f.changed,
            ),
        ];
        div()
            .flex()
            .flex_col()
            .children(checks.into_iter().map(|(id, title, on, count, flip)| {
                let flip = cx.listener(move |view: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    let mut filters = view.filters.clone();
                    flip(&mut filters);
                    view.set_filters(filters, cx);
                });
                check(theme, id, on, title, count).on_click(flip)
            }))
            .into_any_element()
    }
}

fn check(
    theme: &Theme,
    id: &'static str,
    on: bool,
    title: String,
    count: String,
) -> gpui::Stateful<gpui::Div> {
    let c = &theme.colours;
    let box_size = theme.icon() + theme::GAP_TINY;
    div()
        .id(ElementId::Name(format!("conflicts-check-{id}").into()))
        .role(Role::CheckBox)
        .aria_label(SharedString::from(title.clone()))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .items_center()
        .gap(theme::GAP)
        .h(theme.row())
        .px(theme::GAP_SMALL)
        .rounded(theme::CORNER)
        .cursor_pointer()
        .hover(|d| d.bg(theme.hover_wash()))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(box_size)
                .rounded(theme::CORNER)
                .when(on, |d| d.bg(c.accent))
                .when(!on, |d| d.border_1().border_color(c.field_line))
                .when(on, |d| {
                    d.child(icon("check", theme.icon() * 0.8, c.accent_ink))
                }),
        )
        .child(watched(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .sized_text(theme, theme.body())
                .text_color(c.ink),
            title.clone().into(),
            title,
            true,
        ))
        .child(label(theme, theme.small(), c.ink3, count))
}
