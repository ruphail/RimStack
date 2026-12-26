//! Every texture the active mods share, or share with the game, gathered once for the
//! Textures tab: read in a job, as it walks every active mod's folders.

use crate::App;
use rayon::prelude::*;
use rimstack_core::kept::digests::{Digests, Seen};
use rimstack_core::kept::reviews::{self, Judged, Reviews};
use rimstack_core::mods::covers::Covers;
use rimstack_core::mods::hidden::Hidden;
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::versions::{self, Item, Owner, Source, Texture, Wanted};
use rimstack_core::rimworld::engine::Engine;
use rimstack_core::rimworld::paths;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod act;
mod drawn;
mod listing;
mod reset;
pub use act::{Planned, Undo};
pub use drawn::Drawn;
pub use listing::{ByReview, Counts, Faint, Filters, Narrow};
pub use reset::Reset;
pub use reviews::State;

/// How much of a set the game takes from one mod, among the textures it has a version of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    All,
    Part,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Vanilla,
    Mods,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    /// The package id; empty for the game.
    pub key: String,
    pub name: String,
    /// In the active load order.
    pub place: Option<usize>,
    pub id: Option<ModId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub texture: Texture,
    /// By version, as `texture.versions`.
    pub pixels: Vec<Option<(u32, u32)>>,
    /// The earlier version whose file holds the same.
    pub same_as: Vec<Option<usize>>,
    pub digests: Vec<u64>,
    /// A PNG the window can draw as it is: `None` for one only in a DDS or a pack, which is
    /// decoded first.
    pub viewable: Vec<Option<PathBuf>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub item: Item,
    pub state: State,
    /// A version of it is set aside.
    pub overridden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    pub id: ModId,
    pub place: usize,
    pub name: String,
    pub shared: usize,
    pub hidden: usize,
    /// Each other mod it shares textures with: how many, and how many of its own are set aside.
    pub with: Vec<(ModId, usize, usize)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictList {
    pub mode: Mode,
    pub game: Owned,
    /// By `Owner::Mod`'s place.
    pub owners: Vec<Owned>,
    pub textures: Vec<Shown>,
    pub entries: Vec<Entry>,
    /// The mods sharing any, in load order.
    pub mods: Vec<Tally>,
    pub reviewed: usize,
    pub overrides: usize,
    /// Any choice was made, on whatever texture.
    pub chosen: bool,
    pub brought_back: Vec<PathBuf>,
    pub brought_back_mods: usize,
    /// The entries holding one of `brought_back`: none when they are listed in the other mode.
    pub brought_back_here: usize,
    pub vanilla_possible: bool,
}

impl ConflictList {
    pub fn owner(&self, owner: Owner) -> &Owned {
        match owner {
            Owner::Game => &self.game,
            Owner::Mod(at) => &self.owners[at],
        }
    }

    pub fn used_by(&self, entry: usize, owner: Owner) -> Used {
        let (mut has, mut used) = (0, 0);
        for &t in &self.entries[entry].item.members {
            let texture = &self.textures[t].texture;
            if let Some(at) = texture.versions.iter().position(|v| v.owner == owner) {
                has += 1;
                used += usize::from(at == texture.in_use);
            }
        }
        match used {
            0 => Used::No,
            _ if used == has => Used::All,
            _ => Used::Part,
        }
    }

    /// The mods whose versions the game takes for the entry, in load order.
    pub fn in_use_owners(&self, entry: usize) -> Vec<Owner> {
        let mut owners: Vec<Owner> = self.entries[entry]
            .item
            .members
            .iter()
            .map(|&t| {
                let texture = &self.textures[t].texture;
                texture.versions[texture.in_use].owner
            })
            .collect();
        owners.sort();
        owners.dedup();
        owners
    }

    fn judged(&self, shown: &Shown, hidden: impl Fn(usize) -> bool) -> Vec<Judged> {
        let versions = shown.texture.versions.iter().enumerate();
        versions
            .map(|(at, v)| {
                (
                    self.owner(v.owner).key.clone(),
                    shown.digests[at],
                    hidden(at),
                )
            })
            .collect()
    }

