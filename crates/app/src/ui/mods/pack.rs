//! A modpack's change to the load order, asked for by the Modpack card.

use super::Mods;
use crate::ui::navigate::{self, Go};
use crate::workspace::load_order::Side;
use gpui::Context;
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::list::Mod;
use rimstack_core::say;
use std::path::PathBuf;

/// Folders whose mods are to leave the load order, and folders whose mods are to join it.
#[derive(Default)]
pub(super) struct Waiting {
    off: Vec<PathBuf>,
    on: Vec<PathBuf>,
    /// The change is saved once made, as following the pack by itself does.
    save: bool,
    /// A change to save came while the list was being saved: it is saved once that is done.
    save_after: bool,
}

impl Mods {
    /// The mods in the folders `off` leave the load order and those in `on` join it, each
    /// where its category and rules put it: one step, that Undo takes back and the history
    /// keeps, saved where `save` asks it and the list held no unsaved change before it. While
    /// the mod folders are being read or a sort is on show, and for a folder not read yet, it
    /// waits: a sort on show would be kept by it unasked.
    pub fn take_pack(
        &mut self,
        off: Vec<PathBuf>,
        on: Vec<PathBuf>,
        save: bool,
        cx: &mut Context<Self>,
    ) {
        if self.demo {
            return;
        }
        let state = self.list.read(cx);
        if state.rescanning || state.previewing() {
            self.pack_waiting.off.extend(off);
            self.pack_waiting.on.extend(on);
            self.pack_waiting.save |= save;
            return;
        }
        let late = self.take_pack_now(off, on, save, cx);
        if !late.is_empty() {
            self.pack_waiting.on.extend(late);
            self.pack_waiting.save |= save;
        }
    }

    /// Once the mod folders were read, or the sort on show was kept or dropped: what waited
    /// is taken, and a folder still not there is let go.
    pub(super) fn take_pack_waiting(&mut self, cx: &mut Context<Self>) {
        let state = self.list.read(cx);
        if state.rescanning || state.previewing() {
            return;
        }
        let save_after = self.pack_waiting.save_after;
        let waiting = std::mem::replace(
            &mut self.pack_waiting,
            Waiting {
                save_after,
                ..Waiting::default()
            },
        );
        if !waiting.off.is_empty() || !waiting.on.is_empty() {
            self.take_pack_now(waiting.off, waiting.on, waiting.save, cx);
        }
    }

    /// Saves a change made by following the pack, and tells the Modpack card once it is
    /// saved; while another save runs, once that one is done.
    fn save_pack(&mut self, cx: &mut Context<Self>) {
        if self.list.read(cx).saving {
            self.pack_waiting.save_after = true;
            return;
        }
        let told: super::edit::AfterSave = Box::new(|_, cx| navigate::go(Go::PackSaved, cx));
        self.save(Some(told), cx);
    }

    /// A save is done: a change of the pack's that came while it ran is saved now.
    pub(super) fn saved_for_pack(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.pack_waiting.save_after) {
            self.save_pack(cx);
        }
    }

    /// Answers the folders of `on` that are on neither side. A mod kept out by another of its
    /// package id is told of, and nothing is saved where nothing else changed: the look that
    /// follows a save would ask for the same mod again, and so on without end.
    fn take_pack_now(
        &mut self,
        off: Vec<PathBuf>,
        on: Vec<PathBuf>,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Vec<PathBuf> {
        let app = crate::ui::app(cx);
        // Nothing of the player's own waits unsaved: saving writes only the pack's change.
        let clean = !app.session().is_dirty();
        let order = &self.list.read(cx).order;
        let leaving = order.in_folders(&app, Side::Active, &off);
        let mut joining = order.in_folders(&app, Side::Inactive, &on);
        let there = order.in_folders(&app, Side::Active, &on);
        let read = |folder: &PathBuf| joining.iter().chain(&there).any(|(_, f)| f == folder);
        let late: Vec<PathBuf> = on.into_iter().filter(|f| !read(f)).collect();
        let stays = |active: &Mod| !leaving.iter().any(|(id, _)| active.installed == Some(*id));
        let asked: Vec<ModId> = joining.iter().map(|f| f.0).collect();
        let kept_out = order.kept_out(&asked).into_iter();
        let kept_out = kept_out.filter(|(_, _, active)| stays(active));
        let kept_out: Vec<ModId> = kept_out.map(|(id, _, _)| id).collect();
        joining.retain(|(id, _)| !kept_out.contains(id));
        self.say_kept_out(&kept_out, cx);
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
        if save && clean {
            self.save_pack(cx);
        }
        late
    }
}
