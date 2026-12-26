//! Two versions compared closely: the one focused and the one the game uses, wiped across each
//! other or as where their pixels differ.

use super::ConflictsView;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::{count, put};
use crate::workspace::textures::Difference;
use crate::workspace::textures::conflict_list::ConflictList;
use gpui::{
    AnyElement, AppContext, Bounds, Context, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, StyledImage, canvas, div,
    prelude::FluentBuilder, px, size,
};
use rimstack_core::mods::versions::Source;
use rimstack_core::say;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Survey,
    Wipe,
    Difference,
}

struct Cutting;

/// The difference read, for which two files.
pub(super) type Read = Option<((PathBuf, PathBuf), Result<Difference, String>)>;

impl ConflictsView {
    /// The focused version's file and the one in use, of the first texture of the entry.
    fn two(&self, list: &ConflictList, entry: usize) -> Option<(PathBuf, PathBuf, bool)> {
        let drawn = self.survey.drawn.as_ref()?;
        let first = list.entries[entry].item.members[0];
        let texture = &list.textures[first].texture;
        let (focus, in_use) = (self.focused_in(texture)?, texture.in_use);
        if focus == in_use {
            return None;
        }
        let file = |at: usize| drawn.files.first()?.get(at)?.clone();
        let compressed = [focus, in_use]
            .iter()
            .any(|&at| !matches!(texture.versions[at].source, Source::Png));
        Some((file(focus)?, file(in_use)?, compressed))
    }

