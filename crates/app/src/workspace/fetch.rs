use super::App;
use crate::changes::Changes;
use rimstack_core::base::error::{Error, Result};
use rimstack_core::base::links;
use rimstack_core::base::locks::{Held, Shared};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::library::ModId;
use rimstack_core::sources::changes::Note;
use rimstack_core::sources::{git, redownload};
use rimstack_core::{said, say, say_n};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Done {
    pub note: Result<Sentence>,
    pub wrote: bool,
}

impl Done {
    pub(super) fn told(note: Result<Sentence>) -> Self {
        Self { note, wrote: false }
    }

    fn of_a_write(note: Result<Sentence>) -> Self {
        Self {
            wrote: note.is_ok(),
            note,
        }
    }
}

/// When the last ask of Steam ended. Each ask is the game started and stopped in Steam's
/// eyes, and Steam refused asks made right after another: on Dec 12 a download and an
/// unsubscribe that followed a subscribe at once were refused, and the same unsubscribe,
/// asked alone ten minutes later, was done. So one is asked at a time, `STEAM_GAP` apart.
static LAST_STEAM_ASK: Mutex<Option<Instant>> = Mutex::new(None);
const STEAM_GAP: Duration = Duration::from_secs(10);

/// How long Steam is given to be there and signed in: from closed it took 22 seconds.
const STEAM_STARTS: Duration = Duration::from_secs(2 * 60);

/// RimStack opened Steam by itself: once is enough, as the player may have closed it since.
static STEAM_OPENED: AtomicBool = AtomicBool::new(false);

/// How long an ask waits for the gap after the one before, which ended at `last`.
fn steam_wait(last: Option<Instant>, now: Instant, gap: Duration) -> Duration {
    last.map(|ended| gap.saturating_sub(now.saturating_duration_since(ended)))
        .unwrap_or_default()
}

