//! The modpack the player follows: its Workshop collections, the player's own Discord bot that
//! reads the pack's announcements, and what of both still waits on the player. The proposals
//! are made here and applied by the views, unsaved, like any other change to the list.

use super::App;
use super::fetch::{Asker, Done, SteamAsk};
use rimstack_core::base::error::Error;
use rimstack_core::base::links;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::kept::settings::Switch;
use rimstack_core::mods::library::Library;
use rimstack_core::rimworld::{about, id};
use rimstack_core::sources::pack::announce::{self, Announcement};
use rimstack_core::sources::pack::plan::{self, Looked, Proposal, Why};
use rimstack_core::sources::pack::{self, Pack, Snapshot};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Announcements kept with the last look, newest last.
const KEPT_ANNOUNCEMENTS: usize = 400;

/// The first time the announcements are read, those older than this only lend their notes:
/// the player has most likely dealt with them already.
const FIRST_READ_FRESH: u64 = 7 * 24 * 60 * 60;

/// The setting that keeps the Workshop ids of the changes unticked.
const UNTICKED: &str = "packUnticked";

/// Titles asked of Steam in one look, for pack mods that are not installed.
const MOST_TITLES: usize = 300;

/// How long a folder Steam has put in its Workshop folder, and that its record does not list
/// yet, is left alone in case Steam is still writing it.
const SETTLING: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// Workshop ids of the pack's collections; those inside them are read too.
    pub collections: Vec<String>,
    /// The channel in the player's own server that follows the pack's announcements.
    #[serde(default)]
    pub discord_channel: String,
}

// Local Workshop IDs managed by the player, even if the collection drops and
// later re-adds them. Keep them in the snapshot so membership stays accurate.
fn respect_local_choices(snapshot: &mut Snapshot, choices: &str) {
    for id in choices
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
    {
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            snapshot.fresh.remove(id);
            snapshot.awaited.remove(id);
            snapshot.leaving.remove(id);
            snapshot.unsubscribe.remove(id);
        }
    }
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            collections: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            discord_channel: String::new(),
        }
    }
}

/// Where a look takes the pack from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// Steam, and Discord where it is set up.
    Steam,
    /// The pack as last read: only the mods on the disk and the list are looked at again.
    Kept,
}

/// One look at the pack, made off the window's thread.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub proposals: Vec<Proposal>,
    /// How many mods the pack holds.
    pub members: usize,
    /// Why Discord was not read, where it was asked; the collections are read all the same.
    pub discord_problem: Option<Sentence>,
    /// Nothing was kept before this look: the pack as it is now is where the player starts.
    pub first: bool,
    /// The folders of the installed copies of each proposed mod, by Workshop id, each with
    /// whether it is in the list; read with the look so applying it reads nothing from the
    /// disk.
    pub folders: HashMap<String, Vec<(PathBuf, bool)>>,
    /// Folders of mods chosen at an earlier look that are installed now: they join the list.
    pub arrived: Vec<PathBuf>,
    /// The mods whose change still waits on the player, shown at this look or not.
    pub waiting: HashSet<String>,
    /// Mods that left the pack and that the saved list let go of: following the pack, Steam is
    /// asked to drop those it still holds. Empty where it is not followed.
    pub unsubscribe: Vec<String>,
    /// The game was running at the look: following the pack changes nothing until it is
    /// closed.
    pub game_running: bool,
    /// The saved list is not the player's whole one, as once the game emptied it or while a
    /// broken mod is searched for: following the pack changes nothing until it is back.
    pub short: bool,
}

/// What applying the chosen proposals asks of the views.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    /// Folders of the mods that leave the load order, and of those that join it.
    pub off: Vec<PathBuf>,
    pub on: Vec<PathBuf>,
    /// Workshop ids put on the download list, with their titles.
    pub to_download: Vec<(String, String)>,
    /// Changes left unticked: they are not asked again.
    pub declined: usize,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The bytes of base64 written without its padding, in either alphabet.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let six = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
        }
    }
    Some(bytes)
}

/// Whether `text` is written as Discord writes a bot's token: three parts in base64, the
/// first of them the bot's id. A script hands over what was copied last; only such a text is
/// ever sent to Discord as a token.
pub fn bot_token_shaped(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    let id = parts.first().and_then(|id| base64(id));
    let numbered =
        id.is_some_and(|id| (15..=22).contains(&id.len()) && id.iter().all(u8::is_ascii_digit));
    let signed = |part: &&str| {
        let written = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
        part.len() >= 5 && part.bytes().all(written)
    };
    numbered && parts.len() == 3 && parts[1..].iter().all(signed)
}

/// Asks Discord for a channel with a token: `ask(token, channel)`.
type AskDiscord<'a> = dyn Fn(&str, &str) -> Result<Vec<Announcement>, Error> + 'a;

/// Asks Steam to drop the subscriptions to the Workshop ids given.
type AskSteam<'a> = dyn Fn(&[String]) -> Result<Sentence, Error> + 'a;

/// Which of the announcements just `read` ask for their change themselves. What the pack changed
/// since RimStack first looked at it the collections have told, most often before the post is
/// read: asked for by the post as well, a change the player declined meanwhile would come back.
/// So only those from before that look ask, the first time the announcements are read.
fn asking(read: &[Announcement], kept: &Snapshot, now: u64) -> Vec<Announcement> {
    if kept.last_announcement.is_some() {
        return Vec::new();
    }
    let week_ago = announce::snowflake_at(now.saturating_sub(FIRST_READ_FRESH));
    let looked = announce::snowflake_at(kept.since);
    let asks = |a: &&Announcement| {
        let before = kept.is_first() || announce::older(&a.message_id, &looked).is_lt();
        before && announce::older(&a.message_id, &week_ago).is_gt()
    };
    read.iter().filter(asks).cloned().collect()
}

/// Where Steam keeps the game's Workshop mods, where Steam is there to be asked: the folder the
/// game reads, or the one its Mods folder links into.
fn steam_content(paths: &rimstack_core::rimworld::paths::Paths) -> Option<PathBuf> {
    let content = paths
        .workshop
        .clone()
        .or_else(|| paths.steam_workshop.clone());
    content.filter(|_| paths.steam)
}

impl App {
    fn pack_setup_file(&self) -> PathBuf {
        self.data_dir().join("pack-setup.json")
    }

