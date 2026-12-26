//! One version on the surface, with the menu that opens it.

use super::ConflictsView;
use super::surface::{Cell_, Placed, Size};
use crate::ui::menu::{self, Entry};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::put;
use crate::workspace::textures::conflict_list::ConflictList;
use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, StyledImage,
    Window, canvas, div, fill, point, prelude::FluentBuilder, px, size,
};
use rimstack_core::say;
use std::path::PathBuf;

impl ConflictsView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tile(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        cell: Cell_,
        (origin, side): (Point<Pixels>, Pixels),
        (largest, shown_as): ((u32, u32), Size),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let room = self.survey.room.get().origin;
        let local = origin - room;
        let member = cell.member;
        let t = list.entries[entry].item.members[member];
        let texture = &list.textures[t];
        let tile = div()
            .absolute()
            .left(local.x)
            .top(local.y)
            .size(side)
            .overflow_hidden();
        let Some(version) = cell.version else {
            return tile
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(c.line)
                .child(label(theme, theme.small(), c.ink3, put(&say!("Missing"))))
                .into_any_element();
        };
        let in_use = texture.texture.in_use == version;
        let focused = self.survey.focus == cell.owner;
        let owner = cell.owner;
        let pixels = texture.pixels.get(version).copied().flatten();
        let file = self.survey.drawn.as_ref().and_then(|d| {
            let raised = d
                .raised
                .get(cell.member)?
                .get(version)?
                .clone()
                .filter(|_| self.survey.raise);
            raised.or_else(|| d.files.get(cell.member)?.get(version)?.clone())
        });
        let shown =
            pixels.map(|(w, h)| shown_size((w, h), largest, shown_as, self.survey.zoom, side));
        let placed = shown.map(|shown| {
            let at = |free: Pixels, share: f32| match free >= px(0.) {
                true => free / 2.,
                false => free * share,
            };
            let offset = point(
                at(side - shown.width, self.survey.pan.x),
                at(side - shown.height, self.survey.pan.y),
            );
            Bounds::new(offset, shown)
        });
        if let Some(placed) = placed {
            self.survey.placed.borrow_mut().push(Placed {
                picture: Bounds::new(origin + placed.origin, placed.size),
                member: cell.member,
                version,
            });
        }
        let key = format!("{}:{}", list.entries[entry].item.key, self.survey.raise);
        let pictures = self.survey.pictures.of(&key, cx);
        tile.id((
            "conflict-tile",
            cell.member * versions_count(list, entry) + version,
        ))
        .cursor_pointer()
        .on_click(cx.listener(move |view, _, _, cx| view.open_version(owner, member, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                view.focus_mod(owner, cx);
                view.open_menu(member, version, event.position, window, cx);
            }),
        )
        .rounded(theme::GAP_HAIR)
        .when_some(placed.zip(file), |d, (placed, file)| {
            let place = |e: gpui::Div| {
                e.absolute()
                    .left(placed.origin.x)
                    .top(placed.origin.y)
                    .w(placed.size.width)
                    .h(placed.size.height)
            };
            d.child(place(div()).child(checker(theme).size_full()))
                .child(
                    place(div()).child(
                        pictures
                            .img(PathBuf::from(&file))
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    ),
                )
        })
        .when(placed.is_none(), |d| {
            d.flex().items_center().justify_center().child(label(
                theme,
                theme.small(),
                c.ink3,
                put(&say!("Cannot be shown")),
            ))
        })
        .when(texture.texture.versions[version].hidden, |d| {
            d.opacity(0.35)
        })
        .when(focused, |d| d.border_1().border_color(c.focus))
        .when(in_use, |d| d.children(crop_marks(theme, side)))
        .into_any_element()
    }

    /// The version's picture as drawn, and the folder of its loose file where it has one.
    pub(crate) fn open_menu(
        &self,
        member: usize,
        version: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((entry, list)) = &self.survey.of else {
            return;
        };
        let texture = &list.textures[list.entries[*entry].item.members[member]].texture;
        let Some(shown) = texture.versions.get(version) else {
            return;
        };
        let drawn = self.survey.drawn.as_ref();
        let image = drawn.and_then(|d| d.files.get(member)?.get(version)?.clone());
        let mut entries = vec![Entry::Title(list.owner(shown.owner).name.clone().into())];
        if let Some(image) = image {
            let open = Entry::item(put(&say!("Open image")), move |_, cx| {
                cx.open_with_system(&image)
            });
            entries.push(open.icon("image").into());
        }
        if let Some(file) = shown.files.first().cloned() {
            let folder = Entry::item(put(&say!("Open folder")), move |_, cx| {
                cx.reveal_path(&file)
            });
            entries.push(folder.icon("folder-open").into());
        }
        if let Some(side) = self.one_side_choice(member, version) {
            let (me, owner) = (cx.entity().downgrade(), shown.owner);
            let chosen = Entry::item(put(&say!("Use for {} only", side)), move |_, cx| {
                let _ = me.update(cx, |view, cx| view.use_member(member, owner, cx));
            });
            entries.push(chosen.icon("check").into());
        }
        if entries.len() > 1 {
            menu::open_at(at, entries, window, cx);
        }
    }
}

