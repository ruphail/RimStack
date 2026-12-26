use super::ConflictsView;
use crate::ui::rows::{bar, rows};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, label, measure, watched};
use crate::words::put;
use crate::workspace::textures::conflict_list::{ConflictList, Narrow, Tally};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::FluentBuilder,
};
use rimstack_core::mods::library::ModId;
use rimstack_core::say;
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Line {
    Mod(usize),
    Every(ModId),
    With(ModId, ModId, usize),
}

#[derive(Clone, Copy)]
struct Widths {
    place: Pixels,
    number: Pixels,
}

impl ConflictsView {
    fn lines(&self, list: &ConflictList) -> Vec<Line> {
        let mut lines = Vec::new();
        for (at, tally) in list.mods.iter().enumerate() {
            lines.push(Line::Mod(at));
            if self.opened_mod == Some(tally.id) {
                lines.push(Line::Every(tally.id));
                let with = tally.with.iter();
                lines.extend(with.map(|&(other, shared, _)| Line::With(tally.id, other, shared)));
            }
        }
        lines
    }

    fn open_mod(&mut self, id: ModId, cx: &mut Context<Self>) {
        self.opened_mod = (self.opened_mod != Some(id)).then_some(id);
        cx.notify();
    }

    pub(super) fn mods_list(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(list) = self.list.clone() else {
            return div().flex_1().into_any_element();
        };
        let c = &theme.colours;
        let heading = |text: &str| measure(window, theme, text, theme.caption(), theme.medium);
        let body = |text: &str| measure(window, theme, text, theme.body(), FontWeight::NORMAL);
        let (shared, hidden) = (put(&say!("Shared")), put(&say!("Hidden")));
        let widths = Widths {
            place: body("999"),
            number: heading(&shared).max(heading(&hidden)).max(body("99999")),
        };
        let lines: Rc<Vec<Line>> = Rc::new(self.lines(&list));
        let line = theme.row();
        let tops: Rc<[Pixels]> = (0..=lines.len()).map(|at| line * at as f32).collect();
        let (me, drawn, view) = (cx.entity().downgrade(), theme.clone(), cx.entity_id());
        let narrow = self.narrow;
        let shown = rows(
            "conflict-mods",
            self.mods_scroll.clone(),
            tops,
            line,
            view,
            move |range, width, _, _| {
                let theme = &drawn;
                range
                    .filter_map(|at| {
                        let line = *lines.get(at)?;
                        Some(mod_line(theme, &list, line, at, narrow, widths, width, &me))
                    })
                    .collect()
            },
        );
        let column = |text: String, width: Pixels| {
            div()
                .flex()
                .flex_none()
                .justify_end()
                .w(width)
                .child(label(theme, theme.caption(), c.ink3, text).font_weight(theme.medium))
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(theme::GAP)
                    .h(theme.row())
                    .pl(theme::GAP_LARGE)
                    .pr(theme::GAP_WIDE + theme::GAP_HAIR)
                    .child(column("#".into(), widths.place))
                    .child(
                        div().flex_1().min_w_0().child(
                            label(theme, theme.caption(), c.ink3, put(&say!("Mod")))
                                .font_weight(theme.medium),
                        ),
                    )
                    .child(column(shared, widths.number))
                    .child(column(hidden, widths.number)),
            )
            .child(div().relative().flex_1().min_h_0().child(shown).child(bar(
                theme,
                self.mods_scroll.clone(),
                view,
            )))
            .into_any_element()
    }
}

fn name_of(list: &ConflictList, id: ModId) -> String {
    let tally = list.mods.iter().find(|m| m.id == id);
    tally.map(|m| m.name.clone()).unwrap_or_default()
}

/// The two in load order.
fn pair(list: &ConflictList, one: ModId, other: ModId) -> Narrow {
    let place = |id| {
        list.mods
            .iter()
            .find(|m| m.id == id)
            .map(|m: &Tally| m.place)
    };
    match place(one) <= place(other) {
        true => Narrow::Pair(one, other),
        false => Narrow::Pair(other, one),
    }
}

#[allow(clippy::too_many_arguments)]
fn mod_line(
    theme: &Theme,
    list: &ConflictList,
    line: Line,
    at: usize,
    narrow: Narrow,
    widths: Widths,
    width: Pixels,
    me: &WeakEntity<ConflictsView>,
) -> AnyElement {
    let c = &theme.colours;
    let me = me.clone();
    let (place, name, shared, hidden, picks, depth) = match line {
        Line::Mod(m) => {
            let tally = &list.mods[m];
            let most = tally.hidden * 2 > tally.shared;
            (
                Some((tally.place + 1).to_string()),
                tally.name.clone(),
                tally.shared.to_string(),
                Some((tally.hidden.to_string(), most)),
                None,
                0,
            )
        }
        Line::Every(id) => (
            None,
            crate::words::put(&say!("With every mod")),
            String::new(),
            None,
            Some(Narrow::Mod(id)),
            1,
        ),
        Line::With(id, other, shared) => (
            None,
            crate::words::put(&say!("With {}", name_of(list, other))),
            shared.to_string(),
            None,
            Some(pair(list, id, other)),
            1,
        ),
    };
    let current = picks.is_some_and(|p| p == narrow);
    let opens = match line {
        Line::Mod(m) => Some(list.mods[m].id),
        _ => None,
    };
    let number = |text: String, tone| {
        div()
            .flex()
            .flex_none()
            .justify_end()
            .w(widths.number)
            .child(label(theme, theme.small(), tone, text))
    };
    div()
        .id(("conflict-mod", at))
        .flex()
        .items_center()
        .gap(theme::GAP)
        .w(width)
        .h(theme.row())
        .pl(theme::GAP_LARGE)
        .pr(theme::GAP_WIDE + theme::GAP_HAIR)
        .cursor_pointer()
        .when(current, |d| d.bg(c.chosen))
        .when(!current, |d| d.hover(|d| d.bg(theme.hover_wash())))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .w(widths.place)
                .when_some(place, |d, place| {
                    d.child(label(theme, theme.small(), c.ink3, place))
                }),
        )
        .child({
            let shown: gpui::SharedString = name.into();
            watched(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(theme::GAP_LARGE * depth as f32)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .sized_text(theme, theme.body())
                    .text_color(if current { c.on_selected } else { c.ink }),
                shown.clone(),
                shown,
                true,
            )
        })
        .child(number(shared, c.ink2))
        .child(match hidden {
            Some((hidden, most)) => number(hidden, if most { c.warn } else { c.ink2 }),
            None => number(String::new(), c.ink2),
        })
        .on_click(move |_, _, cx| {
            let _ = me.update(cx, |view, cx| match (opens, picks) {
                (Some(id), _) => view.open_mod(id, cx),
                (None, Some(narrow)) => view.narrow_to(narrow, cx),
                (None, None) => {}
            });
        })
        .into_any_element()
}