    fn pack_snapshot_file(&self) -> PathBuf {
        self.data_dir().join("pack.json")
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

    /// What Set up does for Discord, for a script: `rimstack --pack-discord=<channel>`.
    /// Discord is asked for the channel with the token given, or with the one kept where
    /// none is given. Only when it answers are the channel and a given token kept: a token
    /// Discord refuses, or a channel the bot cannot read, changes nothing. How many
    /// announcements the channel holds.
    pub fn connect_discord(&self, channel: &str, token: Option<&str>) -> Result<usize, Sentence> {
        let ask = |token: &str, channel: &str| announce::fetch(token, channel, None);
        self.connect_discord_asking(channel, token, &ask)
    }

    fn connect_discord_asking(
        &self,
        channel: &str,
        given: Option<&str>,
        ask: &AskDiscord,
    ) -> Result<usize, Sentence> {
        let channel = channel.trim();
        // A script's pipe can start what it writes with a byte order mark.
        let given = given.map(|given| given.trim_start_matches('\u{feff}').trim());
        let token = match given {
            Some(token) if bot_token_shaped(token) => token.to_string(),
            Some(_) => return Err(Sentence::from("That is not a Discord bot token")),
            None => match self.discord_vault().get()? {
                Some(kept) if !kept.trim().is_empty() => kept,
                _ => return Err(rimstack_core::say!("No bot token is kept for Discord")),
            },
        };
        let read = ask(&token, channel).map_err(|e| e.sentence().clone())?;
        let setup = Setup {
            discord_channel: channel.to_string(),
            ..self.pack_setup()
        };
        self.set_pack_setup(&setup)
            .map_err(|e| e.sentence().clone())?;
        if given.is_some() {
            self.set_discord_token(&token)?;
        }
        Ok(read.len())
    }

    /// The pack as Steam gives it; a pack that shrank by half is a failed reading, not a
    /// change.
    fn fetch_pack(&self, roots: &[String], kept: &Snapshot) -> Result<Pack, Error> {
        let fetched = pack::fetch(roots)?;
        let (was, is) = (kept.pack.members.len(), fetched.members.len());
        if is * 2 < was {
            return Err(Error::network(rimstack_core::said!(
                "The pack holds less than half of what it held at the last look ({} against {}); nothing is proposed until it looks whole again",
                is,
                was
            )));
        }
        Ok(fetched)
    }

    /// The announcements not read before, oldest first, and why Discord could not be read
    /// where it is set up.
    fn read_announcements(
        &self,
        setup: &Setup,
        kept: &Snapshot,
    ) -> (Vec<Announcement>, Option<Sentence>) {
        let channel = setup.discord_channel.trim();
        if channel.is_empty() {
            return (Vec::new(), None);
        }
        let token = match self.discord_vault().get() {
            Ok(Some(token)) if !token.trim().is_empty() => token,
            Ok(_) => {
                let none = rimstack_core::say!("No bot token is kept for Discord");
                return (Vec::new(), Some(none));
            }
            Err(why) => return (Vec::new(), Some(why)),
        };
        match announce::fetch(&token, channel, kept.last_announcement.as_deref()) {
            Ok(mut read) => {
                read.retain(|a| !kept.announcements.iter().any(|b| announce::same(a, b)));
                (read, None)
            }
            Err(e) => (Vec::new(), Some(e.sentence().clone())),
        }
    }

    /// Blocks on the network when it looks at Steam, and on the reading of the mod folders.
    /// What it finds is kept at once: a change keeps waiting until the saved list holds it
    /// or the player declines it, so nothing depends on this look being applied.
    pub fn look_at_pack(&self, from: From) -> Result<Look, Error> {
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
        let file = self.pack_snapshot_file();
        let mut kept = Snapshot::read(&file).unwrap_or_default();
        if !kept.roots.is_empty() && kept.roots != roots {
            kept = Snapshot::default();
        }
        let first = kept.is_first();
        let fetched = match from {
            From::Steam => Some(self.fetch_pack(&roots, &kept)?),
            From::Kept if first => {
                return Err(Error::refused(rimstack_core::said!("Never checked")));
            }
            From::Kept => None,
        };
        let (read, discord_problem) = match from {
            From::Steam => self.read_announcements(&setup, &kept),
            From::Kept => (Vec::new(), None),
        };
        let loaded = self.library();
        let (library, _) = loaded.as_ref().as_ref().map_err(Clone::clone)?;
        let mut facts = Facts::of(self, library);
        let short = self.list_is_short(&kept, &facts);
        let asking = asking(&read, &kept, now());
        let now_in = fetched.as_ref().unwrap_or(&kept.pack);
        let unticked = self.pack_unticked();
        facts.follow_uploads(&kept, now_in, &unticked);
        let told = asking.iter().filter_map(|a| a.workshop_id.as_ref());
        let left = kept.pack.members.keys().chain(kept.leaving.keys());
        let left = left.chain(told).filter(|id| !now_in.holds(id));
        // Where nobody can tell whether the player still uses a mod, its removal goes on waiting.
        let content = steam_content(&self.paths());
        let uses = |id: &String| facts.uses(id, content.as_deref());
        let waits = left.filter(|id| short || uses(id) != Some(false));
        let taken_back = kept.unsubscribe.iter().filter(|id| uses(id) == Some(true));
        let used: Vec<String> = waits.chain(taken_back).cloned().collect();
        facts.saved.extend(used);
        match fetched {
            Some(fetched) => {
                kept.follow(&fetched, &asking, &facts.saved, now().max(1));
                kept.roots = roots;
                kept.remember(read, KEPT_ANNOUNCEMENTS);
                self.read_titles(&mut kept, &facts);
            }
            None => kept.settle(&facts.saved),
        }
        let choices = self.data_dir().join("pack-manual.txt");
        match std::fs::read_to_string(&choices) {
            Ok(text) => respect_local_choices(&mut kept, &text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(Error::refused(rimstack_core::said!(
                    "Could not read pack-manual.txt"
                )));
            }
        }
        // The list has a new mod's package id through another that stays in it, as the player's
        // own copy of it: the game loads one of them, so there is nothing to follow.
        kept.fresh.retain(|id| !facts.stood_in.contains_key(id));
        // A mod chosen at an earlier look that is installed now joins the list, unless it was
        // unticked since.
        let came: Vec<String> = kept
            .awaited
            .iter()
            .filter(|id| facts.installed.contains(*id) && !unticked.contains(id))
            .cloned()
            .collect();
        let mut arrived = Vec::new();
        for id in &came {
            kept.awaited.remove(id);
            let mut copies = facts.folders.get(id).into_iter().flatten();
            let out = copies.find(|c| !c.1);
            let there = facts.active.contains(id) || facts.stood_in.contains_key(id);
            if let (Some((folder, _)), false) = (out, there) {
                arrived.push(folder.clone());
            }
        }
        kept.write(&file)?;
        // Nothing is left to download of them, though Steam may still bring the others.
        self.forget_listed(&came);
        let mut proposals = plan::plan(&Looked {
            now: &kept.pack,
            fresh: &kept.fresh,
            leaving: &kept.leaving,
            awaited: &kept.awaited,
            gone: &kept.gone,
            announcements: &kept.announcements,
            titles: &kept.titles,
            active: &facts.active,
            installed: &facts.installed,
            names: &facts.names,
        });
        proposals.retain(|p| !came.contains(&p.workshop_id));
        let folders = proposals
            .iter()
            .filter_map(|p| {
                let copies = facts.folders.get(&p.workshop_id)?;
                Some((p.workshop_id.clone(), copies.clone()))
            })
            .collect();
        let count = |why: Why| proposals.iter().filter(|p| p.why == why).count();
        rimstack_core::note!(
            "modpack look from={:?} members={} installed={} in_list={} left={} new={} left_out={} gone={} outside={} awaited={} arrived={} announcements={}",
            from,
            kept.pack.members.len(),
            kept.pack
                .members
                .keys()
                .filter(|id| facts.installed.contains(*id))
                .count(),
            kept.pack
                .members
                .keys()
                .filter(|id| facts.active.contains(*id))
                .count(),
            count(Why::LeftThePack),
            count(Why::NewInPack),
            count(Why::NotInYourList),
            proposals.iter().filter(|p| p.gone).count(),
            count(Why::NotInPack),
            kept.awaited.len(),
            arrived.len(),
            kept.announcements.len()
        );
        let follows = self.settings().switch(Switch::PackApplies);
        let (held, let_go) = match follows {
            true => self.to_drop(&kept),
            false => Default::default(),
        };
        Ok(Look {
            proposals,
            members: kept.pack.members.len(),
            discord_problem,
            first,
            folders,
            arrived,
            waiting: kept
                .fresh
                .into_iter()
                .chain(kept.leaving.into_keys())
                .collect(),
            unsubscribe: held.into_iter().chain(let_go).collect(),
            game_running: follows && self.game_running(),
            short,
        })
    }

    /// The list in `facts` is not the player's whole one: a broken mod is searched for, each round
    /// with a part of the list, or it holds less than half of the pack's installed mods, those new
    /// in the pack aside, as once the game emptied it on a new version. What such a list lacks,
    /// the player did not let go of.
    fn list_is_short(&self, kept: &Snapshot, facts: &Facts) -> bool {
        let new = |id: &String| kept.fresh.contains(id) || kept.awaited.contains(id);
        let members = kept.pack.members.keys();
        let there = members.filter(|id| facts.installed.contains(*id) && !new(id));
        let held = there.clone().filter(|id| facts.saved.contains(*id)).count();
        held * 2 < there.count() || self.hunt().active
    }

    /// What of the mods that wait to be dropped can be now: those to ask Steam for, and those it
    /// holds no folder of. The list is read from the disk again: the game's own menu may have put a
    /// mod back since RimStack read it. A mod nobody can tell of goes on waiting, and all do while
    /// the list is short.
    fn to_drop(&self, kept: &Snapshot) -> (Vec<String>, Vec<String>) {
        let content = steam_content(&self.paths()).filter(|_| !kept.unsubscribe.is_empty());
        let loaded = self.library();
        let (Some(content), Ok((library, _)), Some(on_disk)) =
            (content, loaded.as_ref(), self.mods_config_list())
        else {
            return Default::default();
        };
        let mut facts = Facts::with_saved(self, library, &on_disk);
        if self.list_is_short(kept, &facts) {
            return Default::default();
        }
        facts.follow_uploads(kept, &kept.pack, &self.pack_unticked());
        let queued = kept.unsubscribe.iter().cloned();
        let (mut held, let_go): (Vec<String>, Vec<String>) =
            queued.partition(|id| content.join(id).is_dir());
        held.retain(|id| facts.uses(id, Some(&content)) == Some(false));
        (held, let_go)
    }

    /// The changes the player unticked and did not apply: each stays unticked at the next start.
    pub fn pack_unticked(&self) -> Vec<String> {
        let settings = self.settings();
        settings.listed(UNTICKED).map(String::from).collect()
    }

    pub fn keep_pack_unticked(&self, mut ids: Vec<String>) {
        ids.sort();
        if ids == self.pack_unticked() {
            return;
        }
        if let Err(problem) = self.set_setting(UNTICKED, &ids.join(",")) {
            rimstack_core::problem!("modpack ticks not kept: {problem}");
        }
    }

    /// Steam is asked about the pack's mods that are not installed: its titles show each by
    /// name, and a mod it tells nothing of cannot be downloaded. A failure leaves what was
    /// known as it was.
    fn read_titles(&self, kept: &mut Snapshot, facts: &Facts) {
        let asked: Vec<String> = kept
            .pack
            .members
            .keys()
            .filter(|id| !facts.installed.contains(*id))
            .take(MOST_TITLES)
            .cloned()
            .collect();
        if asked.is_empty() {
            return;
        }
        match rimstack_core::rimworld::workshop::fetch_details(&asked) {
            Ok(details) => {
                let titles = details.into_iter().map(|d| (d.id, d.title)).collect();
                kept.told(&asked, titles);
            }
            Err(problem) => rimstack_core::problem!("modpack titles not read: {problem}"),
        }
    }

    /// Settles every proposal of `look`: the chosen ones are handed back for the views to
    /// make in the load order, unsaved; a mod that is not installed goes on the download list
    /// where there is no Steam to bring it. The others are declined and not asked again. Only
    /// what was declined or is awaited is kept here: a chosen change keeps waiting until the
    /// saved list holds it.
    pub fn apply_pack(&self, look: &Look, chosen: &HashSet<String>) -> Result<Applied, Error> {
        let file = self.pack_snapshot_file();
        let mut kept = Snapshot::read(&file).unwrap_or_default();
        let mut applied = Applied::default();
        let mut dropped = Vec::new();
        for p in &look.proposals {
            let id = &p.workshop_id;
            let copies = look.folders.get(id).map_or(&[][..], Vec::as_slice);
            match (chosen.contains(id), p.adds()) {
                (true, false) => {
                    let in_list = copies.iter().filter(|c| c.1);
                    applied.off.extend(in_list.map(|c| c.0.clone()));
                }
                (true, true) => {
                    if kept.pack.holds(id) {
                        kept.fresh.insert(id.clone());
                    }
                    match copies.iter().find(|c| !c.1) {
                        Some((folder, _)) => applied.on.push(folder.clone()),
                        None => {
                            let title = p.title.clone().unwrap_or_else(|| id.clone());
                            kept.awaited.insert(id.clone());
                            applied.to_download.push((id.clone(), title));
                        }
                    }
                }
                (false, _) => {
                    if kept.awaited.remove(id) {
                        dropped.push(id.clone());
                    }
                    let asked = match p.why {
                        Why::NewInPack => kept.fresh.remove(id),
                        Why::LeftThePack => kept.leaving.remove(id).is_some(),
                        Why::NotInYourList | Why::NotInPack => false,
                    };
                    applied.declined += usize::from(asked);
                }
            }
        }
        kept.write(&file)?;
        // Where Steam brings them, the list would only offer SteamCMD for them.
        if !applied.to_download.is_empty() && !self.paths().steam {
            self.add_pack_to_list(&applied.to_download);
        }
        for id in &dropped {
            self.remove_from_list(id);
        }
        rimstack_core::note!(
            "modpack applied on={} off={} to_download={} declined={}",
            applied.on.len(),
            applied.off.len(),
            applied.to_download.len(),
            applied.declined
        );
        Ok(applied)
    }
}

impl App {
    /// Steam is asked to drop the mods that left the pack and that the saved list let go of,
    /// and their links in the game's Mods folder are taken away: Steam keeps a subscription,
    /// and downloads its updates, until it is dropped. A mod Steam did not drop waits to be
    /// asked again; one Steam no longer holds is let go of, with its link.
    pub fn unsubscribe_left(self: &Arc<Self>) -> Done {
        let ask = |ids: &[String]| {
            let asked = self.ask_steam(SteamAsk::Unsubscribe, ids, Asker::RimStack);
            asked.note
        };
        self.unsubscribe_left_asking(&ask)
    }

