use super::keys::Section8;
use crate::words::put;
use gpui::{App, KeyBinding, Menu, MenuItem, SystemMenuType, actions};
use rimstack_core::say;

actions!(app_menu, [Quit, Hide, HideOthers, ShowAll, Minimize]);

pub fn install(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| {
        cx.defer(|cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, _| window.minimize_window());
            }
        });
    });
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("cmd-m", Minimize, None),
        ]);
    }
    show(cx);
}

/// In the language chosen; macOS alone has a menu bar outside the window. After the keys are
/// bound: a menu holds the keys its actions had when it was made.
pub fn show(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.set_menus(menus());
    }
}

fn menus() -> [Menu; 2] {
    [
        Menu::new("RimStack").items([
            MenuItem::action(put(&say!("Settings…")), Section8),
            MenuItem::separator(),
            MenuItem::os_submenu(put(&say!("Services")), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(put(&say!("Hide RimStack")), Hide),
            MenuItem::action(put(&say!("Hide others")), HideOthers),
            MenuItem::action(put(&say!("Show all")), ShowAll),
            MenuItem::separator(),
            MenuItem::action(put(&say!("Quit RimStack")), Quit),
        ]),
        Menu::new(put(&say!("Window"))).items([MenuItem::action(put(&say!("Minimize")), Minimize)]),
    ]
}
