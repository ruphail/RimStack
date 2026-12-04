//! The modpack the player follows: its Workshop collections, the player's own Discord bot that
//! reads the pack's announcements, and the last look at both. The proposals are made here and
//! applied by the views, unsaved, like any other change to the list.

use super::App;
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::library::Library;
use rimstack_core::rimworld::id;
use rimstack_core::sources::pack::announce::{self, Announcement};
use rimstack_core::sources::pack::plan::{self, Looked, Proposal};
use rimstack_core::sources::pack::{self, Pack, Snapshot};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Announcements kept with the last look, newest last.
const KEPT_ANNOUNCEMENTS: usize = 400;

/// On a first look, announcements older than this only lend their notes: the player has
/// most likely dealt with them already.
const FIRST_LOOK_FRESH: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// Workshop ids of the pack's collections; those inside them are read too.
    pub collections: Vec<String>,
    /// The channel in the player's own server that follows the pack's announcements.
    #[serde(default)]
    pub discord_channel: String,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            collections: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            discord_channel: String::new(),
        }
    }
}

/// One look at the pack, made off the window's thread.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub proposals: Vec<Proposal>,
    pub pack: Pack,
    /// Read this time, oldest first.
    pub announcements: Vec<Announcement>,
    /// Why Discord was not read, where it was asked; the collections are read all the same.
    pub discord_problem: Option<Sentence>,
    pub discord_asked: bool,
    pub first: bool,
    /// Seconds since 1970 of the last look kept, where there is one.
    pub kept_at: Option<u64>,
    /// The folded package ids of the installed copies of each proposed mod, by Workshop id,
    /// read with the look so applying it reads nothing from the disk.
    pub keys: HashMap<String, Vec<String>>,
}

/// What applying the chosen proposals does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    /// The load order to take, unsaved; `None` when it does not change.
    pub list: Option<Vec<String>>,
    pub activated: usize,
    pub deactivated: usize,
    /// Workshop ids put on the download list, with their titles.
    pub to_download: Vec<(String, String)>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Kept beside the last look: mods chosen to be added that are still downloading. They stay
/// new until they are in the list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Pending {
    ids: Vec<String>,
}

impl App {
    fn pack_setup_file(&self) -> PathBuf {
        self.data_dir().join("pack-setup.json")
    }

    fn pack_snapshot_file(&self) -> PathBuf {
        self.data_dir().join("pack.json")
    }

    fn pack_pending_file(&self) -> PathBuf {
        self.data_dir().join("pack-pending.json")
    }

    pub fn pack_setup(&self) -> Setup {
        rimstack_core::base::atomic_file::read_json(&self.pack_setup_file())
            .and_then(|json| serde_json::from_value(json).ok())
            .unwrap_or_default()
    }

    pub fn set_pack_setup(&self, setup: &Setup) -> Result<(), Error> {
        rimstack_core::base::atomic_file::write_json(&self.pack_setup_file(), setup)
    }

    pub fn discord_token_kept(&self) -> bool {
        matches!(self.discord_vault().get(), Ok(Some(t)) if !t.trim().is_empty())
    }

    /// An empty token forgets the one kept.
    pub fn set_discord_token(&self, token: &str) -> Result<(), Sentence> {
        match token.trim() {
            "" => self.discord_vault().delete(),
            token => self.discord_vault().set(token),
        }
    }

    fn pending(&self) -> Pending {
        rimstack_core::base::atomic_file::read_json(&self.pack_pending_file())
            .and_then(|json| serde_json::from_value(json).ok())
            .unwrap_or_default()
    }

