//! Every version of the texture looked at, on one surface: the same size or true to size,
//! zoomed and panned together.

use super::ConflictsView;
use crate::ui::button::Btn;
use crate::ui::controls::Choice;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, label, measure};
use crate::words::put;
use crate::workspace::textures::conflict_list::{ConflictList, Drawn};
use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled,
    Window, canvas, div, point, prelude::FluentBuilder, px, size,
};
use rimstack_core::mods::versions::{Owner, Texture};
use rimstack_core::say;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Same,
    True,
}

pub const ZOOMS: [f32; 4] = [0., 1., 2., 4.];

pub struct Survey {
    /// The entry drawn, in the list it was read from.
    pub(super) of: Option<(usize, std::sync::Arc<ConflictList>)>,
    pub(super) drawn: Option<Rc<Drawn>>,
    /// The mod whose version is focused on every side of the texture.
    pub focus: Owner,
    pub size: Option<Size>,
    /// 0 fits each version to its place.
    pub zoom: f32,
    pub(super) pan: Point<f32>,
    /// Where the pointer is, as a share of the picture's width and height.
    pub(super) pointer: Option<Point<f32>>,
    pub(super) raise: bool,
    pub(super) room: Rc<Cell<Bounds<Pixels>>>,
    pub(super) placed: Rc<RefCell<Vec<Placed>>>,
    dragged: Option<(Point<Pixels>, Point<f32>)>,
    /// The press moved the pictures, so its release opens nothing.
    pub(super) panned: bool,
    pub(super) pictures: crate::ui::pictures::Pictures,
}

impl Default for Survey {
    fn default() -> Self {
        Self {
            of: None,
            drawn: None,
            focus: Owner::Game,
            size: None,
            zoom: 0.,
            pan: point(0.5, 0.5),
            pointer: None,
            raise: true,
            room: Rc::default(),
            placed: Rc::default(),
            dragged: None,
            panned: false,
            pictures: Default::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub picture: Bounds<Pixels>,
    pub member: usize,
    pub version: usize,
}

/// A place on the surface: a member's version, or a member a version lacks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell_ {
    pub member: usize,
    pub owner: Owner,
    pub version: Option<usize>,
}

impl ConflictsView {
    pub(super) fn entry(&self) -> Option<usize> {
        self.listed.get(self.chosen).copied()
    }