    fn unsubscribe_left_asking(&self, ask: &AskSteam) -> Done {
        let file = self.pack_snapshot_file();
        let paths = self.paths();
        let Some(content) = steam_content(&paths) else {
            return Done::told(Ok(Sentence::default()));
        };
        let (held, let_go) = self.to_drop(&Snapshot::read(&file).unwrap_or_default());
        let answer = match held.is_empty() {
            true => Ok(Sentence::default()),
            false => ask(&held),
        };
        let refused = refused_of(&held, &answer);
        let done: Vec<&String> = held
            .iter()
            .chain(&let_go)
            .filter(|id| !refused.contains(id))
            .collect();
        // The links the mods were read through, and any named by the Workshop id, as RimStack
        // and other tools name them.
        let mut found: Vec<(PathBuf, String)> = Vec::new();
        if let Ok((library, _)) = self.library().as_ref() {
            for (mod_id, id) in self.linked_into_steam(library).iter() {
                if let (true, Some(m)) = (done.contains(&id), library.get(*mod_id)) {
                    found.push((m.path.clone(), id.clone()));
                }
            }
        }
        if let Some(mods) = paths.local_mods() {
            found.extend(done.iter().map(|id| (mods.join(id), (*id).clone())));
        }
        found.sort();
        found.dedup();
        let mut unlinked = 0;
        for (link, id) in &found {
            match links::unmake(link, &content.join(id)) {
                Ok(true) => unlinked += 1,
                Ok(false) => {}
                Err(problem) => rimstack_core::problem!(
                    "modpack link {} not taken away: {problem}",
                    link.display()
                ),
            }
        }
        // Read again: a look may have kept something since.
        let mut kept = Snapshot::read(&file).unwrap_or_default();
        for id in &done {
            kept.unsubscribe.remove(*id);
        }
        if let Err(problem) = kept.write(&file) {
            rimstack_core::problem!("modpack unsubscriptions not kept: {problem}");
        }
        let dropped = held.len() - refused.len();
        rimstack_core::note!(
            "modpack unsubscribed in Steam from {dropped} of {} ({}), {} let go of, {unlinked} links taken away",
            held.len(),
            held.join(","),
            let_go.len()
        );
        Done {
            wrote: unlinked > 0,
            note: answer.map(|_| match dropped {
                0 => Sentence::default(),
                n => rimstack_core::say_n!(
                    n,
                    "Unsubscribed in Steam from {} mod that left the pack.",
                    "Unsubscribed in Steam from {} mods that left the pack."
                ),
            }),
        }
    }

    /// The pack's mods chosen that are not installed, subscribed to in Steam, which downloads
    /// them and keeps them up to date: each joins the load order once it is there. One that is
    /// on the download list leaves it once Steam has taken it. Slow: it lasts while Steam
    /// brings them.
    pub fn subscribe_pack(self: &Arc<Self>, ids: &[String], asker: Asker) -> Done {
        let answer = self.ask_steam(SteamAsk::Subscribe, ids, asker).note;
        let refused = refused_of(ids, &answer);
        let taken = ids.iter().filter(|id| !refused.contains(id));
        let taken: Vec<String> = taken.cloned().collect();
        if !taken.is_empty() {
            self.forget_listed(&taken);
            rimstack_core::note!("modpack subscribed in Steam to {}", taken.join(","));
        }
        self.link_awaited();
        Done::told(answer.map(|_| Sentence::default()).map_err(|problem| {
            rimstack_core::problem!("modpack subscriptions: {problem}");
            let again = rimstack_core::say!("RimStack asks Steam again in a few minutes.");
            let said = Sentence::joined(". ", vec![problem.sentence().clone(), again]);
            Error::new(problem.kind(), said)
        }))
    }

    /// Each mod chosen from the pack that Steam has downloaded since is linked in, and the mod
    /// folders are read again: the look that follows adds it to the load order. How many were
    /// linked.
    pub fn link_awaited(self: &Arc<Self>) -> usize {
        let kept = Snapshot::read(&self.pack_snapshot_file()).unwrap_or_default();
        let awaited: Vec<String> = kept.awaited.into_iter().collect();
        let made = self.link_items(&awaited);
        if !made.is_empty() {
            rimstack_core::note!(
                "modpack linked {} from Steam's Workshop folder into the game's Mods folder ({})",
                made.len(),
                made.join(",")
            );
            self.rescan_soon();
        }
        made.len()
    }

    /// Where the copy of the game played is one outside Steam, it loads only its own Mods
    /// folder, which links into Steam's Workshop folder. Each of `ids` that Steam has downloaded
    /// and that is not installed yet is linked in the same way, named by its Workshop id. Those
    /// that were linked.
    pub(super) fn link_items(&self, ids: &[String]) -> Vec<String> {
        let paths = self.paths();
        let (Some(workshop), Some(mods)) = (paths.steam_workshop.clone(), paths.local_mods())
        else {
            return Vec::new();
        };
        // A game that reads the Workshop folder itself needs no link.
        if ids.is_empty() || paths.workshop.is_some() || !mods.is_dir() {
            return Vec::new();
        }
        let installed = self.installed_workshop();
        let waiting = ids.iter().filter(|id| !installed.contains(*id));
        let waiting: Vec<String> = waiting.cloned().collect();
        let record = workshop.parent().and_then(Path::parent).map(|steamapps| {
            steamapps.join(format!(
                "appworkshop_{}.acf",
                rimstack_core::rimworld::paths::APP_ID
            ))
        });
        let listed = record
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map(|acf| rimstack_core::rimworld::workshop::installed_times(&acf));
        let linked = link_downloaded(
            &waiting,
            &workshop,
            &mods,
            listed.as_ref(),
            SystemTime::now(),
        );
        let mut made = Vec::new();
        for (id, outcome) in linked {
            match outcome {
                Ok(()) => made.push(id),
                Err(problem) => rimstack_core::problem!("modpack link for {id}: {problem}"),
            }
        }
        made
    }
}

/// The mods of `ids` that Steam did not do what it was asked with. It names each of them; naming
/// none, it was not reached at all.
fn refused_of<'a>(ids: &'a [String], answer: &Result<Sentence, Error>) -> Vec<&'a String> {
    let Err(problem) = answer else {
        return Vec::new();
    };
    let said = problem.sentence().to_string();
    let named: Vec<&String> = ids.iter().filter(|id| said.contains(*id)).collect();
    match named.is_empty() {
        true => ids.iter().collect(),
        false => named,
    }
}

/// Links into `mods` each of `ids` that Steam has finished downloading into `workshop`: a
/// folder Steam's record lists, or one left as it is for a while where the record does not
/// list it. Nothing is made where something of that name is already in `mods`. What was tried,
/// and how it went.
fn link_downloaded(
    ids: &[String],
    workshop: &Path,
    mods: &Path,
    listed: Option<&HashMap<String, u64>>,
    now: SystemTime,
) -> Vec<(String, std::io::Result<()>)> {
    let settled = |id: &str, folder: &Path| {
        if listed.is_some_and(|listed| listed.contains_key(id)) {
            return true;
        }
        let changed = std::fs::metadata(folder).and_then(|m| m.modified());
        changed.is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age >= SETTLING))
    };
    ids.iter()
        .filter_map(|id| {
            let (from, to) = (workshop.join(id), mods.join(id));
            let taken = to.symlink_metadata().is_ok();
            let ready =
                rimstack_core::rimworld::about::locate(&from).is_some() && settled(id, &from);
            (!taken && ready).then(|| (id.clone(), rimstack_core::base::links::make(&from, &to)))
        })
        .collect()
}

/// What the plan needs to know of the installed mods, by Workshop id.
#[derive(Debug, Default)]
struct Facts {
    /// In the list as it is now, saved or not.
    active: HashSet<String>,
    /// In the list as saved, and the package ids that list names.
    saved: HashSet<String>,
    named: HashSet<String>,
    /// Those whose About.xml can be read.
    installed: HashSet<String>,
    names: HashMap<String, String>,
    /// The folder of every copy, each with whether it is in the list now; those in it first.
    folders: HashMap<String, Vec<(PathBuf, bool)>>,
    /// Those out of the list whose package id it has all the same, meaning another mod: the
    /// game loads one mod of an id. Each with the Workshop id of that other, where it has one.
    stood_in: HashMap<String, Option<String>>,
}

impl Facts {
    /// Every copy counts, wherever it sits: a link in the game's Mods folder to a Workshop
    /// folder is the same mod as the Workshop folder itself.
    fn of(app: &App, library: &Library) -> Self {
        let saved = app.session().saved().to_vec();
        Self::with_saved(app, library, &saved)
    }

    fn with_saved(app: &App, library: &Library, saved: &[String]) -> Self {
        let current = app.session().current().to_vec();
        let (active_ids, saved_ids) = (library.active_ids(&current), library.active_ids(saved));
        let mut facts = Facts {
            named: saved.iter().map(|id| id::split_steam(id).0).collect(),
            ..Facts::default()
        };
        let mut meant: HashMap<String, Option<String>> = HashMap::new();
        let mut others: Vec<(String, String)> = Vec::new();
        for (mod_id, m) in library.loadable() {
            let workshop = pack::workshop_id_of(m.source, &m.folder, &m.path);
            let active = active_ids.contains(&mod_id);
            match (m.key(), active, &workshop) {
                (Some(key), true, _) => drop(meant.insert(key, workshop.clone())),
                (Some(key), false, Some(id)) => others.push((id.clone(), key)),
                _ => {}
            }
            let Some(workshop) = workshop else {
                continue;
            };
            let name = m.display_name().to_string();
            let copies = facts.folders.entry(workshop.clone()).or_default();
            if active {
                facts.active.insert(workshop.clone());
                facts.names.insert(workshop.clone(), name);
                copies.insert(0, (m.path.clone(), true));
            } else {
                facts.names.entry(workshop.clone()).or_insert(name);
                copies.push((m.path.clone(), false));
            }
            if saved_ids.contains(&mod_id) {
                facts.saved.insert(workshop.clone());
            }
            if m.about.is_ok() {
                facts.installed.insert(workshop);
            }
        }
        let another = |(id, key): (String, String)| Some((id, meant.get(&key)?.clone()));
        let stood_in = others.into_iter().filter_map(another);
        facts.stood_in = stood_in.filter(|m| !facts.active.contains(&m.0)).collect();
        facts
    }

    /// The pack put another upload of a mod, of the same package id, in the place of one the list
    /// has, and both are here. The list names package ids alone: it goes on naming the mod, and
    /// from now on means the upload the pack holds. The other one is let go of, unless the player
    /// unticked its removal. Taken for two changes, one would undo the other at every look.
    fn follow_uploads(&mut self, kept: &Snapshot, now: &Pack, unticked: &[String]) {
        let left = |id: &String| {
            let was = kept.pack.holds(id)
                || kept.leaving.contains_key(id)
                || kept.unsubscribe.contains(id);
            was && !now.holds(id) && !unticked.contains(id)
        };
        let replaced = self.stood_in.iter().filter_map(|(new, old)| {
            let old = old.as_ref().filter(|old| now.holds(new) && left(old))?;
            Some((new.clone(), old.clone()))
        });
        for (new, old) in replaced.collect::<Vec<_>>() {
            let mut taken_over = false;
            for list in [&mut self.active, &mut self.saved] {
                if list.remove(&old) {
                    list.insert(new.clone());
                    taken_over = true;
                }
            }
            if taken_over {
                self.stood_in.remove(&new);
            }
        }
    }