    /// Blocks on the network: Steam, then Discord where it is set up.
    pub fn look_at_pack(&self) -> Result<Look, Error> {
        let setup = self.pack_setup();
        let roots: Vec<String> = setup
            .collections
            .iter()
            .flat_map(|c| rimstack_core::rimworld::workshop::ids_in(c))
            .collect();
        if roots.is_empty() {
            return Err(Error::refused(rimstack_core::said!(
                "No collection is set for the modpack"
            )));
        }
        let now_pack = pack::fetch(&roots)?;
        let kept = Snapshot::read(&self.pack_snapshot_file());
        if let Some(kept) = &kept {
            let (was, is) = (kept.pack.members.len(), now_pack.members.len());
            if is * 2 < was {
                return Err(Error::network(rimstack_core::said!(
                    "The pack holds less than half of what it held at the last look ({} against {}); nothing is proposed until it looks whole again",
                    is,
                    was
                )));
            }
        }
        let mut announcements: Vec<Announcement> = kept
            .as_ref()
            .map_or_else(Vec::new, |k| k.announcements.clone());
        let channel = setup.discord_channel.trim().to_string();
        let (mut discord_problem, mut discord_asked) = (None, false);
        if !channel.is_empty() {
            discord_asked = true;
            match self.discord_vault().get() {
                Ok(Some(token)) if !token.trim().is_empty() => {
                    let since = kept.as_ref().and_then(|k| k.last_announcement.as_deref());
                    match announce::fetch(&token, &channel, since) {
                        Ok(read) => announcements.extend(read),
                        Err(e) => discord_problem = Some(e.sentence().clone()),
                    }
                }
                Ok(_) => {
                    discord_problem = Some(rimstack_core::say!("No bot token is kept for Discord"))
                }
                Err(why) => discord_problem = Some(why),
            }
        }
        announcements.sort_by(announce::in_order);
        announcements.dedup_by(|a, b| announce::same(a, b));
        let loaded = self.library();
        let (library, _) = loaded.as_ref().as_ref().map_err(Clone::clone)?;
        let facts = Facts::of(self, library);
        // Mods chosen to be added stay new until they are in the list; those added since, or
        // gone from the pack, are let go.
        let mut pending = self.pending();
        let waiting = pending.ids.len();
        pending
            .ids
            .retain(|id| now_pack.holds(id) && !facts.active.contains(id));
        if pending.ids.len() != waiting {
            rimstack_core::base::atomic_file::write_json(&self.pack_pending_file(), &pending)?;
        }
        let mut before = kept.as_ref().map(|k| k.pack.clone());
        if let Some(before) = before.as_mut() {
            for id in &pending.ids {
                before.members.remove(id);
            }
        }
        let week_ago = announce::snowflake_at(now().saturating_sub(FIRST_LOOK_FRESH));
        let seen_up_to = match &kept {
            Some(kept) => kept.last_announcement.as_deref(),
            None => Some(week_ago.as_str()),
        };
        let proposals = plan::plan(&Looked {
            now: &now_pack,
            before: before.as_ref(),
            announcements: &announcements,
            seen_up_to,
            active: &facts.active,
            installed: &facts.installed,
            names: &facts.names,
        });
        // A look that asks nothing is kept by itself, so the next one compares with it; a
        // first look that asks something keeps the pack at least, and its questions stay.
        let asks = proposals.iter().any(|p| p.why != plan::Why::NotInYourList);
        if !asks || kept.is_none() {
            let mut snapshot = kept.clone().unwrap_or_default();
            snapshot.pack = now_pack.clone();
            snapshot.at = now();
            match asks {
                false => snapshot.remember(announcements.clone(), KEPT_ANNOUNCEMENTS),
                true => {
                    // The week's announcements stay open; older ones are notes from now on.
                    let stale = announcements
                        .iter()
                        .filter(|a| announce::older(&a.message_id, &week_ago).is_le())
                        .cloned()
                        .collect();
                    snapshot.remember(stale, KEPT_ANNOUNCEMENTS);
                    snapshot.last_announcement = Some(week_ago.clone());
                }
            }
            snapshot.write(&self.pack_snapshot_file())?;
        }
        let keys = proposals
            .iter()
            .filter_map(|p| {
                let keys = facts.keys.get(&p.workshop_id)?;
                Some((p.workshop_id.clone(), keys.clone()))
            })
            .collect();
        Ok(Look {
            proposals,
            pack: now_pack,
            announcements,
            discord_problem,
            discord_asked,
            first: kept.is_none(),
            kept_at: kept.map(|k| k.at),
            keys,
        })
    }

