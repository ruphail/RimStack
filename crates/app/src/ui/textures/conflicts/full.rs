//! One version over the whole comparison, at a whole zoom, or every mod's side by side; a set's
//! sides together, or one alone.

mod side_by_side;

use super::ConflictsView;
use crate::ui::button::Btn;
use crate::ui::controls::Choice;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::label;
use crate::words::put;
use crate::workspace::textures::conflict_list::{ConflictList, Used};
use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, StyledImage, canvas, div,
    prelude::FluentBuilder, px,
};
use rimstack_core::mods::versions::Owner;
use rimstack_core::say;
use std::path::PathBuf;

impl ConflictsView {
    /// The version shown of each member: the focused one, or the one in use while F is held.
    pub fn full_shown(&self) -> Vec<(usize, usize)> {
        let Some((entry, list)) = &self.survey.of else {
            return Vec::new();
        };
        let members = &list.entries[*entry].item.members;
        let owner = self.shown_owner(list, *entry);
        members
            .iter()
            .enumerate()
            .filter(|(m, _)| self.full_member.is_none_or(|only| only == *m))
            .filter_map(|(m, &t)| {
                let versions = &list.textures[t].texture.versions;
                Some((m, versions.iter().position(|v| v.owner == owner)?))
            })
            .collect()
    }

    /// Where full screen is drawn: the whole view, over the panes.
    #[cfg(test)]
    pub(crate) fn full_room_bounds(&self) -> Bounds<Pixels> {
        self.full_bounds.get()
    }

    /// The focused mod, or while F is held the one whose version is in use.
    fn shown_owner(&self, list: &ConflictList, entry: usize) -> Owner {
        let members = &list.entries[entry].item.members;
        let member = self
            .full_member
            .and_then(|m| members.get(m))
            .unwrap_or(&members[0]);
        let texture = &list.textures[*member].texture;
        match self.blink {
            true => texture.versions[texture.in_use].owner,
            false => self.survey.focus,
        }
    }

    /// The file drawn for a member's version: raised where it is faint and raising is on.
    fn full_file(&self, member: usize, version: usize) -> Option<PathBuf> {
        let drawn = self.survey.drawn.as_ref()?;
        let raised = drawn.raised.get(member)?.get(version)?.clone();
        let raised = raised.filter(|_| self.survey.raise);
        raised.or_else(|| drawn.files.get(member)?.get(version)?.clone())
    }

    pub(crate) fn set_side_by_side(&mut self, side_by_side: bool, cx: &mut Context<Self>) {
        self.full_side_by_side = side_by_side;
        self.full_zoom = None;
        cx.notify();
    }

    /// For one side shown alone, using the version shown for it alone.
    pub(super) fn use_shown_side(
        &self,
        list: &ConflictList,
        entry: usize,
        cx: &mut Context<Self>,
    ) -> Option<Btn> {
        let member = self.full_member?;
        let t = *list.entries[entry].item.members.get(member)?;
        let owner = self.shown_owner(list, entry);
        let versions = &list.textures[t].texture.versions;
        let version = versions.iter().position(|v| v.owner == owner)?;
        let side = self.one_side_choice(member, version)?;
        Some(
            Btn::new("full-use-side", put(&say!("Use for {} only", side)))
                .primary()
                .enabled(!self.acting)
                .on_click(cx.listener(move |view, _, _, cx| view.use_member(member, owner, cx))),
        )
    }

    /// The largest whole zoom at which every side fits; below one when even that does not.
    fn whole_zoom(
        &self,
        list: &ConflictList,
        entry: usize,
        shown: &[(usize, usize)],
        room: gpui::Size<Pixels>,
    ) -> f32 {
        let members = &list.entries[entry].item.members;
        let gap = f32::from(theme::GAP_LARGE);
        let sizes: Vec<(u32, u32)> = shown
            .iter()
            .filter_map(|&(m, v)| list.textures[members[m]].pixels.get(v).copied().flatten())
            .collect();
        let across: f32 = sizes.iter().map(|(w, _)| *w as f32).sum::<f32>().max(1.);
        let down = sizes.iter().map(|(_, h)| *h as f32).fold(1., f32::max);
        let gaps = gap * sizes.len().saturating_sub(1) as f32;
        let fit = ((f32::from(room.width) - gaps) / across).min(f32::from(room.height) / down);
        if fit >= 1. {
            fit.floor()
        } else {
            fit.max(0.01)
        }
    }

    fn scrolled(&mut self, event: &ScrollEvent, zoom: f32, cx: &mut Context<Self>) {
        let theme = cx.global::<Theme>();
        let delta = event.delta.pixel_delta(theme.line(theme.body())).y;
        let step = if delta < px(0.) { 0.5 } else { 2. };
        if delta != px(0.) {
            self.full_zoom = Some((zoom * step).clamp(0.25, 64.));
            cx.notify();
        }
    }

