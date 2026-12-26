use super::Downloads;
use crate::ui::divider::{Ghost, SideDivider, SidePane, divider};
use crate::ui::theme::{self, Theme};
use gpui::{
    AppContext, ClickEvent, Context, InteractiveElement, KeyDownEvent, Pixels,
    StatefulInteractiveElement, Window,
};

/// The side pane's width in a window `whole` wide, or None when it goes under the page: it
/// shows once the window holds three of its first width, and keeps the page two of them.
pub(super) fn side_width(
    whole: Pixels,
    wanted: Pixels,
    first: Pixels,
    least: Pixels,
) -> Option<Pixels> {
    let most = whole - first * 2. - theme::HANDLE;
    (whole >= first * 3.).then(|| wanted.min(most).max(least))
}

impl Downloads {
    pub(super) fn side_shown(&self, theme: &Theme, window: &Window) -> Option<Pixels> {
        side_width(
            window.viewport_size().width,
            self.side.width,
            SidePane::first(theme),
            SidePane::least(theme),
        )
    }

    pub(super) fn side_divider(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        divider(theme, "downloads-divider", &self.side.keys, window)
            .on_key_down(cx.listener(|d, event: &KeyDownEvent, window, cx| {
                if let Some(shown) = d.side_shown(cx.global::<Theme>(), window) {
                    d.side.nudge(event, shown, cx);
                }
            }))
            .on_drag(SideDivider, |_, _, _, cx| cx.new(|_| Ghost))
            .on_click(cx.listener(|d, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    d.side.set(SidePane::first(cx.global::<Theme>()), cx);
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::side_width;
    use gpui::px;

    #[test]
    fn the_side_pane_keeps_its_least_leaves_the_page_two_first_widths_and_goes_under_it_when_narrow()
     {
        let (first, least) = (px(400.), px(250.));
        let most = px(800.) - crate::ui::theme::HANDLE;
        assert_eq!(side_width(px(1600.), px(100.), first, least), Some(least));
        assert_eq!(side_width(px(1600.), px(900.), first, least), Some(most));
        assert_eq!(side_width(px(1199.), px(300.), first, least), None);
    }
}