    /// Works out the list with the chosen proposals, and keeps this look as the last one.
    /// The list itself is taken by the view, unsaved.
    pub fn apply_pack(&self, look: &Look, chosen: &HashSet<String>) -> Result<Applied, Error> {
        let current = self.session().current().to_vec();
        let mut applied = Applied::default();
        let mut gone: HashSet<&str> = HashSet::new();
        let mut added: Vec<&str> = Vec::new();
        let picked = look
            .proposals
            .iter()
            .filter(|p| chosen.contains(&p.workshop_id));
        for p in picked {
            let keys = look.keys.get(&p.workshop_id).filter(|k| !k.is_empty());
            match (p.adds(), keys) {
                (false, Some(keys)) => {
                    gone.extend(keys.iter().map(String::as_str));
                    applied.deactivated += 1;
                }
                (false, None) => {}
                (true, Some(keys)) => {
                    added.push(&keys[0]);
                    applied.activated += 1;
                }
                (true, None) => {
                    let title = p.title.clone().unwrap_or_else(|| p.workshop_id.clone());
                    applied.to_download.push((p.workshop_id.clone(), title));
                }
            }
        }
        // The game writes `_steam` after the id of a Workshop copy that a local one shadows;
        // either way it is the same mod.
        let base = |entry: &str| id::split_steam(entry).0;
        let mut list: Vec<String> = current
            .iter()
            .filter(|entry| !gone.contains(base(entry).as_str()))
            .cloned()
            .collect();
        for key in added {
            if !list.iter().any(|entry| base(entry) == key) {
                list.push(key.to_string());
            }
        }
        if list != current {
            applied.list = Some(list);
        }
        if !applied.to_download.is_empty() {
            self.add_wanted_to_list(&applied.to_download);
        }
        let mut snapshot = Snapshot::read(&self.pack_snapshot_file()).unwrap_or_default();
        snapshot.pack = look.pack.clone();
        snapshot.at = now();
        snapshot.remember(look.announcements.clone(), KEPT_ANNOUNCEMENTS);
        snapshot.write(&self.pack_snapshot_file())?;
        let pending = Pending {
            ids: applied
                .to_download
                .iter()
                .map(|(id, _)| id.clone())
                .collect(),
        };
        rimstack_core::base::atomic_file::write_json(&self.pack_pending_file(), &pending)?;
        Ok(applied)
    }
}

/// What the plan needs to know of the installed mods, by Workshop id.
#[derive(Debug, Default)]
struct Facts {
    active: HashSet<String>,
    installed: HashSet<String>,
    names: HashMap<String, String>,
    /// Folded package ids of every copy, the one in the list first.
    keys: HashMap<String, Vec<String>>,
}

