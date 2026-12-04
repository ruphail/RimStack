//! A modpack kept as Steam Workshop collections, such as The Progression Modpack: what is in it
//! now, what changed since the last look, and what that asks of the player's list.
//!
//! The collections are the truth. Announcements (see [`announce`]) only add the pack author's
//! words, such as whether a removal is safe in a running save, and stand in for the last look
//! when there is none yet.

pub mod announce;
pub mod plan;

use crate::base::error::Error;
use crate::rimworld::paths::Source;
use crate::rimworld::workshop;
use crate::said;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// The Progression Modpack's three collections on the Workshop, by ferny: the pack itself
/// (1/3, which its announcements call Core), The Progression Content (2/3) and The
/// Progression Cosmetics (3/3).
pub const PROGRESSION: [&str; 3] = ["3521297585", "3521319712", "3637541646"];

/// A collection's title without what only matters on its page: `The Progression Content |
/// (2/3)` and `The Progression Modpack [UPDATED 1.7]` read as the pack's own names.
pub fn tidy_title(title: &str) -> String {
    static NOISE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\s*\[[^\]]*\]|\s*\|?\s*\(\d+\s*/\s*\d+\)").unwrap()
    });
    let tidied = NOISE.replace_all(title, "");
    let tidied = tidied.trim().trim_end_matches(['|', '-', ':']).trim();
    match tidied.is_empty() {
        true => title.trim().to_string(),
        false => tidied.to_string(),
    }
}

/// The Workshop id an installed mod came from, wherever it sits. A Workshop folder is named
/// by it. A copy in the game's Mods folder may be a link to a Workshop folder (as when a copy
/// of the game outside Steam is fed from Steam's), may be named by it (as SteamCMD names
/// them), or may note it in `About/PublishedFileId.txt`. A player's own mod, even one kept in
/// the Workshop folder under a name, has none unless it was published.
pub fn workshop_id_of(source: Source, folder: &str, path: &Path) -> Option<String> {
    let numbered = |s: &str| s.len() >= 4 && s.chars().all(|c| c.is_ascii_digit());
    if numbered(folder) {
        return Some(folder.to_string());
    }
    if source != Source::Local {
        return None;
    }
    let linked = std::fs::read_link(path).ok();
    if let Some(name) = linked.as_deref().and_then(Path::file_name) {
        let name = name.to_string_lossy();
        if numbered(&name) {
            return Some(name.into_owned());
        }
    }
    let noted = std::fs::read_to_string(path.join("About").join("PublishedFileId.txt")).ok()?;
    let noted = noted.trim().trim_start_matches('\u{feff}');
    numbered(noted).then(|| noted.to_string())
}

/// How deep collections inside collections are followed.
const DEEPEST: usize = 4;

/// Steam's `filetype` of a collection inside a collection.
const COLLECTION: u64 = 2;

/// What the pack holds: each mod's Workshop id and the collection it was found in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    /// Workshop id to the title of the collection holding it (the first one found, top down).
    pub members: BTreeMap<String, String>,
    /// Every collection read, by id, with its title.
    pub collections: BTreeMap<String, String>,
}

impl Pack {
    pub fn holds(&self, id: &str) -> bool {
        self.members.contains_key(id)
    }
}

/// One collection's children: ids, each with whether it is itself a collection.
pub type Children = Vec<(String, bool)>;

/// Asks Steam for a level of collections.
pub type AskChildren<'a> = dyn FnMut(&[String]) -> Result<Vec<(String, Children)>, Error> + 'a;

/// Asks Steam for the collections' titles.
pub type AskTitles<'a> = dyn FnMut(&[String]) -> Result<BTreeMap<String, String>, Error> + 'a;