/// What RimStack said, without what Steam's library wrote before it: its own last line.
fn steam_said(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let last = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty());
    last.unwrap_or_default().to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnsubscribeTarget {
    path: PathBuf,
    workshop: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamAsk {
    Subscribe,
    Unsubscribe,
    Download,
}

impl SteamAsk {
    fn word(self) -> &'static str {
        match self {
            SteamAsk::Subscribe => "subscribe",
            SteamAsk::Unsubscribe => "unsubscribe",
            SteamAsk::Download => "download",
        }
    }

    /// How long the program asked stays while Steam brings the mods. Each ask begins with Steam
    /// stopping what it was downloading, so one that stays until new mods are there takes the
    /// place of many. Steam goes on by itself after.
    fn stays(self) -> Duration {
        match self {
            SteamAsk::Subscribe => Duration::from_secs(5 * 60),
            SteamAsk::Unsubscribe | SteamAsk::Download => Duration::from_secs(90),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    /// The player pressed a button: Steam is opened wherever it is closed.
    Player,
    /// RimStack by itself: it opens Steam once while it runs, and lets it be after.
    RimStack,
}

/// Steam in a test: whether it does what it is asked, and what it was asked.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct StandIn {
    pub refuses: bool,
    pub at_work: bool,
    pub asked: Vec<String>,
}

impl App {
    fn mod_folder(&self, id: ModId) -> Result<(PathBuf, String)> {
        let loaded = self.library();
        let (library, _) = loaded.as_ref().as_ref().map_err(Clone::clone)?;
        let m = library
            .get(id)
            .ok_or_else(|| Error::refused(said!("This mod has moved. Rescan the mod folders.")))?;
        Ok((m.path.clone(), m.display_name().to_string()))
    }

    /// Steam runs, and is downloading or putting in place what it downloaded. Asked for
    /// something now it would stop that for a while: what can wait, waits.
    pub fn steam_at_work(&self) -> bool {
        use rimstack_core::{rimworld::steam_log, sources::maintenance};
        #[cfg(test)]
        if let Some(steam) = &*self.steam_stand_in.held() {
            return steam.at_work;
        }
        steam_log::downloads(&self.home).at_work && maintenance::steam_running()
    }

    /// Why Steam's last download came to nothing, unless it is at another.
    pub fn steam_problem(&self) -> Option<String> {
        let downloads = rimstack_core::rimworld::steam_log::downloads(&self.home);
        downloads.problem.filter(|_| !downloads.at_work)
    }

    /// Steam is opened, with no window, where it is closed and its program is known. How long
    /// it is then waited for: not at all where it stays closed.
    fn have_steam_open(&self, asker: Asker) -> Duration {
        use rimstack_core::sources::maintenance::{open_steam, steam_program, steam_running};
        let Some(program) = steam_program(&self.home) else {
            return Duration::ZERO;
        };
        if steam_running() {
            return STEAM_STARTS;
        }
        if asker == Asker::RimStack && STEAM_OPENED.swap(true, Ordering::Relaxed) {
            return Duration::ZERO;
        }
        match open_steam(&program) {
            Ok(()) => {
                rimstack_core::note!("Steam was closed: opened with no window");
                STEAM_STARTS
            }
            Err(problem) => {
                rimstack_core::problem!("Steam not opened: {problem}");
                Duration::ZERO
            }
        }
    }

    /// Steam is asked to update `ids`, by RimStack itself or as the player waits to play. Steam
    /// looks for updates as it opens, and every so often while it runs: found at work, or closed
    /// and opened now, it is left to that. An error where Steam is not there for them.
    pub fn update_by_itself(&self, ids: &[String], asker: Asker) -> Result<()> {
        let running = rimstack_core::sources::maintenance::steam_running();
        let opens = || !running && !self.have_steam_open(asker).is_zero();
        if self.steam_at_work() || opens() {
            rimstack_core::note!(
                "Steam is at its own updates: not asked for {}",
                ids.join(",")
            );
            return Ok(());
        }
        self.ask_steam(SteamAsk::Download, ids, asker)
            .note
            .map(drop)
    }

    /// Through the program started again: Steam shows the game as running
    /// while its library is in use. One ask at a time, apart from the one before. Slow: it lasts
    /// until Steam has brought the mods, or `SteamAsk::stays`.
    pub fn ask_steam(&self, what: SteamAsk, ids: &[String], asker: Asker) -> Done {
        self.ask_steam_report(what, ids, asker).0
    }

    /// With the mods Steam unsubscribed from, also where it refused others.
    fn ask_steam_report(
        &self,
        what: SteamAsk,
        ids: &[String],
        asker: Asker,
    ) -> (Done, HashSet<u64>) {
        #[cfg(test)]
        if let Some(steam) = &mut *self.steam_stand_in.held() {
            steam
                .asked
                .push(format!("{} {}", what.word(), ids.join(",")));
            return match steam.refuses {
                true => {
                    let refused = Error::program(Sentence::from("Steam is not running"));
                    (Done::told(Err(refused)), HashSet::new())
                }
                false => {
                    let all = ids.iter().filter_map(|id| id.parse().ok()).collect();
                    (Done::told(Ok(Sentence::default())), all)
                }
            };
        }
        let request = format!("--steamworks={}:{}", what.word(), ids.join(","));
        // On Linux through /proc: the path of a program rebuilt or
        // updated while it runs no longer leads to it.
        let own = std::path::Path::new("/proc/self/exe");
        let program = match own.exists() {
            true => Ok(own.to_path_buf()),
            false => std::env::current_exe(),
        };
        let mut last = LAST_STEAM_ASK.held();
        let waited = steam_wait(*last, Instant::now(), STEAM_GAP);
        std::thread::sleep(waited);
        // Opened here and not by the program asked: what that one starts is the game to Steam.
        let patience = self.have_steam_open(asker);
        let ran = program.and_then(|program| {
            rimstack_core::base::program::run(
                rimstack_core::base::program::command(program)
                    .arg(&request)
                    .arg(format!("--steam-patience={}", patience.as_secs()))
                    .arg(format!("--steam-stay={}", what.stays().as_secs())),
                patience + what.stays() + Duration::from_secs(60),
            )
        });
        *last = Some(Instant::now());
        drop(last);
        let asked = format!(
            "Steam asked to {} {} (after {} s)",
            what.word(),
            ids.join(","),
            waited.as_secs()
        );
        let unsubscribed = ran.as_ref().map_or_else(
            |_| HashSet::new(),
            |out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter_map(|line| line.strip_prefix("unsubscribed:")?.trim().parse().ok())
                    .collect()
            },
        );
        let done = Done::told(match ran {
            Ok(out) if out.status.success() => {
                rimstack_core::note!("{asked}: done, {}", steam_said(&out.stdout));
                match what {
                    SteamAsk::Download => Ok(say!("Requested a Steam update for {}", ids.len())),
                    _ => Ok(say!("Sent Steam a request for {}", ids.len())),
                }
            }
            Ok(out) => {
                // The program asked said it in the player's language already.
                let said = steam_said(&out.stderr);
                rimstack_core::problem!("{asked}: {said} ({})", out.status);
                Err(Error::program(match said.is_empty() {
                    true => said!("Some Steam requests failed ({})", out.status),
                    false => Sentence::from(said),
                }))
            }
            Err(problem) => {
                rimstack_core::problem!("{asked}: not started: {problem}");
                Err(Error::program(said!("Skipped Steam request ({})", problem)))
            }
        });
        (done, unsubscribed)
    }

    /// What the player subscribes to: what Steam has brought by the time it answers is linked
    /// into the Mods folder of a copy played outside Steam, as the pack's mods are.
    pub fn subscribe(&self, ids: &[String]) -> Done {
        let asked = self.ask_steam(SteamAsk::Subscribe, ids, Asker::Player);
        let linked = self.link_items(ids);
        if !linked.is_empty() {
            let said = linked.join(",");
            rimstack_core::note!("subscribed to by hand, linked into the Mods folder: {said}");
        }
        Done {
            wrote: !linked.is_empty(),
            ..asked
        }
    }

    pub(crate) fn unsubscribe_targets(&self, ids: &[ModId]) -> Vec<UnsubscribeTarget> {
        let loaded = self.library();
        let Ok((library, _)) = loaded.as_ref() else {
            return Vec::new();
        };
        let target = |&id: &ModId| {
            Some(UnsubscribeTarget {
                path: library.get(id)?.path.clone(),
                workshop: self.kept_by_steam(library, id)?,
            })
        };
        ids.iter().filter_map(target).collect()
    }

    pub(crate) fn queue_unsubscribe(
        &self,
        targets: Vec<UnsubscribeTarget>,
    ) -> Vec<UnsubscribeTarget> {
        let loaded = self.library();
        let Ok((library, _)) = loaded.as_ref() else {
            return Vec::new();
        };
        let all: Vec<ModId> = library.ids().map(|(id, _)| id).collect();
        let installed: HashSet<_> = self.unsubscribe_targets(&all).into_iter().collect();
        let mut pending = self.unsubscribing.held();
        let batch: Vec<_> = targets
            .into_iter()
            .filter(|m| installed.contains(m))
            .filter(|m| pending.insert(m.path.clone()))
            .collect();
        drop(pending);
        if !batch.is_empty() {
            self.publish(crate::changes::Changes::UNSUBSCRIBING);
        }
        batch
    }

    pub(crate) fn unsubscribing_paths(&self) -> HashSet<PathBuf> {
        self.unsubscribing.held().clone()
    }

    pub(crate) fn unsubscribe(&self, batch: Vec<UnsubscribeTarget>) -> Done {
        self.unsubscribe_with(batch, |ids| {
            self.ask_steam_report(SteamAsk::Unsubscribe, ids, Asker::Player)
        })
    }

    fn unsubscribe_with(
        &self,
        batch: Vec<UnsubscribeTarget>,
        ask: impl FnOnce(&[String]) -> (Done, HashSet<u64>),
    ) -> Done {
        let loaded = self.library();
        if let Ok((library, _)) = loaded.as_ref() {
            let paths: HashSet<_> = batch.iter().map(|item| &item.path).collect();
            let ids: Vec<_> = library
                .ids()
                .filter_map(|(id, m)| paths.contains(&m.path).then_some(id))
                .collect();
            self.take_back_own_files(&ids);
        }
        let ids: Vec<_> = batch.iter().map(|item| item.workshop.clone()).collect();
        let (mut done, accepted) = ask(&ids);
        let all = done.note.is_ok();
        let (dropped, refused): (Vec<_>, Vec<_>) = batch.into_iter().partition(|item| {
            let id = item.workshop.parse::<u64>();
            all || id.is_ok_and(|id| accepted.contains(&id))
        });
        if all {
            done.note = Ok(say_n!(
                ids.len(),
                "Unsubscribed from {} mod",
                "Unsubscribed from {} mods"
            ));
        }
        for item in &refused {
            self.unsubscribing.held().remove(&item.path);
        }
        self.unlink(&dropped);
        self.rescan();
        done
    }

    /// Steam takes its own folders away; the links to them in the Mods folder of a copy played
    /// outside Steam would be left, leading nowhere.
    fn unlink(&self, dropped: &[UnsubscribeTarget]) {
        let Some(content) = self.paths().steam_workshop.clone() else {
            return;
        };
        for item in dropped {
            if let Err(problem) = links::unmake(&item.path, &content.join(&item.workshop)) {
                rimstack_core::problem!("link {} not taken away: {problem}", item.path.display());
            }
        }
    }

    /// Steam deletes the folders some time after it answers, and leaves those that hold files it
    /// did not ship: a mod is hidden until its folder is gone or is such a leftover.
    pub(super) fn forget_unsubscribed(&self) {
        let loaded = self.library();
        let Ok((library, _)) = loaded.as_ref() else {
            return;
        };
        let mut pending = self.unsubscribing.held();
        if pending.is_empty() {
            return;
        }
        let there: HashSet<_> = library.loadable().map(|(_, m)| &m.path).collect();
        pending.retain(|path| there.contains(path));
    }

    /// The DDS files RimStack made are deleted and the textures it set aside put back, so the
    /// folder holds only what the mod shipped.
    fn take_back_own_files(&self, ids: &[ModId]) {
        if ids.is_empty() {
            return;
        }
        let never = std::sync::atomic::AtomicBool::new(false);
        self.convert_textures(ids, true, &never, &|_| {});
        for &id in ids {
            if let Err(problem) = self.unhide_mod(id) {
                rimstack_core::problem!("{problem}");
            }
        }
    }

    pub fn update_checkout(&self, id: ModId) -> Done {
        let (folder, name) = match self.mod_folder(id) {
            Ok(found) => found,
            Err(problem) => return Done::told(Err(problem)),
        };
        let frozen = self.frozen_at(id);
        if !frozen.is_empty() {
            return Done::told(Err(Error::refused(said!(
                "{} is frozen at {}. Unfreeze it first.",
                name,
                git::short(&frozen)
            ))));
        }
        let updated = git::update(&folder);
        match &updated {
            Ok(_) => self.checkout_updated(&folder),
            Err(problem) => self.checkout_refused(&folder, problem.sentence()),
        }
        self.publish(Changes::UPDATES);
        Done::of_a_write(match updated {
            Ok(commit) => Ok(say!("Updated {}: {}", name, commit)),
            Err(problem) => Err(Error::new(
                problem.kind(),
                said!("Not updated: {}", problem.within()),
            )),
        })
    }

    /// The commits an update would bring, as last fetched.
    pub fn commits_ahead(&self, id: ModId) -> Result<Vec<Note>> {
        let (folder, _) = self.mod_folder(id)?;
        let commits = git::commits_ahead(&folder)?.into_iter();
        Ok(commits.map(|(time, text)| Note { time, text }).collect())
    }

    /// The commit a mod's checkout is kept at; empty where it follows its updates.
    pub fn frozen_at(&self, id: ModId) -> String {
        let loaded = self.library();
        let key = loaded.as_ref().as_ref().ok();
        let key = key.and_then(|(library, _)| Some(library.get(id)?.note_key()));
        let notes = self.notes().reading();
        key.and_then(|key| notes.get(&key))
            .map(|note| note.frozen.clone())
            .unwrap_or_default()
    }

    /// Kept at a commit, the one its folder is at where none is given: no check or update
    /// moves it until `follow_updates`.
    pub fn freeze(&self, id: ModId, commit: Option<String>) -> Done {
        let (folder, name) = match self.mod_folder(id) {
            Ok(found) => found,
            Err(problem) => return Done::told(Err(problem)),
        };
        let frozen = git::head(&folder).and_then(|at| {
            let wanted = commit.unwrap_or_else(|| at.clone());
            let moves = wanted != at;
            if moves {
                git::move_to(&folder, &wanted)?;
            }
            Ok((wanted, moves))
        });
        let (at, wrote) = match frozen {
            Ok(frozen) => frozen,
            Err(problem) => {
                return Done::told(Err(Error::new(
                    problem.kind(),
                    said!("Not frozen: {}", problem.within()),
                )));
            }
        };
        if let Ok(count) = git::behind_last_fetched(&folder) {
            self.checkout_behind(&folder, count as u64);
        }
        let changes = Changes::NOTES | Changes::UPDATES;
        self.change_notes(&[id], changes, |note| note.frozen = at.clone());
        Done {
            note: Ok(say!("Froze {} at {}", name, git::short(&at))),
            wrote,
        }
    }

    pub fn follow_updates(&self, id: ModId) -> Done {
        let name = match self.mod_folder(id) {
            Ok((_, name)) => name,
            Err(problem) => return Done::told(Err(problem)),
        };
        let changes = Changes::NOTES | Changes::UPDATES;
        self.change_notes(&[id], changes, |note| note.frozen.clear());
        Done::told(Ok(say!("{} is no longer frozen", name)))
    }

    pub fn clone_repository(&self, link: &str) -> Done {
        let Some(mods) = self.paths().local_mods() else {
            return Done::told(Err(Error::refused(said!("Game folder unknown"))));
        };
        Done::of_a_write(match git::clone(link, &mods) {
            Ok(into) => Ok(say!("Cloned {} into {}", link, into.display())),
            Err(problem) => Err(Error::new(
                problem.kind(),
                said!("Not cloned: {}", problem.within()),
            )),
        })
    }

    pub fn install_steamcmd(&self) -> Done {
        Done::told(match redownload::install(self.data_dir()) {
            Ok(_) => {
                self.look_for_steamcmd();
                self.publish(Changes::DOWNLOAD_LIST);
                Ok(say!("SteamCMD installed"))
            }
            Err(problem) => Err(Error::new(
                problem.kind(),
                said!("SteamCMD not installed: {}", problem.within()),
            )),
        })
    }

    pub fn download_listed(&self) -> Done {
        if self.listed_ids().is_empty() {
            return Done::told(Err(Error::refused(said!("The download list is empty"))));
        }
        if let Err(problem) = self.steamcmd_and_local() {
            return Done::told(Err(problem));
        }
        self.clear_list_failures();
        let ids = self.vet_list();
        if ids.is_empty() {
            return Done::told(Err(Self::nothing_to_ask()));
        }
        let outcomes = match self.fetch_into_local(&ids) {
            Ok(outcomes) => outcomes,
            Err(problem) => return Done::told(Err(problem)),
        };
        self.apply_downloads(&outcomes);
        let n = outcomes.len();
        super::copies::done_of(&outcomes, say!("{} downloaded", n), |failed, first| {
            said!("{} of {} not downloaded: {}", failed, n, first.within())
        })
    }

    fn nothing_to_ask() -> Error {
        Error::refused(said!(
            "No items can be checked on Steam. See each row for details."
        ))
    }

    pub fn subscribe_listed(&self) -> Done {
        self.clear_list_failures();
        let ids = self.vet_list();
        if ids.is_empty() {
            return Done::told(Err(Self::nothing_to_ask()));
        }
        let done = self.subscribe(&ids);
        if done.note.is_ok() {
            self.forget_listed(&ids);
        }
        done
    }

    /// Slow when a crash left a copy to delete: off the window's thread, before the library is
    /// read.
    pub fn settle_downloads(&self) {
        let Some(local) = self.paths().local_mods() else {
            return;
        };
        for problem in redownload::settle_within(&local) {
            rimstack_core::problem!("{problem}");
        }
    }

    pub fn redownload(&self, id: ModId) -> Done {
        let found = self.mod_folder(id).and_then(|(folder, _)| {
            let workshop = self
                .workshop_id(id)
                // What a link leads to is Steam's own: the copy would take the link's place.
                .filter(|_| !links::is_link(&folder))
                .ok_or_else(|| Error::refused(said!("Not a Workshop mod")))?;
            Ok((folder, workshop))
        });
        let scratch = self.data_dir().join("steamcmd");
        let done = found.and_then(|(folder, workshop)| {
            let steamcmd = (*self.steamcmd())
                .clone()
                .ok_or_else(|| Error::refused(said!("SteamCMD is not installed")))?;
            let fetched =
                redownload::fetch_all(&steamcmd, std::slice::from_ref(&workshop), &scratch);
            redownload::replace(&folder, fetched.first()?)
        });
        Done::of_a_write(match done {
            Ok(()) => Ok(say!("Downloaded again")),
            Err(problem) => Err(Error::new(
                problem.kind(),
                said!("Not downloaded again: {}", problem.within()),
            )),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::workspace::tests::installed;
    use rimstack_core::base::error::Kind;
    use rimstack_core::mods::hidden::Hidden;
    use rimstack_core::mods::library::ModId;
    use std::fs;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    #[test]
    fn an_ask_of_steam_waits_out_the_gap_after_the_one_before() {
        let gap = Duration::from_secs(10);
        let now = Instant::now();
        assert_eq!(super::steam_wait(None, now, gap), Duration::ZERO);
        let ended = now - Duration::from_secs(3);
        assert_eq!(
            super::steam_wait(Some(ended), now, gap),
            Duration::from_secs(7)
        );
        let long_ago = now - Duration::from_secs(60);
        assert_eq!(super::steam_wait(Some(long_ago), now, gap), Duration::ZERO);
        // A clock read before the last ask ended waits the whole gap, never more.
        assert_eq!(super::steam_wait(Some(now), ended, gap), gap);
    }

    #[test]
    fn what_steam_s_library_writes_is_left_out_of_what_rimstack_said() {
        let stderr = b"Setting breakpad minidump AppID = 294100\r\n\
            SteamInternal_SetMinidumpSteamID:  Caching Steam ID:  1 [API loaded no]\r\n\
            Steam refused 6 of 6\r\n\r\n";
        assert_eq!(super::steam_said(stderr), "Steam refused 6 of 6");
        assert_eq!(super::steam_said(b""), "");
    }

    #[test]
    fn a_local_mod_is_not_downloaded_again_and_a_gone_one_is_not_updated() {
        let (_tmp, app) = installed();
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let roads = library.ids().find(|(_, m)| m.folder == "roads").unwrap().0;
        drop(loaded);
        let done = app.redownload(roads);
        assert_eq!(done.note.unwrap_err().kind(), Kind::Refused);
        assert!(!done.wrote);
        let gone = app.update_checkout(ModId::new(0, 99));
        assert_eq!(gone.note.unwrap_err().kind(), Kind::Refused);
        let not_git = app.update_checkout(roads);
        assert!(not_git.note.is_err() && !not_git.wrote);
    }

    #[test]
    fn a_frozen_checkout_is_neither_due_nor_updated_until_it_follows_its_updates_again() {
        let (tmp, app) = installed();
        let (origin, roads) = (
            tmp.path().join("origin"),
            tmp.path().join("game/Mods/roads"),
        );
        let git = |dir: &std::path::Path, args: &[&str]| {
            let ran = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .output()
                .unwrap();
            assert!(ran.status.success(), "{ran:?}");
        };
        fs::rename(&roads, &origin).unwrap();
        git(&origin, &["init", "--quiet", "-b", "main"]);
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "first"]);
        fs::write(origin.join("new.txt"), "2").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "second"]);
        let (from, to) = (origin.to_str().unwrap(), roads.to_str().unwrap());
        git(tmp.path(), &["clone", "--quiet", from, to]);
        app.rescan();
        let id_of_roads = || {
            let loaded = app.library();
            let (library, _) = loaded.as_ref().as_ref().unwrap();
            library.ids().find(|(_, m)| m.folder == "roads").unwrap().0
        };
        let id = id_of_roads();
        let history = app.commits_of(id);
        let first = history.commits.iter().find(|c| c.text == "first").unwrap();

        let frozen = app.freeze(id, Some(first.hash.clone()));
        assert!(frozen.note.is_ok() && frozen.wrote);
        assert!(!roads.join("new.txt").exists());
        let row = &app.kept_updates().unwrap().checkouts[0];
        assert!(!row.due());
        assert_eq!(row.behind, Some(1));
        let refused = app.update_checkout(id);
        assert_eq!(refused.note.unwrap_err().kind(), Kind::Refused);

        app.follow_updates(id).note.unwrap();
        assert!(app.kept_updates().unwrap().checkouts[0].due());
        app.update_checkout(id).note.unwrap();
        assert!(roads.join("new.txt").exists());
        let in_place = app.freeze(id, None);
        assert!(in_place.note.is_ok() && !in_place.wrote);
        assert_eq!(app.frozen_at(id), app.commits_of(id).at);
    }

    #[test]
    fn before_unsubscribing_only_what_rimstack_added_is_taken_back() {
        let (tmp, app) = installed();
        let textures = tmp.path().join("game/Mods/roads/Textures");
        fs::create_dir_all(&textures).unwrap();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))
            .save(textures.join("road.png"))
            .unwrap();
        fs::write(textures.join("own.dds"), "the author's own").unwrap();
        fs::write(textures.join("rock.png"), "set aside").unwrap();
        let mut hidden = Hidden::read(&app.hidden_file());
        hidden.hide(&textures.join("rock.png")).unwrap();
        hidden.write(&app.hidden_file()).unwrap();
        let id = app.texture_rows().rows[0].id;
        let stop = AtomicBool::new(false);
        app.convert_textures(&[id], false, &stop, &|_| {});
        assert!(textures.join("road.dds").exists());

        app.take_back_own_files(&[id]);

        let mut left: Vec<String> = fs::read_dir(&textures)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["own.dds", "road.png", "rock.png"]);
    }

    /// Steam's `answer` and the ids it `accepted`, to a request about three mods it installed.
    fn unsubscribed_from_three(
        answer: super::Done,
        accepted: &[u64],
    ) -> (tempfile::TempDir, crate::workspace::App, super::Done) {
        let (tmp, app) = installed();
        for folder in ["900002", "900003", "900004"] {
            let about = tmp.path().join("workshop").join(folder).join("About");
            fs::create_dir_all(&about).unwrap();
            fs::write(
                about.join("About.xml"),
                format!("<ModMetaData><packageId>test.m{folder}</packageId><name>{folder}</name></ModMetaData>"),
            )
            .unwrap();
        }
        app.rescan();
        let ids: Vec<_> = {
            let loaded = app.library();
            let (library, _) = loaded.as_ref().as_ref().unwrap();
            let ours = library.ids().filter(|(_, m)| m.folder.starts_with("90000"));
            ours.map(|(id, _)| id).collect()
        };
        let batch = app.queue_unsubscribe(app.unsubscribe_targets(&ids));
        assert_eq!(batch.len(), 3);
        let done = app.unsubscribe_with(batch, |_| {
            assert!(inactive(&app).is_empty());
            (answer, accepted.iter().copied().collect())
        });
        (tmp, app, done)
    }

    fn inactive(app: &crate::workspace::App) -> Vec<String> {
        use crate::workspace::load_order::{LoadOrder, Side};
        let rows = LoadOrder::read(app, true, None).rows(app, Side::Inactive);
        let names = rows.iter().map(|row| row.name.to_string());
        let mut names: Vec<_> = names.filter(|name| name.starts_with("90000")).collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn an_unsubscribed_mod_is_hidden_until_steam_is_done_with_its_folder() {
        let asked = super::Done::told(Ok(rimstack_core::said!("Steam was asked")));
        let (tmp, app, done) = unsubscribed_from_three(asked, &[]);
        assert_eq!(done.note.unwrap().to_string(), "Unsubscribed from 3 mods");
        let workshop = tmp.path().join("workshop");
        assert!(workshop.join("900002").is_dir());
        assert!(inactive(&app).is_empty());

        fs::remove_dir_all(workshop.join("900002")).unwrap();
        fs::create_dir_all(workshop.join("900003/Textures")).unwrap();
        fs::remove_dir_all(workshop.join("900003/About")).unwrap();
        app.rescan();
        let left: Vec<_> = app.unsubscribing_paths().into_iter().collect();
        assert_eq!(left, [workshop.join("900004")]);
        assert!(inactive(&app).is_empty());
    }

    #[test]
    fn a_mod_steam_refused_is_shown_again_at_once_and_can_be_asked_about_again() {
        use rimstack_core::base::error::Error;
        let refused = Error::program(rimstack_core::said!("Steam refused some"));
        let (_tmp, app, done) = unsubscribed_from_three(super::Done::told(Err(refused)), &[900002]);
        assert!(done.note.is_err());
        assert_eq!(inactive(&app), ["900003", "900004"]);
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let again = library.ids().find(|(_, m)| m.folder == "900003").unwrap().0;
        let batch = app.queue_unsubscribe(app.unsubscribe_targets(&[again]));
        assert_eq!(batch.len(), 1);
    }

    #[test]
    fn a_mod_left_aside_by_a_crash_is_back_when_the_library_is_read() {
        let (tmp, app) = installed();
        let mods = tmp.path().join("game/Mods");
        fs::rename(mods.join("roads"), mods.join("roads.rimstack-old")).unwrap();
        fs::create_dir_all(mods.join("roads.rimstack-new/About")).unwrap();
        app.settle_downloads();
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let folders: Vec<&str> = library.ids().map(|(_, m)| m.folder.as_str()).collect();
        assert!(folders.contains(&"roads"), "{folders:?}");
        assert!(!mods.join("roads.rimstack-old").exists());
        assert!(!mods.join("roads.rimstack-new").exists());
    }

    /// A tiny Workshop mod (719 bytes when chosen); SteamCMD is installed into the scratch folder.
    #[test]
    #[ignore = "needs the network, Linux, a scratch HOME and RIMSTACK_SCRATCH: an empty folder"]
    fn the_list_is_downloaded_by_steamcmd_into_the_games_mods() {
        use crate::workspace::App;
        use rimstack_core::rimworld::paths;
        const TINY: &str = "3223946831";
        let scratch = std::path::PathBuf::from(std::env::var_os("RIMSTACK_SCRATCH").unwrap());
        assert_eq!(
            std::env::var_os("HOME").map(Into::into),
            Some(scratch.clone())
        );
        let core = scratch.join("game/Data/Core/About");
        fs::create_dir_all(&core).unwrap();
        fs::write(
            core.join("About.xml"),
            "<ModMetaData><packageId>Ludeon.RimWorld</packageId></ModMetaData>",
        )
        .unwrap();
        fs::create_dir_all(scratch.join("game/Mods")).unwrap();
        fs::write(scratch.join("game/Version.txt"), "1.6.4871 rev598").unwrap();
        fs::create_dir_all(scratch.join("config/Config")).unwrap();
        let given = paths::Overrides {
            game: Some(scratch.join("game")),
            config: Some(scratch.join("config")),
            workshop: Some(scratch.join("workshop")),
        };
        let app = App::new(
            scratch.join("home"),
            &scratch.join("settings"),
            &scratch.join("data"),
            given,
        );
        let installed = app.install_steamcmd();
        println!("install: {:?}", installed.note);
        installed.note.unwrap();
        assert!(app.steamcmd().is_some());
        let added = app.add_to_list(TINY, false);
        println!("added: {:?}", added.added);
        assert_eq!(app.listed_ids(), [TINY]);
        let done = app.download_listed();
        println!("download: {:?}", done.note);
        done.note.unwrap();
        let mod_folder = scratch.join("game/Mods").join(TINY);
        assert!(mod_folder.join("About/About.xml").is_file());
        let noted = fs::read_to_string(mod_folder.join("About/PublishedFileId.txt")).unwrap();
        assert_eq!(noted.trim(), TINY);
        assert!(app.listed_ids().is_empty());
        let recorded = app.copies().get(TINY).unwrap().have;
        assert!(
            recorded.manifest != 0 && recorded.updated != 0,
            "{recorded:?}"
        );
    }
}
