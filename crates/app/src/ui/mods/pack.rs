//! A modpack's change to the load order, asked for by the Modpack card.

use super::Mods;
use crate::workspace::load_order::Side;
use gpui::Context;
use rimstack_core::mods::library::ModId;
use rimstack_core::say;
use std::path::PathBuf;

/// Folders whose mods are to leave the load order, and folders whose mods are to join it.
#[derive(Default)]
pub(super) struct Waiting {
    off: Vec<PathBuf>,
    on: Vec<PathBuf>,
}

impl Mods {
    /// The mods in the folders `off` leave the load order and those in `on` join it, each
    /// where its category and rules put it: one step, unsaved, that Undo takes back and the
    /// history keeps. While the mod folders are being read or a sort is on show, and for a
    /// folder not read yet, it waits: a sort on show would be kept by it unasked.
    pub fn take_pack(&mut self, off: Vec<PathBuf>, on: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.demo {
            return;
        }
        let state = self.list.read(cx);
        if state.rescanning || state.previewing() {
            self.pack_waiting.off.extend(off);
            self.pack_waiting.on.extend(on);
            return;
        }
        let late = self.take_pack_now(off, on, cx);
        self.pack_waiting.on.extend(late);
    }

    /// Once the mod folders were read, or the sort on show was kept or dropped: what waited
    /// is taken, and a folder still not there is let go.
    pub(super) fn take_pack_waiting(&mut self, cx: &mut Context<Self>) {
        let state = self.list.read(cx);
        if state.rescanning || state.previewing() {
            return;
        }
        let waiting = std::mem::take(&mut self.pack_waiting);
        if !waiting.off.is_empty() || !waiting.on.is_empty() {
            self.take_pack_now(waiting.off, waiting.on, cx);
        }
    }

    /// Answers the folders of `on` that are on neither side.
    fn take_pack_now(
        &mut self,
        off: Vec<PathBuf>,
        on: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Vec<PathBuf> {
        let app = crate::ui::app(cx);
        let order = &self.list.read(cx).order;
        let leaving = order.in_folders(&app, Side::Active, &off);
        let joining = order.in_folders(&app, Side::Inactive, &on);
        let there = order.in_folders(&app, Side::Active, &on);
        let read = |folder: &PathBuf| joining.iter().chain(&there).any(|(_, f)| f == folder);
        let late: Vec<PathBuf> = on.into_iter().filter(|f| !read(f)).collect();
        if leaving.is_empty() && joining.is_empty() {
            return late;
        }
        let ids =
            |found: &[(ModId, PathBuf)]| -> Vec<ModId> { found.iter().map(|f| f.0).collect() };
        let (off, on) = (ids(&leaving), ids(&joining));
        let before = app.snapshot("@pack", app.session().current());
        self.edit_list(cx, |list, _| list.order.exchange(&app, &off, &on));
        self.changed(cx);
        let said = say!("Modpack: {} activated, {} deactivated", on.len(), off.len());
        app.note_change(said.clone(), before.as_deref());
        self.done_said(said, cx);
        late
    }
}
