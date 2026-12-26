use super::{Workshop, acts};
use crate::ui::focus;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, icon, label};
use crate::words::put;
use crate::workspace::browse::{Offer, Row};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Pixels,
    RenderOnce, Role, StatefulInteractiveElement, Styled, StyledImage, WeakEntity, Window, div,
    img, prelude::FluentBuilder,
};
use rimstack_core::say;
use std::path::PathBuf;

#[derive(IntoElement)]
pub(super) struct Card {
    pub at: usize,
    pub row: Row,
    pub offer: Option<Offer>,
    pub preview: Option<PathBuf>,
    pub current: bool,
    pub width: Pixels,
    pub me: WeakEntity<Workshop>,
    pub thumbs: crate::ui::thumbs::Shared,
}

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::Name(format!("card-{}", self.row.id).into());
        let handle = focus::handle(id.clone(), window, cx);
        let theme = cx.global::<Theme>().clone();
        let c = &theme.colours;
        let row = &self.row;
        let inner = self.width - theme::GAP_MEDIUM * 2.;
        let letter: String = row
            .title
            .chars()
            .next()
            .map(|l| l.to_uppercase().collect())
            .unwrap_or_default();
        let mark = |tone, name| {
            div()
                .absolute()
                .top(theme::GAP_SMALL)
                .right(theme::GAP_SMALL)
                .flex()
                .items_center()
                .justify_center()
                .size(theme.control())
                .rounded(theme.control() / 2.)
                .bg(tone)
                .child(icon(name, theme.icon(), c.accent_ink))
        };
        let picture = self.preview.as_ref().and_then(|path| {
            let scale = window.scale_factor();
            let device = |logical: Pixels| (f32::from(logical) * scale).round() as u32;
            let size = (device(inner), device(inner * 9. / 16.));
            let path = path.to_string_lossy();
            crate::ui::thumbs::thumb(&self.thumbs, &path, size, self.me.entity_id(), cx)
        });
        let picture = div()
            .relative()
            .w(inner)
            .h(inner * 9. / 16.)
            .rounded(theme::CORNER)
            .bg(c.ctl)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .child(label(&theme, theme.display(), c.ink3, letter).font_weight(theme.semibold))
            .when_some(picture, |d, picture| {
                d.child(
                    img(picture)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            })
            .when(row.installed, |d| d.child(mark(c.ok, "check")))
            .when(row.on_list && !row.installed, |d| {
                d.child(mark(c.moved, "list"))
            });
        let author = row
            .author
            .as_ref()
            .map(|a| put(&say!("by {}", a.clone())))
            .unwrap_or_default();
        let line = theme.line(theme.body());
        let (chosen, row_id) = (self.me.clone(), row.id.clone());
        let button = self
            .offer
            .map(|offer| acts::button(("card-act", self.at), &row.id, offer, &self.me));
        let menu_row = row.clone();
        let menu_me = self.me.clone();
        let stars = row.stars.clone();
        let card = div()
            .id(id)
            .role(Role::Button)
            .aria_label(row.title.clone())
            .relative()
            .flex_none()
            .w(self.width)
            .p(theme::GAP_MEDIUM)
            .rounded(theme::CORNER_LARGE)
            .bg(c.card)
            .cursor_pointer()
            .hover(|d| d.bg(gpui::Hsla::blend(c.card, theme.hover_wash())))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::CORNER_LARGE)
                    .border_1()
                    .border_color(c.line),
            )
            .when(self.current, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::CORNER_LARGE)
                        .border_2()
                        .border_color(c.focus),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::GAP_SMALL)
                    .child(picture)
                    .child(
                        div()
                            .h(line)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .sized_text(&theme, theme.body())
                            .font_weight(theme.semibold)
                            .text_color(c.ink)
                            .child(row.title.clone()),
                    )
                    .child(
                        div()
                            .h(line)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .sized_text(&theme, theme.small())
                            .text_color(c.ink3)
                            .child(author),
                    )
                    .when(!stars.is_empty(), |d| {
                        d.child(div().flex().gap(theme::GAP_HAIR).children(stars.iter().map(
                            |on| icon("star", theme.icon(), if *on { c.warn } else { c.line }),
                        )))
                    })
                    .child(
                        div()
                            .h(theme.control())
                            .flex()
                            .items_center()
                            .children(button),
                    ),
            )
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                acts::menu(&menu_row, &menu_me, event.position, window, cx)
            })
            .on_click(move |_, _, cx| {
                let id = row_id.clone();
                let _ = chosen.update(cx, |w, cx| w.select(id, cx));
            });
        focus::reachable(card, &handle, theme::CORNER_LARGE, false, window, &theme)
    }
}