impl Facts {
    /// Every copy counts, wherever it sits: a link in the game's Mods folder to a Workshop
    /// folder is the same mod as the Workshop folder itself.
    fn of(app: &App, library: &Library) -> Self {
        let active_ids = app.active_now(library);
        let mut facts = Facts::default();
        for (mod_id, m) in library.loadable() {
            let Some(workshop) = pack::workshop_id_of(m.source, &m.folder, &m.path) else {
                continue;
            };
            let name = m.display_name().to_string();
            let active = active_ids.contains(&mod_id);
            if active {
                facts.active.insert(workshop.clone());
                facts.names.insert(workshop.clone(), name);
            } else {
                facts.names.entry(workshop.clone()).or_insert(name);
            }
            if let Some(key) = m.key() {
                let keys = facts.keys.entry(workshop.clone()).or_default();
                match active {
                    true => keys.insert(0, key),
                    false => keys.push(key),
                }
            }
            facts.installed.insert(workshop);
        }
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rimstack_core::sources::pack::plan::Why;

    fn about(folder: &std::path::Path, id: &str, name: &str) {
        std::fs::create_dir_all(folder.join("About")).unwrap();
        let xml =
            format!("<ModMetaData><packageId>{id}</packageId><name>{name}</name></ModMetaData>");
        std::fs::write(folder.join("About/About.xml"), xml).unwrap();
    }

    fn proposal(id: &str, why: Why, installed: bool) -> Proposal {
        Proposal {
            workshop_id: id.into(),
            title: Some(format!("Mod {id}")),
            why,
            collection: "The Progression Modpack".into(),
            installed,
            chosen: true,
            announcement: None,
        }
    }

    /// A copy of the game outside Steam whose Mods folder links into Steam's Workshop folder,
    /// as RimStack sees it with no Workshop folder of its own.
    #[cfg(unix)]
    #[test]
    fn linked_and_steamcmd_copies_count_and_applying_edits_the_list_unsaved() {
        let (tmp, app) = crate::workspace::tests::installed();
        let root = tmp.path();
        let steam = root.join("steam/content/294100");
        about(
            &steam.join("3727287885"),
            "Ferny.WorkHistory",
            "Work History",
        );
        std::os::unix::fs::symlink(
            steam.join("3727287885"),
            root.join("game/Mods/Work History"),
        )
        .unwrap();
        about(
            &root.join("game/Mods/3612345678"),
            "Someone.Dividers",
            "Colonist Bar Dividers",
        );
        std::fs::write(
            root.join("config/Config/ModsConfig.xml"),
            "<ModsConfigData><activeMods><li>ludeon.rimworld</li><li>ferny.workhistory</li><li>ann.roads</li></activeMods></ModsConfigData>",
        )
        .unwrap();
        app.rescan();
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let facts = Facts::of(&app, library);
        assert!(facts.active.contains("3727287885"), "{facts:?}");
        assert!(!facts.active.contains("3612345678"));
        assert!(facts.installed.contains("3612345678"));
        assert_eq!(facts.names["3727287885"], "Work History");
        assert_eq!(
            facts.keys["3612345678"],
            vec!["someone.dividers".to_string()]
        );

        let proposals = vec![
            proposal("3727287885", Why::LeftThePack, true),
            proposal("3612345678", Why::NewInPack, true),
            proposal("3600000001", Why::NewInPack, false),
            proposal("3500000002", Why::NotInYourList, true),
        ];
        let look = Look {
            keys: facts
                .keys
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            proposals,
            ..Look::default()
        };
        let chosen: HashSet<String> = ["3727287885", "3612345678", "3600000001"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let applied = app.apply_pack(&look, &chosen).unwrap();
        assert_eq!(
            applied.list,
            Some(vec![
                "ludeon.rimworld".to_string(),
                "ann.roads".to_string(),
                "someone.dividers".to_string()
            ])
        );
        assert_eq!((applied.activated, applied.deactivated), (1, 1));
        assert_eq!(
            applied.to_download,
            vec![("3600000001".to_string(), "Mod 3600000001".to_string())]
        );
        assert_eq!(app.pending().ids, vec!["3600000001".to_string()]);
        assert!(Snapshot::read(&app.pack_snapshot_file()).is_some());
        assert_eq!(
            app.session().current().len(),
            3,
            "nothing is taken before the view does"
        );
    }

    #[test]
    fn the_setup_starts_on_progression_and_survives_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(
            dir.path().to_path_buf(),
            &dir.path().join("settings"),
            &dir.path().join("data"),
            Default::default(),
        );
        assert_eq!(
            app.pack_setup().collections,
            vec!["3521297585", "3521319712", "3637541646"]
        );
        let setup = Setup {
            collections: vec!["123456789".into()],
            discord_channel: "1311111111111111111".into(),
        };
        app.set_pack_setup(&setup).unwrap();
        assert_eq!(app.pack_setup(), setup);
        assert!(!app.discord_token_kept());
        app.set_discord_token("  abc  ").unwrap();
        assert!(app.discord_token_kept());
        app.set_discord_token("").unwrap();
        assert!(!app.discord_token_kept());
    }
}
