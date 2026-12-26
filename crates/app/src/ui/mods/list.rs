//! One list of rows, a view of its own so that scrolling it draws
//! nothing else, with its bar always shown and its thumb held to scroll.

mod tops;

use super::Mods;
use super::rows;
use crate::ui::rows::{Scroll, Scrolling};
use crate::ui::theme::{self, Theme};
use crate::ui::thumbs;
use crate::workspace::load_order::{Orders, RowView, Side};
use gpui::AnimationExt;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::FluentBuilder, px,
};
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::list::{Category, SortKey};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use tops::{Made, MadeFor, spacer};

#[derive(Clone, PartialEq)]
pub struct Shown {
    pub rows: Rc<Vec<RowView>>,
    pub orders: Rc<Orders>,
    pub view: Rc<crate::workspace::ModsView>,
    pub marks: Rc<rows::Marks>,
    pub chosen: Rc<HashSet<ModId>>,
    /// Whether its mods may be dragged: not while Sort is shown, nor in an order of a column.
    pub movable: bool,
    pub dimmed: bool,
    pub single: bool,
    pub previewing: bool,
    pub picking: bool,
    /// Its mods, headings and filter aside: where a drop past its last row lands.
    pub count: usize,
}

pub struct ModList {
    side: Side,
    shown: Shown,
    /// Each row's top, then the whole height, the room above and the footer counted.
    tops: Rc<[Pixels]>,
    /// Whether `tops` were made for rows holding a picture, which the list's width decides
    /// while it is drawn; tops made again then are taken at the next render.
    made_for: Rc<std::cell::Cell<MadeFor>>,
    refitted: Rc<RefCell<Option<Rc<[Pixels]>>>>,
    widths: Rc<RefCell<rows::Widths>>,
    scroll: Scrolling,
    thumbs: thumbs::Shared,
    sideways: gpui::Entity<super::sideways::Sideways>,
    mods: WeakEntity<Mods>,
    made: Rc<RefCell<Made>>,
    pub(super) bench: Option<super::bench::Bench>,
    focus: gpui::FocusHandle,
    dragged_at: Option<(gpui::Point<Pixels>, gpui::Bounds<Pixels>)>,
    pulling: Option<gpui::Task<()>>,
    /// Shared with the drop, which may not update this view while it changes the load order.
    landing: Rc<std::cell::Cell<Option<Landing>>>,
    /// How far down the window the pointer is while over the list, and where the list's top was
    /// drawn: which row it is on is read from them as the list scrolls under it.
    pointer: Option<Pixels>,
    drawn_top: Rc<std::cell::Cell<Pixels>>,
    /// The mods sliding to the places they were moved to, and how many rows each comes from;
    /// a new slide is a new turn, which starts each row's animation again.
    slides: Rc<std::collections::HashMap<ModId, i32>>,
    slide_turn: u64,
    slide_end: Option<gpui::Task<()>>,
}

/// Where what is dragged falls: above row `row`, before the mod at `place` in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub row: usize,
    pub place: usize,
}

/// The row's slide: `Theme.quick`, eased out; the rows slide for 400 ms
/// before a row drawn anew stops starting one.
const SLIDE: std::time::Duration = std::time::Duration::from_millis(140);
const SLIDES_FOR: std::time::Duration = std::time::Duration::from_millis(400);

const PULL_EVERY: std::time::Duration = std::time::Duration::from_millis(16);

pub use crate::ui::rows::bar_room;

impl ModList {
    pub fn new(
        side: Side,
        shown: Shown,
        thumbs: thumbs::Shared,
        sideways: gpui::Entity<super::sideways::Sideways>,
        mods: WeakEntity<Mods>,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = cx.global::<Theme>().clone();
        let mut scroll = Scroll::default();
        scroll.set_reduce_motion(theme.appearance.reduce_motion);
        cx.observe_global::<Theme>(|list, cx| {
            let theme = cx.global::<Theme>().clone();
            *list.widths.borrow_mut() = rows::Widths::default();
            list.make_tops(&theme);
            list.scroll
                .borrow_mut()
                .set_reduce_motion(theme.appearance.reduce_motion);
            *list.made.borrow_mut() = Made::default();
            cx.notify();
        })
        .detach();
        Self {
            side,
            tops: tops::guessed(&theme, side, &shown.rows),
            made_for: Rc::default(),
            refitted: Rc::default(),
            widths: Rc::default(),
            shown,
            scroll: Rc::new(std::cell::RefCell::new(scroll)),
            thumbs,
            sideways,
            mods,
            made: Rc::default(),
            bench: None,
            focus: cx.focus_handle().tab_stop(true),
            dragged_at: None,
            pulling: None,
            landing: Rc::default(),
            pointer: None,
            drawn_top: Rc::default(),
            slides: Rc::default(),
            slide_turn: 0,
            slide_end: None,
        }
    }