impl ConflictsView {
    /// The side's name when a version of one side of a set can be used alone: not in use, and
    /// one `to_use` takes.
    pub(super) fn one_side_choice(&self, member: usize, version: usize) -> Option<String> {
        let (entry, list) = self.survey.of.as_ref()?;
        let members = &list.entries[*entry].item.members;
        let texture = &list.textures[*members.get(member)?].texture;
        let usable = members.len() > 1
            && version != texture.in_use
            && rimstack_core::mods::versions::to_use(texture, version).is_ok();
        usable.then(|| super::caption::side_of(&texture.name))
    }
}

pub(super) fn versions_count(list: &ConflictList, entry: usize) -> usize {
    let members = list.entries[entry].item.members.iter();
    members
        .map(|&t| list.textures[t].texture.versions.len())
        .max()
        .unwrap_or(1)
}

/// Gold corners: the version the game uses.
pub(super) fn crop_marks(theme: &Theme, side: Pixels) -> Vec<gpui::Div> {
    let (gold, arm, weight) = (
        theme.colours.brand,
        (side / 6.).min(theme.sized(18.)),
        px(2.),
    );
    let corner = |left: bool, top: bool| {
        let place = |d: gpui::Div| {
            let d = if left { d.left_0() } else { d.right_0() };
            if top { d.top_0() } else { d.bottom_0() }
        };
        [
            place(div().absolute().w(arm).h(weight).bg(gold)),
            place(div().absolute().w(weight).h(arm).bg(gold)),
        ]
    };
    [(true, true), (false, true), (true, false), (false, false)]
        .into_iter()
        .flat_map(|(l, t)| corner(l, t))
        .collect()
}

pub(super) fn checker(theme: &Theme) -> gpui::Canvas<()> {
    let (dark, light, step) = (theme.colours.ctl, theme.colours.seg, theme.sized(8.));
    canvas(
        |_, _, _| (),
        move |area: Bounds<Pixels>, _, window, _| {
            window.paint_quad(fill(area, dark));
            let across = (area.size.width / step).ceil() as usize;
            let down = (area.size.height / step).ceil() as usize;
            for row in 0..down {
                for column in (row % 2..across).step_by(2) {
                    let corner = point(
                        area.left() + step * column as f32,
                        area.top() + step * row as f32,
                    );
                    let square = size(
                        step.min(area.right() - corner.x),
                        step.min(area.bottom() - corner.y),
                    );
                    window.paint_quad(fill(Bounds::new(corner, square), light));
                }
            }
        },
    )
}

/// The size a version is drawn at in a place `side` wide.
pub(super) fn shown_size(
    (width, height): (u32, u32),
    (largest_w, largest_h): (u32, u32),
    shown_as: Size,
    zoom: f32,
    side: Pixels,
) -> gpui::Size<Pixels> {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let long = w.max(h);
    let scale = match (shown_as, zoom > 0.) {
        (Size::Same, false) => f32::from(side) / long,
        (Size::True, false) => f32::from(side) / largest_w.max(largest_h).max(1) as f32,
        (Size::Same, true) => zoom * largest_w.max(largest_h) as f32 / long,
        (Size::True, true) => zoom,
    };
    size(px(w * scale), px(h * scale))
}
