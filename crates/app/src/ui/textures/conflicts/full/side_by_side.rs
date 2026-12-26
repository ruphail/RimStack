//! Full screen side by side: each mod's version of the sides shown, a column a mod, all at one
//! zoom.

use super::super::ConflictsView;
use super::super::surface::{Cell_, Size};
use crate::ui::pictures::Shown;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::put;
use crate::workspace::textures::conflict_list::ConflictList;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, StyledImage, div, point, prelude::FluentBuilder, px,
};
use rimstack_core::mods::versions::Owner;
use rimstack_core::say;

/// Where a version is drawn: its place in the grid, the cell's size, the largest version's
/// pixels and the zoom.
struct Place {
    member: usize,
    column: usize,
    cell: gpui::Size<Pixels>,
    largest: (u32, u32),
    zoom: f32,
}

impl ConflictsView {
    /// The columns, and the zoom they are drawn at: the largest whole one that fits `room`.
    pub(super) fn side_by_side(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        room: gpui::Size<Pixels>,
        pictures: &Shown,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f32) {
        let members = &list.entries[entry].item.members;
        let rows: Vec<usize> = (0..members.len())
            .filter(|m| self.full_member.is_none_or(|only| only == *m))
            .collect();
        let version_of = |m: usize, owner: Owner| {
            let versions = &list.textures[members[m]].texture.versions;
            versions.iter().position(|v| v.owner == owner)
        };
        let columns: Vec<Owner> = Self::columns(list, entry)
            .into_iter()
            .filter(|&o| rows.iter().any(|&m| version_of(m, o).is_some()))
            .collect();
        let mut largest = (1u32, 1u32);
        for &m in &rows {
            for &owner in &columns {
                let pixels = version_of(m, owner)
                    .and_then(|v| list.textures[members[m]].pixels.get(v).copied().flatten());
                if let Some((w, h)) = pixels {
                    largest = (largest.0.max(w), largest.1.max(h));
                }
            }
        }
        let gap = theme::GAP_LARGE;
        let caption = super::super::caption::height(theme);
        let (across, down) = (columns.len().max(1) as f32, rows.len().max(1) as f32);
        let wide = (f32::from(room.width) - f32::from(gap) * (across - 1.)) / across;
        let high = (f32::from(room.height) - f32::from(caption) - f32::from(gap) * down) / down;
        let fit = (wide / largest.0 as f32).min(high / largest.1 as f32);
        let zoom = self.full_zoom.unwrap_or(match fit >= 1. {
            true => fit.floor(),
            false => fit.max(0.01),
        });
        let cell = gpui::size(px(largest.0 as f32 * zoom), px(largest.1 as f32 * zoom));
        let mut shown = Vec::new();
        for (column, &owner) in columns.iter().enumerate() {
            let head = super::super::caption::caption(
                theme,
                list,
                entry,
                Cell_ {
                    member: rows[0],
                    owner,
                    version: version_of(rows[0], owner),
                },
                self.survey.drawn.as_deref(),
                point(px(0.), px(0.)),
                cell.width,
            );
            let mut cells = Vec::new();
            for &member in &rows {
                let place = Place {
                    member,
                    column,
                    cell,
                    largest,
                    zoom,
                };
                cells.push(self.compared(theme, list, entry, owner, place, pictures, cx));
            }
            shown.push(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(gap)
                    .child(div().relative().w(cell.width).h(caption).child(head))
                    .children(cells),
            );
        }
        let grid = div()
            .flex()
            .items_start()
            .justify_center()
            .gap(gap)
            .children(shown);
        (grid.into_any_element(), zoom)
    }

    #[allow(clippy::too_many_arguments)]
    fn compared(
        &self,
        theme: &Theme,
        list: &ConflictList,
        entry: usize,
        owner: Owner,
        place: Place,
        pictures: &Shown,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let shown = &list.textures[list.entries[entry].item.members[place.member]];
        let version = shown.texture.versions.iter().position(|v| v.owner == owner);
        let cell = div()
            .id(("full-compared", place.member * 64 + place.column))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(place.cell.width)
            .h(place.cell.height)
            .rounded(theme::GAP_HAIR)
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| view.focus_mod(owner, cx)));
        let Some(version) = version else {
            return cell
                .border_1()
                .border_color(c.line)
                .child(label(theme, theme.small(), c.ink3, put(&say!("Missing"))))
                .into_any_element();
        };
        let (w, h) = shown
            .pixels
            .get(version)
            .copied()
            .flatten()
            .unwrap_or(place.largest);
        let scale = match self.size_shown(list, entry) {
            Size::Same => {
                let (lw, lh) = (place.largest.0 as f32, place.largest.1 as f32);
                (lw / w.max(1) as f32).min(lh / h.max(1) as f32) * place.zoom
            }
            Size::True => place.zoom,
        };
        let size = gpui::size(px(w as f32 * scale), px(h as f32 * scale));
        let picture = div()
            .relative()
            .w(size.width)
            .h(size.height)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(super::super::tile::checker(theme).size_full()),
            )
            .when_some(self.full_file(place.member, version), |d, file| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(pictures.img(file).size_full().object_fit(ObjectFit::Fill)),
                )
            });
        cell.child(picture)
            .when(self.survey.focus == owner, |d| {
                d.border_1().border_color(c.focus)
            })
            .when(shown.texture.in_use == version, |d| {
                d.children(super::super::tile::crop_marks(theme, place.cell.width))
            })
            .when(shown.texture.versions[version].hidden, |d| d.opacity(0.35))
            .into_any_element()
    }
}