    /// As it would be with `chosen` in use where given, by member.
    fn fingerprint(&self, item: &Item, chosen: &dyn Fn(usize) -> Option<usize>) -> u64 {
        let members: Vec<(&str, Vec<Judged>, usize)> = item
            .members
            .iter()
            .map(|&t| {
                let shown = &self.textures[t];
                let versions = &shown.texture.versions;
                let (judged, in_use) = match chosen(t) {
                    Some(c) => (self.judged(shown, |at| at > c), c),
                    None => (
                        self.judged(shown, |at| versions[at].hidden),
                        shown.texture.in_use,
                    ),
                };
                (shown.texture.name.as_str(), judged, in_use)
            })
            .collect();
        let members: Vec<reviews::Member<'_>> = members
            .iter()
            .map(|(name, judged, in_use)| (*name, judged.as_slice(), *in_use))
            .collect();
        reviews::fingerprint(&members)
    }
}

fn viewable_of(version: &versions::Version) -> Option<PathBuf> {
    let is_png = |file: &&PathBuf| {
        file.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("png"))
    };
    match version.source {
        Source::Dds => None,
        Source::Png | Source::Pack(_) => version.files.iter().find(is_png).cloned(),
    }
}

fn seen(digests: &Digests, version: &versions::Version) -> Option<Seen> {
    match (&version.source, version.picture()) {
        (Source::Pack(packed), _) => digests.of_packed(packed).ok(),
        (_, Some(file)) => digests.of(file).ok(),
        (_, None) => None,
    }
}

fn shown(texture: Texture, digests: &Digests) -> Shown {
    let seen: Vec<Option<Seen>> = texture.versions.iter().map(|v| seen(digests, v)).collect();
    let held: Vec<u64> = seen
        .iter()
        .map(|s| s.map_or(0, |seen| seen.digest))
        .collect();
    let same_as = (0..held.len())
        .map(|at| (0..at).find(|&j| held[at] != 0 && held[j] == held[at]))
        .collect();
    Shown {
        pixels: seen
            .iter()
            .map(|s| s.and_then(|seen| seen.pixels))
            .collect(),
        viewable: texture.versions.iter().map(viewable_of).collect(),
        same_as,
        digests: held,
        texture,
    }
}

/// Shared, set aside, and the same by other mod.
type Counted = (usize, usize, BTreeMap<usize, (usize, usize)>);

fn tallies(owners: &[Owned], textures: &[Shown]) -> Vec<Tally> {
    let mut counts: BTreeMap<usize, Counted> = BTreeMap::new();
    for shown in textures {
        let mods: Vec<(usize, bool)> = shown
            .texture
            .versions
            .iter()
            .filter_map(|v| match v.owner {
                Owner::Mod(at) => Some((at, v.hidden)),
                Owner::Game => None,
            })
            .collect();
        for &(at, hidden) in &mods {
            let held = counts.entry(at).or_default();
            held.0 += 1;
            held.1 += usize::from(hidden);
            for &(other, _) in mods.iter().filter(|(o, _)| *o != at) {
                let pair = held.2.entry(other).or_default();
                pair.0 += 1;
                pair.1 += usize::from(hidden);
            }
        }
    }
    counts
        .into_iter()
        .filter_map(|(at, (shared, hidden, with))| {
            let owned = &owners[at];
            Some(Tally {
                id: owned.id?,
                place: owned.place?,
                name: owned.name.clone(),
                shared,
                hidden,
                with: with
                    .into_iter()
                    .filter_map(|(o, (n, h))| Some((owners[o].id?, n, h)))
                    .collect(),
            })
        })
        .collect()
}

impl App {
    pub fn reviews_file(&self) -> PathBuf {
        self.data_dir().join("texture-reviews.json")
    }

    fn digests_file(&self) -> PathBuf {
        self.data_dir().join("cache").join("texture-digests.json")
    }

