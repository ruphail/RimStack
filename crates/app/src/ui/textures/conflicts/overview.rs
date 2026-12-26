//! The textures listed as tiles by folder, to scan many at a glance and pick one to compare.

use super::ConflictsView;
use crate::ui::rows::{bar, rows};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, icon, label, watched};
use crate::workspace::textures::conflict_list::ConflictList;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, canvas, div, img, prelude::FluentBuilder, px,
};
use std::ops::Range;
use std::rc::Rc;

enum Line {
    Folder(String, usize),
    Tiles(Range<usize>),
}

impl ConflictsView {
    pub fn overview(&self) -> bool {
        self.overview
    }

    pub(super) fn toggle_overview(&mut self, cx: &mut Context<Self>) {
        self.overview = !self.overview;
        cx.notify();
    }

    /// Compares the texture at this place in the list.
    pub fn open_tile(&mut self, place: usize, cx: &mut Context<Self>) {
        self.overview = false;
        self.look_at(place, cx);
    }

    fn tile_side(theme: &Theme) -> Pixels {
        theme.sized(96.)
    }

    fn overview_lines(&self, list: &ConflictList, columns: usize) -> Vec<Line> {
        let folder_of = |place: usize| {
            let key = list.entries[self.listed[place]]
                .item
                .key
                .trim_end_matches('*');
            key.rsplit_once('/')
                .map_or(String::new(), |(f, _)| f.to_string())
        };
        let mut lines = Vec::new();
        let mut from = 0;
        while from < self.listed.len() {
            let folder = folder_of(from);
            let to = (from..self.listed.len())
                .find(|&p| folder_of(p) != folder)
                .unwrap_or(self.listed.len());
            lines.push(Line::Folder(folder, to - from));
            let mut start = from;
            while start < to {
                let end = (start + columns.max(1)).min(to);
                lines.push(Line::Tiles(start..end));
                start = end;
            }
            from = to;
        }
        lines
    }

    pub(super) fn overview_board(
        &self,
        theme: &Theme,
        list: &std::sync::Arc<ConflictList>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let side = Self::tile_side(theme);
        let gap = theme::GAP_LARGE;
        let width = self.overview_width.get();
        let columns = ((f32::from(width - gap) / f32::from(side + gap)).floor() as usize).max(1);
        let lines = Rc::new(self.overview_lines(list, columns));
        let tile_height = side + theme.line(theme.small()) + theme::GAP_SMALL * 2.;
        let folder_height = theme.row() + theme::GAP;
        let mut top = px(0.);
        let tops: Rc<[Pixels]> = std::iter::once(px(0.))
            .chain(lines.iter().map(|line| {
                top += match line {
                    Line::Folder(..) => folder_height,
                    Line::Tiles(_) => tile_height + gap,
                };
                top
            }))
            .collect();
        let marks: Rc<Vec<Option<&'static str>>> =
            Rc::new(self.listed.iter().map(|&e| self.marked(list, e)).collect());
        let (listed, list, chosen) = (self.listed.clone(), list.clone(), self.chosen);
        let (me, drawn, view, thumbs) = (
            cx.entity().downgrade(),
            theme.clone(),
            cx.entity_id(),
            self.thumbs.clone(),
        );
        let shown = rows(
            "conflict-overview",
            self.overview_scroll.clone(),
            tops,
            tile_height,
            view,
            move |range, _, window, cx| {
                let theme = &drawn;
                let c = &theme.colours;
                range
                    .filter_map(|at| {
                        let line = match lines.get(at)? {
                            Line::Folder(folder, count) => div()
                                .flex()
                                .items_end()
                                .gap(theme::GAP)
                                .h(folder_height)
                                .px(gap)
                                .pb(theme::GAP_TINY)
                                .child(
                                    label(theme, theme.body(), c.ink, folder.clone())
                                        .font_weight(theme.semibold),
                                )
                                .child(label(
                                    theme,
                                    theme.small(),
                                    c.ink3,
                                    crate::words::count(*count),
                                ))
                                .into_any_element(),
                            Line::Tiles(places) => {
                                let pixels =
                                    (f32::from(side) * window.scale_factor()).round() as u32;
                                let tiles = places.clone().map(|place| {
                                    let entry = listed[place];
                                    let picture =
                                        super::tree::in_use(&list, entry).and_then(|file| {
                                            crate::ui::thumbs::thumb(
                                                &thumbs,
                                                &file,
                                                (pixels, pixels),
                                                view,
                                                cx,
                                            )
                                        });
                                    let shown = &list.entries[entry];
                                    let first = &list.textures[shown.item.members[0]].texture;
                                    let name: gpui::SharedString =
                                        super::tree::file_name(shown, first).into();
                                    let me = me.clone();
                                    let current = place == chosen;
                                    div()
                                        .id(("overview-tile", place))
                                        .flex()
                                        .flex_col()
                                        .flex_none()
                                        .w(side)
                                        .gap(theme::GAP_SMALL)
                                        .cursor_pointer()
                                        .when(shown.state.is_reviewed() && !current, |d| {
                                            d.opacity(theme::DIMMED)
                                        })
                                        .child(
                                            div()
                                                .relative()
                                                .size(side)
                                                .rounded(theme::GAP_HAIR)
                                                .bg(c.ctl)
                                                .overflow_hidden()
                                                .when(current, |d| {
                                                    d.border_2().border_color(c.focus)
                                                })
                                                .when_some(picture, |d, picture| {
                                                    d.child(img(picture).size_full())
                                                })
                                                .when_some(marks[place], |d, mark| {
                                                    let tone = match mark {
                                                        "triangle-alert" => c.warn,
                                                        "refresh-cw" => c.accent,
                                                        _ => c.ink2,
                                                    };
                                                    d.child(
                                                        div()
                                                            .absolute()
                                                            .top(theme::GAP_TINY)
                                                            .right(theme::GAP_TINY)
                                                            .p(theme::GAP_TINY)
                                                            .rounded(theme::CORNER)
                                                            .bg(c.panel)
                                                            .child(icon(mark, theme.icon(), tone)),
                                                    )
                                                }),
                                        )
                                        .child(watched(
                                            div()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .sized_text(theme, theme.small())
                                                .text_color(c.ink2),
                                            name.clone(),
                                            name,
                                            true,
                                        ))
                                        .on_click(move |_, _, cx| {
                                            let _ =
                                                me.update(cx, |view, cx| view.open_tile(place, cx));
                                        })
                                });
                                div()
                                    .flex()
                                    .gap(gap)
                                    .px(gap)
                                    .h(tile_height + gap)
                                    .children(tiles)
                                    .into_any_element()
                            }
                        };
                        Some(line)
                    })
                    .collect()
            },
        );
        let (cell, me) = (self.overview_width.clone(), cx.entity_id());
        let measured = canvas(
            move |bounds, _, cx| {
                if cell.replace(bounds.size.width) != bounds.size.width {
                    crate::ui::redraw_after(me, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .bg(c.well)
            .child(measured)
            .child(shown)
            .child(bar(theme, self.overview_scroll.clone(), view))
            .into_any_element()
    }
}
