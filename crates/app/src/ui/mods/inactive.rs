use super::Mods;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{Btn, Chip, btn_width, chip_width, label, measure};
use crate::words::{count, put};
use crate::workspace::load_order::Side;
use gpui::{
    Context, FontWeight, ParentElement, Pixels, Styled, Window, div, prelude::FluentBuilder, px,
};
use rimstack_core::say;

impl Mods {
    pub(super) fn inactive_pane(
        &mut self,
        theme: &Theme,
        width: Pixels,
        drawer: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let title = put(&say!("Inactive"));
        let counted = count(self.list.read(cx).count(Side::Inactive));
        let order = put(&self.orders.inactive_said);
        let hide = match drawer {
            true => put(&say!("Pin")),
            false => put(&say!("Hide")),
        };
        let fresh = (self.reads.fresh > 0).then(|| put(&say!("{} new", count(self.reads.fresh))));
        let title_wide = measure(window, theme, &title, theme.heading(), FontWeight::BOLD)
            + theme::GAP
            + measure(window, theme, &counted, theme.body(), FontWeight::NORMAL);
        let fresh_wide = fresh.as_deref().map_or(px(0.), |said| {
            theme::GAP + chip_width(window, theme, said, false)
        });
        let room = width - theme::GAP_CARD - theme::GAP_LARGE;
        let fits = |order: &str, hide: &str, fresh: Pixels| {
            let buttons = btn_width(window, theme, order, true, true)
                + theme::GAP
                + btn_width(window, theme, hide, hide.is_empty(), false);
            title_wide + fresh + theme::GAP * 2. + buttons <= room
        };
        let order_worded = fits(&order, &hide, fresh_wide);
        let hide_worded = order_worded || fits("", &hide, fresh_wide);
        let fresh = fresh.filter(|_| hide_worded || fits("", "", fresh_wide));
        let hide_button = |id: &'static str, icon: &'static str| match hide_worded {
            true => Btn::new(id, hide.clone()),
            false => Btn::new(id, "").icon(icon).spoken(hide.clone()),
        };
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::GAP)
            .child({
                let me = cx.entity().downgrade();
                let button = Btn::new(
                    "inactive-order",
                    if order_worded { order } else { String::new() },
                )
                .icon("arrow-up-down")
                .tip(put(&say!("Sort inactive mods")))
                .spoken(put(&say!("Sort inactive mods")))
                .opens(move |below, window, cx| {
                    let _ = me.update(cx, |mods, cx| mods.inactive_order_menu(below, window, cx));
                });
                super::columns::placed(button, self.layout.menu_buttons.order.clone())
            })
            .child(match drawer {
                true => hide_button("pin-inactive", "panel-left-open")
                    .tip(put(&say!("Keep open beside the load order")))
                    .on_click(cx.listener(|mods, _, _, cx| mods.set_hidden(false, cx))),
                false => hide_button("hide-inactive", "panel-left-close")
                    .tip(put(&say!(
                        "Collapse the list. Reopen it from the left edge."
                    )))
                    .on_click(cx.listener(|mods, _, _, cx| mods.set_hidden(true, cx))),
            });
        let mirror = drawer.then(|| {
            div()
                .px(theme::GAP_LARGE)
                .pb(theme::GAP)
                .child(self.filter_field(
                    &self.mirror.clone(),
                    "drawer-filter",
                    width - theme::GAP_LARGE * 2.,
                    theme,
                    window,
                    cx,
                ))
        });
        let only_new = self.reads.fresh > 0 && self.filter_text(cx) == "is:new";
        let activate = only_new.then(|| {
            div().flex().px(theme::GAP_LARGE).pb(theme::GAP).child(
                Btn::new(
                    "activate-fresh",
                    put(&say!("Activate all {}", count(self.reads.fresh))),
                )
                .primary()
                .enabled(!self.list.read(cx).previewing())
                .tip(put(&say!(
                    "Follow load rules for each mod. Undo reverses all moves."
                )))
                .on_click(cx.listener(|mods, _, _, cx| mods.activate_fresh(cx))),
            )
        });
        let shows = !super::columns::chosen(&self.view, &self.orders, Side::Inactive).is_empty();
        let headings = shows.then(|| {
            let columns = super::columns::columns(
                theme,
                &self.orders,
                &self.view,
                Side::Inactive,
                width,
                window,
            );
            self.heads(theme, Side::Inactive, &columns, window, cx)
        });
        if !shows {
            self.layout.shown[Side::Inactive as usize].clear();
        }
        let c = &theme.colours;
        div()
            .flex()
            .flex_col()
            .h_full()
            .bg(c.panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .pl(theme::GAP_CARD)
                    .pr(theme::GAP_LARGE)
                    .gap(theme::GAP)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .gap(theme::GAP)
                            .h(theme.header())
                            .child(
                                label(theme, theme.heading(), c.ink, title)
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(label(theme, theme.body(), c.ink3, counted))
                            .when_some(fresh, |d, said| {
                                d.child(
                                    Chip::new(said)
                                        .tone(c.ok)
                                        .tip(put(&say!("Show mods installed since the last launch from RimStack.")))
                                        .on_click(
                                            "fresh-chip",
                                            cx.listener(|mods, _, _, cx| {
                                                let only = mods.filter_text(cx) == "is:new";
                                                mods.filter_by(if only { "" } else { "is:new" }, cx);
                                            }),
                                        ),
                                )
                            }),
                    )
                    .child(buttons),
            )
            .children(mirror)
            .children(activate)
            .children(headings)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(crate::ui::cached(self.list(Side::Inactive).clone())),
            )
    }
}
