//! What the pack asks of the player's list, worked out from what still waits on the player
//! (see [`super::Snapshot`]) and the list as it is now. Nothing here touches the list: the
//! player picks from the proposals and the app applies them, unsaved, like any other edit.
//!
//! Only mods that were in the pack are ever ticked for removal, so the player's own mods (fix
//! patches, local copies, extras) are never touched unless the player ticks them.

use super::Pack;
use super::announce::{Announcement, MidSave};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It left the pack and is still in the list.
    LeftThePack,
    /// It came into the pack and is not in the list yet.
    NewInPack,
    /// In the pack, but left out of the list before RimStack looked, or by choice since.
    NotInYourList,
    /// A Workshop mod in the list that the pack does not hold: the player's own addition, or
    /// one that left the pack before RimStack looked. Shown to be looked over, never asked.
    NotInPack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub workshop_id: String,
    /// The installed mod's name, else the announcement's or the Workshop's; `None` when none
    /// is known.
    pub title: Option<String>,
    pub why: Why,
    /// The collection it is in, or was in; empty for a mod the pack never held.
    pub collection: String,
    pub installed: bool,
    /// Ticked to start with.
    pub chosen: bool,
    /// Chosen before and not installed yet: it joins the list by itself once it is.
    pub awaited: bool,
    /// Not installed, and Steam tells nothing of it: it cannot be downloaded.
    pub gone: bool,
    /// The newest announcement about this mod, with the author's note.
    pub announcement: Option<Announcement>,
}

impl Proposal {
    /// Ticked, it joins the list; otherwise ticked it leaves it.
    pub fn adds(&self) -> bool {
        matches!(self.why, Why::NewInPack | Why::NotInYourList)
    }

    /// A change the pack made that the list has not followed, rather than something shown
    /// only to be looked over.
    pub fn asked(&self) -> bool {
        matches!(self.why, Why::LeftThePack | Why::NewInPack)
    }

    pub fn mid_save(&self) -> MidSave {
        self.announcement
            .as_ref()
            .map_or(MidSave::NotSaid, |a| a.mid_save)
    }
}

pub struct Looked<'a> {
    pub now: &'a Pack,
    pub fresh: &'a BTreeSet<String>,
    pub leaving: &'a BTreeMap<String, String>,
    pub awaited: &'a BTreeSet<String>,
    /// Pack mods that Steam tells nothing of.
    pub gone: &'a BTreeSet<String>,
    /// Oldest first; they lend their notes and titles.
    pub announcements: &'a [Announcement],
    /// Workshop titles of mods that are not installed.
    pub titles: &'a BTreeMap<String, String>,
    /// Workshop ids of the mods in the player's list as it is now, saved or not.
    pub active: &'a HashSet<String>,
    pub installed: &'a HashSet<String>,
    /// Names of installed mods by Workshop id.
    pub names: &'a HashMap<String, String>,
}

pub fn plan(looked: &Looked) -> Vec<Proposal> {
    let mut newest: HashMap<&str, &Announcement> = HashMap::new();
    for a in looked.announcements {
        if let Some(id) = &a.workshop_id {
            newest.insert(id.as_str(), a);
        }
    }
    let title = |id: &str| {
        let installed = looked.names.get(id).cloned();
        let announced = || newest.get(id).map(|a| a.title.clone());
        installed
            .or_else(announced)
            .or_else(|| looked.titles.get(id).cloned())
    };
    let proposal = |id: &str, why: Why, collection: &str| {
        let announcement = newest.get(id).map(|a| (*a).clone());
        let unsafe_now = announcement
            .as_ref()
            .is_some_and(|a| a.mid_save == MidSave::Unsafe);
        let installed = looked.installed.contains(id);
        let adds = matches!(why, Why::NewInPack | Why::NotInYourList);
        // What cannot be had is not a change to make: it is shown with the mods left out.
        let gone = adds && !installed && looked.gone.contains(id);
        let why = match gone {
            true => Why::NotInYourList,
            false => why,
        };
        let awaited = adds && !installed && !gone && looked.awaited.contains(id);
        Proposal {
            workshop_id: id.to_string(),
            title: title(id),
            why,
            collection: collection.to_string(),
            installed,
            // The player chose what waits for its download, whatever its author says of it.
            chosen: matches!(why, Why::LeftThePack | Why::NewInPack) && (!unsafe_now || awaited),
            awaited,
            gone,
            announcement,
        }
    };

    let mut found = Vec::new();
    for (id, collection) in looked.leaving {
        if looked.active.contains(id) && !looked.now.holds(id) {
            found.push(proposal(id, Why::LeftThePack, collection));
        }
    }
    for (id, collection) in &looked.now.members {
        if looked.active.contains(id) {
            continue;
        }
        let why = match looked.fresh.contains(id) {
            true => Why::NewInPack,
            false => Why::NotInYourList,
        };
        found.push(proposal(id, why, collection));
    }
    for id in looked.active {
        if !looked.now.holds(id) && !looked.leaving.contains_key(id) {
            found.push(proposal(id, Why::NotInPack, ""));
        }
    }
    found.sort_by(in_order);
    found
}

