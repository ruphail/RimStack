//! What is written under a version: where it loads, whose it is, its size, and whether the
//! game uses it.

use super::surface::Cell_;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, label, watched};
use crate::words::put;
use crate::workspace::textures::conflict_list::{ConflictList, Drawn, Used};
use gpui::{
    AnyElement, IntoElement, ParentElement, Pixels, Point, Styled, div, prelude::FluentBuilder,
};
use rimstack_core::mods::versions::Owner;
use rimstack_core::say;
use std::collections::BTreeMap;

pub(super) fn height(theme: &Theme) -> Pixels {
    theme.line(theme.body()) + theme.line(theme.small()) + theme::GAP_SMALL * 2.
}

/// The side a set's member is, as its name ends.
pub(super) fn side_of(name: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    let said = match file.rsplit_once('_').map(|(_, side)| side) {
        Some("north") => say!("North"),
        Some("east") => say!("East"),
        Some("south") => say!("South"),
        Some("west") => say!("West"),
        Some("northm") => say!("North mask"),
        Some("eastm") => say!("East mask"),
        Some("southm") => say!("South mask"),
        Some("westm") => say!("West mask"),
        Some("m") => say!("Mask"),
        _ => return file.to_string(),
    };
    put(&said)
}

pub(super) fn caption(
    theme: &Theme,
    list: &ConflictList,
    entry: usize,
    cell: Cell_,
    drawn: Option<&Drawn>,
    at: Point<Pixels>,
    width: Pixels,
) -> AnyElement {
    let c = &theme.colours;
    let owned = list.owner(cell.owner);
    let columns = super::ConflictsView::columns(list, entry);
    let digit = columns
        .iter()
        .position(|&o| o == cell.owner)
        .filter(|&at| at < 9);
    let place = digit.map_or_else(String::new, |at| (at + 1).to_string());
    let name = match cell.owner {
        Owner::Game => put(&say!("Vanilla")),
        Owner::Mod(_) => owned.name.clone(),
    };
    let t = list.entries[entry].item.members[cell.member];
    let shown = &list.textures[t];
    let facts = cell.version.map(|v| {
        let pixels = shown.pixels.get(v).copied().flatten();
        let most = most_common(shown.pixels.iter().flatten().copied());
        let size = pixels.map(|(w, h)| (format!("{w} × {h}"), Some((w, h)) != most));
        let peak = drawn.and_then(|d| *d.peaks.get(cell.member)?.get(v)?);
        let faint = drawn
            .and_then(|d| d.raised.get(cell.member)?.get(v)?.as_ref())
            .and(peak);
        let set = list.entries[entry].item.members.len() > 1;
        let used = match set {
            true => list.used_by(entry, cell.owner),
            false if shown.texture.in_use == v => Used::All,
            false => Used::No,
        };
        let state = if used == Used::All {
            Some((put(&say!("In use")), c.brand))
        } else if used == Used::Part {
            Some((put(&say!("Partly in use")), c.brand))
        } else {
            shown.same_as.get(v).copied().flatten().map(|earlier| {
                let name = list
                    .owner(shown.texture.versions[earlier].owner)
                    .name
                    .clone();
                (put(&say!("Same file as {}", name)), c.ink3)
            })
        };
        (size, faint, state)
    });
    let one_line = |text: String, size: Pixels, colour, weight| {
        let text: gpui::SharedString = text.into();
        watched(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .sized_text(theme, size)
                .font_weight(weight)
                .text_color(colour),
            text.clone(),
            text,
            true,
        )
    };
    let (size, faint, state) = facts.unwrap_or((None, None, None));
    div()
        .absolute()
        .left(at.x)
        .top(at.y)
        .w(width)
        .h(height(theme))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .flex()
                .gap(theme::GAP_SMALL)
                .child(label(theme, theme.body(), c.ink3, place))
                .child(one_line(name, theme.body(), c.ink, theme.semibold)),
        )
        .child(
            div()
                .flex()
                .gap(theme::GAP)
                .min_w_0()
                .when_some(size, |d, (size, odd)| {
                    d.child(label(
                        theme,
                        theme.small(),
                        if odd { c.warn } else { c.ink2 },
                        size,
                    ))
                })
                .when_some(faint, |d, peak| {
                    d.child(label(
                        theme,
                        theme.small(),
                        c.warn,
                        put(&say!("{}% max opacity", peak)),
                    ))
                })
                .when_some(state, |d, (said, colour)| {
                    d.child(one_line(said, theme.small(), colour, theme.medium))
                }),
        )
        .into_any_element()
}

fn most_common(sizes: impl Iterator<Item = (u32, u32)>) -> Option<(u32, u32)> {
    let mut counted = BTreeMap::<(u32, u32), usize>::new();
    for size in sizes {
        *counted.entry(size).or_default() += 1;
    }
    counted
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(size, _)| size)
}
