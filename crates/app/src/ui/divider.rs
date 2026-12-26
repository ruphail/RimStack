use super::notices;
use super::theme::{self, Theme};
use crate::jobs::Lane;
use gpui::{
    Context, Div, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use std::time::Duration;

/// The quiet after a divider stops before its width is kept.
pub const SETTLED: Duration = Duration::from_millis(400);

/// However large the text, a side pane leaves two thirds of the window to the rest.
const MOST_SHARE: f32 = 1. / 3.;

/// What a drag shows under the pointer when what it moves moves in place: nothing.
pub struct Ghost;

impl gpui::Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// What a side pane's divider drags.
#[derive(Clone, Copy)]
pub struct SideDivider;

/// A pane on the right of a section, its width kept in the section's group of the settings.
pub struct SidePane {
    pub width: Pixels,
    pub keys: FocusHandle,
    group: &'static str,
    demo: bool,
    kept: Lane,
}

impl SidePane {
    pub fn new(group: &'static str, demo: bool, cx: &mut gpui::App) -> Self {
        let kept = match demo {
            true => None,
            false => super::app(cx).side_pane(group),
        };
        Self {
            width: kept.map_or_else(|| Self::first(cx.global::<Theme>()), px),
            keys: cx.focus_handle().tab_stop(true),
            group,
            demo,
            kept: Lane::default(),
        }
    }

    pub fn first(theme: &Theme) -> Pixels {
        theme.sized(360.)
    }

    pub fn least(theme: &Theme) -> Pixels {
        theme.sized(260.)
    }

    pub fn narrow(theme: &Theme) -> Pixels {
        theme.sized(250.)
    }

    pub fn within(pane: Pixels, window_width: Pixels) -> Pixels {
        pane.min(window_width * MOST_SHARE)
    }

    pub fn set<V: 'static>(&mut self, width: Pixels, cx: &mut Context<V>) {
        if self.width == width {
            return;
        }
        self.width = width;
        if !self.demo {
            let (group, kept) = (self.group, f32::from(width));
            self.kept.after(SETTLED, cx, move |_, cx| {
                if let Err(problem) = super::app(cx).keep_side_pane(group, kept) {
                    notices::say(crate::words::said_of(&problem), notices::Tone::Err, cx);
                }
            });
        }
        cx.notify();
    }

    /// Moves the edge of a pane drawn `shown` wide, when `event` is a key that does.
    pub fn nudge<V: 'static>(&mut self, event: &KeyDownEvent, shown: Pixels, cx: &mut Context<V>) {
        if let Some(by) = nudged(cx.global::<Theme>(), event) {
            cx.stop_propagation();
            self.set(shown - by, cx);
        }
    }
}

/// How far Left or Right moves a divider, rightwards; None for any other key.
pub fn nudged(theme: &Theme, event: &KeyDownEvent) -> Option<Pixels> {
    match event.keystroke.key.as_str() {
        "left" => Some(-theme.sized(24.)),
        "right" => Some(theme.sized(24.)),
        _ => None,
    }
}

pub fn divider(
    theme: &Theme,
    id: &'static str,
    handle: &FocusHandle,
    window: &Window,
) -> Stateful<Div> {
    let c = &theme.colours;
    let focus = c.focus;
    let held = handle.is_focused(window);
    div()
        .id(id)
        .group(id)
        .role(gpui::Role::Splitter)
        .track_focus(handle)
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .flex()
        .flex_none()
        .justify_center()
        .w(theme::HANDLE)
        .h_full()
        .cursor_col_resize()
        .child(
            div()
                .w(px(1.))
                .h_full()
                .bg(c.edge)
                .when(held, |d| d.w(px(3.)).bg(focus))
                .group_hover(id, move |s| s.w(px(3.)).bg(focus)),
        )
}