    /// Whether the player's list, as saved or as it is now, holds the mod. One that is not among
    /// the mods read, as while a fresh copy of the game has no link to it, is told by its folder
    /// in Steam's own, `content`; `None` where that does not tell, as while Steam writes it.
    fn uses(&self, id: &str, content: Option<&Path>) -> Option<bool> {
        if self.active.contains(id) || self.saved.contains(id) {
            return Some(true);
        }
        let folder = content.map(|content| content.join(id));
        let Some(folder) = folder.filter(|f| f.is_dir() && !self.installed.contains(id)) else {
            return Some(false);
        };
        let about = about::parse(&std::fs::read(about::locate(&folder)?).ok()?).ok()?;
        Some(self.named.contains(&id::split_steam(&about.package_id).0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rimstack_core::sources::downloads::Origin;
    use std::collections::BTreeSet;

    #[test]
    fn manual_mods_are_not_added_on_arrival_or_removed_on_pack_changes() {
        let mut snapshot = Snapshot::default();
        snapshot.fresh.extend(["12".to_string(), "123".to_string()]);
        snapshot.awaited.insert("12".to_string());
        snapshot
            .leaving
            .insert("34".to_string(), "Core".to_string());
        snapshot.unsubscribe.insert("34".to_string());
        respect_local_choices(&mut snapshot, "\u{feff}12\r\n 34 \n");
        assert!(snapshot.fresh.contains("123"));
        assert!(!snapshot.fresh.contains("12"));
        assert!(snapshot.awaited.is_empty());
        assert!(snapshot.leaving.is_empty());
        assert!(snapshot.unsubscribe.is_empty());
    }

    fn about(folder: &std::path::Path, id: &str, name: &str) {
        std::fs::create_dir_all(folder.join("About")).unwrap();
        let xml =
            format!("<ModMetaData><packageId>{id}</packageId><name>{name}</name></ModMetaData>");
        std::fs::write(folder.join("About/About.xml"), xml).unwrap();
    }

    fn pack_of(members: &[(&str, &str)]) -> Pack {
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

    /// How many changes the pack made that the list has not followed.
    fn asks(look: &Look) -> usize {
        look.proposals.iter().filter(|p| p.asked()).count()
    }

    fn summary(look: &Look) -> Vec<(&str, Why, bool)> {
        look.proposals
            .iter()
            .map(|p| (p.workshop_id.as_str(), p.why, p.chosen))
            .collect()
    }

    const WORK_HISTORY: &str = "3727287885";
    const DIVIDERS: &str = "3612345678";
    const NOT_INSTALLED: &str = "3600000001";
    const LEFT_OUT: &str = "3500000002";
    const OWN_EXTRA: &str = "2010777010";

    /// A copy of the game outside Steam whose Mods folder links into Steam's Workshop folder,
    /// as RimStack sees it with no Workshop folder of its own: Work History linked and in the
    /// list, Colonist Bar Dividers a SteamCMD copy out of it, and a Workshop mod of the
    /// player's own in it.
    #[cfg(unix)]
    fn linked() -> (tempfile::TempDir, App) {
        let (tmp, app) = crate::workspace::tests::installed();
        let root = tmp.path();
        let steam = root.join("steam/content/294100");
        about(
            &steam.join(WORK_HISTORY),
            "Ferny.WorkHistory",
            "Work History",
        );
        std::os::unix::fs::symlink(
            steam.join(WORK_HISTORY),
            root.join("game/Mods/Work History"),
        )
        .unwrap();
        about(
            &root.join("game/Mods").join(DIVIDERS),
            "Someone.Dividers",
            "Colonist Bar Dividers",
        );
        about(
            &root.join("game/Mods").join(OWN_EXTRA),
            "Lanilor.ProgressRenderer",
            "Progress Renderer",
        );
        std::fs::write(
            root.join("config/Config/ModsConfig.xml"),
            "<ModsConfigData><activeMods><li>ludeon.rimworld</li><li>ferny.workhistory</li><li>ann.roads</li><li>lanilor.progressrenderer</li></activeMods></ModsConfigData>",
        )
        .unwrap();
        app.rescan();
        (tmp, app)
    }

    /// The pack no longer holds Work History; the Dividers and a mod that is not installed
    /// came in; one more was left out before RimStack looked.
    fn changed_pack(app: &App) {
        let mut kept = Snapshot {
            roots: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            ..Snapshot::default()
        };
        let saved = set(&[WORK_HISTORY]);
        let before = pack_of(&[(WORK_HISTORY, "Core"), (LEFT_OUT, "Content")]);
        kept.follow(&before, &[], &saved, 10);
        let now = pack_of(&[
            (DIVIDERS, "Core"),
            (NOT_INSTALLED, "Core"),
            (LEFT_OUT, "Content"),
        ]);
        kept.follow(&now, &[], &saved, 20);
        kept.titles
            .insert(NOT_INSTALLED.into(), "Not Yet Here".into());
        kept.write(&app.pack_snapshot_file()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_mod_steam_has_downloaded_is_linked_in_by_its_workshop_id_and_nothing_else_is() {
        let tmp = tempfile::tempdir().unwrap();
        let workshop = tmp.path().join("steam/workshop/content/294100");
        let mods = tmp.path().join("game/Mods");
        std::fs::create_dir_all(&mods).unwrap();
        // Downloaded, and listed in Steam's record.
        about(&workshop.join("3100000001"), "A.One", "One");
        // Downloaded but not listed yet: Steam may still be writing it.
        about(&workshop.join("3100000002"), "A.Two", "Two");
        // 3100000003 is not downloaded yet; 3100000004 is in the Mods folder already.
        about(&workshop.join("3100000004"), "A.Four", "Four");
        std::fs::create_dir_all(mods.join("3100000004")).unwrap();
        let listed: HashMap<String, u64> =
            [("3100000001".to_string(), 1), ("3100000004".to_string(), 1)].into();
        let ids: Vec<String> = ["3100000001", "3100000002", "3100000003", "3100000004"]
            .map(String::from)
            .to_vec();
        let tried = |at: SystemTime| -> Vec<String> {
            let tried = link_downloaded(&ids, &workshop, &mods, Some(&listed), at);
            tried
                .into_iter()
                .map(|(id, outcome)| {
                    outcome.unwrap();
                    id
                })
                .collect()
        };
        let now = SystemTime::now();
        assert_eq!(tried(now), ["3100000001"]);
        assert!(mods.join("3100000001/About/About.xml").is_file());
        assert_eq!(
            std::fs::read_link(mods.join("3100000001")).unwrap(),
            workshop.join("3100000001")
        );
        assert!(tried(now).is_empty(), "a link is made once");
        // Left alone longer than Steam takes to write it, an unlisted folder is linked too.
        assert_eq!(
            tried(now + SETTLING + Duration::from_secs(1)),
            ["3100000002"]
        );
        assert!(!mods.join("3100000003").exists());
        let four = mods.join("3100000004").symlink_metadata().unwrap();
        assert!(
            !four.file_type().is_symlink(),
            "what was there is left as it was"
        );
    }

    /// A copy of the game outside Steam, set by hand, beside a Steam library that holds the
    /// game and its Workshop folder, as on a computer whose copy's Mods folder links into
    /// Steam's: the app, Steam's Workshop folder and the copy's folder. Steam's record lists
    /// `record`: each item's id, when it was published and its manifest.
    #[cfg(unix)]
    pub(crate) fn outside_steam(
        record: &[(&str, u64, u64)],
    ) -> (tempfile::TempDir, Arc<App>, PathBuf, PathBuf) {
        use rimstack_core::rimworld::paths::Overrides;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let library = root.join("steam-library");
        let steam_root = root.join("home/.local/share/Steam");
        std::fs::create_dir_all(steam_root.join("steamapps")).unwrap();
        let vdf = format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" \"apps\" {{ \"294100\" \"1\" }} }} }}",
            library.display()
        );
        std::fs::write(steam_root.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        about(
            &library.join("steamapps/common/RimWorld/Data/Core"),
            "Ludeon.RimWorld",
            "Core",
        );
        let content = library.join("steamapps/workshop/content/294100");
        std::fs::create_dir_all(&content).unwrap();
        let items: String = record
            .iter()
            .map(|(id, updated, manifest)| {
                format!(
                    "\"{id}\" {{ \"size\" \"1\" \"timeupdated\" \"{updated}\" \"manifest\" \"{manifest}\" }} "
                )
            })
            .collect();
        std::fs::write(
            library.join("steamapps/workshop/appworkshop_294100.acf"),
            format!("\"AppWorkshop\" {{ \"WorkshopItemsInstalled\" {{ {items}}} }}"),
        )
        .unwrap();
        let copy = root.join("desktop/RimWorld");
        about(&copy.join("Data/Core"), "Ludeon.RimWorld", "Core");
        std::fs::create_dir_all(copy.join("Mods")).unwrap();
        std::fs::write(copy.join("Version.txt"), "1.6.4871 rev598").unwrap();
        std::fs::create_dir_all(root.join("config/Config")).unwrap();
        std::fs::write(
            root.join("config/Config/ModsConfig.xml"),
            "<ModsConfigData><activeMods><li>ludeon.rimworld</li></activeMods></ModsConfigData>",
        )
        .unwrap();
        let given = Overrides {
            game: Some(copy.clone()),
            config: Some(root.join("config")),
            workshop: None,
        };
        let app = Arc::new(App::new(
            root.join("home"),
            &root.join("settings"),
            &root.join("data"),
            given,
        ));
        (tmp, app, content, copy)
    }

    /// Started outside Steam, the copy reads only its own Mods folder: before Play, each mod
    /// of Steam's Workshop folder and of the game's LocalMods gets a link there, even when the
    /// game then fails to start, and a link that leads nowhere is set aside beside it.
    #[cfg(unix)]
    #[test]
    fn before_play_every_mod_is_linked_into_a_copy_outside_steam_and_a_dead_link_set_aside() {
        use rimstack_core::base::links;
        const ONE: &str = "3100000021";
        const GONE: &str = "3100000022";
        let (_tmp, app, content, copy) = outside_steam(&[(ONE, 1, 0)]);
        about(&content.join(ONE), "ann.one", "One");
        about(&copy.join("LocalMods/MyPatch"), "me.patch", "Patch");
        let mods = copy.join("Mods");
        let gone = content.join(GONE);
        about(&gone, "ann.gone", "Gone");
        links::make(&gone, &mods.join(GONE)).unwrap();
        std::fs::remove_dir_all(&gone).unwrap();
        app.set_setting("launch", "direct").unwrap();
        assert!(
            app.launch(false).is_err(),
            "the copy here has no game to start"
        );
        assert!(links::leads_to(&mods.join(ONE), &content.join(ONE)));
        assert!(links::leads_to(
            &mods.join("MyPatch"),
            &copy.join("LocalMods/MyPatch")
        ));
        assert!(mods.join(GONE).symlink_metadata().is_err());
        assert!(links::leads_to(
            &copy.join("LinkBackup-RimStack").join(GONE),
            &gone
        ));
        assert!(!app.sync_mod_links("at start"), "in step, nothing changes");
    }

    /// What Steam downloaded while RimStack was closed is linked before the mods are read, by
    /// whoever asks for them first, and only in the program that asked for it.
    #[cfg(unix)]
    #[test]
    fn a_mod_steam_downloaded_while_rimstack_was_closed_is_in_the_first_reading() {
        const ONE: &str = "3100000023";
        let first_reading = |linked_first: bool| {
            let (_tmp, app, content, copy) = outside_steam(&[(ONE, 1, 0)]);
            about(&content.join(ONE), "ann.one", "One");
            let link = copy.join("Mods").join(ONE);
            if linked_first {
                app.order_before_reading();
            }
            let reads = || {
                let (app, link) = (app.clone(), link.clone());
                std::thread::spawn(move || {
                    let loaded = app.library();
                    let (library, _) = loaded.as_ref().as_ref().unwrap();
                    library.installed.iter().any(|m| m.path == link)
                })
            };
            let readers: Vec<_> = (0..4).map(|_| reads()).collect();
            drop(app.session());
            let held = readers.into_iter().map(|reader| reader.join().unwrap());
            (held.collect::<Vec<bool>>(), link.exists())
        };
        assert_eq!(first_reading(true), (vec![true; 4], true));
        assert_eq!(first_reading(false), (vec![false; 4], false));
    }

    /// A pack mod chosen at Apply that Steam has downloaded since is linked into the copy's
    /// Mods folder and counts as installed; one Steam has not downloaded yet is not touched.
    #[cfg(unix)]
    #[test]
    fn a_pack_mod_steam_downloaded_is_linked_into_a_copy_outside_steam_and_installed() {
        let (_tmp, app, content, copy) = outside_steam(&[(NOT_INSTALLED, 1, 0)]);
        about(&content.join(NOT_INSTALLED), "Late.Arrival", "Not Yet Here");
        let paths = app.paths();
        assert_eq!(
            paths.workshop, None,
            "the copy does not read Steam's Workshop folder"
        );
        assert!(paths.steam_game.is_some() && paths.steam_workshop.is_some());
        let kept = Snapshot {
            pack: pack_of(&[(NOT_INSTALLED, "Core"), (LEFT_OUT, "Content")]),
            awaited: set(&[NOT_INSTALLED, LEFT_OUT]).into_iter().collect(),
            at: 10,
            ..Snapshot::default()
        };
        kept.write(&app.pack_snapshot_file()).unwrap();

        assert_eq!(app.link_awaited(), 1);
        let link = copy.join("Mods").join(NOT_INSTALLED);
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            content.join(NOT_INSTALLED)
        );
        assert!(!copy.join("Mods").join(LEFT_OUT).exists());
        app.rescan();
        assert!(app.installed_workshop().contains(NOT_INSTALLED));
        assert_eq!(
            app.link_awaited(),
            0,
            "an installed mod is not linked again"
        );
    }

    /// Three mods left the pack and the saved list let go of them: one linked in by its id,
    /// one linked under a name of its own, and one whose folder Steam has taken away already.
    #[cfg(unix)]
    #[test]
    fn a_mod_let_go_of_is_dropped_in_steam_with_its_link_and_one_steam_refused_waits() {
        const ONE: &str = "3100000011";
        const TWO: &str = "3100000012";
        const GONE: &str = "3100000013";
        let (_tmp, app, content, copy) = outside_steam(&[(ONE, 1, 0), (TWO, 1, 0)]);
        assert!(app.paths().steam);
        about(&content.join(ONE), "A.One", "One");
        about(&content.join(TWO), "A.Two", "Two");
        let mods = copy.join("Mods");
        links::make(&content.join(ONE), &mods.join(ONE)).unwrap();
        links::make(&content.join(TWO), &mods.join("Two, named")).unwrap();
        std::fs::create_dir_all(content.join(GONE)).unwrap();
        links::make(&content.join(GONE), &mods.join(GONE)).unwrap();
        std::fs::remove_dir(content.join(GONE)).unwrap();
        app.rescan();
        let kept = Snapshot {
            roots: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            pack: pack_of(&[("3100000099", "Core")]),
            at: 10,
            unsubscribe: set(&[ONE, TWO, GONE]).into_iter().collect(),
            ..Snapshot::default()
        };
        let file = app.pack_snapshot_file();
        kept.write(&file).unwrap();
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            look.unsubscribe,
            [ONE, TWO, GONE],
            "Steam holds no folder of the third: only its link is left"
        );
        assert!(!look.game_running);
        let waiting = || Snapshot::read(&file).unwrap().unsubscribe;
        let gone = |link: &Path| std::fs::symlink_metadata(link).is_err();

        // Steam drops the first and refuses the second, naming it.
        let asked = std::cell::RefCell::new(Vec::new());
        let refuse_two = |ids: &[String]| {
            asked.borrow_mut().push(ids.to_vec());
            let said = format!("Steam did not do all it was asked: {TWO}: Steam refused it (2)");
            Err(Error::program(Sentence::from(said)))
        };
        let done = app.unsubscribe_left_asking(&refuse_two);
        assert_eq!(asked.borrow().as_slice(), [vec![ONE, TWO]]);
        assert!(done.note.is_err() && done.wrote);
        assert!(
            gone(&mods.join(ONE)),
            "the link to what Steam dropped is gone"
        );
        assert!(
            content.join(ONE).join("About/About.xml").is_file(),
            "Steam takes its own folder away, never RimStack"
        );
        assert!(gone(&mods.join(GONE)), "so is the link that led nowhere");
        assert!(mods.join("Two, named").is_dir(), "refused: its link stays");
        assert_eq!(waiting(), BTreeSet::from([TWO.to_string()]));

        // Steam not reached at all: nothing is done and it still waits.
        let unreached = |_: &[String]| -> Result<Sentence, Error> {
            Err(Error::program(Sentence::from(
                "Steam is not running, or does not own the game",
            )))
        };
        let done = app.unsubscribe_left_asking(&unreached);
        assert!(done.note.is_err() && !done.wrote);
        assert!(mods.join("Two, named").is_dir());
        assert_eq!(waiting().len(), 1);

        // Asked again, Steam drops it: its link, named otherwise, goes too.
        let drops = |_: &[String]| Ok(Sentence::from("Steam was asked about 1"));
        let done = app.unsubscribe_left_asking(&drops);
        let said = done.note.unwrap().to_string();
        assert_eq!(said, "Unsubscribed in Steam from 1 mod that left the pack.");
        assert!(gone(&mods.join("Two, named")));
        assert!(waiting().is_empty());
    }

    /// A mod that left the pack, whose folder Steam holds and the copy's Mods folder does not
    /// link, as in a fresh copy of the game: not read among the mods, it is told by Steam's own
    /// folder that the saved list still names it, and Steam is not asked to delete it.
    #[cfg(unix)]
    #[test]
    fn a_mod_the_saved_list_names_is_not_let_go_of_while_it_is_not_read() {
        const ONE: &str = "3100000011";
        let (tmp, app, content, _copy) = outside_steam(&[(ONE, 1, 0)]);
        about(&content.join(ONE), "Ann.One", "One");
        let list = tmp.path().join("config/Config/ModsConfig.xml");
        let save = |mods: &str| {
            let xml = format!(
                "<ModsConfigData><activeMods><li>ludeon.rimworld</li><li>other.mod</li>{mods}</activeMods></ModsConfigData>"
            );
            std::fs::write(&list, xml).unwrap();
            app.reread_folders();
        };
        let file = app.pack_snapshot_file();
        let waits = || {
            let kept = Snapshot::read(&file).unwrap();
            (kept.leaving.contains_key(ONE), kept.unsubscribe.len())
        };
        let kept = Snapshot {
            roots: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            pack: pack_of(&[("3100000099", "Core")]),
            at: 10,
            leaving: [(ONE.to_string(), "Core".to_string())].into(),
            ..Snapshot::default()
        };
        kept.write(&file).unwrap();
        // Written in the saved list as the game writes a Workshop copy beside a local one, too.
        for named in ["<li>ann.one</li>", "<li>ann.one_steam</li>"] {
            save(named);
            let look = app.look_at_pack(From::Kept).unwrap();
            assert!(look.unsubscribe.is_empty(), "{named} is still played");
            assert_eq!(waits(), (true, 0), "{named}: its removal still waits");
        }
        // Steam is writing its folder: nobody can tell which mod it is.
        let xml = content.join(ONE).join("About/About.xml");
        let whole = std::fs::read(&xml).unwrap();
        std::fs::write(&xml, "<ModMeta").unwrap();
        assert!(app.look_at_pack(From::Kept).unwrap().unsubscribe.is_empty());
        assert_eq!(waits(), (true, 0));
        std::fs::write(&xml, whole).unwrap();
        // Saved without it: Steam is asked to drop it.
        save("");
        assert_eq!(app.look_at_pack(From::Kept).unwrap().unsubscribe, [ONE]);
        assert_eq!(waits(), (false, 1));
        // Put back in the list by hand before Steam was asked: the player keeps it.
        save("<li>ann.one</li>");
        assert!(app.look_at_pack(From::Kept).unwrap().unsubscribe.is_empty());
        assert_eq!(waits(), (false, 0));
    }

    /// Five mods of the pack linked into a copy outside Steam and played. Ann.One left the pack;
    /// what is kept says its removal waits, or, `let_go`, that Steam is to drop it.
    #[cfg(unix)]
    struct Played {
        tmp: tempfile::TempDir,
        app: Arc<App>,
        content: PathBuf,
    }

    #[cfg(unix)]
    impl Played {
        const ONE: &str = "3100000011";
        const WHOLE: &str = "<li>ann.one</li><li>bob.a</li><li>bob.b</li><li>bob.c</li>";
        const WITHOUT: &str = "<li>bob.a</li><li>bob.b</li><li>bob.c</li>";

        fn new(let_go: bool) -> Self {
            let (tmp, app, content, copy) = outside_steam(&[]);
            let members = ["3100000021", "3100000022", "3100000023"];
            let ids = [Self::ONE].into_iter().chain(members);
            for (id, name) in ids.zip(["Ann.One", "Bob.A", "Bob.B", "Bob.C"]) {
                about(&content.join(id), name, name);
                links::make(&content.join(id), &copy.join("Mods").join(id)).unwrap();
            }
            let mut kept = Snapshot {
                roots: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
                pack: pack_of(&members.map(|id| (id, "Core"))),
                at: 10,
                ..Snapshot::default()
            };
            match let_go {
                true => drop(kept.unsubscribe.insert(Self::ONE.into())),
                false => drop(kept.leaving.insert(Self::ONE.into(), "Core".into())),
            }
            kept.write(&app.pack_snapshot_file()).unwrap();
            let played = Self { tmp, app, content };
            played.saved(match let_go {
                true => Self::WITHOUT,
                false => Self::WHOLE,
            });
            played
        }

        /// The game writes its list: RimStack has not read it yet.
        fn on_disk(&self, mods: &str) {
            let file = self.tmp.path().join("config/Config/ModsConfig.xml");
            let xml = format!(
                "<ModsConfigData><activeMods><li>ludeon.rimworld</li>{mods}</activeMods></ModsConfigData>"
            );
            std::fs::write(file, xml).unwrap();
        }

        /// Written, and read as at the next start.
        fn saved(&self, mods: &str) {
            self.on_disk(mods);
            self.app.reread_folders();
        }

        fn about_one(&self) -> PathBuf {
            self.content.join(Self::ONE).join("About/About.xml")
        }

        /// What Steam is asked to drop by following the pack: a look, `then`, and the job it
        /// started.
        fn dropped_after(&self, then: impl FnOnce()) -> Vec<String> {
            let look = self.app.look_at_pack(From::Kept).unwrap();
            then();
            let asked = std::cell::RefCell::new(Vec::new());
            let drops = |ids: &[String]| {
                asked.borrow_mut().extend(ids.to_vec());
                Ok(Sentence::default())
            };
            if !look.unsubscribe.is_empty() {
                self.app.unsubscribe_left_asking(&drops);
            }
            asked.into_inner()
        }

        fn dropped(&self) -> Vec<String> {
            self.dropped_after(|| ())
        }

        fn waits(&self) -> bool {
            let kept = Snapshot::read(&self.app.pack_snapshot_file()).unwrap();
            kept.leaving.contains_key(Self::ONE)
        }
    }

    /// Steam deletes the folder of a mod it is asked to drop. A mod linked in and played is not
    /// let go of because its About.xml cannot be read for a moment, as while Steam updates it.
    #[cfg(unix)]
    #[test]
    fn a_mod_played_is_not_dropped_in_steam_while_its_about_cannot_be_read() {
        let played = Played::new(false);
        let whole = std::fs::read(played.about_one()).unwrap();
        for half in [Some("<ModMeta"), None] {
            match half {
                Some(half) => std::fs::write(played.about_one(), half).unwrap(),
                None => std::fs::remove_file(played.about_one()).unwrap(),
            }
            played.app.rescan();
            assert!(played.dropped().is_empty() && played.waits(), "{half:?}");
        }
        std::fs::write(played.about_one(), whole).unwrap();
        played.app.rescan();
        let look = played.app.look_at_pack(From::Kept).unwrap();
        assert_eq!(summary(&look), [(Played::ONE, Why::LeftThePack, true)]);
        // Saved without it, it is dropped.
        played.saved(Played::WITHOUT);
        assert_eq!(played.dropped(), [Played::ONE]);
    }

    /// The game empties its list on a new version, and the player may play on, or add a mod,
    /// before the list is put back: they let go of nothing, so what left the pack stays.
    #[cfg(unix)]
    #[test]
    fn a_list_the_game_emptied_lets_go_of_nothing_and_the_pack_waits_until_it_is_back() {
        let played = Played::new(false);
        let short = || played.app.look_at_pack(From::Kept).unwrap().short;
        assert!(!short());
        for (emptied, launched) in [("", false), ("", true), ("<li>me.harmony</li>", true)] {
            played.saved(emptied);
            if launched {
                played.app.record_launch();
            }
            assert!(played.dropped().is_empty() && played.waits(), "{emptied}");
            assert!(short());
        }
        std::fs::remove_file(played.app.paths().mods_config().unwrap()).unwrap();
        played.app.reread_folders();
        assert!(played.app.look_at_pack(From::Kept).is_err() && played.waits());
        played.saved(Played::WHOLE);
        let look = played.app.look_at_pack(From::Kept).unwrap();
        assert_eq!(summary(&look), [(Played::ONE, Why::LeftThePack, true)]);
        assert!(!look.short);
    }

    /// Each round of the search for a broken mod saves a part of the list.
    #[cfg(unix)]
    #[test]
    fn a_search_for_the_broken_mod_lets_go_of_nothing() {
        let played = Played::new(false);
        played.app.start_hunt(false, &[]);
        played.saved(Played::WITHOUT);
        assert!(played.dropped().is_empty() && played.waits());
        // Ended, the list is given back; it is not saved yet.
        let whole = played.app.end_hunt(false);
        played.app.session().record(whole);
        assert!(played.dropped().is_empty() && played.waits());
        played.saved(Played::WITHOUT);
        assert_eq!(played.dropped(), [Played::ONE]);
    }

    /// A mod that waits to be dropped in Steam is put back in the game's own menu, before the look
    /// or between it and the asking: the list is read again right before Steam is asked.
    #[cfg(unix)]
    #[test]
    fn a_mod_put_back_in_the_game_s_own_menu_is_not_dropped_in_steam() {
        let played = Played::new(true);
        played.on_disk(Played::WHOLE);
        assert!(played.dropped().is_empty());
        played.on_disk(Played::WITHOUT);
        assert!(
            played
                .dropped_after(|| played.on_disk(Played::WHOLE))
                .is_empty()
        );
        // The game emptied its list, or it cannot be read: nobody can tell what is played.
        played.on_disk("");
        assert!(played.dropped().is_empty());
        std::fs::remove_file(played.app.paths().mods_config().unwrap()).unwrap();
        assert!(played.dropped().is_empty());
        played.on_disk(Played::WITHOUT);
        assert_eq!(played.dropped(), [Played::ONE]);
    }

    /// The pack replaces Ann.One by another upload of the same package id, `ANEW`, which is here
    /// already: the list goes on naming it, nothing in it changes, and only the old upload is
    /// dropped in Steam.
    #[cfg(unix)]
    #[test]
    fn a_mod_replaced_by_another_upload_of_its_package_id_stays_in_the_list() {
        const ANEW: &str = "3100000031";
        let replaced = |in_unsubscribe: bool| {
            let played = Played::new(false);
            let mods = played.app.paths().local_mods().unwrap();
            about(&played.content.join(ANEW), "Ann.One", "One, continued");
            links::make(&played.content.join(ANEW), &mods.join(ANEW)).unwrap();
            played.app.rescan();
            let file = played.app.pack_snapshot_file();
            let mut kept = Snapshot::read(&file).unwrap();
            kept.pack.members.insert(ANEW.into(), "Core".into());
            kept.fresh.insert(ANEW.into());
            if in_unsubscribe {
                kept.leaving.clear();
                kept.unsubscribe.insert(Played::ONE.into());
            }
            kept.write(&file).unwrap();
            (played, file, mods)
        };
        // Found at one look, or the old one let go of before the new one was there.
        for in_unsubscribe in [false, true] {
            let (played, file, mods) = replaced(in_unsubscribe);
            let look = played.app.look_at_pack(From::Kept).unwrap();
            assert!(summary(&look).is_empty(), "the list needs no change");
            assert!(look.arrived.is_empty());
            assert_eq!(look.unsubscribe, [Played::ONE]);
            assert_eq!(played.dropped(), [Played::ONE]);
            assert!(mods.join(Played::ONE).symlink_metadata().is_err());
            assert!(mods.join(ANEW).join("About/About.xml").is_file());
            let kept = Snapshot::read(&file).unwrap();
            assert!(kept.fresh.is_empty() && kept.leaving.is_empty());
            assert!(kept.unsubscribe.is_empty());
        }
        // The player keeps the old one: it stays, and the new one is only shown.
        let (played, _, mods) = replaced(false);
        played.app.keep_pack_unticked(vec![Played::ONE.into()]);
        let look = played.app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            summary(&look),
            [
                (Played::ONE, Why::LeftThePack, true),
                (ANEW, Why::NotInYourList, false)
            ]
        );
        assert!(played.dropped().is_empty());
        assert!(mods.join(Played::ONE).is_dir());
    }

    /// The player plays a copy of their own of a mod that comes into the pack: the list has its
    /// package id, so the pack's upload is not asked for, installed before or arriving.
    #[cfg(unix)]
    #[test]
    fn a_new_mod_the_player_has_a_copy_of_in_the_list_is_only_shown() {
        const ANEW: &str = "3100000031";
        let played = Played::new(false);
        let mods = played.app.paths().local_mods().unwrap();
        // Of two folders with one package id the game loads the first by name.
        about(&mods.join("1, my copy"), "Bob.Two", "Two, my copy");
        played.saved(&format!("{}<li>bob.two</li>", Played::WITHOUT));
        about(&played.content.join(ANEW), "Bob.Two", "Two");
        links::make(&played.content.join(ANEW), &mods.join(ANEW)).unwrap();
        played.app.rescan();
        let file = played.app.pack_snapshot_file();
        for awaited in [false, true] {
            let mut kept = Snapshot::read(&file).unwrap();
            kept.pack.members.insert(ANEW.into(), "Core".into());
            kept.fresh.insert(ANEW.into());
            if awaited {
                kept.awaited.insert(ANEW.into());
            }
            kept.write(&file).unwrap();
            let look = played.app.look_at_pack(From::Kept).unwrap();
            assert!(look.arrived.is_empty());
            let shown = summary(&look).into_iter().find(|p| p.0 == ANEW);
            match awaited {
                true => assert_eq!(shown, None),
                false => assert_eq!(shown, Some((ANEW, Why::NotInYourList, false))),
            }
            let kept = Snapshot::read(&file).unwrap();
            assert!(kept.fresh.is_empty() && kept.awaited.is_empty());
        }
    }

    /// The mods linked into a copy outside Steam are subscriptions as well: the Workshop page
    /// offers to unsubscribe, a collection's are activated, and what Steam drops goes with its
    /// link. What the player subscribes to is linked once Steam has brought it.
    #[cfg(unix)]
    #[test]
    fn the_mods_linked_from_steam_are_the_player_s_subscriptions() {
        use crate::workspace::load_order::LoadOrder;
        const NEW: &str = "3100000041";
        let played = Played::new(false);
        let (app, mods) = (&played.app, played.app.paths().local_mods().unwrap());
        about(&mods.join("3100000051"), "Bob.Copy", "A copy by SteamCMD");
        app.rescan();
        let id_of = |folder: &str| {
            let loaded = app.library();
            let (library, _) = loaded.as_ref().as_ref().unwrap();
            library.ids().find(|(_, m)| m.folder == folder).unwrap().0
        };
        let one = id_of(Played::ONE);
        assert_eq!(app.workshop_id(one).as_deref(), Some(Played::ONE));
        assert_eq!(app.workshop_id(id_of("3100000051")), None);
        let marks = app.marks();
        let subscribed = |id: &str| marks.installed[id].as_ref().unwrap().subscribed;
        assert!(subscribed(Played::ONE) && !subscribed("3100000051"));
        assert!(app.redownload(one).note.is_err(), "Steam's own folder");

        // Out of the list, a collection's mods are found to be activated.
        app.session().record(vec!["ludeon.rimworld".into()]);
        let order = LoadOrder::read(app, true, None);
        let asked = [Played::ONE.to_string(), NEW.to_string()];
        assert_eq!(
            order.to_activate(app, &asked),
            (vec![one], vec![NEW.to_string()])
        );

        // Subscribed to, and there by the time Steam answers: linked in.
        about(&played.content.join(NEW), "Bob.New", "New");
        let acf = played.content.join("../../appworkshop_294100.acf");
        let items = format!("\"{NEW}\" {{ \"size\" \"1\" \"timeupdated\" \"1\" }}");
        let record = format!("\"AppWorkshop\" {{ \"WorkshopItemsInstalled\" {{ {items} }} }}");
        std::fs::write(acf, record).unwrap();
        *app.steam_stand_in.lock().unwrap() = Some(Default::default());
        let done = app.subscribe(&[NEW.to_string()]);
        assert!(done.note.is_ok() && done.wrote);
        assert!(links::leads_to(&mods.join(NEW), &played.content.join(NEW)));
        app.rescan();

        let batch = app.queue_unsubscribe(app.unsubscribe_targets(&[id_of(NEW)]));
        assert_eq!(batch.len(), 1);
        assert!(app.unsubscribe(batch).note.is_ok());
        assert!(mods.join(NEW).symlink_metadata().is_err());
        assert!(played.content.join(NEW).is_dir(), "Steam's to take away");
        assert!(app.unsubscribing_paths().is_empty());
    }

    /// A pack mod the player never had leaves the pack. Subscribed to by hand weeks later, it is
    /// the player's own.
    #[cfg(unix)]
    #[test]
    fn a_mod_steam_never_held_does_not_wait_to_be_dropped() {
        let played = Played::new(true);
        let folder = played.content.join(Played::ONE);
        std::fs::remove_dir_all(&folder).unwrap();
        played.app.rescan();
        assert!(played.dropped().is_empty(), "there is nothing to ask Steam");
        about(&folder, "Ann.One", "One");
        played.app.rescan();
        assert!(played.dropped().is_empty());
    }

    /// A mod chosen from the pack and unticked before Steam had downloaded it does not join the
    /// list when it arrives; ticked again, it does.
    #[cfg(unix)]
    #[test]
    fn a_mod_unticked_before_it_arrived_does_not_join_the_list() {
        let (tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        app.apply_pack(&look, &set(&[NOT_INSTALLED])).unwrap();
        app.keep_pack_unticked(vec![NOT_INSTALLED.to_string()]);
        let folder = tmp.path().join("game/Mods").join(NOT_INSTALLED);
        about(&folder, "Late.Arrival", "Not Yet Here");
        app.rescan();
        assert!(app.look_at_pack(From::Kept).unwrap().arrived.is_empty());
        app.keep_pack_unticked(Vec::new());
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(look.arrived, vec![folder]);
    }

    /// A change is told by the collections; its post is most often read later. By then the
    /// player may have declined it, and the post only lends its note. The first time the posts
    /// are read, those from the week before RimStack first looked still ask.
    #[test]
    fn a_post_read_after_its_change_was_declined_does_not_ask_about_it_again() {
        const DAY: u64 = 24 * 60 * 60;
        const FIRST_LOOK: u64 = 1_798_000_000;
        let post = |secs: u64, change, id: &str| Announcement {
            message_id: announce::snowflake_at(secs),
            change,
            workshop_id: Some(id.into()),
            collection: "Core".into(),
            ..Announcement::default()
        };
        use announce::Change;
        let saved = set(&["1", "2"]);
        let mut kept = Snapshot::default();
        let before = pack_of(&[("1", "Core"), ("2", "Core")]);
        kept.follow(&before, &[], &saved, FIRST_LOOK);
        let now_in = pack_of(&[("1", "Core"), ("3", "Core")]);
        kept.follow(&now_in, &[], &saved, FIRST_LOOK + DAY);
        assert!(kept.fresh.contains("3") && kept.leaving.contains_key("2"));
        // Both declined, then their posts are read, with one from before the first look.
        kept.fresh.clear();
        kept.leaving.clear();
        let read = [
            post(FIRST_LOOK - DAY, Change::Removed, "5"),
            post(FIRST_LOOK - 30 * DAY, Change::Removed, "6"),
            post(FIRST_LOOK + DAY, Change::Added, "3"),
            post(FIRST_LOOK + DAY, Change::Removed, "2"),
        ];
        let at = FIRST_LOOK + 2 * DAY;
        let ids = |asking: Vec<Announcement>| -> Vec<String> {
            asking.into_iter().filter_map(|a| a.workshop_id).collect()
        };
        assert_eq!(ids(asking(&read, &kept, at)), ["5"], "Discord just set up");
        kept.last_announcement = Some(announce::snowflake_at(FIRST_LOOK));
        assert!(
            asking(&read, &kept, at).is_empty(),
            "the posts were read before"
        );
        // A pack never looked at takes all of the last week's.
        let first = Snapshot::default();
        assert_eq!(ids(asking(&read, &first, at)), ["5", "3", "2"]);
        // A look kept by an earlier build does not tell when it began: nothing is asked twice.
        kept.last_announcement = None;
        kept.since = 0;
        assert!(asking(&read, &kept, at).is_empty());
    }

    /// Not followed, the pack asks nothing of Steam by itself: what waits stays as it is.
    #[cfg(unix)]
    #[test]
    fn a_pack_not_followed_asks_steam_to_drop_nothing() {
        const ONE: &str = "3100000011";
        let (_tmp, app, content, _copy) = outside_steam(&[(ONE, 1, 0)]);
        about(&content.join(ONE), "A.One", "One");
        app.keep_setting("packApplies", "off").unwrap();
        let kept = Snapshot {
            roots: pack::PROGRESSION.iter().map(|c| c.to_string()).collect(),
            pack: pack_of(&[("3100000099", "Core")]),
            at: 10,
            unsubscribe: set(&[ONE]).into_iter().collect(),
            ..Snapshot::default()
        };
        kept.write(&app.pack_snapshot_file()).unwrap();
        let look = app.look_at_pack(From::Kept).unwrap();
        assert!(look.unsubscribe.is_empty() && !look.game_running);
        let kept = Snapshot::read(&app.pack_snapshot_file()).unwrap();
        assert_eq!(kept.unsubscribe.len(), 1);
    }

    /// The copy's Mods folder links into Steam's Workshop folder: those mods are Steam's to
    /// update, by Steam's record, and never a checkout Git pulls into, nor a copy of unknown
    /// version.
    #[cfg(unix)]
    #[test]
    fn a_link_into_steams_workshop_folder_is_updated_by_steam_and_never_by_git() {
        use rimstack_core::kept::updates::LastCheck;
        const ONE: &str = "3100000011";
        const TWO: &str = "3100000012";
        let (_tmp, app, content, copy) = outside_steam(&[(ONE, 100, 5), (TWO, 300, 7)]);
        about(&content.join(ONE), "A.One", "One");
        about(&content.join(TWO), "A.Two", "Two");
        // The author shipped the first with its Git folder.
        let git = content.join(ONE).join(".git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let mods = copy.join("Mods");
        links::make(&content.join(ONE), &mods.join(ONE)).unwrap();
        links::make(&content.join(TWO), &mods.join("Two, named")).unwrap();
        // A copy SteamCMD made, named by its id, is not Steam's.
        about(&mods.join("3100000013"), "A.Three", "Three");
        app.rescan();
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let linked = app.linked_into_steam(library);
        let mut ids: Vec<&str> = linked.values().map(String::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, [ONE, TWO]);

        let kept = LastCheck {
            checked: Some(400),
            now: [
                (ONE.into(), 200),
                (TWO.into(), 300),
                ("3100000013".into(), 50),
            ]
            .into(),
            manifests: [(ONE.into(), 6), (TWO.into(), 7)].into(),
            ..LastCheck::default()
        };
        let report = app.updates_of(library, &kept);
        let behind: Vec<(&str, Origin)> = report
            .items
            .iter()
            .map(|row| (row.id.as_str(), row.origin))
            .collect();
        assert_eq!(behind, [(ONE, Origin::Steam)], "Two is as new as Steam's");
        assert_eq!(report.by_steam().count(), 1);
        let untracked: Vec<&str> = report.untracked.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            untracked,
            ["Three"],
            "the links are no copies of unknown version"
        );
        assert!(
            report.checkouts.is_empty(),
            "Steam's folder is never pulled into"
        );

        // Git asked about Workshop mods too: it is asked, and still never pulled into.
        app.keep_setting("gitForWorkshop", "on").unwrap();
        let report = app.updates_of(library, &kept);
        assert_eq!(report.checkouts.len(), 1);
        assert!(report.checkouts[0].workshop);
    }

    #[cfg(unix)]
    #[test]
    fn linked_and_steamcmd_copies_count_and_the_list_as_saved_is_told_from_the_list_now() {
        let (_tmp, app) = linked();
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let facts = Facts::of(&app, library);
        assert!(facts.active.contains(WORK_HISTORY), "{facts:?}");
        assert!(!facts.active.contains(DIVIDERS));
        assert!(facts.installed.contains(DIVIDERS));
        assert_eq!(facts.names[WORK_HISTORY], "Work History");
        assert_eq!(facts.folders[DIVIDERS].len(), 1);
        assert!(!facts.folders[DIVIDERS][0].1);
        assert!(
            facts.folders[WORK_HISTORY][0]
                .0
                .ends_with("Mods/Work History")
        );
        // Taken out of the list in the window, not saved.
        let unsaved = vec!["ludeon.rimworld".to_string(), "ann.roads".to_string()];
        app.session().record(unsaved);
        let facts = Facts::of(&app, library);
        assert!(!facts.active.contains(WORK_HISTORY));
        assert!(facts.saved.contains(WORK_HISTORY));
    }

    #[cfg(unix)]
    #[test]
    fn a_look_proposes_what_the_pack_changed_and_applying_hands_the_folders_to_the_views() {
        let (tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            summary(&look),
            vec![
                (WORK_HISTORY, Why::LeftThePack, true),
                (DIVIDERS, Why::NewInPack, true),
                (NOT_INSTALLED, Why::NewInPack, true),
                (LEFT_OUT, Why::NotInYourList, false),
                (OWN_EXTRA, Why::NotInPack, false),
            ]
        );
        assert_eq!((asks(&look), look.members, look.first), (3, 3, false));
        assert_eq!(look.proposals[2].title.as_deref(), Some("Not Yet Here"));
        assert_eq!(
            look.proposals[4].title.as_deref(),
            Some("Progress Renderer")
        );

        let chosen = set(&[WORK_HISTORY, DIVIDERS, NOT_INSTALLED]);
        let applied = app.apply_pack(&look, &chosen).unwrap();
        let mods = tmp.path().join("game/Mods");
        assert_eq!(applied.off, vec![mods.join("Work History")]);
        assert_eq!(applied.on, vec![mods.join(DIVIDERS)]);
        assert_eq!(
            applied.to_download,
            vec![(NOT_INSTALLED.to_string(), "Not Yet Here".to_string())]
        );
        assert_eq!(applied.declined, 0);
        assert_eq!(app.listed_ids(), vec![NOT_INSTALLED.to_string()]);
        assert_eq!(
            app.session().current().len(),
            4,
            "nothing is taken before the view does"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_change_applied_but_never_saved_is_proposed_again_and_a_saved_one_is_settled() {
        let (_tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        let chosen = set(&[WORK_HISTORY, DIVIDERS, NOT_INSTALLED]);
        app.apply_pack(&look, &chosen).unwrap();
        // The views made the change in the list; it is not saved.
        let changed: Vec<String> = [
            "ludeon.rimworld",
            "ann.roads",
            "lanilor.progressrenderer",
            "someone.dividers",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let saved = app.session().current().to_vec();
        app.session().record(changed.clone());
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(asks(&look), 1, "only the mod still to download");
        assert!(look.proposals[0].awaited);
        // Thrown away instead of saved, as when the window is closed: everything asks again.
        app.session().record(saved);
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            summary(&look)[..3],
            [
                (WORK_HISTORY, Why::LeftThePack, true),
                (DIVIDERS, Why::NewInPack, true),
                (NOT_INSTALLED, Why::NewInPack, true),
            ]
        );
        // Made again and saved: settled. Deactivated by hand later, it is the player's choice.
        app.session().record(changed.clone());
        app.session().mark_saved_as(changed);
        assert_eq!(asks(&app.look_at_pack(From::Kept).unwrap()), 1);
        let by_hand: Vec<String> = ["ludeon.rimworld", "ann.roads"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        app.session().record(by_hand.clone());
        app.session().mark_saved_as(by_hand);
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            summary(&look),
            vec![
                (NOT_INSTALLED, Why::NewInPack, true),
                (LEFT_OUT, Why::NotInYourList, false),
                (DIVIDERS, Why::NotInYourList, false),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_declined_change_is_not_asked_again_and_stays_listed_to_be_picked_later() {
        let (_tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        // Nothing ticked: all three are declined.
        let applied = app.apply_pack(&look, &HashSet::new()).unwrap();
        assert_eq!(applied.declined, 3);
        assert!(applied.off.is_empty() && applied.on.is_empty());
        assert!(applied.to_download.is_empty());
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(
            summary(&look),
            vec![
                (LEFT_OUT, Why::NotInYourList, false),
                (DIVIDERS, Why::NotInYourList, false),
                (NOT_INSTALLED, Why::NotInYourList, false),
                (OWN_EXTRA, Why::NotInPack, false),
                (WORK_HISTORY, Why::NotInPack, false),
            ]
        );
        assert_eq!(asks(&look), 0);
        // Picked later from those only shown: the player's own extra leaves, the Dividers join.
        let applied = app.apply_pack(&look, &set(&[OWN_EXTRA, DIVIDERS])).unwrap();
        assert_eq!(applied.off.len(), 1);
        assert!(applied.off[0].ends_with(OWN_EXTRA));
        assert!(applied.on[0].ends_with(DIVIDERS));
        // The Dividers were asked for: not saved, they are proposed as new, ticked.
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(summary(&look)[0], (DIVIDERS, Why::NewInPack, true));
    }

    #[cfg(unix)]
    #[test]
    fn a_mod_chosen_before_it_was_installed_joins_the_list_once_it_is_there() {
        let (tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        app.apply_pack(&look, &set(&[NOT_INSTALLED])).unwrap();
        let look = app.look_at_pack(From::Kept).unwrap();
        assert!(look.arrived.is_empty());
        let listed = app.list_shown();
        assert_eq!((listed.count, &*listed.rows[0].id), (1, NOT_INSTALLED));
        assert_eq!(listed.rows[0].reason, rimstack_core::say!("Modpack"));
        // SteamCMD, or Steam and a link, puts it in the game's Mods folder.
        let folder = tmp.path().join("game/Mods").join(NOT_INSTALLED);
        about(&folder, "Late.Arrival", "Not Yet Here");
        app.rescan();
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(look.arrived, vec![folder]);
        assert!(
            look.proposals
                .iter()
                .all(|p| p.workshop_id != NOT_INSTALLED),
            "it is on its way into the list, not asked again"
        );
        assert!(app.listed_ids().is_empty(), "nothing is left to download");
        // Told once: were it then taken out again by Undo, it would be proposed, not forced.
        let look = app.look_at_pack(From::Kept).unwrap();
        assert!(look.arrived.is_empty());
        assert_eq!(summary(&look)[0], (NOT_INSTALLED, Why::NewInPack, true));
    }

    #[cfg(unix)]
    #[test]
    fn a_mod_unticked_while_it_waits_for_its_download_is_no_longer_waited_for() {
        let (_tmp, app) = linked();
        changed_pack(&app);
        let look = app.look_at_pack(From::Kept).unwrap();
        app.apply_pack(&look, &set(&[NOT_INSTALLED])).unwrap();
        assert_eq!(app.listed_ids(), vec![NOT_INSTALLED.to_string()]);
        let look = app.look_at_pack(From::Kept).unwrap();
        assert!(look.proposals[0].awaited);
        app.apply_pack(&look, &HashSet::new()).unwrap();
        assert!(app.listed_ids().is_empty(), "taken off the download list");
        let look = app.look_at_pack(From::Kept).unwrap();
        assert_eq!(asks(&look), 0);
        assert!(look.proposals.iter().all(|p| !p.awaited));
    }

    #[cfg(unix)]
    #[test]
    fn a_new_mod_steam_tells_nothing_of_is_shown_as_gone_and_is_not_a_change_to_make() {
        let (_tmp, app) = linked();
        changed_pack(&app);
        let file = app.pack_snapshot_file();
        let mut kept = Snapshot::read(&file).unwrap();
        kept.gone.insert(NOT_INSTALLED.into());
        kept.write(&file).unwrap();
        let look = app.look_at_pack(From::Kept).unwrap();
        let of = |id: &str| look.proposals.iter().find(|p| p.workshop_id == id);
        let gone = of(NOT_INSTALLED).unwrap();
        assert!(gone.gone && !gone.chosen);
        assert_eq!(gone.why, Why::NotInYourList);
        assert!(!of(DIVIDERS).unwrap().gone);
        assert_eq!(asks(&look), 2, "Work History leaves and the Dividers join");
    }

    #[test]
    fn nothing_is_looked_at_on_the_disk_alone_before_steam_was_read_once() {
        let (_tmp, app) = crate::workspace::tests::installed();
        assert!(app.look_at_pack(From::Kept).is_err());
        // Other collections are another pack: what was kept of this one says nothing of it.
        changed_pack(&app);
        assert!(app.look_at_pack(From::Kept).is_ok());
        let other = Setup {
            collections: vec!["123456789".into()],
            discord_channel: String::new(),
        };
        app.set_pack_setup(&other).unwrap();
        assert!(app.look_at_pack(From::Kept).is_err());
    }

    /// Put together here: a token written whole reads as a leaked one to whoever scans the
    /// code for secrets. Its first part is the id 198622483471925248.
    fn token() -> String {
        ["MTk4NjIyNDgzNDcxOTI1MjQ4", "Cl2FMQ", &"x".repeat(27)].join(".")
    }

    const CHANNEL: &str = "1311111111111111111";

    #[test]
    fn only_a_text_written_as_a_bot_token_is_taken_for_one() {
        let token = token();
        assert!(bot_token_shaped(&token));
        // A web token has three such parts too; its first is no number.
        let web = [
            "eyJhbGciOiJIUzI1NiJ9",
            "eyJzdWIiOiIxMjMifQ",
            &"a".repeat(27),
        ]
        .join(".");
        let two_parts = token.rsplit_once('.').unwrap().0;
        let not_one = [
            "",
            "hunter2",
            "https://discord.com/developers/applications",
            &web,
            two_parts,
            &format!("{token}.more"),
            &format!("{token} "),
            &token.replace('.', " "),
            &token.replacen('x', "!", 1),
        ];
        for text in not_one {
            assert!(!bot_token_shaped(text), "{text:?}");
        }
    }

    #[test]
    fn a_script_sets_discord_up_only_once_discord_answers() {
        let (_tmp, app) = crate::workspace::tests::installed();
        let token = token();
        let asked = std::cell::RefCell::new(Vec::new());
        let refuse = |token: &str, channel: &str| {
            asked.borrow_mut().push(format!("{token} {channel}"));
            Err(Error::refused(rimstack_core::said!(
                "Discord refused the bot's token"
            )))
        };
        let said = app.connect_discord_asking(CHANNEL, Some(&token), &refuse);
        let refused = rimstack_core::say!("Discord refused the bot's token");
        assert_eq!(said, Err(refused));
        assert_eq!(app.pack_setup(), Setup::default());
        assert!(!app.discord_token_kept());

        // What was copied is not a token: Discord is not asked.
        let said = app.connect_discord_asking(CHANNEL, Some("hunter2"), &refuse);
        assert!(said.is_err());
        assert_eq!(asked.borrow().len(), 1);

        let answer = |token: &str, channel: &str| {
            asked.borrow_mut().push(format!("{token} {channel}"));
            Ok(vec![Announcement::default(); 2])
        };
        let given = format!("\u{feff}  {token}\r\n");
        let said = app.connect_discord_asking(&format!(" {CHANNEL} "), Some(&given), &answer);
        assert_eq!(said, Ok(2));
        let kept = app.pack_setup();
        assert_eq!(kept.discord_channel, CHANNEL);
        assert_eq!(kept.collections, Setup::default().collections);
        assert_eq!(app.discord_vault().get(), Ok(Some(token.clone())));
        assert_eq!(
            asked.borrow().last().unwrap(),
            &format!("{token} {CHANNEL}")
        );

        // With no token given the kept one is asked with, and stays.
        let other = "1322222222222222222";
        assert_eq!(app.connect_discord_asking(other, None, &answer), Ok(2));
        assert_eq!(asked.borrow().last().unwrap(), &format!("{token} {other}"));
        assert_eq!(app.pack_setup().discord_channel, other);
        assert_eq!(
            app.connect_discord_asking(CHANNEL, None, &refuse).ok(),
            None
        );
        assert_eq!(app.pack_setup().discord_channel, other);
        assert!(app.discord_token_kept());
    }

    #[test]
    fn with_no_token_given_and_none_kept_discord_is_not_asked() {
        let (_tmp, app) = crate::workspace::tests::installed();
        let ask = |_: &str, _: &str| -> Result<Vec<Announcement>, Error> {
            panic!("Discord was asked with no token");
        };
        let none = rimstack_core::say!("No bot token is kept for Discord");
        assert_eq!(app.connect_discord_asking(CHANNEL, None, &ask), Err(none));
        assert_eq!(app.pack_setup(), Setup::default());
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
