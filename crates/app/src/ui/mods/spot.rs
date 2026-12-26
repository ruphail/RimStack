use super::Mods;
use super::list::ModList;
use crate::workspace::load_order::{RowView, Side};
use gpui::{Context, Pixels, px};
use rimstack_core::mods::library::ModId;
use std::collections::HashMap;

/// Where a list was scrolled to, held by its mods: rows come and go around them.
pub struct Spot {
    /// The first mod shown, then those to fall back on, the nearest below it first.
    nearest: Vec<ModId>,
    /// How far below that mod's top the list's own was; less than 0 under a heading.
    within: Pixels,
    top: Pixels,
}

impl Spot {
    fn carried(&mut self, same: &HashMap<ModId, ModId>) {
        let kept = self.nearest.iter().filter_map(|id| same.get(id).copied());
        self.nearest = kept.collect();
    }
}

impl ModList {
    fn spot(&self) -> Spot {
        let top = self.scroll().borrow().top();
        let nearest: Vec<(usize, ModId)> = nearest(&self.shown().rows, self.top_row()).collect();
        Spot {
            within: nearest
                .first()
                .map_or(px(0.), |(at, _)| top - self.row_top(*at)),
            nearest: nearest.into_iter().map(|(_, id)| id).collect(),
            top,
        }
    }

    fn rows_of_mods(&self) -> HashMap<ModId, usize> {
        let mut rows = HashMap::new();
        for (at, row) in self.shown().rows.iter().enumerate() {
            if let Some(id) = row.mod_id {
                rows.entry(id).or_insert(at);
            }
        }
        rows
    }

    /// Where the list is, is going and was asked to go, carried from `rows` placed at `tops` to
    /// the rows it shows now: as far from the same mod, or the nearest one still shown, else
    /// into the same row. The top of the list stays the top.
    pub(super) fn carry_places(&self, rows: &[RowView], tops: &[Pixels]) {
        let (now, last) = (self.rows_of_mods(), self.shown().rows.len());
        let carried = |at: Pixels| {
            if at <= px(0.) {
                return at;
            }
            let row = tops.partition_point(|top| *top <= at).saturating_sub(1);
            let mut nearest = nearest(rows, row).peekable();
            let first = nearest.peek().map(|(first, _)| *first);
            let found = first.zip(nearest.find_map(|(_, id)| now.get(&id).copied()));
            let (from, to) = found.unwrap_or((row, row.min(last)));
            self.row_top(to) + (at - tops[from])
        };
        self.scroll().borrow_mut().remap(carried);
    }

    fn return_to(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        let rows = self.rows_of_mods();
        let at = spot.nearest.iter().find_map(|id| rows.get(id));
        let top = at.map_or(spot.top, |at| self.row_top(*at) + spot.within);
        self.scroll().borrow_mut().rest_at(top);
        cx.notify();
    }
}

/// The mods from row `at` down, then those above it, nearest first.
fn nearest(rows: &[RowView], at: usize) -> impl Iterator<Item = (usize, ModId)> + '_ {
    let at = at.min(rows.len());
    (at..rows.len())
        .chain((0..at).rev())
        .filter_map(|row| Some((row, rows[row].mod_id?)))
}

impl Mods {
    /// Called with the rows of before the filter still shown.
    pub(super) fn keep_spots(&mut self, cx: &gpui::App) {
        if self.before_filter.is_none() {
            let spot = |side| self.list(side).read(cx).spot();
            self.before_filter = Some([spot(Side::Active), spot(Side::Inactive)]);
        }
    }

    pub(super) fn return_to_spots(&mut self, cx: &mut Context<Self>) {
        let Some(spots) = self.before_filter.take() else {
            return;
        };
        for (side, spot) in [Side::Active, Side::Inactive].into_iter().zip(&spots) {
            let list = self.list(side).clone();
            list.update(cx, |list, cx| list.return_to(spot, cx));
        }
    }

    pub(super) fn carry_spots(&mut self, same: &HashMap<ModId, ModId>) {
        for spot in self.before_filter.iter_mut().flatten() {
            spot.carried(same);
        }
    }
}
