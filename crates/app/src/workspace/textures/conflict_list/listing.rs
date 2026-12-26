use super::{ConflictList, State};
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::versions::Owner;
use std::collections::BTreeSet;

/// Which entries are listed: every one, those a mod has a version of, those two mods share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Narrow {
    Everything,
    Mod(ModId),
    Pair(ModId, ModId),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ByReview {
    #[default]
    All,
    ToReview,
    Reviewed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filters {
    pub text: String,
    pub sizes: bool,
    pub faint: bool,
    /// Three versions or more.
    pub many: bool,
    pub changed: bool,
    pub by_review: ByReview,
    pub overrides: bool,
    /// Holds a file Steam put back after it was set aside.
    pub restored: bool,
}

/// How many of the entries listed without the checks each check would keep; `faint` is
/// `None` while a version's opacity is still being read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub found: usize,
    pub sizes: usize,
    pub faint: Option<usize>,
    pub many: usize,
    pub changed: usize,
    pub reviewed: usize,
}

/// Whether a texture's version, by their places, is faint; `None` until read.
pub type Faint<'a> = &'a dyn Fn(usize, usize) -> Option<bool>;

impl ConflictList {
    fn has(&self, entry: usize, id: ModId) -> bool {
        self.entries[entry].item.members.iter().any(|&t| {
            let versions = &self.textures[t].texture.versions;
            versions
                .iter()
                .any(|v| matches!(v.owner, Owner::Mod(_)) && self.owner(v.owner).id == Some(id))
        })
    }

    pub(super) fn is_in(&self, entry: usize, narrow: Narrow) -> bool {
        match narrow {
            Narrow::Everything => true,
            Narrow::Mod(id) => self.has(entry, id),
            Narrow::Pair(a, b) => self.has(entry, a) && self.has(entry, b),
        }
    }

    pub fn sizes_differ(&self, entry: usize) -> bool {
        self.entries[entry].item.members.iter().any(|&t| {
            let sizes: BTreeSet<(u32, u32)> =
                self.textures[t].pixels.iter().flatten().copied().collect();
            sizes.len() > 1
        })
    }

    pub(super) fn restored(&self, entry: usize) -> bool {
        self.entries[entry].item.members.iter().any(|&t| {
            let versions = &self.textures[t].texture.versions;
            versions
                .iter()
                .any(|v| v.files.iter().any(|f| self.brought_back.contains(f)))
        })
    }

    fn many(&self, entry: usize) -> bool {
        let members = &self.entries[entry].item.members;
        members
            .iter()
            .any(|&t| self.textures[t].texture.versions.len() > 2)
    }

    pub fn faint(&self, entry: usize, faint: Faint<'_>) -> Option<bool> {
        let mut unread = false;
        for &t in &self.entries[entry].item.members {
            for v in 0..self.textures[t].texture.versions.len() {
                match faint(t, v) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => unread = true,
                }
            }
        }
        (!unread).then_some(false)
    }

    fn named(&self, entry: usize, text: &str) -> bool {
        let item = &self.entries[entry].item;
        item.key.contains(text)
            || item.members.iter().any(|&t| {
                let versions = &self.textures[t].texture.versions;
                versions
                    .iter()
                    .any(|v| self.owner(v.owner).name.to_lowercase().contains(text))
            })
    }

    /// Narrowed and found by name, in the order the folders list them.
    fn found(&self, narrow: Narrow, text: &str) -> Vec<usize> {
        let text = text.trim().to_lowercase();
        let mut found: Vec<usize> = (0..self.entries.len())
            .filter(|&e| self.is_in(e, narrow))
            .filter(|&e| text.is_empty() || self.named(e, &text))
            .collect();
        let name = |e: usize| self.entries[e].item.key.trim_end_matches('*').to_string();
        found.sort_by(|&a, &b| super::super::folders::order(&name(a), &name(b)));
        found
    }

    pub fn listed(&self, narrow: Narrow, filters: &Filters, faint: Faint<'_>) -> Vec<usize> {
        self.found(narrow, &filters.text)
            .into_iter()
            .filter(|&e| {
                let entry = &self.entries[e];
                (!filters.sizes || self.sizes_differ(e))
                    && (!filters.faint || self.faint(e, faint) == Some(true))
                    && (!filters.many || self.many(e))
                    && (!filters.changed || matches!(entry.state, State::Changed(_)))
                    && match filters.by_review {
                        ByReview::All => true,
                        ByReview::ToReview => !entry.state.is_reviewed(),
                        ByReview::Reviewed => entry.state.is_reviewed(),
                    }
                    && (!filters.overrides || entry.overridden)
                    && (!filters.restored || self.restored(e))
            })
            .collect()
    }

    pub fn counts(&self, narrow: Narrow, filters: &Filters, faint: Faint<'_>) -> Counts {
        let found = self.found(narrow, &filters.text);
        let count = |keep: &dyn Fn(usize) -> bool| found.iter().filter(|&&e| keep(e)).count();
        let faints: Option<Vec<bool>> = found.iter().map(|&e| self.faint(e, faint)).collect();
        Counts {
            found: found.len(),
            sizes: count(&|e| self.sizes_differ(e)),
            faint: faints.map(|all| all.into_iter().filter(|f| *f).count()),
            many: count(&|e| self.many(e)),
            changed: count(&|e| matches!(self.entries[e].state, State::Changed(_))),
            reviewed: count(&|e| self.entries[e].state.is_reviewed()),
        }
    }
}
