//! The keys of the comparison: Up and Down change the texture, Left and Right the version.

use super::ConflictsView;
use gpui::{Context, KeyDownEvent, KeyUpEvent, Window};

impl ConflictsView {
    pub(crate) fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    #[cfg(test)]
    pub(crate) fn type_in_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable;
        let field = self.filter.read(cx).focus_handle(cx);
        window.focus(&field, cx);
    }

    pub(super) fn step_entry(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.listed.len().saturating_sub(1);
        let to = self.chosen.saturating_add_signed(by).min(last);
        if to != self.chosen || self.done {
            self.look_at(to, cx);
        }
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.filter.read(cx).is_focused(window) {
            return;
        }
        let stroke = &event.keystroke;
        if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
            return;
        }
        let again = event.is_held;
        let key = stroke.key.as_str();
        let moving = matches!(key, "up" | "down" | "escape" | "g" | "f");
        if !moving && !(self.focus.is_focused(window) && self.comparing()) {
            return;
        }
        match key {
            "up" => self.step_entry(-1, cx),
            "down" => self.step_entry(1, cx),
            "left" => self.step_version(-1, cx),
            "right" => self.step_version(1, cx),
            "space" if !again && stroke.modifiers.shift => self.keep_listed(cx),
            "space" if !again => self.keep_current(cx),
            "enter" if !again => self.set_full(true, cx),
            "escape" if self.asking.is_some() => self.cancel_asked(cx),
            "escape" if self.full => self.set_full(false, cx),
            "escape" if self.overview => self.toggle_overview(cx),
            "g" if !again && !self.full => self.toggle_overview(cx),
            "f" => {
                if !self.blink {
                    self.blink = true;
                    cx.notify();
                }
            }
            digit if !again && digit.len() == 1 && ("1"..="9").contains(&digit) => {
                let at = digit.parse::<usize>().unwrap_or(1) - 1;
                if let Some(owner) = self.column(at) {
                    self.focus_mod(owner, cx);
                    self.use_focused(cx);
                }
            }
            "space" | "enter" => {}
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Versions are shown to choose from: not the end of the list, a preference being
    /// confirmed or the overview.
    fn comparing(&self) -> bool {
        !self.done && !self.overview && self.asking.is_none() && self.survey.of.is_some()
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "f" && self.blink {
            self.blink = false;
            cx.notify();
        }
    }

    /// The mod of the versions' column `at`, as numbered under them.
    fn column(&self, at: usize) -> Option<rimstack_core::mods::versions::Owner> {
        let (entry, list) = self.survey.of.as_ref()?;
        Self::columns(list, *entry).get(at).copied()
    }

    pub(super) fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.survey.of.is_none() && full {
            return;
        }
        self.full = full;
        self.full_member = None;
        self.full_zoom = None;
        cx.notify();
    }

    pub fn full_screen_once_drawn(&mut self, cx: &mut Context<Self>) {
        match self.survey.drawn.is_some() {
            true => self.set_full(true, cx),
            false => self.full_once_drawn = true,
        }
    }

    pub fn full_screen(&self) -> bool {
        self.full
    }
}