    pub(super) fn full(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.full {
            return None;
        }
        let (entry, list) = self.survey.of.clone()?;
        let c = &theme.colours;
        let members = &list.entries[entry].item.members;
        let shown = self.full_shown();
        let shown_owner = self.shown_owner(&list, entry);
        let owner = list.owner(shown_owner);
        let side_in_use = self.full_member.and_then(|m| {
            let texture = &list.textures[*members.get(m)?].texture;
            Some(texture.versions[texture.in_use].owner)
        });
        let room = self.full_room.get().size;
        let key = match self.full_member.and_then(|m| members.get(m)) {
            Some(&t) => list.textures[t].texture.name.clone(),
            None => list.entries[entry]
                .item
                .key
                .trim_end_matches('*')
                .to_string(),
        };
        let pictures = self
            .survey
            .pictures
            .of(&format!("full:{key}:{}", self.survey.raise), cx);
        let compared = self
            .full_side_by_side
            .then(|| self.side_by_side(theme, &list, entry, room, &pictures, cx));
        let zoom = match &compared {
            Some((_, zoom)) => *zoom,
            None => self
                .full_zoom
                .unwrap_or_else(|| self.whole_zoom(&list, entry, &shown, room)),
        };
        let compared = compared.map(|(grid, _)| grid);
        let single = compared.is_none();
        let pixels = shown
            .first()
            .and_then(|&(m, v)| list.textures[members[m]].pixels.get(v).copied().flatten());
        let facts = [
            Some(owner.name.clone()),
            pixels.map(|(w, h)| format!("{w} × {h}")),
            Some(put(&say!(
                "{}×",
                format!("{zoom:.2}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
            ))),
            Some(put(&say!("{} of {}", self.chosen + 1, self.listed.len()))),
        ];
        let shown = if single { shown } else { Vec::new() };
        let sides = shown.iter().map(|&(m, v)| {
            let (w, h) = list.textures[members[m]]
                .pixels
                .get(v)
                .copied()
                .flatten()
                .unwrap_or((1, 1));
            let size = gpui::size(px(w as f32 * zoom), px(h as f32 * zoom));
            div()
                .flex_none()
                .w(size.width)
                .h(size.height)
                .when_some(self.full_file(m, v), |d, file| {
                    d.child(pictures.img(file).size_full().object_fit(ObjectFit::Fill))
                })
        });
        let (room_cell, me) = (self.full_room.clone(), cx.entity_id());
        let measured = canvas(
            move |bounds: Bounds<Pixels>, _, cx| {
                if room_cell.replace(bounds) != bounds {
                    crate::ui::redraw_after(me, cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let columns = Self::columns(&list, entry);
        let strip = columns.into_iter().enumerate().map(|(at, column)| {
            let name = list.owner(column).name.clone();
            let said = match at < 9 {
                true => format!("{}  {name}", at + 1),
                false => name,
            };
            let current = column == shown_owner;
            let in_use = match side_in_use {
                Some(owner) => column == owner,
                None => list.used_by(entry, column) == Used::All,
            };
            div()
                .id(("full-version", at))
                .px(theme::GAP)
                .py(theme::GAP_TINY)
                .rounded(theme::CORNER)
                .cursor_pointer()
                .when(current, |d| d.border_1().border_color(c.focus))
                .child(label(
                    theme,
                    theme.small(),
                    if in_use { c.brand } else { c.ink2 },
                    said,
                ))
                .on_click(cx.listener(move |view, _, _, cx| view.focus_mod(column, cx)))
        });
        let strip: Vec<_> = strip.collect();
        let looks = [say!("Single"), say!("Side by side")].map(|s| SharedString::from(put(&s)));
        let look = Choice::new("full-look", looks.to_vec(), usize::from(!single))
            .title(put(&say!("Show")))
            .on_pick(crate::ui::act(cx, |view: &mut Self, at: usize, _, cx| {
                view.set_side_by_side(at == 1, cx)
            }));
        let flag = self.flag(theme, &list, entry, cx);
        let actions = self.action_bar(theme, &list, entry, cx);
        let whole = self.full_bounds.clone();
        let whole_measured = canvas(
            move |bounds: Bounds<Pixels>, _, _| whole.set(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(c.well)
                .child(whole_measured)
                .child(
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
                        .child(label(theme, theme.body(), c.ink, key).font_weight(theme.semibold))
                        .children(
                            facts
                                .into_iter()
                                .flatten()
                                .map(|f| label(theme, theme.small(), c.ink2, f)),
                        )
                        .child(div().flex_1())
                        .child(look)
                        .child(
                            Btn::new("full-back", put(&say!("Back")))
                                .tip(put(&say!("All versions (Esc)")))
                                .on_click(cx.listener(|view, _, _, cx| view.set_full(false, cx))),
                        ),
                )
                .child(
                    div()
                        .id("full-room")
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .items_center()
                        .justify_center()
                        .gap(theme::GAP_LARGE)
                        .overflow_hidden()
                        .child(measured)
                        .children(sides)
                        .children(compared)
                        .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                            view.scrolled(event, zoom, cx)
                        })),
                )
                .when(single, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .gap(theme::GAP)
                            .px(theme::GAP_LARGE)
                            .py(theme::GAP)
                            .border_t_1()
                            .border_color(c.edge)
                            .children(strip),
                    )
                })
                .children(flag)
                .child(actions)
                .into_any_element(),
        )
    }
}