    pub(super) fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.look = look;
        self.read_difference(cx);
        cx.notify();
    }

    /// Reads the difference when it is shown and its two files changed.
    pub(super) fn read_difference(&mut self, cx: &mut Context<Self>) {
        if self.look != Look::Difference {
            return;
        }
        let Some((list, entry)) = self.list.clone().zip(self.entry()) else {
            return;
        };
        let Some((from, to, compressed)) = self.two(&list, entry) else {
            return;
        };
        if self
            .difference
            .as_ref()
            .is_some_and(|(of, _)| *of == (from.clone(), to.clone()))
        {
            return;
        }
        let app = crate::ui::app(cx);
        self.differing.run(
            "texture difference",
            cx,
            move |_| {
                let found = app.difference_of(&from, &to, compressed);
                (
                    (from, to),
                    found.map_err(|problem| crate::words::said_of(&problem)),
                )
            },
            |view, read, cx| {
                view.difference = Some(read);
                cx.notify();
            },
        );
    }

    pub(super) fn two_board(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let first = list.entries[entry].item.members[0];
        let shown = &list.textures[first];
        let texture = &shown.texture;
        let in_use = texture.in_use;
        let focus = self.focused_in(texture).unwrap_or(in_use);
        let name = |at: usize| list.owner(texture.versions[at].owner).name.clone();
        let message = |said: String| {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .bg(c.well)
                .child(label(theme, theme.body(), c.ink2, said))
                .into_any_element()
        };
        let Some((focused, used, _)) = self.two(list, entry) else {
            return message(match focus == in_use {
                true => put(&say!(
                    "In Grid, select a different version to compare with the current one."
                )),
                false => put(&say!("Reading the textures…")),
            });
        };
        let used_pixels = shown.pixels.get(in_use).copied().flatten();
        let focused_pixels = shown.pixels.get(focus).copied().flatten();
        let same_size = focused_pixels.is_some() && focused_pixels == used_pixels;
        let pixels = match self.look {
            Look::Difference => used_pixels.or(focused_pixels),
            _ => focused_pixels,
        };
        let room = self.survey.room.get().size;
        let margin = theme::GAP_LARGE;
        let mut caption = theme.line(theme.body()) + theme::GAP;
        if self.look == Look::Difference && !same_size {
            caption += theme.line(theme.small()) + theme::GAP;
        }
        let (w, h) = pixels.unwrap_or((1, 1));
        let ratio = w.max(1) as f32 / h.max(1) as f32;
        let height = (room.height - margin * 2. - caption).max(px(1.));
        let width = (room.width - margin * 2.).max(px(1.)).min(height * ratio);
        let picture = size(width, width / ratio);
        let pictures = self
            .survey
            .pictures
            .of(&format!("two:{}", list.entries[entry].item.key), cx);
        let (room_cell, me) = (self.survey.room.clone(), cx.entity_id());
        let measured = canvas(
            move |bounds, _, cx| {
                if room_cell.replace(bounds) != bounds {
                    crate::ui::redraw_after(me, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let board = div()
            .id("conflicts-two")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .gap(theme::GAP)
            .p(margin)
            .overflow_hidden()
            .bg(c.well)
            .child(measured);
        match self.look {
            Look::Difference => {
                let stretched = used_pixels.filter(|_| !same_size).map(|(w, h)| {
                    let size = format!("{w} × {h}");
                    put(&say!("{} scaled to {} for comparison", name(focus), size))
                });
                let (said, file) = match &self.difference {
                    Some((of, Ok(found))) if *of == (focused.clone(), used.clone()) => {
                        let said = match found.differing {
                            0 => put(&say!("{} and {} are the same", name(focus), name(in_use))),
                            n => put(&say!(
                                "{} of {} pixels differ between {} and {} ({}%)",
                                count(n as usize),
                                count(found.total as usize),
                                name(focus),
                                name(in_use),
                                format!("{:.1}", 100. * n as f64 / found.total.max(1) as f64)
                            )),
                        };
                        (said, Some(found.file.clone()))
                    }
                    Some((_, Err(problem))) => (problem.clone(), None),
                    _ => (put(&say!("Reading the textures…")), None),
                };
                board
                    .child(label(theme, theme.body(), c.ink, said))
                    .when_some(stretched, |d, said| {
                        d.child(label(theme, theme.small(), c.ink3, said))
                    })
                    .when_some(file, |d, file| {
                        d.child(
                            div().w(picture.width).h(picture.height).child(
                                pictures
                                    .img(PathBuf::from(file))
                                    .size_full()
                                    .object_fit(ObjectFit::Fill),
                            ),
                        )
                    })
                    .into_any_element()
            }
            _ => {
                let cut = picture.width * self.cut;
                let handle = theme.icon() * 2.;
                board
                    .child(
                        div()
                            .flex()
                            .w(picture.width)
                            .justify_between()
                            .child(label(theme, theme.body(), c.ink, name(focus)))
                            .child(label(theme, theme.body(), c.brand, name(in_use))),
                    )
                    .child(
                        div()
                            .id("conflicts-wipe")
                            .relative()
                            .w(picture.width)
                            .h(picture.height)
                            .child(
                                pictures
                                    .img(used.clone())
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                    .object_fit(ObjectFit::Fill),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(cut)
                                    .overflow_hidden()
                                    .child(
                                        pictures
                                            .img(focused.clone())
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .w(picture.width)
                                            .h(picture.height)
                                            .object_fit(ObjectFit::Fill),
                                    ),
                            )
                            .child(
                                div()
                                    .id("conflicts-wipe-handle")
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(cut - handle / 2.)
                                    .w(handle)
                                    .cursor_col_resize()
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(handle / 2. - px(1.))
                                            .w(px(2.))
                                            .bg(c.focus),
                                    )
                                    .on_drag(Cutting, |_, _, _, cx| {
                                        cx.new(|_| crate::ui::divider::Ghost)
                                    }),
                            )
                            .on_drag_move::<Cutting>(cx.listener(
                                |view, event: &gpui::DragMoveEvent<Cutting>, _, cx| {
                                    let bounds: Bounds<Pixels> = event.bounds;
                                    let at = event.event.position.x - bounds.left();
                                    view.cut = (at / bounds.size.width.max(px(1.))).clamp(0., 1.);
                                    cx.notify();
                                },
                            )),
                    )
                    .into_any_element()
            }
        }
    }
}