    /// What the list shows now: compared before `show`, since an update that changes nothing
    /// still draws the list again when the Mods tab around it is drawn.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// New rows: the list stays at the mods it showed, as far down as it can.
    pub fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let new_rows = !Rc::ptr_eq(&shown.rows, &self.shown.rows);
        let old = std::mem::replace(&mut self.shown, shown);
        if new_rows {
            let refitted = self.refitted.borrow_mut().take();
            let old_tops = refitted.unwrap_or_else(|| self.tops.clone());
            let theme = cx.global::<Theme>().clone();
            self.make_tops(&theme);
            self.carry_places(&old.rows, &old_tops);
        }
        *self.made.borrow_mut() = Made::default();
        cx.notify();
    }

    fn make_tops(&mut self, theme: &Theme) {
        self.refitted.borrow_mut().take();
        self.made_for.set(None);
        self.tops = tops::guessed(theme, self.side, &self.shown.rows);
    }

    pub fn scroll(&self) -> &Scrolling {
        &self.scroll
    }

    pub fn reveal(&mut self, at: usize, cx: &mut Context<Self>) {
        if let (Some(&top), Some(&bottom)) = (self.tops.get(at), self.tops.get(at + 1)) {
            self.scroll.borrow_mut().centre(top, bottom);
            cx.notify();
        }
    }

    /// Scrolls just enough for row `at` to show whole, as `ListView.Contain` did, and clear of
    /// the category heading kept at the top.
    pub fn contain(&mut self, at: usize, cx: &mut Context<Self>) {
        if let (Some(&top), Some(&bottom)) = (self.tops.get(at), self.tops.get(at + 1)) {
            let headed = self.shown.rows.first().is_some_and(|r| r.is_header);
            let clear = match headed {
                true => cx.global::<Theme>().control(),
                false => px(0.),
            };
            self.scroll.borrow_mut().contain(top - clear, bottom);
            cx.notify();
        }
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    fn top_category(&self) -> Option<(Category, Pixels)> {
        let rows = &self.shown.rows;
        if !rows.first().is_some_and(|r| r.is_header) {
            return None;
        }
        let top = self.scroll.borrow().top();
        let first = self.top_row();
        let row = rows.get(first).filter(|r| r.is_sub || !r.is_header)?;
        Some((row.category, top))
    }

    /// Each mod of `slides` comes to its row from that many rows away, unless motion is reduced.
    pub fn slide(&mut self, slides: std::collections::HashMap<ModId, i32>, cx: &mut Context<Self>) {
        if cx.global::<Theme>().appearance.reduce_motion || slides.is_empty() {
            return;
        }
        self.slides = Rc::new(slides);
        self.slide_turn += 1;
        let turn = self.slide_turn;
        self.slide_end = Some(cx.spawn(async move |list, cx| {
            cx.background_executor().timer(SLIDES_FOR).await;
            let _ = list.update(cx, |list, _| {
                if list.slide_turn == turn {
                    list.slides = Rc::default();
                }
            });
        }));
        cx.notify();
    }

    /// The row the pointer is on, which alone has its buttons.
    pub fn pointed(&self) -> Option<usize> {
        self.pointed_row(self.pointer)
    }

    #[cfg(test)]
    pub fn shows_pictures(&self) -> bool {
        let made = self.made.borrow();
        made.columns
            .as_ref()
            .is_some_and(|columns| columns.tile.is_some())
    }

    #[cfg(test)]
    pub fn picture(&self) -> Option<gpui::Size<Pixels>> {
        self.made
            .borrow()
            .columns
            .as_ref()
            .and_then(|columns| columns.tile)
    }

    #[cfg(test)]
    pub fn short_dates(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let made = self.made.borrow();
        made.columns
            .as_ref()
            .map(|columns| (columns.short.clone(), columns.shortest.clone()))
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn last_row_height(&self) -> Pixels {
        let last = self.tops.len() - 2;
        self.tops[last] - self.tops[last - 1]
    }

    #[cfg(test)]
    pub fn drawn_at(&self, at: usize) -> Pixels {
        self.drawn_top.get() + self.tops[at] - self.scroll.borrow().top()
    }

    fn pointed_row(&self, pointer: Option<Pixels>) -> Option<usize> {
        let at = pointer? - self.drawn_top.get() + self.scroll.borrow().top();
        let (first, end) = (*self.tops.first()?, *self.tops.last()?);
        (at >= first && at < end).then(|| {
            self.tops
                .partition_point(|row| *row <= at)
                .saturating_sub(1)
                .min(self.shown.rows.len().saturating_sub(1))
        })
    }

    fn point(&mut self, pointer: Option<Pixels>, cx: &mut Context<Self>) {
        let (was, now) = (self.pointed_row(self.pointer), self.pointed_row(pointer));
        self.pointer = pointer;
        if was != now {
            cx.notify();
        }
    }

    fn dragged_over(
        &mut self,
        at: gpui::Point<Pixels>,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.dragged_at = Some((at, bounds));
        self.follow_landing(at, bounds, cx);
        if self.pulling.is_some() {
            return;
        }
        self.pulling = Some(cx.spawn(async move |list, cx| {
            loop {
                cx.background_executor().timer(PULL_EVERY).await;
                let going = list.update(cx, |list, cx| list.pull(cx)).unwrap_or(false);
                if !going {
                    break;
                }
            }
        }));
    }

    /// `None` between folded categories, which do not show the mods either side.
    pub fn landing_at(&self, y: Pixels, theme: &Theme) -> Option<Landing> {
        let rows = &self.shown.rows;
        let at = y - self.drawn_top.get() + self.scroll.borrow().top();
        let ends = self.rows_end(theme);
        if rows.is_empty() || at >= ends {
            return Some(Landing {
                row: rows.len(),
                place: self.shown.count,
            });
        }
        let on = self
            .tops
            .partition_point(|top| *top <= at)
            .saturating_sub(1);
        let bottom = self.tops.get(on + 1).copied().unwrap_or(ends).min(ends);
        let row = on + usize::from(at >= (self.tops[on] + bottom) / 2.);
        let index_of = |row: usize| {
            rows.get(row)
                .and_then(|r| r.mod_index.filter(|_| !r.is_header))
        };
        let above = || index_of(row.checked_sub(1)?).map(|index| index + 1);
        let below = || {
            let open = rows[row..]
                .iter()
                .take_while(|r| r.is_header && !r.collapsed);
            index_of(row + open.count())
        };
        let place = index_of(row).or_else(above).or_else(below)?;
        Some(Landing { row, place })
    }

    fn follow_landing(
        &mut self,
        at: gpui::Point<Pixels>,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let over = bounds.contains(&at);
        let landing = over
            .then(|| self.landing_at(at.y, cx.global::<Theme>()))
            .flatten();
        if self.landing.replace(landing) != landing {
            cx.notify();
        }
    }

    fn pull(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((at, bounds)) = self.dragged_at.filter(|_| cx.has_active_drag()) else {
            self.dragged_at = None;
            self.pulling = None;
            return false;
        };
        let theme = cx.global::<Theme>();
        let (edge, step) = (theme.sized(40.), theme.sized(22.));
        let (y, height) = (at.y - bounds.top(), bounds.size.height);
        let outside = at.x < bounds.left() || at.x > bounds.right();
        if outside || y < -edge || y > height + edge {
            return true;
        }
        let pull = if y < edge {
            -((edge - y.max(px(0.))) / edge)
        } else if y > height - edge {
            (y.min(height) - (height - edge)) / edge
        } else {
            0.
        };
        if pull != 0. {
            let mut scroll = self.scroll.borrow_mut();
            let top = scroll.top();
            scroll.set_top(top + step * pull);
            drop(scroll);
            self.follow_landing(at, bounds, cx);
            cx.notify();
        }
        true
    }

    pub fn row_top(&self, at: usize) -> Pixels {
        self.tops[at]
    }

    pub fn top_row(&self) -> usize {
        let top = self.scroll.borrow().top();
        self.tops
            .partition_point(|row| *row <= top)
            .saturating_sub(1)
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static RENDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Render for ModList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        RENDERS.with(|renders| renders.set(renders.get() + 1));
        let theme = cx.global::<Theme>().clone();
        if let Some(tops) = self.refitted.borrow_mut().take() {
            self.tops = tops;
        }
        self.bench_frame(window, cx);
        let (side, shown, thumbs, mods) = (
            self.side,
            self.shown.clone(),
            self.thumbs.clone(),
            self.mods.clone(),
        );
        let (made, list_id) = (self.made.clone(), cx.entity_id());
        let refit = tops::Refit {
            made: made.clone(),
            shown: shown.clone(),
            theme: theme.clone(),
            side,
            made_for: self.made_for.clone(),
            refitted: self.refitted.clone(),
            widths: self.widths.clone(),
            list: list_id,
        };
        let widths = self.widths.clone();
        let pointed = self.pointed_row(self.pointer);
        let (slides, slide_turn) = (self.slides.clone(), self.slide_turn);
        let drawn_top = self.drawn_top.clone();
        let drawn_theme = theme.clone();
        let room = bar_room(&theme);
        let line = theme.sized(40.);
        let (x, reach) = {
            let sideways = self.sideways.read(cx);
            (sideways.x(), sideways.reach())
        };
        let list = crate::ui::rows::rows(
            ("mod-list", side as usize),
            self.scroll.clone(),
            self.tops.clone(),
            line,
            cx.entity_id(),
            move |range, width, window, cx| {
                let theme = &drawn_theme;
                let mut made = made.borrow_mut();
                tops::lay_out(&mut made, theme, &shown, side, width, window);
                let past = made
                    .columns
                    .as_ref()
                    .map_or(px(0.), |columns| columns.across - columns.room);
                reach.set(past.max(px(0.)));
                let name_room = tops::name_room(made.columns.as_deref(), width, theme);
                let chosen_ids: Vec<ModId> = shown.chosen.iter().copied().collect();
                let around = rows::Around {
                    x,
                    pointed,
                    movable: shown.movable,
                    chosen_ids: &chosen_ids,
                    marks: &shown.marks,
                    single: shown.single,
                    buttons: !shown.previewing && !shown.picking,
                    previewing: shown.previewing,
                    headed: side == Side::Active
                        && match shown.orders.active_key {
                            "" => shown.view.headings,
                            key => key == SortKey::Group.key(),
                        },
                    order_shown: tops::order_shown(made.columns.as_deref(), &shown, side),
                    widths: &widths,
                };
                let tile = made.columns.as_ref().and_then(|columns| columns.tile);
                let drawn = range
                    .clone()
                    .map(|at| {
                        let row = &shown.rows[at];
                        let chosen = row.mod_id.is_some_and(|id| shown.chosen.contains(&id));
                        let drawn = rows::row(
                            window,
                            theme,
                            name_room,
                            side,
                            at,
                            row,
                            made.columns.as_deref(),
                            chosen,
                            &around,
                            mods.clone(),
                            &thumbs,
                            list_id,
                            cx,
                        );
                        let shown = div().pr(room).child(drawn);
                        match row.mod_id.and_then(|id| slides.get(&id)) {
                            Some(&places) if !row.is_header => {
                                let most = theme.sized(400.);
                                let from = (rows::height(theme, row, tile, rows::Lines::ONE)
                                    * places as f32)
                                    .clamp(-most, most);
                                div()
                                    .size_full()
                                    .child(
                                        shown.w_full().h_full().flex_none().with_animation(
                                            ("slide", (slide_turn as usize) << 20 | at),
                                            gpui::Animation::new(SLIDE)
                                                .with_easing(|t| 1. - (1. - t).powi(3)),
                                            move |row, done| row.mt(from * (1. - done)),
                                        ),
                                    )
                                    .into_any_element()
                            }
                            _ => shown.into_any_element(),
                        }
                    })
                    .collect();
                match tile.is_some() {
                    true => {
                        rows::ahead(window, theme, &shown.rows, &range, &thumbs, cx);
                        rows::while_idle(window, theme, side, &shown.rows, &thumbs, cx);
                    }
                    false => thumbs::let_go_list(&thumbs, side as usize),
                }
                drawn
            },
        )
        .refit(move |width, window, cx| refit.tops(width, window, cx));
        let focused = self.focus.is_focused(window);
        let (keyed, focus) = (self.mods.clone(), self.focus.clone());
        let heading = self
            .top_category()
            .map(|(category, top)| self.top_heading(&theme, category, top, cx));
        let line_at = self.landing_line(&theme, cx);
        let (landing, landed) = (self.landing.clone(), self.mods.clone());
        div()
            .id(("mod-list-pane", side as usize))
            .track_focus(&self.focus)
            .role(gpui::Role::List)
            .aria_label(crate::words::put(&match side {
                Side::Active => rimstack_core::say!("Load order"),
                Side::Inactive => rimstack_core::say!("Inactive mods"),
            }))
            .relative()
            .size_full()
            .when(self.shown.dimmed, |d| d.opacity(0.5))
            .child(
                gpui::canvas(
                    move |bounds, _, _| drawn_top.set(bounds.top()),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_move(cx.listener(|list, event: &gpui::MouseMoveEvent, _, cx| {
                list.point(Some(event.position.y), cx)
            }))
            .on_hover(cx.listener(|list, over: &bool, _, cx| {
                if !over {
                    list.point(None, cx);
                }
            }))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                window.focus(&focus, cx)
            })
            .on_drag_move::<rows::Held>(cx.listener(
                |list, event: &gpui::DragMoveEvent<rows::Held>, _, cx| {
                    list.dragged_over(event.event.position, event.bounds, cx)
                },
            ))
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                let _ = keyed.update(cx, |mods, cx| mods.list_key(side, event, window, cx));
            })
            .on_scroll({
                let sideways = self.sideways.clone();
                move |event, _, cx| {
                    if super::sideways::is_sideways(event) {
                        super::sideways::wheel(&sideways, event, line, cx);
                        cx.stop_propagation();
                    }
                }
            })
            .on_drop(move |held: &rows::Held, _, cx| {
                let (held, landing) = (held.clone(), landing.take());
                if let Some(Landing { place, .. }) = landing {
                    let _ = landed.update(cx, |mods, cx| {
                        mods.drop_on((held.side, held.index, held.ids), (side, place), cx)
                    });
                }
            })
            .child(list)
            .children(heading)
            .children(line_at)
            .when(focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(theme::GAP_LINE)
                        .rounded(theme::CORNER)
                        .border_2()
                        .border_color(theme.colours.focus),
                )
            })
            .child(crate::ui::rows::bar(
                &theme,
                self.scroll.clone(),
                cx.entity_id(),
            ))
            .child(super::sideways::bar(&theme, &self.sideways, cx))
    }
}

