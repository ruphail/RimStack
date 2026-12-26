use super::{Edited, Entered, TextField};
use crate::ui::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyWindowHandle, AppContext, Context, Entity, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, KeyContext, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, Window, div,
};
use gpui_base::input::{Enter, Escape, InputEditorStyle, InputEvent, InputState, TextareaState};

#[derive(Clone)]
enum State {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

/// The same code for either state: gpui-base names its engine only through these two.
macro_rules! each {
    ($state:expr, |$s:ident| $body:expr) => {
        match $state {
            State::Line($s) => $body,
            State::Area($s) => $body,
        }
    };
}

pub(super) struct Engine {
    state: State,
    pub(super) focus: FocusHandle,
    window: AnyWindowHandle,
    painted: Option<(Hsla, Hsla)>,
    _heard: [Subscription; 2],
}

impl TextField {
    /// Made when first drawn: the engine needs a window, and a field is made without one.
    fn engine(&mut self, window: &mut Window, cx: &mut Context<Self>) -> State {
        if let Some(engine) = &self.engine {
            return engine.state.clone();
        }
        let masked = self.masked;
        let state = match self.area {
            0 => State::Line(cx.new(|cx| InputState::new(window, cx).masked(masked))),
            rows => {
                State::Area(cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows, usize::MAX)))
            }
        };
        let (text, clean, read_only) = (&self.text, !self.kept_on_escape, self.read_only);
        each!(&state, |s| s.update(cx, |state, cx| {
            state.set_context_menu_enabled(false);
            state.set_clean_on_escape(clean);
            state.set_readonly(read_only, cx);
            state.set_value(text.clone(), window, cx);
            state.set_selected_range(text.len()..text.len(), cx);
        }));
        let focus = each!(&state, |s| s.read(cx).focus_handle(cx));
        let heard = [
            each!(&state, |s| cx.subscribe(
                s,
                |field, s, event: &InputEvent, cx| {
                    match event {
                        InputEvent::Change => {
                            field.text = s.read(cx).value().to_string();
                            cx.emit(Edited);
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => {
                            if field.area == 0 {
                                cx.emit(Entered)
                            }
                        }
                        InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    }
                }
            )),
            cx.on_focus(&self.focus, window, |field, window, cx| {
                if let Some(engine) = &field.engine {
                    window.focus(&engine.focus, cx);
                }
            }),
        ];
        if self.focus.is_focused(window) {
            let to = focus.clone();
            window.defer(cx, move |window, cx| window.focus(&to, cx));
        }
        self.engine = Some(Engine {
            state: state.clone(),
            focus,
            window: window.window_handle(),
            painted: None,
            _heard: heard,
        });
        state
    }

    /// Hands the engine the text held here, once the window is free to give it.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = &self.engine else {
            return;
        };
        let (state, window, text) = (engine.state.clone(), engine.window, self.text.clone());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                each!(&state, |s| s.update(cx, |state, cx| {
                    if state.value().as_ref() != text {
                        state.set_value(text.clone(), window, cx);
                        state.set_selected_range(text.len()..text.len(), cx);
                    }
                }))
            });
        });
    }

    fn paint_with(&mut self, ink: Hsla, selection: Hsla, cx: &mut Context<Self>) {
        let read_only = self.read_only;
        let Some(engine) = &mut self.engine else {
            return;
        };
        if engine.painted == Some((ink, selection)) {
            return;
        }
        engine.painted = Some((ink, selection));
        // `InputEditorStyle::resolved` takes a transparent colour as unset and paints the
        // palette's instead.
        let caret = match read_only {
            true => Hsla {
                a: f32::EPSILON,
                ..ink
            },
            false => ink,
        };
        let style = InputEditorStyle {
            foreground: ink,
            caret,
            selection,
            ..Default::default()
        };
        each!(&engine.state, |s| s
            .update(cx, |state, _| state.set_editor_style(style)));
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let state = self.engine(window, cx);
        self.focused.set(self.is_focused(window));
        let ink = self.colour.unwrap_or(theme.colours.ink);
        self.paint_with(ink, theme.colours.accent, cx);
        let line = theme.line(self.size);
        let kind = match (self.area, self.read_only) {
            (0, _) => "TextField line",
            (_, false) => "TextField area",
            (_, true) => "TextField area read_only",
        };
        div()
            .id("text-field")
            .key_context(KeyContext::parse(kind).unwrap_or_default())
            .track_focus(&self.focus)
            .role(match self.read_only {
                true => gpui::Role::Label,
                false => gpui::Role::TextInput,
            })
            .when(!self.spoken.is_empty(), |d| {
                d.aria_label(self.spoken.clone())
            })
            .w_full()
            .when(self.area == 0, |d| d.h(line))
            .font_family(theme.family.clone())
            .text_size(self.size)
            .line_height(line)
            .text_color(ink)
            .when_some(self.weight, |d, weight| d.font_weight(weight))
            .on_action(cx.listener(|_, _: &Enter, _, _| {}))
            .on_action(cx.listener(|_, _: &Escape, _, _| {}))
            .child(each!(state, |s| s.into_any_element()))
    }
}