    pub(super) fn texture_digests(&self) -> &Digests {
        self.digests
            .get_or_init(|| Digests::read(&self.digests_file()))
    }

    pub(super) fn keep_texture_digests(&self) {
        if let Err(problem) = self.texture_digests().write(&self.digests_file()) {
            rimstack_core::problem!("{problem}");
        }
    }

    /// Reads every active mod's textures: call it in a job.
    pub fn texture_conflicts(&self, mode: Mode) -> Option<ConflictList> {
        let loaded = self.library();
        let (library, _) = loaded.as_ref().as_ref().ok()?;
        let active = self.active_keys(library);
        let arranged = library.arrange(self.session().current());
        let mut owners = Vec::new();
        for (place, m) in arranged.active.iter().enumerate() {
            let Some((id, installed)) = m.installed.and_then(|id| Some((id, library.get(id)?)))
            else {
                continue;
            };
            if installed.source == paths::Source::Official {
                continue;
            }
            owners.push((
                Owned {
                    key: installed.key().unwrap_or_default(),
                    name: installed.display_name().to_string(),
                    place: Some(place),
                    id: Some(id),
                },
                installed.path.clone(),
            ));
        }
        let packs = library.engine() == Engine::Waylith;
        let covered = Covers::read(&self.covers_file()).intact();
        let provided: Vec<_> = owners
            .par_iter()
            .enumerate()
            .map(|(at, (_, root))| {
                let folders = self.folders_read(library, root, &active);
                versions::provided(&folders, Owner::Mod(at), packs, &covered)
            })
            .collect();
        let wanted = match mode {
            Mode::Vanilla => Wanted::Vanilla,
            Mode::Mods => Wanted::Mods,
        };
        let found = versions::gather(&self.game_textures(), &provided, wanted);
        let digests = self.texture_digests();
        let textures: Vec<Shown> = found.into_par_iter().map(|t| shown(t, digests)).collect();
        self.keep_texture_digests();
        let folders: Vec<PathBuf> = owners.iter().map(|(_, root)| root.clone()).collect();
        let owners: Vec<Owned> = owners.into_iter().map(|(owned, _)| owned).collect();
        let hidden = Hidden::read(&self.hidden_file());
        let brought_back = hidden.brought_back();
        let brought_back_mods = brought_back
            .iter()
            .filter_map(|file| folders.iter().position(|root| file.starts_with(root)))
            .collect::<BTreeSet<_>>()
            .len();
        let mut list = ConflictList {
            mode,
            game: Owned {
                key: String::new(),
                name: "RimWorld".into(),
                place: None,
                id: None,
            },
            mods: tallies(&owners, &textures),
            owners,
            textures,
            entries: Vec::new(),
            reviewed: 0,
            overrides: 0,
            chosen: false,
            brought_back,
            brought_back_mods,
            brought_back_here: 0,
            vanilla_possible: packs,
        };
        let plain: Vec<Texture> = list.textures.iter().map(|s| s.texture.clone()).collect();
        let reviews = Reviews::read(&self.reviews_file());
        list.entries = versions::sets(&plain)
            .into_iter()
            .map(|item| {
                let fingerprint = list.fingerprint(&item, &|_| None);
                let overridden = item.members.iter().any(|&t| {
                    let versions = &list.textures[t].texture.versions;
                    versions.iter().any(|v| v.hidden)
                });
                Entry {
                    state: reviews.state(&item.key, fingerprint),
                    item,
                    overridden,
                }
            })
            .collect();
        list.chosen = !hidden.set_aside().is_empty()
            || !Covers::read(&self.covers_file()).targets().is_empty()
            || reviews.keys().next().is_some();
        list.reviewed = list
            .entries
            .iter()
            .filter(|e| e.state.is_reviewed())
            .count();
        list.overrides = list.entries.iter().filter(|e| e.overridden).count();
        list.brought_back_here = (0..list.entries.len())
            .filter(|&e| list.restored(e))
            .count();
        Some(list)
    }
}

#[cfg(test)]
mod tests;