impl ModList {
    fn rows_end(&self, theme: &Theme) -> Pixels {
        let (_, below) = spacer(theme, self.side);
        self.tops.last().map_or(px(0.), |last| *last - below)
    }

    fn landing_line(&self, theme: &Theme, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let landing = self.landing.get().filter(|_| cx.has_active_drag())?;
        let scroll = self.scroll.borrow();
        let end = self.rows_end(theme);
        let top = self
            .tops
            .get(landing.row)
            .map_or(end, |top| (*top).min(end))
            - scroll.top();
        if top < px(0.) || top > scroll.shown() {
            return None;
        }
        let c = &theme.colours;
        Some(
            div()
                .absolute()
                .left(theme::GAP_SMALL)
                .right(bar_room(theme))
                .top((top - px(1.5)).max(px(0.)))
                .h(px(3.))
                .rounded(px(1.5))
                .bg(c.focus)
                .child(
                    div()
                        .absolute()
                        .left(px(-3.))
                        .top(px(-3.))
                        .size(theme.dot_large())
                        .rounded_full()
                        .bg(c.focus),
                )
                .into_any_element(),
        )
    }

    fn top_heading(
        &self,
        theme: &Theme,
        category: Category,
        top: Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let c = &theme.colours;
        let tall = theme.control();
        let next = self
            .tops
            .partition_point(|row| *row <= top + tall)
            .saturating_sub(1);
        let pushed = self
            .shown
            .rows
            .get(next)
            .filter(|r| r.is_header && !r.is_sub && !r.again)
            .map_or(px(0.), |_| (self.tops[next] - top - tall).min(px(0.)));
        let colour = theme.category_colour(category as usize);
        let icon = theme::CATEGORY_ICONS
            .get(category as usize)
            .copied()
            .unwrap_or("package");
        let name = theme::CATEGORY_NAMES
            .get(category as usize)
            .map(|name| {
                crate::words::put(&rimstack_core::base::sentence::Sentence::said(
                    name,
                    Vec::new(),
                ))
            })
            .unwrap_or_default();
        let mods = self.mods.clone();
        let _ = cx;
        div()
            .id(("top-heading", self.side as usize))
            .absolute()
            .left_0()
            .right(bar_room(theme))
            .top(pushed)
            .h(tall)
            .bg(match self.side {
                Side::Active => c.win,
                Side::Inactive => c.panel,
            })
            .child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top_0()
                    .bottom_0()
                    .w(px(3.))
                    .bg(colour),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .pl(theme::GAP_WIDE + theme.sized(10.) + theme::GAP_SMALL)
                    .flex()
                    .items_center()
                    .gap(theme::GAP_SMALL)
                    .child(crate::ui::widgets::icon(icon, theme.icon(), colour))
                    .child(
                        crate::ui::widgets::label(theme, theme.small(), c.ink, name)
                            .font_weight(theme.semibold),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(theme::GAP_SMALL)
                    .right(theme::GAP_SMALL)
                    .h(px(1.))
                    .bg(c.line),
            )
            .on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
                let at = event.position;
                let _ = mods.update(cx, |mods, cx| mods.category_menu(category, at, window, cx));
            })
            .into_any_element()
    }
}
