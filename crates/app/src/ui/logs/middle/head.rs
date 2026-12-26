use crate::ui::button::Btn;
use crate::ui::controls::{Choice, Toggle};
use crate::ui::field::Field;
use crate::ui::logs::{Logs, View};

use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, btn_width, label, measure};
use crate::words::{count, put};
use crate::workspace::logs::{head, moment, since};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::FluentBuilder, px,
};
use rimstack_core::say;

impl Logs {
    pub(super) fn head(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let report = self.report.clone();
        let facts = report.as_deref().map(head);
        let path = facts
            .as_ref()
            .map(|f| f.path.to_string())
            .unwrap_or_default();
        let written = match facts.as_ref().filter(|f| f.written > 0) {
            Some(facts) => moment(facts.written),
            None if self.previous => put(&say!("Previous launch")),
            None => put(&say!("Last launch")),
        };
        let about = facts.as_ref().map(|f| put(&f.about)).unwrap_or_default();
        let room = Self::middle_width(theme, window) - theme::GAP_CARD - theme::GAP_LARGE;
        let (open, copy, find) = (
            put(&say!("Open file")),
            put(&say!("Copy path")),
            put(&say!("Find the broken mod")),
        );
        let finds = !self.demo && !self.hunting;
        let compact = theme.icon() + theme.sized(14.);
        let written_wide = measure(window, theme, &written, theme.title(), theme.semibold);
        let tight = room
            < written_wide.max(measure(
                window,
                theme,
                &about,
                theme.small(),
                FontWeight::NORMAL,
            )) + compact * 2.
                + btn_width(window, theme, &find, true, false)
                + theme::GAP * 3.;
        let (opened, copied) = (path.clone(), path.clone());
        let files = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::GAP)
            .child(
                Btn::new("open-log", "")
                    .icon("external-link")
                    .spoken(open.clone())
                    .tip(format!("{open}  {path}"))
                    .enabled(!path.is_empty())
                    .on_click(move |_, _, cx| cx.open_with_system(std::path::Path::new(&opened))),
            )
            .child(
                Btn::new("copy-log-path", "")
                    .icon("copy")
                    .tip(copy)
                    .enabled(!path.is_empty())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()))
                    }),
            )
            .when(finds, |d| {
                let tip = format!("{}. {}", find, put(&say!("RimStack disables half the remaining mods each round. Test the game and report the result. Your list is restored at the end.")));
                let button = Btn::new("find-broken", if tight { String::new() } else { find.clone() });
                d.child(
                    button
                        .icon("search")
                        .spoken(find.clone())
                        .tip(tip)
                        .on_click(cx.listener(|_, _, _, cx| crate::ui::navigate::go(crate::ui::navigate::Go::FindBroken(Vec::new()), cx))),
                )
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::GAP)
            .min_h(theme.header())
            .py(theme::GAP_SMALL)
            .pl(theme::GAP_CARD)
            .pr(theme::GAP_LARGE)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(label(theme, theme.title(), c.ink, written).font_weight(theme.semibold))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .sized_text(theme, theme.small())
                            .text_color(c.ink3)
                            .child(about),
                    ),
            )
            .child(files)
            .into_any_element()
    }

    pub(super) fn since_box(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = &theme.colours;
        let on_last = !self.previous && self.kept.is_none();
        let report = self.report.clone()?;
        let since = since(&report).filter(|_| on_last && self.view == View::Errors)?;
        let ids = since.ids.to_vec();
        let mut column = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .sized_text(theme, theme.body())
                    .font_weight(theme.semibold)
                    .text_color(c.ink)
                    .child(put(&say!("Since the last clean launch"))),
            )
            .child(label(theme, theme.small(), c.ink2, moment(since.time)));
        if since.same {
            column = column.child(label(
                theme,
                theme.body(),
                c.ink2,
                put(&say!("Same load order")),
            ));
        } else {
            if !since.added.is_empty() {
                column = column.child(
                    div()
                        .sized_text(theme, theme.body())
                        .text_color(c.ink)
                        .child(format!("{} {}", put(&say!("Added")), since.added)),
                );
            }
            if !since.removed.is_empty() {
                column = column.child(
                    div()
                        .sized_text(theme, theme.body())
                        .text_color(c.ink)
                        .child(format!("{} {}", put(&say!("Removed")), since.removed)),
                );
            }
            if since.reordered {
                column = column.child(label(
                    theme,
                    theme.body(),
                    c.ink2,
                    put(&say!("Order changed")),
                ));
            }
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap(theme::GAP)
                .mx(theme::GAP_LARGE)
                .mb(theme::GAP)
                .py(theme::GAP_MEDIUM)
                .pl(theme::GAP_LARGE)
                .pr(theme::GAP_MEDIUM)
                .rounded(theme::CORNER_LARGE)
                .bg(c.card)
                .child(column)
                .when(!since.same, |d| {
                    d.child(
                        Btn::new("use-clean-list", put(&say!("Use")))
                            .tip(put(&say!("Restore the mod list from the last clean launch. Click Save to apply it.")))
                            .on_click(cx.listener(move |_, _, _, cx| crate::ui::navigate::go(crate::ui::navigate::Go::UseList(ids.clone()), cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// What is listed and how many of each, and the filter beside it where there is room.
    pub(super) fn views_row(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let counted = |name: String, many: usize| match many {
            0 => name,
            many => format!("{name} {}", count(many)),
        };
        let (errors, mods) = self
            .report
            .as_ref()
            .map_or((0, 0), |r| (r.errors.len(), r.culprits.len()));
        let views: Vec<SharedString> = vec![
            counted(put(&say!("Errors")), errors).into(),
            counted(put(&say!("Mods")), mods).into(),
            put(&say!("Log")).into(),
        ];
        let wraps = self.view == View::Log;
        let switch = match wraps {
            true => {
                theme::GAP * 2.
                    + theme.sized(38.)
                    + measure(
                        window,
                        theme,
                        &put(&say!("Wrap long lines")),
                        theme.small(),
                        FontWeight::NORMAL,
                    )
            }
            false => px(0.),
        };
        let room = Self::middle_width(theme, window) - theme::GAP_LARGE * 2.;
        let beside =
            room - Choice::width(window, theme, &views) - theme::GAP - switch >= theme.sized(180.);
        let choice = Choice::new("log-view", views, self.view.index())
            .title(put(&say!("View")))
            .on_pick(crate::ui::act(cx, |logs, at: usize, _, cx| {
                logs.view = View::at(at);
                cx.notify();
            }));
        let filter = (self.view != View::Mods).then(|| {
            let placeholder = match self.view {
                View::Log => put(&say!("Search the log")),
                _ => put(&say!("Filter by text or mod")),
            };
            let field = Field {
                id: "log-filter",
                text: &self.filter,
                icon: "",
                placeholder,
                found: None,
                keys: None,
            };
            let field = div()
                .flex_1()
                .min_w_0()
                .child(field.render(theme, window, cx));
            div()
                .flex()
                .items_center()
                .gap(theme::GAP)
                .when(beside, |d| d.flex_1().min_w_0())
                .when(!beside, |d| d.w_full())
                .child(field)
                .when(wraps, |d| {
                    d.child(self.wrap_switch(
                        "wrap-log",
                        "wrapLog",
                        self.wrap_log,
                        put(&say!("Wrap long lines in the log")),
                        theme,
                        cx,
                    ))
                })
        });
        div()
            .flex()
            .flex_none()
            .when(beside, |d| d.items_center())
            .when(!beside, |d| d.flex_col().items_start())
            .gap(theme::GAP)
            .mx(theme::GAP_LARGE)
            .mb(theme::GAP)
            .child(choice)
            .children(filter)
            .into_any_element()
    }

    pub(in crate::ui::logs) fn wrap_switch(
        &self,
        id: &'static str,
        key: &'static str,
        on: bool,
        tip: String,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = put(&say!("Wrap long lines"));
        let switch = div()
            .id(id)
            .flex()
            .items_center()
            .gap(theme::GAP)
            .child(
                Toggle::new((id, 1usize), on, title.clone())
                    .silent()
                    .on_flip(crate::ui::act(cx, move |logs, on: bool, _, cx| {
                        logs.keep_wrap(key, on, cx)
                    })),
            )
            .child(label(theme, theme.small(), theme.colours.ink2, title));
        crate::ui::tip::tipped(switch, tip.into()).into_any_element()
    }
}
