//! Where a list's rows go: its columns at its width, and each row's top.

use super::Shown;
use crate::ui::mods::columns::{chosen, columns};
use crate::ui::mods::rows::{self, Columns, Widths};
use crate::ui::theme::{self, Theme};
use crate::workspace::load_order::{RowView, Side};
use gpui::{EntityId, Pixels, Window, px};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Made {
    pub width: Pixels,
    pub view: Rc<crate::workspace::ModsView>,
    pub columns: Option<Rc<Columns>>,
}

/// What tops were made from once the list was drawn: its width, and its view, rows and orders
/// by address.
pub(super) type MadeFor = Option<(Pixels, usize, usize, usize)>;

pub(super) fn spacer(theme: &Theme, side: Side) -> (Pixels, Pixels) {
    let footer = theme.sized(30.);
    match side {
        Side::Active => (theme::GAP_TINY, footer + theme::GAP_TINY),
        Side::Inactive => (px(0.), footer),
    }
}

/// The columns for `width`, made again when it or the view changed.
pub(super) fn lay_out(
    made: &mut Made,
    theme: &Theme,
    shown: &Shown,
    side: Side,
    width: Pixels,
    window: &Window,
) {
    if made.width == width && Rc::ptr_eq(&made.view, &shown.view) {
        return;
    }
    let shows = side == Side::Active
        || rows::pictured(theme, side)
        || !chosen(&shown.view, &shown.orders, side).is_empty();
    let columns = shows.then(|| {
        Rc::new(columns(
            theme,
            &shown.orders,
            &shown.view,
            side,
            width,
            window,
        ))
    });
    *made = Made {
        width,
        view: shown.view.clone(),
        columns,
    };
}

pub(super) fn name_room(columns: Option<&Columns>, width: Pixels, theme: &Theme) -> Pixels {
    match columns {
        Some(columns) => columns.name_room,
        None => {
            width
                - super::bar_room(theme)
                - theme::GAP_WIDE * 2.
                - theme.sized(13.)
                - theme::GAP_SMALL * 2.
        }
    }
}

/// Whether a column shows the value the list is ordered by.
pub(super) fn order_shown(columns: Option<&Columns>, shown: &Shown, side: Side) -> bool {
    columns.is_some_and(|columns| {
        let key = shown.orders.key(side);
        columns.fitting.iter().any(|(shown, _)| *shown == key)
    })
}

/// Tops before the list is drawn at a width: as tall as a whole picture, each name on a line.
pub(super) fn guessed(theme: &Theme, side: Side, rows: &[RowView]) -> Rc<[Pixels]> {
    let tile = rows::pictured(theme, side).then(|| rows::full_tile(theme));
    tops_of(theme, side, rows, tile, |_| rows::Lines::ONE)
}

fn tops_of(
    theme: &Theme,
    side: Side,
    rows: &[RowView],
    tile: Option<gpui::Size<Pixels>>,
    mut lines: impl FnMut(&RowView) -> rows::Lines,
) -> Rc<[Pixels]> {
    let (above, below) = spacer(theme, side);
    let mut tops = Vec::with_capacity(rows.len() + 1);
    let mut at = above;
    for row in rows {
        tops.push(at);
        at += rows::height(theme, row, tile, lines(row));
    }
    tops.push(at + below);
    tops.into()
}

/// What the list's rows are placed from while it is drawn, shared with the list.
pub(super) struct Refit {
    pub made: Rc<RefCell<Made>>,
    pub shown: Shown,
    pub theme: Theme,
    pub side: Side,
    pub made_for: Rc<Cell<MadeFor>>,
    pub refitted: Rc<RefCell<Option<Rc<[Pixels]>>>>,
    pub widths: Rc<RefCell<Widths>>,
    pub list: EntityId,
}

impl Refit {
    /// The tops at `width`, when they are not the ones made already; the list takes them at its
    /// next render, which is asked for.
    pub fn tops(
        &self,
        width: Pixels,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Rc<[Pixels]>> {
        let (theme, shown, side) = (&self.theme, &self.shown, self.side);
        let mut made = self.made.borrow_mut();
        lay_out(&mut made, theme, shown, side, width, window);
        let address = |rc: *const ()| rc as usize;
        let made_for = Some((
            width,
            address(Rc::as_ptr(&shown.view).cast()),
            address(Rc::as_ptr(&shown.rows).cast()),
            address(Rc::as_ptr(&shown.orders).cast()),
        ));
        if self.made_for.replace(made_for) == made_for {
            return None;
        }
        let columns = made.columns.as_deref();
        let room = name_room(columns, width, theme);
        let order_shown = order_shown(columns, shown, side);
        let tile = columns.and_then(|columns| columns.tile);
        let widths = &mut self.widths.borrow_mut();
        let tops = tops_of(theme, side, &shown.rows, tile, |row| {
            rows::lines(window, theme, row, room, columns, order_shown, widths)
        });
        *self.refitted.borrow_mut() = Some(tops.clone());
        crate::ui::redraw_after(self.list, cx);
        Some(tops)
    }
}
