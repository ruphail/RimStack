//! What a change to the pack asks of the player's list. Nothing here touches the list: the
//! player picks from the proposals and the app applies them, unsaved, like any other edit.
//!
//! Only mods that were in the pack are ever proposed for removal, so the player's own mods
//! (fix patches, local copies, extras) are never touched.

use super::Pack;
use super::announce::{Announcement, Change, MidSave, older};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It was in the pack and is no longer.
    LeftThePack,
    /// It came into the pack since the last look, or was announced.
    NewInPack,
    /// In the pack, but not in the player's list; perhaps by choice.
    NotInYourList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub workshop_id: String,
    /// The installed mod's name, else the announcement's; `None` when neither is known.
    pub title: Option<String>,
    pub why: Why,
    /// The collection it is in, or was in.
    pub collection: String,
    pub installed: bool,
    /// Ticked to start with.
    pub chosen: bool,
    /// The newest announcement about this mod, with the author's note.
    pub announcement: Option<Announcement>,
}

impl Proposal {
    pub fn adds(&self) -> bool {
        self.why != Why::LeftThePack
    }

    pub fn mid_save(&self) -> MidSave {
        self.announcement
            .as_ref()
            .map_or(MidSave::NotSaid, |a| a.mid_save)
    }
}

pub struct Looked<'a> {
    pub now: &'a Pack,
    /// The pack at the last look; `None` on the first.
    pub before: Option<&'a Pack>,
    /// Oldest first.
    pub announcements: &'a [Announcement],
    /// The newest announcement already put to the player at the last look kept. Those up to
    /// it only lend their notes: what the player did about them then stands.
    pub seen_up_to: Option<&'a str>,
    /// Workshop ids of the mods in the player's list (active).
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
    let fresh = |a: &Announcement| {
        looked
            .seen_up_to
            .is_none_or(|seen| older(seen, &a.message_id).is_lt())
    };
    let announced = |id: &str, change: Change| {
        newest
            .get(id)
            .is_some_and(|a| a.change == change && fresh(a))
    };
    let title = |id: &str| {
        looked
            .names
            .get(id)
            .cloned()
            .or_else(|| newest.get(id).map(|a| a.title.clone()))
    };
    let proposal = |id: &str, why: Why, collection: String| {
        let announcement = newest.get(id).map(|a| (*a).clone());
        let unsafe_now = announcement
            .as_ref()
            .is_some_and(|a| a.mid_save == MidSave::Unsafe);
        Proposal {
            workshop_id: id.to_string(),
            title: title(id),
            why,
            collection,
            installed: looked.installed.contains(id),
            chosen: why != Why::NotInYourList && !unsafe_now,
            announcement,
        }
    };

    let mut found = Vec::new();
    let mut gone: Vec<(String, String)> = looked
        .before
        .into_iter()
        .flat_map(|b| b.members.iter())
        .filter(|(id, _)| !looked.now.holds(id))
        .map(|(id, c)| (id.clone(), c.clone()))
        .collect();
    for (id, a) in &newest {
        let missing = !looked.now.holds(id) && !gone.iter().any(|(g, _)| g == id);
        if a.change == Change::Removed && missing && fresh(a) {
            gone.push((id.to_string(), a.collection.clone()));
        }
    }
    for (id, collection) in gone {
        if looked.active.contains(&id) {
            found.push(proposal(&id, Why::LeftThePack, collection));
        }
    }
    for (id, collection) in &looked.now.members {
        if looked.active.contains(id) {
            continue;
        }
        let new = looked.before.is_some_and(|b| !b.holds(id)) || announced(id, Change::Added);
        let why = match new {
            true => Why::NewInPack,
            false => Why::NotInYourList,
        };
        found.push(proposal(id, why, collection.clone()));
    }
    found.sort_by(|a, b| {
        let named = |p: &Proposal| p.title.clone().unwrap_or_default().to_lowercase();
        (a.why, &a.collection, named(a)).cmp(&(b.why, &b.collection, named(b)))
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_mod_that_left_the_pack_is_proposed_for_removal_and_the_players_own_never_are() {
        let before = pack(&[("1", "Core"), ("2", "Core")]);
        let now = pack(&[("1", "Core"), ("3", "Core")]);
        let active = set(&["1", "2", "999"]);
        let installed = set(&["1", "2", "999"]);
        let names = HashMap::from([("2".to_string(), "Work History".to_string())]);
        let p = plan(&Looked {
            now: &now,
            before: Some(&before),
            announcements: &[],
            seen_up_to: None,
            active: &active,
            installed: &installed,
            names: &names,
        });
        let summary: Vec<(&str, Why, bool, bool)> = p
            .iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen, p.installed))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("2", Why::LeftThePack, true, true),
                ("3", Why::NewInPack, true, false)
            ]
        );
        assert_eq!(p[0].title.as_deref(), Some("Work History"));
        assert!(!p[0].adds() && p[1].adds());
    }

    #[test]
    fn on_a_first_look_only_announcements_say_what_is_new_and_the_rest_waits_unticked() {
        let now = pack(&[("1", "Core"), ("3", "Core"), ("4", "Extras")]);
        let announcements = [
            announced("3", Change::Added, MidSave::NotSaid),
            announced("2", Change::Removed, MidSave::Safe),
        ];
        let active = set(&["1", "2"]);
        let p = plan(&Looked {
            now: &now,
            before: None,
            announcements: &announcements,
            seen_up_to: None,
            active: &active,
            installed: &set(&["1", "2"]),
            names: &HashMap::new(),
        });
        let summary: Vec<(&str, Why, bool)> = p
            .iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("2", Why::LeftThePack, true),
                ("3", Why::NewInPack, true),
                ("4", Why::NotInYourList, false)
            ]
        );
        assert_eq!(p[0].mid_save(), MidSave::Safe);
        assert_eq!(p[0].title.as_deref(), Some("Mod 2"));
    }

    #[test]
    fn a_change_unsafe_in_a_running_save_is_left_unticked_and_a_stale_announcement_is_ignored() {
        let before = pack(&[("1", "Core"), ("2", "Core")]);
        let now = pack(&[("2", "Core"), ("5", "Core")]);
        let announcements = [
            announced("1", Change::Removed, MidSave::Unsafe),
            // Announced as removed, but it is back in the pack.
            announced("2", Change::Removed, MidSave::Safe),
            announced("5", Change::Added, MidSave::Unsafe),
        ];
        let active = set(&["1", "2"]);
        let p = plan(&Looked {
            now: &now,
            before: Some(&before),
            announcements: &announcements,
            seen_up_to: None,
            active: &active,
            installed: &set(&["1", "2"]),
            names: &HashMap::new(),
        });
        let summary: Vec<(&str, Why, bool)> = p
            .iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen))
            .collect();
        assert_eq!(
            summary,
            vec![("1", Why::LeftThePack, false), ("5", Why::NewInPack, false)]
        );
    }

    #[test]
    fn announcements_already_put_to_the_player_only_lend_their_notes() {
        // At the last look the player left 5 out and kept 2, both announced then.
        let before = pack(&[("1", "Core"), ("5", "Core")]);
        let now = pack(&[("1", "Core"), ("5", "Core")]);
        let announcements = [
            announced("2", Change::Removed, MidSave::Safe),
            announced("5", Change::Added, MidSave::NotSaid),
            announced("7", Change::Removed, MidSave::NotSaid),
        ];
        let active = set(&["1", "2", "7"]);
        let looked = |seen_up_to| {
            plan(&Looked {
                now: &now,
                before: Some(&before),
                announcements: &announcements,
                seen_up_to,
                active: &active,
                installed: &set(&["1", "2", "5", "7"]),
                names: &HashMap::new(),
            })
        };
        let p = looked(Some("5"));
        let summary: Vec<(&str, Why, bool)> = p
            .iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen))
            .collect();
        // 7 is newer than the last look: it still asks. 2 and 5 do not ask again.
        assert_eq!(
            summary,
            vec![
                ("7", Why::LeftThePack, true),
                ("5", Why::NotInYourList, false)
            ]
        );
        assert!(p[1].announcement.is_some(), "the note stays");
        assert_eq!(looked(None).len(), 3, "unseen, all three ask");
    }

    #[test]
    fn removed_and_inactive_or_added_and_active_ask_nothing() {
        let before = pack(&[("1", "Core")]);
        let now = pack(&[("2", "Core")]);
        let active = set(&["2"]);
        let p = plan(&Looked {
            now: &now,
            before: Some(&before),
            announcements: &[],
            seen_up_to: None,
            active: &active,
            installed: &set(&["2"]),
            names: &HashMap::new(),
        });
        assert!(p.is_empty());
    }
}