    /// Reads what the entry looked at is drawn from, when it or the list changed.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        let (Some(list), Some(entry)) = (self.list.clone(), self.entry()) else {
            self.survey.of = None;
            self.survey.drawn = None;
            return;
        };
        let same = self.survey.of.as_ref();
        if same.is_some_and(|(e, l)| *e == entry && std::sync::Arc::ptr_eq(l, &list)) {
            return;
        }
        let moved = same.is_none_or(|(e, l)| {
            l.entries.get(*e).map(|x| &x.item.key) != Some(&list.entries[entry].item.key)
        });
        let first = &list.textures[list.entries[entry].item.members[0]].texture;
        let columns = Self::columns(&list, entry);
        let kept = self.focus_owner.as_ref().and_then(|owner| {
            columns
                .iter()
                .copied()
                .find(|&o| &list.owner(o).key == owner)
        });
        self.survey.focus = kept.unwrap_or(first.versions[first.in_use].owner);
        if moved {
            self.full_member = None;
            self.survey.pan = point(0.5, 0.5);
            self.survey.pointer = None;
            self.survey.drawn = None;
            self.survey.size = None;
        }
        self.survey.of = Some((entry, list.clone()));
        let (app, members) = (crate::ui::app(cx), list.members_of(entry));
        self.drawing.run(
            "texture pictures",
            cx,
            move |_| app.drawn(&members),
            |view, drawn, cx| {
                view.survey.drawn = Some(Rc::new(drawn));
                view.full |= std::mem::take(&mut view.full_once_drawn);
                view.read_difference(cx);
                cx.notify();
            },
        );
    }

    /// The owners of the versions shown, as columns, in load order.
    pub(super) fn columns(list: &ConflictList, entry: usize) -> Vec<Owner> {
        let mut owners: Vec<Owner> = list.entries[entry]
            .item
            .members
            .iter()
            .flat_map(|&t| list.textures[t].texture.versions.iter().map(|v| v.owner))
            .collect();
        owners.sort();
        owners.dedup();
        owners
    }

    /// Rows and columns: a set's sides by its versions, one texture's versions wrapped.
    pub fn grid(&self) -> Option<(usize, usize)> {
        let (entry, list) = self.survey.of.as_ref()?;
        let members = list.entries[*entry].item.members.len();
        let columns = Self::columns(list, *entry).len();
        if members > 1 {
            return Some((members, columns));
        }
        let room = self.survey.room.get().size;
        let (columns, _) = wrapped(columns, room, self.caption_height_for(), theme::GAP_LARGE);
        Some((self.versions_shown().div_ceil(columns.max(1)), columns))
    }

    fn versions_shown(&self) -> usize {
        self.survey
            .of
            .as_ref()
            .map_or(0, |(e, l)| Self::columns(l, *e).len())
    }

    fn caption_height_for(&self) -> Pixels {
        self.caption_height.get()
    }

    pub fn step_version(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some((entry, list)) = self.survey.of.clone() else {
            return;
        };
        let columns = Self::columns(&list, entry);
        let Some(at) = columns.iter().position(|&o| o == self.survey.focus) else {
            return;
        };
        let to = (at as isize + by).rem_euclid(columns.len() as isize) as usize;
        self.focus_mod(columns[to], cx);
    }

    /// A tile clicked: its version full screen, alone when it is one side of a set.
    pub(crate) fn open_version(&mut self, owner: Owner, member: usize, cx: &mut Context<Self>) {
        if self.survey.panned {
            return;
        }
        self.focus_mod(owner, cx);
        let set = self.survey.of.as_ref();
        let set = set.is_some_and(|(e, l)| l.entries[*e].item.members.len() > 1);
        self.set_full(true, cx);
        self.full_member = set.then_some(member);
    }

    pub(super) fn focus_mod(&mut self, owner: Owner, cx: &mut Context<Self>) {
        self.survey.focus = owner;
        if let Some((_, list)) = &self.survey.of {
            self.focus_owner = Some(list.owner(owner).key.clone());
        }
        self.read_difference(cx);
        cx.notify();
    }

    /// The focused mod's version of a texture, `None` where it has none.
    pub(super) fn focused_in(&self, texture: &Texture) -> Option<usize> {
        let versions = texture.versions.iter();
        versions.clone().position(|v| v.owner == self.survey.focus)
    }

    fn set_size(&mut self, size: Size, cx: &mut Context<Self>) {
        self.survey.size = Some(size);
        cx.notify();
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.survey.zoom = zoom;
        cx.notify();
    }

    /// Ctrl and the wheel step through the zooms, closer on the point under the pointer.
    fn wheel_zoom(&mut self, event: &gpui::ScrollEvent, cx: &mut Context<Self>) {
        if !(event.modifiers.control || event.modifiers.platform) {
            return;
        }
        cx.stop_propagation();
        let theme = cx.global::<Theme>();
        let up = event.delta.pixel_delta(theme.line(theme.body())).y;
        let at = ZOOMS
            .iter()
            .position(|z| *z == self.survey.zoom)
            .unwrap_or(0);
        let to = match up {
            up if up > px(0.) => (at + 1).min(ZOOMS.len() - 1),
            up if up < px(0.) => at.saturating_sub(1),
            _ => return,
        };
        if to > at
            && let Some(pointer) = self.survey.pointer
        {
            self.survey.pan = pointer;
        }
        self.set_zoom(ZOOMS[to], cx);
    }

    fn point_at(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((from, pan)) = self.survey.dragged.filter(|_| event.dragging()) {
            let moved = event.position - from;
            self.survey.panned |= moved.x.abs() + moved.y.abs() > theme::GAP_TINY;
            let placed = self.survey.placed.borrow().first().copied();
            if let Some(placed) = placed {
                let over = |side: Pixels| f32::from(side).max(1.);
                self.survey.pan = point(
                    (pan.x - f32::from(moved.x) / over(placed.picture.size.width)).clamp(0., 1.),
                    (pan.y - f32::from(moved.y) / over(placed.picture.size.height)).clamp(0., 1.),
                );
            }
            cx.notify();
            return;
        }
        let placed = self.survey.placed.borrow().clone();
        let over = placed.iter().find(|p| p.picture.contains(&event.position));
        let pointer = over.map(|p| {
            let at = event.position - p.picture.origin;
            point(
                f32::from(at.x) / f32::from(p.picture.size.width).max(1.),
                f32::from(at.y) / f32::from(p.picture.size.height).max(1.),
            )
        });
        let readout = over.zip(pointer).and_then(|(p, at)| self.readout(p, at));
        crate::ui::around::change(cx, |around| around.pixel = readout);
        self.survey.pointer = pointer;
    }

    fn readout(&self, placed: &Placed, at: Point<f32>) -> Option<String> {
        let drawn = self.survey.drawn.as_ref()?;
        let picture = drawn
            .pictures
            .get(placed.member)?
            .get(placed.version)?
            .as_ref()?;
        let x = ((at.x * picture.width() as f32) as u32).min(picture.width().saturating_sub(1));
        let y = ((at.y * picture.height() as f32) as u32).min(picture.height().saturating_sub(1));
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        let colour = format!("#{r:02x}{g:02x}{b:02x}");
        let opacity = (f32::from(a) / 2.55).round() as u32;
        Some(put(&say!(
            "Pixel {}, {}: {}, {}% opaque",
            x,
            y,
            colour,
            opacity
        )))
    }

    fn pointer_left(&mut self, cx: &mut Context<Self>) {
        crate::ui::around::change(cx, |around| around.pixel = None);
        self.survey.pointer = None;
    }

    pub(super) fn surface(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let Some(list) = self.list.clone() else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(label(
                    theme,
                    theme.body(),
                    c.ink3,
                    put(&say!("Reading the textures…")),
                ))
                .into_any_element();
        };
        let panel = |inner: AnyElement| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(inner)
                .into_any_element()
        };
        if let Some(asked) = self.asked(theme, cx) {
            return panel(asked);
        }
        if self.overview && !self.listed.is_empty() {
            return panel(self.overview_board(theme, &list, cx));
        }
        let shown = self
            .survey
            .of
            .clone()
            .filter(|_| !self.done && !self.listed.is_empty());
        let Some((entry, list)) = shown else {
            return panel(self.finished(theme, &list, cx));
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.toolbar(theme, &list, entry, window, cx))
            .children(self.flag(theme, &list, entry, cx))
            .child(match self.look {
                super::two::Look::Survey => self.board(theme, &list, entry, window, cx),
                _ => self.two_board(theme, &list, entry, cx),
            })
            .child(self.action_bar(theme, &list, entry, cx))
            .into_any_element()
    }

    fn toolbar(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let key = list.entries[entry].item.key.trim_end_matches('*');
        let (folder, file) = key.rsplit_once('/').map_or(("", key), |(f, n)| (f, n));
        let place = put(&say!("{} of {}", self.chosen + 1, self.listed.len()));
        let looks = [say!("Grid"), say!("Split view"), say!("Difference")]
            .map(|s| SharedString::from(put(&s)));
        let look_at = self.look as usize;
        let sizes = [say!("Same size"), say!("True size")].map(|s| SharedString::from(put(&s)));
        let size_at = usize::from(self.size_shown(list, entry) == Size::True);
        let zooms =
            [say!("Fit"), say!("1×"), say!("2×"), say!("4×")].map(|s| SharedString::from(put(&s)));
        let zoom_at = ZOOMS
            .iter()
            .position(|z| *z == self.survey.zoom)
            .unwrap_or(0);
        let faint = self
            .survey
            .drawn
            .as_ref()
            .is_some_and(|d| d.raised.iter().flatten().any(Option::is_some));
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(theme::GAP_LARGE)
            .px(theme::GAP_LARGE)
            .py(theme::GAP)
            .border_b_1()
            .border_color(c.edge)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .overflow_hidden()
                    .min_w(measure(window, theme, file, theme.body(), theme.semibold))
                    .child({
                        let folder: SharedString = format!("{folder}/").into();
                        crate::ui::widgets::watched(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_start()
                                .sized_text(theme, theme.body())
                                .text_color(c.ink3),
                            folder.clone(),
                            folder,
                            true,
                        )
                    })
                    .child(
                        label(theme, theme.body(), c.ink, file.to_string())
                            .flex_none()
                            .font_weight(theme.semibold),
                    ),
            )
            .child(label(theme, theme.small(), c.ink2, place))
            .when(faint, |d| {
                d.child(
                    Btn::new("conflicts-raise", put(&say!("Boost opacity")))
                        .primary_if(self.survey.raise)
                        .tip(put(&say!(
                            "Increase preview opacity without changing the files"
                        )))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.survey.raise = !view.survey.raise;
                            cx.notify();
                        })),
                )
            })
            .child(
                Choice::new("conflicts-look", looks.to_vec(), look_at)
                    .title(put(&say!("Compare")))
                    .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                        let looks = [
                            super::two::Look::Survey,
                            super::two::Look::Wipe,
                            super::two::Look::Difference,
                        ];
                        view.set_look(looks[at.min(2)], cx)
                    })),
            )
            .when(self.look == super::two::Look::Survey, |d| {
                d.child(
                    Choice::new("conflicts-size", sizes.to_vec(), size_at)
                        .title(put(&say!("Size")))
                        .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                            view.set_size([Size::Same, Size::True][at.min(1)], cx)
                        })),
                )
            })
            .when(self.look == super::two::Look::Survey, |d| {
                d.child(
                    Choice::new("conflicts-zoom", zooms.to_vec(), zoom_at)
                        .title(put(&say!("Zoom")))
                        .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                            view.set_zoom(ZOOMS[at.min(3)], cx)
                        })),
                )
            })
            .into_any_element()
    }

    /// Same when the versions' sizes differ, unless chosen.
    pub(super) fn size_shown(&self, list: &ConflictList, entry: usize) -> Size {
        self.survey.size.unwrap_or(match list.sizes_differ(entry) {
            true => Size::Same,
            false => Size::True,
        })
    }

    fn board(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let members = &list.entries[entry].item.members;
        let owners = Self::columns(list, entry);
        let gap = theme::GAP_LARGE;
        let caption = super::caption::height(theme);
        self.caption_height.set(caption);
        let room = self.survey.room.get();
        let side_names: Vec<String> = match members.len() {
            1 => Vec::new(),
            _ => members
                .iter()
                .map(|&t| super::caption::side_of(&list.textures[t].texture.name))
                .collect(),
        };
        let names_width = side_names
            .iter()
            .map(|n| measure(window, theme, n, theme.small(), FontWeight::NORMAL))
            .fold(px(0.), Pixels::max);
        let inner = size(
            (room.size.width - gap * 2. - names_width).max(px(1.)),
            (room.size.height - gap * 2.).max(px(1.)),
        );
        let (columns, side) = match members.len() {
            1 => wrapped(owners.len(), inner, caption, gap),
            rows => (
                owners.len(),
                fitted(owners.len(), rows, inner, caption, gap, true),
            ),
        };
        let cells: Vec<Cell_> = members
            .iter()
            .enumerate()
            .flat_map(|(member, &t)| {
                let versions = &list.textures[t].texture.versions;
                owners.iter().map(move |&owner| Cell_ {
                    member,
                    owner,
                    version: versions.iter().position(|v| v.owner == owner),
                })
            })
            .collect();
        let largest = cells
            .iter()
            .filter_map(|cell| {
                let t = members[cell.member];
                list.textures[t]
                    .pixels
                    .get(cell.version?)
                    .copied()
                    .flatten()
            })
            .fold((1, 1), |(w, h), (pw, ph)| (w.max(pw), h.max(ph)));
        let size_shown = self.size_shown(list, entry);
        self.survey.placed.borrow_mut().clear();
        let used = side * columns as f32 + gap * columns.saturating_sub(1) as f32;
        let spare = ((inner.width - used) / 2.).max(px(0.));
        let origin = room.origin + point(gap + names_width + spare, gap);
        let mut tiles = Vec::new();
        for (at, cell) in cells.iter().enumerate() {
            let (row, column) = match members.len() {
                1 => (at / columns.max(1), at % columns.max(1)),
                _ => (
                    cell.member,
                    owners.iter().position(|o| *o == cell.owner).unwrap_or(0),
                ),
            };
            let caption_above = members.len() > 1;
            let top = match caption_above {
                true => caption + (side + gap) * row as f32,
                false => (side + caption + gap) * row as f32,
            };
            let left = (side + gap) * column as f32;
            let tile_origin = origin + point(left, top);
            tiles.push(self.tile(
                theme,
                list,
                entry,
                *cell,
                (tile_origin, side),
                (largest, size_shown),
                cx,
            ));
            let show_caption = !caption_above || cell.member == 0;
            if show_caption {
                let caption_top = match caption_above {
                    true => origin.y,
                    false => tile_origin.y + side,
                };
                tiles.push(super::caption::caption(
                    theme,
                    list,
                    entry,
                    *cell,
                    self.survey.drawn.as_deref(),
                    point(tile_origin.x - room.origin.x, caption_top - room.origin.y),
                    side,
                ));
            }
        }
        let names = side_names.into_iter().enumerate().map(|(row, name)| {
            let top = gap + caption + (side + gap) * row as f32 + side / 2.;
            div()
                .absolute()
                .left(spare + gap / 2.)
                .top(top - theme.line(theme.small()) / 2.)
                .child(label(theme, theme.small(), c.ink2, name))
                .into_any_element()
        });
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
        div()
            .id("conflicts-board")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(c.well)
            .child(measured)
            .children(tiles)
            .children(names)
            .on_mouse_move(
                cx.listener(|view, event: &MouseMoveEvent, _, cx| view.point_at(event, cx)),
            )
            .on_scroll(
                cx.listener(|view, event: &gpui::ScrollEvent, _, cx| view.wheel_zoom(event, cx)),
            )
            .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                if !hovered {
                    view.pointer_left(cx)
                }
            }))
            .when(self.survey.zoom > 0., |d| {
                d.cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, event: &gpui::MouseDownEvent, _, _| {
                            view.survey.dragged = Some((event.position, view.survey.pan));
                            view.survey.panned = false;
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|view, _, _, _| view.survey.dragged = None),
                    )
            })
            .into_any_element()
    }
}

/// The side of each place, `columns` by `rows` with a caption under or above each row.
fn fitted(
    columns: usize,
    rows: usize,
    room: gpui::Size<Pixels>,
    caption: Pixels,
    gap: Pixels,
    above: bool,
) -> Pixels {
    let (columns, rows) = (columns.max(1) as f32, rows.max(1) as f32);
    let across = (room.width - gap * (columns - 1.)) / columns;
    let captions = if above { caption } else { caption * rows };
    let down = (room.height - gap * (rows - 1.) - captions) / rows;
    across.min(down).max(px(1.))
}

/// The columns that draw `count` versions largest, and the side each gets.
fn wrapped(
    count: usize,
    room: gpui::Size<Pixels>,
    caption: Pixels,
    gap: Pixels,
) -> (usize, Pixels) {
    (1..=count.max(1))
        .map(|columns| {
            let rows = count.max(1).div_ceil(columns);
            (columns, fitted(columns, rows, room, caption, gap, false))
        })
        .fold(
            (1, px(0.)),
            |best, next| if next.1 > best.1 { next } else { best },
        )
}