/// `GetCollectionDetails`, keeping whether each child is a collection.
pub fn parse_tree(json: &str) -> Result<Vec<(String, Children)>, Error> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| Error::format(said!("Steam's answer is not JSON: {}", e)))?;
    let all = root["response"]["collectiondetails"]
        .as_array()
        .ok_or_else(|| Error::format(said!("Steam's answer has no collections")))?;
    let text = |v: &Value| match &v["publishedfileid"] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let child = |c: &Value| {
        let kind = c["filetype"].as_u64().unwrap_or(0);
        Some((text(c)?, kind == COLLECTION))
    };
    // A collection Steam would not give (private, removed, or a hiccup) is left out, so it is
    // never read as an empty one.
    let given = |c: &&Value| c["result"].as_u64().is_none_or(|r| r == 1);
    Ok(all
        .iter()
        .filter(given)
        .filter_map(|c| {
            let children = c["children"].as_array();
            Some((
                text(c)?,
                children.map_or(Vec::new(), |l| l.iter().filter_map(child).collect()),
            ))
        })
        .collect())
}

/// Walks the collections from `roots` down, asking `children_of` for each level; titles come
/// from `title_of`. Network-free, so it is tested; [`fetch`] gives it Steam.
pub fn walk(
    roots: &[String],
    children_of: &mut AskChildren,
    title_of: &mut AskTitles,
) -> Result<Pack, Error> {
    let mut pack = Pack::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut level: Vec<String> = roots
        .iter()
        .filter(|r| seen.insert((*r).clone()))
        .cloned()
        .collect();
    let mut order: Vec<(String, Vec<String>)> = Vec::new();
    for _ in 0..DEEPEST {
        if level.is_empty() {
            break;
        }
        let answered = children_of(&level)?;
        let mut next = Vec::new();
        for id in &level {
            let Some((_, children)) = answered.iter().find(|(c, _)| c == id) else {
                // Half a pack would read as every missing mod removed from it.
                return Err(Error::network(said!(
                    "Steam did not give the collection {}; nothing is proposed until it does",
                    id.clone()
                )));
            };
            let mut items = Vec::new();
            for (child, is_collection) in children {
                if *is_collection {
                    if seen.insert(child.clone()) {
                        next.push(child.clone());
                    }
                } else {
                    items.push(child.clone());
                }
            }
            order.push((id.clone(), items));
        }
        level = next;
    }
    if order.iter().all(|(_, items)| items.is_empty()) {
        return Err(Error::network(said!(
            "Steam did not answer for the pack's collections"
        )));
    }
    let ids: Vec<String> = order.iter().map(|(id, _)| id.clone()).collect();
    let titles = title_of(&ids)?;
    for (id, items) in order {
        let title = titles
            .get(&id)
            .map_or_else(|| id.clone(), |t| tidy_title(t));
        for item in items {
            pack.members.entry(item).or_insert_with(|| title.clone());
        }
        pack.collections.insert(id, title);
    }
    Ok(pack)
}

/// Blocks on the network; needs no Steam key.
pub fn fetch(roots: &[String]) -> Result<Pack, Error> {
    let agent = crate::base::web::steam_agent();
    let mut children_of = |ids: &[String]| -> Result<Vec<(String, Children)>, Error> {
        let mut all = Vec::new();
        for batch in ids.chunks(100) {
            let mut form = vec![("collectioncount".to_string(), batch.len().to_string())];
            for (i, id) in batch.iter().enumerate() {
                form.push((format!("publishedfileids[{i}]"), id.clone()));
            }
            let pairs = form.iter().map(|(k, v)| (k.as_str(), v.as_str()));
            let mut response = agent
                .post(workshop::COLLECTIONS_URL)
                .send_form(pairs)
                .map_err(crate::base::web::steam_failed)?;
            let text = crate::base::web::read_text(&mut response, 32 * 1024 * 1024)
                .map_err(crate::base::web::steam_failed)?;
            all.extend(parse_tree(&text)?);
        }
        Ok(all)
    };
    let mut title_of = |ids: &[String]| -> Result<BTreeMap<String, String>, Error> {
        Ok(workshop::fetch_details(ids)?
            .into_iter()
            .map(|d| (d.id, d.title))
            .collect())
    };
    walk(roots, &mut children_of, &mut title_of)
}