/// By what is asked, those that cannot be had last, then by collection, then by name.
pub fn in_order(a: &Proposal, b: &Proposal) -> std::cmp::Ordering {
    let named = |p: &Proposal| p.title.clone().unwrap_or_default().to_lowercase();
    (a.why, a.gone, &a.collection, named(a), &a.workshop_id).cmp(&(
        b.why,
        b.gone,
        &b.collection,
        named(b),
        &b.workshop_id,
    ))
}

/// The proposals as they stand once the `chosen` ones were applied to the list and the others
/// declined: what was done goes, what was declined is no longer asked, and a new mod that is
/// not installed waits for its download.
pub fn after(proposals: Vec<Proposal>, chosen: &HashSet<String>) -> Vec<Proposal> {
    let mut left: Vec<Proposal> = proposals
        .into_iter()
        .filter_map(|mut p| {
            match (chosen.contains(&p.workshop_id), p.why) {
                (true, Why::LeftThePack | Why::NotInPack) => return None,
                (true, _) if p.installed => return None,
                (true, _) => {
                    p.why = Why::NewInPack;
                    p.awaited = true;
                    p.gone = false;
                    p.chosen = true;
                }
                (false, Why::NewInPack) => {
                    p.why = Why::NotInYourList;
                    p.awaited = false;
                    p.chosen = false;
                }
                (false, Why::LeftThePack) => {
                    p.why = Why::NotInPack;
                    p.collection.clear();
                    p.chosen = false;
                }
                (false, _) => {}
            }
            Some(p)
        })
        .collect();
    left.sort_by(in_order);
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::pack::announce::Change;

    fn pack(members: &[(&str, &str)]) -> Pack {
        Pack {
            members: members
                .iter()
                .map(|(i, c)| (i.to_string(), c.to_string()))
                .collect(),
            collections: Default::default(),
        }
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn sorted(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn left(ids: &[&str]) -> BTreeMap<String, String> {
        ids.iter()
            .map(|s| (s.to_string(), "Core".to_string()))
            .collect()
    }

    fn announced(id: &str, change: Change, mid_save: MidSave) -> Announcement {
        Announcement {
            message_id: id.to_string(),
            change,
            title: format!("Mod {id}"),
            workshop_id: Some(id.to_string()),
            collection: "Core".into(),
            mid_save,
            ..Announcement::default()
        }
    }

    struct Case {
        now: Pack,
        fresh: BTreeSet<String>,
        leaving: BTreeMap<String, String>,
        awaited: BTreeSet<String>,
        gone: BTreeSet<String>,
        announcements: Vec<Announcement>,
        titles: BTreeMap<String, String>,
        active: HashSet<String>,
        installed: HashSet<String>,
        names: HashMap<String, String>,
    }

    impl Case {
        fn of(now: &[(&str, &str)], active: &[&str]) -> Self {
            Case {
                now: pack(now),
                fresh: BTreeSet::new(),
                leaving: BTreeMap::new(),
                awaited: BTreeSet::new(),
                gone: BTreeSet::new(),
                announcements: Vec::new(),
                titles: BTreeMap::new(),
                active: set(active),
                installed: set(active),
                names: HashMap::new(),
            }
        }

        fn plan(&self) -> Vec<Proposal> {
            plan(&Looked {
                now: &self.now,
                fresh: &self.fresh,
                leaving: &self.leaving,
                awaited: &self.awaited,
                gone: &self.gone,
                announcements: &self.announcements,
                titles: &self.titles,
                active: &self.active,
                installed: &self.installed,
                names: &self.names,
            })
        }
    }

    fn summary(p: &[Proposal]) -> Vec<(&str, Why, bool)> {
        p.iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen))
            .collect()
    }

    #[test]
    fn what_left_is_ticked_to_go_what_came_in_to_join_and_the_rest_is_only_shown() {
        // 2 left the pack; 3 came in; 4 was left out before; 999 is the player's own.
        let mut case = Case::of(
            &[("1", "Core"), ("3", "Core"), ("4", "Extras")],
            &["1", "2", "999"],
        );
        case.leaving = left(&["2"]);
        case.fresh = sorted(&["3"]);
        case.names
            .insert("2".to_string(), "Work History".to_string());
        case.titles.insert("3".to_string(), "Three".to_string());
        let p = case.plan();
        assert_eq!(
            summary(&p),
            vec![
                ("2", Why::LeftThePack, true),
                ("3", Why::NewInPack, true),
                ("4", Why::NotInYourList, false),
                ("999", Why::NotInPack, false),
            ]
        );
        assert_eq!(p[0].title.as_deref(), Some("Work History"));
        assert_eq!(p[1].title.as_deref(), Some("Three"), "Steam's title");
        assert!(!p[0].adds() && p[1].adds() && p[2].adds() && !p[3].adds());
        assert!(p[0].asked() && p[1].asked() && !p[2].asked() && !p[3].asked());
        assert!(p[0].installed && !p[1].installed);
        assert_eq!(p[3].collection, "");
    }

    #[test]
    fn a_change_made_in_the_list_asks_nothing_saved_or_not() {
        let mut case = Case::of(&[("1", "Core"), ("3", "Core")], &["1", "3"]);
        case.leaving = left(&["2"]);
        case.fresh = sorted(&["3"]);
        assert!(case.plan().is_empty(), "2 is out of the list and 3 in it");
        // Undone before it was saved: both ask again.
        case.active = set(&["1", "2"]);
        assert_eq!(
            summary(&case.plan()),
            vec![("2", Why::LeftThePack, true), ("3", Why::NewInPack, true)]
        );
    }

    #[test]
    fn a_change_unsafe_in_a_running_save_is_left_unticked_and_notes_stay_with_their_mods() {
        let mut case = Case::of(&[("2", "Core"), ("5", "Core")], &["1", "2"]);
        case.leaving = left(&["1"]);
        case.fresh = sorted(&["5"]);
        case.announcements = vec![
            announced("1", Change::Removed, MidSave::Unsafe),
            announced("5", Change::Added, MidSave::Unsafe),
        ];
        let p = case.plan();
        assert_eq!(
            summary(&p),
            vec![("1", Why::LeftThePack, false), ("5", Why::NewInPack, false)]
        );
        assert_eq!(p[0].mid_save(), MidSave::Unsafe);
        assert_eq!(p[1].title.as_deref(), Some("Mod 5"), "the announcement's");
        // An old note stays beside a mod that is only shown.
        case.fresh.clear();
        case.announcements = vec![announced("5", Change::Added, MidSave::Safe)];
        let p = case.plan();
        assert_eq!(p[1].why, Why::NotInYourList);
        assert_eq!(p[1].mid_save(), MidSave::Safe);
    }

    #[test]
    fn a_new_mod_chosen_before_and_still_downloading_is_marked_as_awaited() {
        let mut case = Case::of(&[("1", "Core"), ("3", "Core"), ("4", "Core")], &["1"]);
        case.fresh = sorted(&["3", "4"]);
        case.awaited = sorted(&["3", "4"]);
        case.installed = set(&["1", "4"]);
        let p = case.plan();
        assert!(p[0].awaited && !p[0].installed);
        assert!(!p[1].awaited, "4 is installed: it is no longer waited for");
        // Chosen though its author calls it not safe mid-save, it stays chosen while it waits.
        case.announcements = vec![announced("3", Change::Added, MidSave::Unsafe)];
        let chosen = |case: &Case| case.plan().iter().any(|p| p.workshop_id == "3" && p.chosen);
        assert!(chosen(&case));
        case.awaited.clear();
        assert!(!chosen(&case));
    }

    #[test]
    fn a_mod_that_cannot_be_had_is_shown_last_among_those_left_out_and_never_asked() {
        // 3 and 4 came in; Steam tells nothing of 4, nor of 6, which was left out before.
        let mut case = Case::of(
            &[
                ("3", "Core"),
                ("4", "Core"),
                ("5", "Core"),
                ("6", "Core"),
                ("7", "Core"),
            ],
            &["7"],
        );
        case.fresh = sorted(&["3", "4"]);
        case.gone = sorted(&["4", "6", "7"]);
        case.awaited = sorted(&["4"]);
        case.titles.insert("5".to_string(), "Five".to_string());
        let p = case.plan();
        assert_eq!(
            summary(&p),
            vec![
                ("3", Why::NewInPack, true),
                ("5", Why::NotInYourList, false),
                ("4", Why::NotInYourList, false),
                ("6", Why::NotInYourList, false),
            ],
            "7 is installed and in the list: what Steam says of it is of no matter"
        );
        assert!(!p[0].gone && !p[1].gone && p[2].gone && p[3].gone);
        assert!(!p[2].awaited && !p[2].asked());
    }

    #[test]
    fn applying_settles_every_proposal_one_way_or_the_other() {
        let mut case = Case::of(
            &[("3", "Core"), ("4", "Core"), ("5", "Core"), ("6", "Core")],
            &["1", "2", "999"],
        );
        case.leaving = left(&["1", "2"]);
        case.fresh = sorted(&["3", "4", "5"]);
        case.installed = set(&["1", "2", "999", "3", "5"]);
        let p = case.plan();
        // Chosen: 1 leaves, 3 (installed) joins, 4 (not installed) is to be downloaded.
        // Declined: 2 stays, 5 stays out. 6 and 999 were only shown.
        let chosen = set(&["1", "3", "4"]);
        let rest = after(p, &chosen);
        assert_eq!(
            summary(&rest),
            vec![
                ("4", Why::NewInPack, true),
                ("5", Why::NotInYourList, false),
                ("6", Why::NotInYourList, false),
                ("2", Why::NotInPack, false),
                ("999", Why::NotInPack, false),
            ]
        );
        assert!(rest[0].awaited);
        // Ticked among those only shown: 6 is to be downloaded, 999 leaves.
        let rest = after(rest, &set(&["4", "6", "999"]));
        assert_eq!(
            summary(&rest),
            vec![
                ("4", Why::NewInPack, true),
                ("6", Why::NewInPack, true),
                ("5", Why::NotInYourList, false),
                ("2", Why::NotInPack, false),
            ]
        );
    }
}
