//! Where a view asks the window to go: another section, a mod in the load order, a list used.
//! Told to one router the shell hears, so a view needs no handle on the others and is never
//! updated by them while it updates.

use super::section::Section;
use gpui::{App as Cx, AppContext, Entity, EventEmitter, Global};
use rimstack_core::mods::library::ModId;

#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Section(Section),
    ShowMod(ModId),
    UseList(Vec<String>),
    /// The load order becomes these mods, unsaved, with the window left where it is.
    TakeList(Vec<String>),
    /// A modpack's change, with the window left where it is: the mods in the first folders
    /// leave the load order, those in the second join it. Unsaved, unless the third says the
    /// pack is followed by itself and the list holds no unsaved change of the player's own.
    TakePack(Vec<std::path::PathBuf>, Vec<std::path::PathBuf>, bool),
    /// A modpack's change followed by itself was saved.
    PackSaved,
    /// Workshop ids: the installed ones are activated now, the others once they are installed.
    Activate(Vec<String>),
    SetActive(ModId, bool),
    StartHints,
    Distrust(ModId),
    SearchedInMods,
    /// The mods list narrowed to the mods that have a replacement.
    ReplacedInMods,
    /// The search for the broken mod, these ids of the load order kept active throughout.
    FindBroken(Vec<String>),
    /// The Textures tab's conflicts, read for one comparison and narrowed.
    TextureConflicts(
        crate::workspace::textures::conflict_list::Mode,
        super::textures::conflicts::Narrow,
    ),
    Browse(String),
    Subscribe(String),
    Redownload(ModId),
    Unsubscribe(Vec<crate::workspace::fetch::UnsubscribeTarget>),
    AskUnsubscribe(ModId),
    AskBin(ModId),
    UpdateFromGit(ModId),
    /// Its checkout kept at a commit, the one it is at where none is named.
    Freeze(ModId, Option<String>),
    FollowUpdates(ModId),
    Problem(
        super::problem::Act,
        Box<crate::workspace::load_order::ProblemSaid>,
    ),
    /// The download list downloaded, subscribed to, or SteamCMD installed for it, each asked
    /// first.
    DownloadListed,
    SubscribeListed,
    InstallSteamcmd,
    FetchNotes(ModId),
}

pub struct Router;

impl EventEmitter<Go> for Router {}

struct Held(Entity<Router>);

impl Global for Held {}

pub fn install(cx: &mut Cx) {
    let router = cx.new(|_| Router);
    cx.set_global(Held(router));
}

pub fn router(cx: &Cx) -> Entity<Router> {
    cx.global::<Held>().0.clone()
}

/// Heard once the update asking it is done, as an event is.
pub fn go(to: Go, cx: &mut Cx) {
    router(cx).update(cx, |_, cx| cx.emit(to));
}
