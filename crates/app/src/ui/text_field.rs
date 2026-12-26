mod engine;

use gpui::{
    App as Cx, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, NoAction, Pixels, Window,
};

/// What a field is told, for a view to take before it.
pub use gpui_base::input::{Backspace, Escape};

/// A key held with Command on macOS and Ctrl elsewhere, as GPUI names it.
#[macro_export]
macro_rules! command {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

pub fn bind_keys(cx: &mut Cx) {
    gpui_base::init(cx);
    // A blinking caret is a timer that repeats while a field holds the keys, which a test's
    // executor never sees settle.
    gpui_base::Theme::global_mut(cx).cursor_blink = gpui_base::input::CursorBlink::steady();
    let (line, read_only) = ("line > Input", "read_only > Input");
    cx.bind_keys([
        KeyBinding::new("up", NoAction, Some(line)),
        KeyBinding::new("down", NoAction, Some(line)),
        KeyBinding::new("pageup", NoAction, Some(line)),
        KeyBinding::new("pagedown", NoAction, Some(line)),
        KeyBinding::new("backspace", NoAction, Some(read_only)),
        KeyBinding::new("delete", NoAction, Some(read_only)),
        KeyBinding::new("enter", NoAction, Some(read_only)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new(
            "ctrl-shift-z",
            gpui_base::input::Redo,
            Some("TextField > Input"),
        ),
    ]);
}

/// Told after each change of the text.
pub struct Edited;

pub struct Entered;

/// A text box edited by gpui-base's engine, its text kept here as well: a caller without a
/// window reads and sets it at once, and the engine follows when it has one.
pub struct TextField {
    focus: FocusHandle,
    text: String,
    size: Pixels,
    /// Shown as bullets, as `TextInput.Password`: a key, which is not copied either.
    masked: bool,
    focused: std::cell::Cell<bool>,
    /// The rows a field of several lines shows at least; 0 for one line.
    area: usize,
    /// Esc leaves the text as it is, as in a field that holds what is kept rather than a filter.
    kept_on_escape: bool,
    /// Shown to be selected and copied, never typed in, as `CopyText` was.
    read_only: bool,
    weight: Option<gpui::FontWeight>,
    colour: Option<gpui::Hsla>,
    spoken: gpui::SharedString,
    engine: Option<engine::Engine>,
}

impl EventEmitter<Edited> for TextField {}
impl EventEmitter<Entered> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &Cx) -> FocusHandle {
        self.engine
            .as_ref()
            .map_or(&self.focus, |engine| &engine.focus)
            .clone()
    }
}

impl TextField {
    pub fn new(size: Pixels, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            size,
            masked: false,
            focused: std::cell::Cell::new(false),
            area: 0,
            kept_on_escape: false,
            read_only: false,
            weight: None,
            colour: None,
            spoken: gpui::SharedString::default(),
            engine: None,
        }
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self.several_lines(1)
    }

    pub fn weight(mut self, weight: gpui::FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    pub fn colour(mut self, colour: gpui::Hsla) -> Self {
        self.colour = Some(colour);
        self
    }

    /// A field of several lines, `rows` tall at least, where Enter starts a line.
    pub fn several_lines(mut self, rows: usize) -> Self {
        self.area = rows.max(1);
        self.kept_on_escape = true;
        self
    }

    pub fn kept_on_escape(mut self) -> Self {
        self.kept_on_escape = true;
        self
    }

    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_string();
        self.sync(cx);
        cx.emit(Edited);
        cx.notify();
    }

    /// The text held, changed without telling: what a view shows of its own state.
    pub fn set_text_quietly(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_string();
        self.sync(cx);
        cx.notify();
    }

    /// Whether the keys were here when last drawn, for a listener that has no window.
    pub fn is_focused_now(&self) -> bool {
        self.focused.get()
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
            || self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.focus.is_focused(window))
    }

    pub fn speak_as(&mut self, spoken: &str) {
        self.spoken = spoken.to_string().into();
    }

    pub fn spoken(&self) -> &str {
        &self.spoken
    }
}