/// The last look at the pack, kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub pack: Pack,
    /// Seconds since 1970.
    pub at: u64,
    /// The newest announcement read, so the next read starts after it.
    #[serde(default)]
    pub last_announcement: Option<String>,
    /// Announcements kept so their notes stay beside the changes they explain.
    #[serde(default)]
    pub announcements: Vec<announce::Announcement>,
}

impl Snapshot {
    pub fn read(file: &Path) -> Option<Snapshot> {
        let json = crate::base::atomic_file::read_json(file)?;
        serde_json::from_value(json).ok()
    }

    pub fn write(&self, file: &Path) -> Result<(), Error> {
        crate::base::atomic_file::write_json(file, self)
    }

    /// Keeps the newest `most` announcements, newest last.
    pub fn remember(&mut self, read: Vec<announce::Announcement>, most: usize) {
        for a in read {
            if !self.announcements.iter().any(|b| announce::same(&a, b)) {
                self.announcements.push(a);
            }
        }
        self.announcements.sort_by(announce::in_order);
        let extra = self.announcements.len().saturating_sub(most);
        self.announcements.drain(..extra);
        if let Some(newest) = self.announcements.last() {
            let later = self
                .last_announcement
                .as_ref()
                .is_none_or(|l| announce::older(l, &newest.message_id).is_lt());
            if later {
                self.last_announcement = Some(newest.message_id.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = r#"{"response":{"result":1,"resultcount":1,"collectiondetails":[
        {"publishedfileid":"100","result":1,"children":[
            {"publishedfileid":"200","sortorder":0,"filetype":2},
            {"publishedfileid":"1","sortorder":1,"filetype":0}]}]}}"#;

    #[test]
    fn a_tree_keeps_which_children_are_collections() {
        let tree = parse_tree(TREE).unwrap();
        assert_eq!(
            tree,
            vec![(
                "100".to_string(),
                vec![("200".to_string(), true), ("1".to_string(), false)]
            )]
        );
        assert!(parse_tree("{}").is_err());
    }

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn collections_inside_collections_are_followed_once_and_items_keep_the_first_collection() {
        // 100 holds Core (200) and Extras (300) and mod 1; Core holds 1 and 2; Extras holds
        // 3 and Core again.
        let mut asked = Vec::new();
        let mut children_of = |ids: &[String]| {
            asked.push(ids.to_vec());
            Ok(ids
                .iter()
                .map(|id| {
                    let kids = match id.as_str() {
                        "100" => vec![("200", true), ("300", true), ("1", false)],
                        "200" => vec![("1", false), ("2", false)],
                        "300" => vec![("3", false), ("200", true)],
                        _ => vec![],
                    };
                    let kids = kids.into_iter().map(|(k, c)| (k.to_string(), c)).collect();
                    (id.clone(), kids)
                })
                .collect())
        };
        let mut title_of = |ids: &[String]| {
            Ok(ids
                .iter()
                .map(|id| {
                    let t = match id.as_str() {
                        "100" => "The Progression Modpack",
                        "200" => "Core",
                        _ => "Extras",
                    };
                    (id.clone(), t.to_string())
                })
                .collect())
        };
        let pack = walk(&s(&["100"]), &mut children_of, &mut title_of).unwrap();
        assert_eq!(asked, vec![s(&["100"]), s(&["200", "300"])]);
        assert_eq!(pack.members["1"], "The Progression Modpack");
        assert_eq!(pack.members["2"], "Core");
        assert_eq!(pack.members["3"], "Extras");
        assert_eq!(pack.collections.len(), 3);
        assert!(!pack.holds("200"), "a collection is not a member");
    }

    #[test]
    fn a_mod_is_known_by_its_workshop_id_however_it_was_installed() {
        let dir = tempfile::tempdir().unwrap();
        let workshop = dir.path().join("workshop/content/294100");
        let mods = dir.path().join("game/Mods");
        for folder in ["3727287885", "ProgressionLoadGuard"] {
            std::fs::create_dir_all(workshop.join(folder).join("About")).unwrap();
        }
        std::fs::create_dir_all(&mods).unwrap();
        let noted = mods.join("Work History copy");
        std::fs::create_dir_all(noted.join("About")).unwrap();
        std::fs::write(
            noted.join("About/PublishedFileId.txt"),
            "\u{feff}3727287885\r\n",
        )
        .unwrap();
        let own = mods.join("My Fixes");
        std::fs::create_dir_all(own.join("About")).unwrap();

        let id = |source, folder: &str, path: &Path| workshop_id_of(source, folder, path);
        let w = Source::Workshop;
        assert_eq!(
            id(w, "3727287885", &workshop.join("3727287885")).as_deref(),
            Some("3727287885")
        );
        assert_eq!(
            id(
                w,
                "ProgressionLoadGuard",
                &workshop.join("ProgressionLoadGuard")
            ),
            None
        );
        assert_eq!(
            id(Source::Local, "3612345678", &mods.join("3612345678")).as_deref(),
            Some("3612345678")
        );
        assert_eq!(
            id(Source::Local, "Work History copy", &noted).as_deref(),
            Some("3727287885")
        );
        assert_eq!(id(Source::Local, "My Fixes", &own), None);
        assert_eq!(
            id(Source::Official, "Core", &dir.path().join("game/Data/Core")),
            None
        );
        #[cfg(unix)]
        {
            let link = mods.join("Work History");
            std::os::unix::fs::symlink(workshop.join("3727287885"), &link).unwrap();
            assert_eq!(
                id(Source::Local, "Work History", &link).as_deref(),
                Some("3727287885")
            );
            let fix = mods.join("ProgressionLoadGuard");
            std::os::unix::fs::symlink(workshop.join("ProgressionLoadGuard"), &fix).unwrap();
            assert_eq!(id(Source::Local, "ProgressionLoadGuard", &fix), None);
        }
    }

    #[test]
    fn titles_lose_their_page_markers() {
        assert_eq!(
            tidy_title("The Progression Content | (2/3)"),
            "The Progression Content"
        );
        assert_eq!(
            tidy_title("The Progression Cosmetics | (3/3)"),
            "The Progression Cosmetics"
        );
        assert_eq!(
            tidy_title("The Progression Modpack [UPDATED 1.7]"),
            "The Progression Modpack"
        );
        assert_eq!(tidy_title("Core"), "Core");
        assert_eq!(tidy_title("[1.7]"), "[1.7]");
    }

    #[test]
    fn no_answer_or_part_of_one_is_a_failure_not_a_smaller_pack() {
        let mut titles = |_: &[String]| Ok(BTreeMap::new());
        let mut none = |_: &[String]| Ok(Vec::new());
        assert!(walk(&s(&["100"]), &mut none, &mut titles).is_err());
        let mut empty = |ids: &[String]| Ok(ids.iter().map(|i| (i.clone(), Vec::new())).collect());
        assert!(walk(&s(&["100"]), &mut empty, &mut titles).is_err());
        // Core (200) is withheld by Steam: its mods must not look removed.
        let refused = r#"{"response":{"collectiondetails":[
            {"publishedfileid":"100","result":1,"children":[{"publishedfileid":"200","filetype":2},{"publishedfileid":"1","filetype":0}]},
            {"publishedfileid":"200","result":9}]}}"#;
        let mut partly = |_: &[String]| parse_tree(refused);
        assert!(walk(&s(&["100"]), &mut partly, &mut titles).is_err());
    }

    #[test]
    fn a_snapshot_survives_the_disk_and_remembers_the_newest_announcement() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pack.json");
        let mut snapshot = Snapshot::default();
        snapshot.pack.members.insert("1".into(), "Core".into());
        let a = |id: &str| announce::Announcement {
            message_id: id.into(),
            ..announce::Announcement::default()
        };
        snapshot.remember(vec![a("30"), a("9"), a("100")], 2);
        assert_eq!(snapshot.announcements.len(), 2);
        assert_eq!(snapshot.announcements[0].message_id, "30");
        assert_eq!(snapshot.last_announcement.as_deref(), Some("100"));
        snapshot.write(&file).unwrap();
        assert_eq!(Snapshot::read(&file), Some(snapshot));
        assert_eq!(Snapshot::read(&dir.path().join("none.json")), None);
    }
}
