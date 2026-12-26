use super::Workshop;
use crate::ui::button::Btn;
use crate::ui::menu::{self, Entry};
use crate::ui::navigate::{Go, go};
use crate::ui::theme::Theme;
use crate::ui::widgets::btn_width;
use crate::words::put;
use crate::workspace::browse::{Offer, Removal, Row};
use gpui::{App, ElementId, Pixels, Point, WeakEntity, Window};
use rimstack_core::say;

fn texts() -> [String; 4] {
    [
        put(&say!("Add")),
        put(&say!("Remove from list")),
        put(&say!("Activate")),
        put(&say!("Deactivate")),
    ]
}

fn said(offer: Offer) -> (String, &'static str) {
    let [add, take_off, activate, deactivate] = texts();
    match offer {
        Offer::Add => (add, "plus"),
        Offer::TakeOff => (take_off, "x"),
        Offer::Activate(_) => (activate, "check"),
        Offer::Deactivate(_) => (deactivate, "x"),
    }
}

pub(super) fn widest(theme: &Theme, window: &Window) -> Pixels {
    let widths = texts().map(|text| btn_width(window, theme, &text, true, false));
    widths.into_iter().fold(Pixels::ZERO, Pixels::max)
}

fn run(offer: Offer, item: &str, workshop: &WeakEntity<Workshop>, cx: &mut App) {
    match offer {
        Offer::Add => {
            let _ = workshop.update(cx, |w, cx| w.add(item.to_string(), false, cx));
        }
        Offer::TakeOff => crate::ui::app(cx).remove_from_list(item),
        Offer::Activate(id) => go(Go::SetActive(id, true), cx),
        Offer::Deactivate(id) => go(Go::SetActive(id, false), cx),
    }
}

pub(super) fn button(
    id: impl Into<ElementId>,
    item: &str,
    offer: Offer,
    workshop: &WeakEntity<Workshop>,
) -> Btn {
    let (text, icon) = said(offer);
    let (item, workshop) = (item.to_string(), workshop.clone());
    Btn::new(id, text).icon(icon).on_click(move |_, _, cx| {
        cx.stop_propagation();
        run(offer, &item, &workshop, cx)
    })
}

fn removal_said(removal: Removal) -> (String, &'static str) {
    match removal.subscribed {
        true => (put(&say!("Unsubscribe…")), "minus"),
        false => (put(&say!("Move to the bin…")), "trash-2"),
    }
}

fn ask_removal(removal: Removal, cx: &mut App) {
    let to = match removal.subscribed {
        true => Go::AskUnsubscribe(removal.mod_id),
        false => Go::AskBin(removal.mod_id),
    };
    go(to, cx)
}

fn why_off(removal: Removal) -> String {
    match removal.in_use {
        true => put(&say!("Deactivate it first")),
        false => String::new(),
    }
}

pub(super) fn removal_button(removal: Removal) -> Btn {
    let (text, icon) = removal_said(removal);
    Btn::new("details-remove", text)
        .icon(icon)
        .danger()
        .enabled(!removal.in_use)
        .tip(why_off(removal))
        .on_click(move |_, _, cx| ask_removal(removal, cx))
}

pub(super) fn menu(
    row: &Row,
    workshop: &WeakEntity<Workshop>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let active = crate::ui::order::read(cx).active;
    let mut entries: Vec<Entry> = Vec::new();
    if let Some(offer) = row.offer(&active) {
        let (text, icon) = said(offer);
        let (item, workshop) = (row.id.clone(), workshop.clone());
        let act = Entry::item(text, move |_, cx| run(offer, &item, &workshop, cx));
        entries.push(act.icon(icon).into());
    }
    let page = crate::ui::workshop_page(&row.id);
    let open = Entry::item(put(&say!("Workshop page")), move |_, cx| {
        crate::ui::open_page(&page, cx)
    });
    entries.push(open.icon("external-link").into());
    if let Some(removal) = row.removal(&active) {
        let (text, icon) = removal_said(removal);
        let remove = Entry::item(text, move |_, cx| ask_removal(removal, cx))
            .icon(icon)
            .danger()
            .off(removal.in_use)
            .tip(why_off(removal));
        entries.extend([Entry::Line, remove.into()]);
    }
    menu::open_at(at, entries, window, cx);
}
