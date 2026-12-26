//! Steam shows the game as running while its library is loaded, so `act` runs
//! in a short-lived process of its own (`main` calls it for `--steamworks=`).

use crate::base::error::Error;
use crate::base::sentence::Sentence;
use crate::{said, say};

use std::ffi::{CStr, c_int, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::rimworld::paths::APP_ID as GAME;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Subscribe,
    Unsubscribe,
    Download,
}

const KNOWN: [&str; 9] = [
    "libsteam_api.so",
    "steam_api64.dll",
    "libsteam_api.dylib",
    "RimWorldLinux_Data/Plugins/libsteam_api.so",
    "RimWorldLinux_Data/Plugins/x86_64/libsteam_api.so",
    "RimWorldWin64_Data/Plugins/steam_api64.dll",
    "RimWorldWin64_Data/Plugins/x86_64/steam_api64.dll",
    "Contents/Plugins/steam_api.bundle/Contents/MacOS/libsteam_api.dylib",
    "RimWorldMac.app/Contents/Plugins/steam_api.bundle/Contents/MacOS/libsteam_api.dylib",
];

pub fn library(game_dir: &Path) -> Option<PathBuf> {
    if let Some(known) = KNOWN
        .iter()
        .map(|at| game_dir.join(at))
        .find(|at| at.is_file())
    {
        return Some(known);
    }
    const NAMES: [&str; 3] = ["libsteam_api.so", "steam_api64.dll", "libsteam_api.dylib"];
    // Deep enough for the plugin folder inside a Mac application bundle.
    const DEEPEST: usize = 4;
    let named = |entry: &crate::base::walk::Entry| {
        let name = entry.path.file_name();
        !entry.is_dir && name.is_some_and(|n| NAMES.iter().any(|name| n == *name))
    };
    let found = crate::base::walk::tree(game_dir, DEEPEST)
        .into_iter()
        .filter(named);
    found
        .min_by_key(|entry| entry.within.components().count())
        .map(|entry| entry.path)
}

/// The library of Steam's own copy of the game comes first: a copy played outside Steam may
/// carry one that does not reach Steam, which would take a subscription and do nothing.
pub fn library_of(paths: &crate::rimworld::paths::Paths) -> Option<PathBuf> {
    [paths.steam_game.as_deref(), paths.game.as_deref()]
        .into_iter()
        .flatten()
        .find_map(library)
}

pub fn parse(request: &str) -> Option<(Action, Vec<u64>)> {
    let (what, ids) = request.split_once(':')?;
    let action = match what {
        "subscribe" => Action::Subscribe,
        "unsubscribe" => Action::Unsubscribe,
        "download" => Action::Download,
        _ => return None,
    };
    let ids: Option<Vec<u64>> = ids.split(',').map(|id| id.trim().parse().ok()).collect();
    ids.filter(|ids| !ids.is_empty()).map(|ids| (action, ids))
}

/// Versioned name, `{prefix}0NN`; the newest found wins.
fn interface(
    steam: &libloading::Library,
    prefix: &str,
) -> Option<unsafe extern "C" fn() -> *mut c_void> {
    (10..=40).rev().find_map(|version| {
        let name = format!("{prefix}0{version}\0");
        // SAFETY: the symbol, when present, is the flat API's accessor,
        // which takes nothing and returns the interface.
        unsafe { steam.get(name.as_bytes()).ok().map(|found| *found) }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    Plain,
    Flat,
    Safe,
}

impl Start {
    // SDK 1.59 on made SteamAPI_Init an inline wrapper; the library exports
    // SteamAPI_InitFlat and SteamAPI_InitSafe instead.
    const ORDER: [Start; 3] = [Start::Plain, Start::Flat, Start::Safe];

    fn symbol(self) -> &'static [u8] {
        match self {
            Start::Plain => b"SteamAPI_Init\0",
            Start::Flat => b"SteamAPI_InitFlat\0",
            Start::Safe => b"SteamAPI_InitSafe\0",
        }
    }
}

fn start_with(has: impl Fn(&[u8]) -> bool) -> Option<Start> {
    Start::ORDER.into_iter().find(|start| has(start.symbol()))
}

fn start_of(steam: &libloading::Library) -> Option<Start> {
    // SAFETY: looked up, never called.
    start_with(|name| unsafe { steam.get::<unsafe extern "C" fn()>(name).is_ok() })
}

fn workshop_interface(
    steam: &libloading::Library,
) -> Option<unsafe extern "C" fn() -> *mut c_void> {
    interface(steam, "SteamAPI_SteamUGC_v")
}

/// Set before any thread starts: changing the environment while another
/// thread reads it is unsound.
pub fn environment() -> [(&'static str, String); 2] {
    [
        ("SteamAppId", GAME.to_string()),
        ("SteamGameId", GAME.to_string()),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Refused(i32),
    Unconfirmed,
}

// RemoteStorage(Un)subscribePublishedFileResult_t. Steam packs its callback structs to 4
// bytes on Linux and macOS, to 8 on Windows, and GetAPICallResult refuses any other size.
#[cfg_attr(not(windows), repr(C, packed(4)))]
#[cfg_attr(windows, repr(C))]
#[derive(Default, Clone, Copy)]
struct Answer {
    result: i32,
    id: u64,
}

const SUBSCRIBE_ANSWER: i32 = 1313;
const UNSUBSCRIBE_ANSWER: i32 = 1315;
const RESULT_OK: i32 = 1;

// EItemState.
const STATE_SUBSCRIBED: u32 = 1;
const STATE_INSTALLED: u32 = 4;
const STATE_NEEDS_UPDATE: u32 = 8;
const STATE_DOWNLOADING: u32 = 16;
const STATE_DOWNLOAD_PENDING: u32 = 32;
/// Steam has yet to bring the mod, or is bringing it.
const STATE_ON_ITS_WAY: u32 = STATE_NEEDS_UPDATE | STATE_DOWNLOADING | STATE_DOWNLOAD_PENDING;

/// How often Steam's library is let work, and what it says is looked at.
const STEP: Duration = Duration::from_millis(100);
/// As the game starts in its eyes, Steam asks its server for the list of subscriptions, and
/// drops from its own the mods subscribed to before the answer is there: nothing is asked of
/// it until the list has settled.
const SETTLING: Duration = Duration::from_secs(3);
/// Steam's answers are waited for until this long passes without one.
const LONGEST_SILENCE: Duration = Duration::from_secs(10);
/// Nothing moved for this long: Steam is asked by name for the mods that are missing.
const STILL: Duration = Duration::from_secs(20);
/// Nothing moved for this long: the visit ends, and Steam goes on by itself.
const GIVEN_UP: Duration = Duration::from_secs(60);
/// How often a subscription Steam lost again is made anew.
const MOST_AGAIN: usize = 3;
/// How long the visit goes on once every mod is there.
const LINGERING: Duration = Duration::from_secs(1);

fn answered(result: i32) -> Outcome {
    match result {
        RESULT_OK => Outcome::Done,
        refused => Outcome::Refused(refused),
    }
}

fn seen(action: Action, state: u32) -> Outcome {
    let subscribed = state & STATE_SUBSCRIBED != 0;
    match (action, subscribed) {
        (Action::Subscribe, true) | (Action::Unsubscribe, false) => Outcome::Done,
        _ => Outcome::Unconfirmed,
    }
}

fn result_name(result: i32) -> Option<Sentence> {
    Some(match result {
        2 => say!("failure"),
        3 => say!("no connection"),
        9 => say!("file not found"),
        15 => say!("access denied"),
        16 => say!("timed out"),
        20 => say!("service unavailable"),
        25 => say!("limit exceeded"),
        _ => return None,
    })
}

fn reported(outcomes: &[(u64, Outcome)]) -> Result<(), Error> {
    let failed: Vec<Sentence> = outcomes
        .iter()
        .filter_map(|(id, outcome)| match outcome {
            Outcome::Done => None,
            Outcome::Refused(result) => Some(match result_name(*result) {
                Some(name) => say!("{}: Steam refused it, {} ({})", id, name.inside(), result),
                None => say!("{}: Steam refused it ({})", id, result),
            }),
            Outcome::Unconfirmed => Some(say!("{}: Steam did not confirm it", id)),
        })
        .collect();
    match failed.is_empty() {
        true => Ok(()),
        false => Err(Error::program(said!(
            "Some Steam requests failed ({})",
            Sentence::listed(failed).inside()
        ))),
    }
}

/// Steam's library as a visit uses it, apart from the visit so that what is asked, and when, is
/// tested without Steam.
trait Workshop {
    /// Lets the library work for a moment: Steam takes requests and answers them only then.
    fn step(&mut self);
    /// How long the visit has lasted.
    fn now(&self) -> Duration;
    /// The mod's `EItemState`; `None` where the library does not tell.
    fn state(&self, id: u64) -> Option<u32>;
    /// How much of the mod has been downloaded, where Steam is at it.
    fn downloaded(&self, id: u64) -> u64;
    /// Subscribes to the mod, or unsubscribes from it: the call to look for an answer to.
    fn ask(&mut self, action: Action, id: u64) -> u64;
    /// Steam's answer to a call, once it is there: `Some(None)` where it cannot be read.
    fn answer(&mut self, action: Action, call: u64) -> Option<Option<Outcome>>;
    /// Asks for the mod to be downloaded, or updated, after those asked for before it. Never as
    /// a high priority: such a request takes the place of the one before, so that of many only
    /// the last is brought, and it stops what Steam is downloading. Whether Steam took it.
    fn fetch(&mut self, id: u64) -> bool;
}

/// How long a visit may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patience {
    /// For Steam to be there and signed in: it takes a while from its start.
    pub to_start: Duration,
    /// For Steam to bring the mods asked for. It goes on by itself after.
    pub to_stay: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            to_start: Duration::ZERO,
            to_stay: Duration::from_secs(90),
        }
    }
}

/// What came of a visit, for the log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Visit {
    /// How many of the mods asked about are there and up to date.
    pub here: usize,
    pub of: usize,
    /// How many subscriptions Steam had lost again were made anew.
    pub again: usize,
    /// How many mods Steam was asked for by name, having stood still.
    pub named: usize,
    /// The mods that are not there, each with its `EItemState`.
    pub missing: Vec<(u64, u32)>,
    pub took: Duration,
}

impl std::fmt::Display for Visit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut said = Vec::new();
        if self.of > 0 {
            said.push(format!("{} of {} here", self.here, self.of));
        }
        if self.again > 0 {
            said.push(format!("{} subscribed to again", self.again));
        }
        if self.named > 0 {
            said.push(format!("{} asked for by name", self.named));
        }
        if !self.missing.is_empty() {
            let first = self.missing.iter().take(20);
            let missing: Vec<String> = first.map(|(id, state)| format!("{id}={state}")).collect();
            said.push(format!("missing {}", missing.join(",")));
        }
        said.push(format!("{} s", self.took.as_secs()));
        f.write_str(&said.join(", "))
    }
}

fn wait(steam: &mut impl Workshop, longest: Duration) {
    let until = steam.now() + longest;
    while steam.now() < until {
        steam.step();
    }
}

/// Subscribes or unsubscribes, and waits for as long as answers come; what is not answered is
/// judged by the state the mod is in then.
fn asked(steam: &mut impl Workshop, action: Action, ids: &[u64]) -> Vec<(u64, Outcome)> {
    let calls: Vec<u64> = ids.iter().map(|id| steam.ask(action, *id)).collect();
    let mut answers: Vec<Option<Outcome>> = vec![None; ids.len()];
    let mut waiting: Vec<usize> = (0..ids.len()).filter(|i| calls[*i] != 0).collect();
    let mut heard = steam.now();
    while !waiting.is_empty() && steam.now() - heard < LONGEST_SILENCE {
        steam.step();
        let before = waiting.len();
        waiting.retain(|&i| match steam.answer(action, calls[i]) {
            Some(answer) => {
                answers[i] = answer;
                false
            }
            None => true,
        });
        if waiting.len() < before {
            heard = steam.now();
        }
    }
    ids.iter()
        .zip(answers)
        .map(|(id, answer)| {
            let judged = || match steam.state(*id) {
                Some(state) => seen(action, state),
                None => Outcome::Unconfirmed,
            };
            (*id, answer.unwrap_or_else(judged))
        })
        .collect()
}

fn is_here(state: u32) -> bool {
    state & STATE_INSTALLED != 0 && state & STATE_ON_ITS_WAY == 0
}

/// Stays while Steam brings `ids`: until all are there, nothing moves any more or `longest` is
/// over. Asked by itself Steam begins at once, with all it is subscribed to in one go; only once
/// it stands still is it asked by name for what is missing. Where the mods are `subscribed` to, a
/// subscription Steam loses meanwhile is made again.
fn stay(steam: &mut impl Workshop, ids: &[u64], subscribed: bool, longest: Duration) -> Visit {
    let mut visit = Visit {
        of: ids.len(),
        ..Visit::default()
    };
    if ids.iter().any(|id| steam.state(*id).is_none()) {
        wait(steam, SETTLING);
        return visit;
    }
    let started = steam.now();
    let (mut moved, mut tries, mut whole) = (started, 0, None);
    let mut before = Vec::new();
    loop {
        steam.step();
        let now = steam.now();
        let look = |id: &u64| (steam.state(*id).unwrap_or(0), steam.downloaded(*id));
        let after: Vec<(u32, u64)> = ids.iter().map(look).collect();
        if after != before {
            moved = now;
            before = after;
        }
        let with = |is: &dyn Fn(u32) -> bool| -> Vec<u64> {
            let found = ids.iter().zip(&before).filter(|(_, (state, _))| is(*state));
            found.map(|(id, _)| *id).collect()
        };
        let lost = with(&|state| state & STATE_SUBSCRIBED == 0);
        let missing = with(&|state| !is_here(state));
        visit.here = ids.len() - missing.len();
        if subscribed && !lost.is_empty() && tries < MOST_AGAIN {
            tries += 1;
            visit.again += lost.len();
            asked(steam, Action::Subscribe, &lost);
            moved = steam.now();
            continue;
        }
        let done = match missing.is_empty() {
            true => now - *whole.get_or_insert(now) >= LINGERING,
            false => {
                whole = None;
                now - moved >= GIVEN_UP
            }
        };
        if done || now - started >= longest {
            let state = |id: &u64| (*id, steam.state(*id).unwrap_or(0));
            visit.missing = missing.iter().map(state).collect();
            return visit;
        }
        if visit.named == 0 && now - moved >= STILL {
            visit.named = missing.len();
            for id in missing {
                steam.fetch(id);
            }
        }
    }
}

/// One visit to Steam, once it is there and signed in. `confirmed` is told each mod Steam
/// subscribed to or unsubscribed from, also where it refused others.
fn visit(
    steam: &mut impl Workshop,
    action: Action,
    ids: &[u64],
    longest: Duration,
    mut confirmed: impl FnMut(u64),
) -> Result<Visit, Error> {
    wait(steam, SETTLING);
    let (outcomes, mut visit): (Vec<(u64, Outcome)>, Visit) = match action {
        Action::Subscribe => {
            let there = |id: &u64| steam.state(*id).unwrap_or(0) & STATE_SUBSCRIBED != 0;
            let new: Vec<u64> = ids.iter().copied().filter(|id| !there(id)).collect();
            let outcomes = asked(steam, action, &new);
            let refused = |id: &u64| {
                let refusal = |outcome: &Outcome| matches!(outcome, Outcome::Refused(_));
                outcomes
                    .iter()
                    .any(|(of, outcome)| of == id && refusal(outcome))
            };
            let taken: Vec<u64> = ids.iter().copied().filter(|id| !refused(id)).collect();
            let visit = stay(steam, &taken, true, longest);
            // What was only not confirmed at first may have been taken since.
            let judged = |(id, outcome): (u64, Outcome)| match (outcome, steam.state(id)) {
                (Outcome::Unconfirmed, Some(state)) => (id, seen(action, state)),
                _ => (id, outcome),
            };
            (outcomes.into_iter().map(judged).collect(), visit)
        }
        Action::Unsubscribe => {
            let outcomes = asked(steam, action, ids);
            wait(steam, LINGERING);
            (outcomes, Visit::default())
        }
        Action::Download => {
            // What Steam knows to be out of date it brings by itself, all in one go.
            let known = |id: &u64| steam.state(*id).unwrap_or(0) & STATE_ON_ITS_WAY != 0;
            let unknown: Vec<u64> = ids.iter().copied().filter(|id| !known(id)).collect();
            let took = |id: &u64| steam.fetch(*id);
            let refused = unknown.iter().map(took).filter(|took| !took).count();
            if refused > 0 && refused == ids.len() {
                wait(steam, LINGERING);
                return Err(Error::program(said!(
                    "Steam refused {} of {}",
                    refused,
                    ids.len()
                )));
            }
            (Vec::new(), stay(steam, ids, false, longest))
        }
    };
    visit.took = steam.now();
    for &(id, outcome) in &outcomes {
        if outcome == Outcome::Done {
            confirmed(id);
        }
    }
    reported(&outcomes).map(|()| visit)
}

fn missing(what: &str) -> Error {
    Error::program(said!("{} missing from the Steam library", what))
}

// SteamAPI_InitFlat(SteamErrMsg *) -> ESteamAPIInitResult: SteamErrMsg is
// char[1024], 0 is k_ESteamAPIInitResult_OK.
type Flat = unsafe extern "C" fn(*mut [u8; 1024]) -> c_int;
/// k_ESteamAPIInitResult_NoSteamClient.
const NO_STEAM: c_int = 2;
/// Of what Steam says while it is open and has not signed in.
const NOT_SIGNED_IN: &str = "ConnectToGlobalUser";

/// # Safety
/// `steam` is a Steamworks library and `start` was found in it.
unsafe fn started(steam: &libloading::Library, start: Start) -> Result<(), Error> {
    let refused = || said!("Steam is closed or this account does not own RimWorld");
    // SAFETY: each symbol is called as steam_api.h declares it.
    unsafe {
        match start {
            Start::Plain | Start::Safe => {
                let init: libloading::Symbol<unsafe extern "C" fn() -> bool> = steam
                    .get(start.symbol())
                    .map_err(|_| missing("SteamAPI_Init"))?;
                init()
                    .then_some(())
                    .ok_or_else(|| Error::program(refused()))
            }
            Start::Flat => {
                let init: libloading::Symbol<Flat> = steam
                    .get(start.symbol())
                    .map_err(|_| missing("SteamAPI_Init"))?;
                let mut message = [0u8; 1024];
                match init(&mut message) {
                    0 => Ok(()),
                    NO_STEAM => Err(Error::program(refused())),
                    _ => Err(Error::program(match said_by_steam(&message) {
                        Some(message) if message.contains(NOT_SIGNED_IN) => {
                            said!("Steam is open, but not signed in yet")
                        }
                        Some(message) => {
                            said!("Steam launch failed ({})", message)
                        }
                        None => refused(),
                    })),
                }
            }
        }
    }
}

fn said_by_steam(message: &[u8]) -> Option<String> {
    let message = CStr::from_bytes_until_nul(message).ok()?.to_string_lossy();
    let message = message.trim();
    (!message.is_empty()).then(|| message.to_string())
}

/// Tried again until `until`: Steam that was only just opened is not there at first, and then
/// not signed in.
///
/// # Safety
/// As `started`.
unsafe fn started_by(
    steam: &libloading::Library,
    start: Start,
    until: Instant,
) -> Result<(), Error> {
    loop {
        // SAFETY: the caller's.
        let tried = unsafe { started(steam, start) };
        if tried.is_ok() || Instant::now() >= until {
            return tried;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

type Callbacks = unsafe extern "C" fn();

/// Waits, until `until`, for Steam to be connected: without its servers it takes a subscription
/// and loses it. A library that cannot tell is taken at its word.
///
/// # Safety
/// `steam` is a Steamworks library that was started, and `run` its SteamAPI_RunCallbacks.
unsafe fn connected(
    steam: &libloading::Library,
    run: &libloading::Symbol<Callbacks>,
    until: Instant,
) -> Result<(), Error> {
    type LoggedOn = unsafe extern "C" fn(*mut c_void) -> bool;
    // SAFETY: called as steam_api.json declares them.
    unsafe {
        let user = interface(steam, "SteamAPI_SteamUser_v").map(|accessor| accessor());
        let logged_on = steam.get::<LoggedOn>(b"SteamAPI_ISteamUser_BLoggedOn\0");
        let (Some(user), Ok(logged_on)) = (user.filter(|user| !user.is_null()), logged_on) else {
            return Ok(());
        };
        loop {
            run();
            if logged_on(user) {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(Error::program(said!(
                    "Steam has no connection to its servers"
                )));
            }
            std::thread::sleep(STEP);
        }
    }
}

type Item = unsafe extern "C" fn(*mut c_void, u64) -> u64;
// ISteamUGC::DownloadItem(id, high priority): true when Steam took it.
type Fetch = unsafe extern "C" fn(*mut c_void, u64, bool) -> bool;
type State = unsafe extern "C" fn(*mut c_void, u64) -> u32;
// ISteamUGC::GetItemDownloadInfo(id, downloaded, total): true where there is any.
type Progress = unsafe extern "C" fn(*mut c_void, u64, *mut u64, *mut u64) -> bool;
type Completed = unsafe extern "C" fn(*mut c_void, u64, *mut bool) -> bool;
type Answered = unsafe extern "C" fn(*mut c_void, u64, *mut c_void, i32, i32, *mut bool) -> bool;

/// The game's own Steamworks library, started. Its symbols are called as its flat C interface
/// is declared (steam_api.json), its interfaces only while it is started.
struct Real<'a> {
    began: Instant,
    run: libloading::Symbol<'a, Callbacks>,
    workshop: *mut c_void,
    utils: Option<*mut c_void>,
    /// The one symbol the visit's action needs.
    item: Option<libloading::Symbol<'a, Item>>,
    fetch: Option<libloading::Symbol<'a, Fetch>>,
    state: Option<libloading::Symbol<'a, State>>,
    progress: Option<libloading::Symbol<'a, Progress>>,
    completed: Option<libloading::Symbol<'a, Completed>>,
    answer: Option<libloading::Symbol<'a, Answered>>,
}

impl Workshop for Real<'_> {
    fn step(&mut self) {
        // SAFETY: as `Real` says; so are the calls below.
        unsafe { (self.run)() };
        std::thread::sleep(STEP);
    }

    fn now(&self) -> Duration {
        self.began.elapsed()
    }

    fn state(&self, id: u64) -> Option<u32> {
        let state = self.state.as_ref()?;
        Some(unsafe { state(self.workshop, id) })
    }

    fn downloaded(&self, id: u64) -> u64 {
        let (mut downloaded, mut total) = (0, 0);
        let known = self
            .progress
            .as_ref()
            .is_some_and(|info| unsafe { info(self.workshop, id, &mut downloaded, &mut total) });
        if known { downloaded } else { 0 }
    }

    fn ask(&mut self, _action: Action, id: u64) -> u64 {
        let asked = |item: &libloading::Symbol<Item>| unsafe { item(self.workshop, id) };
        self.item.as_ref().map_or(0, asked)
    }

    fn answer(&mut self, action: Action, call: u64) -> Option<Option<Outcome>> {
        let (utils, completed, answer) =
            (self.utils?, self.completed.as_ref()?, self.answer.as_ref()?);
        let expected = match action {
            Action::Unsubscribe => UNSUBSCRIBE_ANSWER,
            _ => SUBSCRIBE_ANSWER,
        };
        let mut failed = false;
        // The call handle is one SubscribeItem or UnsubscribeItem returned, and
        // GetAPICallResult writes at most the size it is given into an `Answer`.
        unsafe {
            if !completed(utils, call, &mut failed) {
                return None;
            }
            let mut got = Answer::default();
            let size = std::mem::size_of::<Answer>() as i32;
            let read = answer(
                utils,
                call,
                (&raw mut got).cast(),
                size,
                expected,
                &mut failed,
            );
            Some((read && !failed).then(|| answered(got.result)))
        }
    }

    fn fetch(&mut self, id: u64) -> bool {
        let asked = |fetch: &libloading::Symbol<Fetch>| unsafe { fetch(self.workshop, id, false) };
        self.fetch.as_ref().is_some_and(asked)
    }
}

/// The process's environment must hold `environment()`. Slow: one visit takes as long as
/// `patience` lets it. The game shows as running in Steam meanwhile, and a visit stops what Steam
/// is downloading for a moment as it begins: one that stays does what many short ones cannot.
pub fn act(
    library: &Path,
    action: Action,
    ids: &[u64],
    patience: Patience,
    confirmed: impl FnMut(u64),
) -> Result<Visit, Error> {
    // SAFETY: the game's own Steamworks library, called as its flat C interface is declared:
    // Init before anything else, the interfaces only while initialised, Shutdown last.
    unsafe {
        let steam = libloading::Library::new(library).map_err(|e| Error::file(library, e))?;
        let start = start_of(&steam).ok_or_else(|| missing("SteamAPI_Init"))?;
        let run: libloading::Symbol<Callbacks> = steam
            .get(b"SteamAPI_RunCallbacks\0")
            .map_err(|_| missing("SteamAPI_RunCallbacks"))?;
        let shutdown: libloading::Symbol<unsafe extern "C" fn()> = steam
            .get(b"SteamAPI_Shutdown\0")
            .map_err(|_| missing("SteamAPI_Shutdown"))?;
        // Looked up before Init, so a library without it is left alone.
        let item: Option<libloading::Symbol<Item>> = match action {
            Action::Subscribe => steam.get(b"SteamAPI_ISteamUGC_SubscribeItem\0").ok(),
            Action::Unsubscribe => steam.get(b"SteamAPI_ISteamUGC_UnsubscribeItem\0").ok(),
            Action::Download => None,
        };
        let fetch: Option<libloading::Symbol<Fetch>> =
            steam.get(b"SteamAPI_ISteamUGC_DownloadItem\0").ok();
        let able = match action {
            Action::Download => fetch.is_some(),
            _ => item.is_some(),
        };
        if !able {
            return Err(missing("way to do that"));
        }
        let interface_of_utils = interface(&steam, "SteamAPI_SteamUtils_v");
        let interface_of_workshop =
            workshop_interface(&steam).ok_or_else(|| missing("Workshop interface"))?;
        let until = Instant::now() + patience.to_start;
        started_by(&steam, start, until)?;
        // It is told a moment after the start.
        let told_by = until.max(Instant::now() + Duration::from_secs(5));
        if let Err(problem) = connected(&steam, &run, told_by) {
            shutdown();
            return Err(problem);
        }
        let workshop = interface_of_workshop();
        if workshop.is_null() {
            shutdown();
            return Err(Error::program(said!(
                "Steam Workshop interface unavailable"
            )));
        }
        let mut real = Real {
            began: Instant::now(),
            run,
            workshop,
            utils: interface_of_utils
                .map(|accessor| accessor())
                .filter(|utils| !utils.is_null()),
            item,
            fetch,
            state: steam.get(b"SteamAPI_ISteamUGC_GetItemState\0").ok(),
            progress: steam.get(b"SteamAPI_ISteamUGC_GetItemDownloadInfo\0").ok(),
            completed: steam.get(b"SteamAPI_ISteamUtils_IsAPICallCompleted\0").ok(),
            answer: steam.get(b"SteamAPI_ISteamUtils_GetAPICallResult\0").ok(),
        };
        let visited = visit(&mut real, action, ids, patience.to_stay, confirmed);
        shutdown();
        visited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_what_to_do_and_to_which_items() {
        assert_eq!(
            parse("subscribe:1,22, 333"),
            Some((Action::Subscribe, vec![1, 22, 333]))
        );
        assert_eq!(parse("unsubscribe:7"), Some((Action::Unsubscribe, vec![7])));
        assert_eq!(parse("download:7,8"), Some((Action::Download, vec![7, 8])));
        assert_eq!(parse("delete:7"), None);
        assert_eq!(parse("subscribe:"), None);
        assert_eq!(parse("subscribe:1,x"), None);
    }

    #[test]
    fn steam_s_answer_is_ok_only_for_its_first_result() {
        assert_eq!(answered(1), Outcome::Done);
        assert_eq!(answered(2), Outcome::Refused(2));
        assert_eq!(answered(15), Outcome::Refused(15));
    }

    #[test]
    fn an_item_s_state_confirms_what_was_asked() {
        assert_eq!(seen(Action::Subscribe, 1 | 4), Outcome::Done);
        assert_eq!(seen(Action::Subscribe, 4), Outcome::Unconfirmed);
        assert_eq!(seen(Action::Unsubscribe, 0), Outcome::Done);
        assert_eq!(seen(Action::Unsubscribe, 1), Outcome::Unconfirmed);
    }

    #[test]
    fn only_the_items_steam_did_not_do_are_reported() {
        assert!(reported(&[(1, Outcome::Done), (2, Outcome::Done)]).is_ok());
        let said = reported(&[
            (1, Outcome::Done),
            (22, Outcome::Refused(15)),
            (333, Outcome::Unconfirmed),
            (4444, Outcome::Refused(77)),
        ])
        .unwrap_err()
        .to_string();
        assert!(!said.contains("1:"), "{said}");
        assert!(
            said.contains("22: Steam refused it, access denied (15)"),
            "{said}"
        );
        assert!(said.contains("333: Steam did not confirm it"), "{said}");
        assert!(said.contains("4444: Steam refused it (77)"), "{said}");
    }

    const FRESH: u32 = STATE_SUBSCRIBED | STATE_NEEDS_UPDATE;
    const HERE: u32 = STATE_SUBSCRIBED | STATE_INSTALLED;

    type Happens = Box<dyn Fn(&mut MadeUp)>;

    /// A Steam with a clock of its own, on which `happens` comes about.
    #[derive(Default)]
    struct MadeUp {
        now: Duration,
        states: std::collections::BTreeMap<u64, u32>,
        /// How long after it is subscribed to, or asked for by name, a mod is there.
        brings_after: Option<Duration>,
        refuses: Vec<u64>,
        /// When what was asked of a mod is answered, where that is not at once.
        answers_at: std::collections::BTreeMap<u64, Duration>,
        happens: Vec<(Duration, Happens)>,
        /// What was asked, each with the second it was asked in.
        asked: Vec<(u64, String)>,
    }

    impl MadeUp {
        fn bring(&mut self, id: u64) {
            if let Some(after) = self.brings_after {
                let there: Happens = Box::new(move |steam: &mut MadeUp| {
                    let state = steam.states.get(&id).copied().unwrap_or(0);
                    if state & STATE_SUBSCRIBED != 0 {
                        steam.states.insert(id, HERE);
                    }
                });
                self.happens.push((self.now + after, there));
            }
        }

        fn said(&self) -> Vec<&str> {
            self.asked.iter().map(|(_, said)| said.as_str()).collect()
        }
    }

    impl Workshop for MadeUp {
        fn step(&mut self) {
            self.now += STEP;
            let now = self.now;
            let happens = std::mem::take(&mut self.happens).into_iter();
            let (due, later): (Vec<_>, Vec<_>) = happens.partition(|(at, _)| *at <= now);
            self.happens = later;
            for (_, happen) in due {
                happen(self);
            }
        }

        fn now(&self) -> Duration {
            self.now
        }

        fn state(&self, id: u64) -> Option<u32> {
            Some(self.states.get(&id).copied().unwrap_or(0))
        }

        fn downloaded(&self, _id: u64) -> u64 {
            0
        }

        fn ask(&mut self, action: Action, id: u64) -> u64 {
            let (word, state) = match action {
                Action::Unsubscribe => ("unsubscribe", 0),
                _ => ("subscribe", FRESH),
            };
            self.asked
                .push((self.now.as_secs(), format!("{word} {id}")));
            if !self.refuses.contains(&id) {
                self.states.insert(id, state);
                self.bring(id);
            }
            id
        }

        fn answer(&mut self, _action: Action, call: u64) -> Option<Option<Outcome>> {
            if self.answers_at.get(&call).is_some_and(|at| self.now < *at) {
                return None;
            }
            Some(Some(answered(match self.refuses.contains(&call) {
                true => 15,
                false => RESULT_OK,
            })))
        }

        fn fetch(&mut self, id: u64) -> bool {
            self.asked.push((self.now.as_secs(), format!("fetch {id}")));
            if !self.refuses.contains(&id) {
                *self.states.entry(id).or_default() |= STATE_DOWNLOAD_PENDING;
                self.bring(id);
            }
            !self.refuses.contains(&id)
        }
    }

    const LONG: Duration = Duration::from_secs(300);

    fn long_visit(steam: &mut MadeUp, action: Action, ids: &[u64]) -> Result<Visit, Error> {
        visit(steam, action, ids, LONG, |_| ())
    }

    #[test]
    fn a_visit_subscribes_once_steam_s_list_has_settled_and_stays_until_the_mods_are_there() {
        let mut steam = MadeUp {
            brings_after: Some(Duration::from_secs(9)),
            ..MadeUp::default()
        };
        let visited = long_visit(&mut steam, Action::Subscribe, &[1, 2, 3]).unwrap();
        let once = [1, 2, 3].map(|id| (3, format!("subscribe {id}")));
        assert_eq!(steam.asked, once, "nothing is asked for by name");
        assert_eq!((visited.here, visited.of), (3, 3));
        assert!(visited.missing.is_empty() && visited.again == 0);
        assert!((13..=14).contains(&visited.took.as_secs()), "{visited}");
        assert_eq!(visited.to_string(), "3 of 3 here, 13 s");
    }

    /// As on Dec 21: of 14 mods subscribed to, Steam dropped four again as its server's list came.
    #[test]
    fn a_subscription_steam_loses_is_made_again() {
        let lost: Happens = Box::new(|steam: &mut MadeUp| {
            steam.states.insert(2, 0);
        });
        let mut steam = MadeUp {
            brings_after: Some(Duration::from_secs(8)),
            happens: vec![(Duration::from_secs(5), lost)],
            ..MadeUp::default()
        };
        let visited = long_visit(&mut steam, Action::Subscribe, &[1, 2]).unwrap();
        assert_eq!(steam.said(), ["subscribe 1", "subscribe 2", "subscribe 2"]);
        assert_eq!((visited.here, visited.again), (2, 1));

        // One Steam loses every time is not made without end.
        let mut steam = MadeUp::default();
        for second in 0..200 {
            let lost: Happens = Box::new(|steam: &mut MadeUp| {
                steam.states.insert(1, 0);
            });
            steam.happens.push((Duration::from_secs(second), lost));
        }
        let visited = long_visit(&mut steam, Action::Subscribe, &[1]).unwrap();
        assert_eq!(visited.again, MOST_AGAIN);
        assert_eq!(visited.missing, [(1, 0)]);
    }

    #[test]
    fn steam_standing_still_is_asked_by_name_once_and_then_left_to_itself() {
        let mut steam = MadeUp::default();
        let visited = long_visit(&mut steam, Action::Subscribe, &[1, 2]).unwrap();
        let by_name = ["subscribe 1", "subscribe 2", "fetch 1", "fetch 2"];
        assert_eq!(steam.said(), by_name);
        assert!(steam.asked[2].0 >= 3 + STILL.as_secs());
        assert_eq!((visited.here, visited.named), (0, 2));
        let stuck = FRESH | STATE_DOWNLOAD_PENDING;
        assert_eq!(visited.missing, [(1, stuck), (2, stuck)]);
        assert!((83..=86).contains(&visited.took.as_secs()), "{visited}");
        let said = visited.to_string();
        assert!(said.starts_with("0 of 2 here, 2 asked for by name, missing 1=41,2=41, 8"));
    }

    #[test]
    fn a_visit_ends_when_its_time_is_over_though_steam_goes_on() {
        let mut steam = MadeUp::default();
        for second in 0..400 {
            let moves: Happens = Box::new(move |steam: &mut MadeUp| {
                let other = match second % 2 {
                    0 => 0,
                    _ => STATE_DOWNLOADING,
                };
                steam.states.insert(1, FRESH | other);
            });
            steam.happens.push((Duration::from_secs(second), moves));
        }
        let visited = long_visit(&mut steam, Action::Subscribe, &[1]).unwrap();
        assert!((300..=305).contains(&visited.took.as_secs()), "{visited}");
        assert_eq!(visited.named, 0, "Steam was at it all along");
        assert_eq!(visited.missing.len(), 1);
    }

    #[test]
    fn a_mod_subscribed_to_before_is_only_waited_for_and_a_refused_one_is_told() {
        let mut steam = MadeUp {
            brings_after: Some(Duration::from_secs(2)),
            refuses: vec![3],
            ..MadeUp::default()
        };
        steam.states.insert(1, FRESH);
        let there: Happens = Box::new(|steam: &mut MadeUp| {
            steam.states.insert(1, HERE);
        });
        steam.happens.push((Duration::from_secs(6), there));
        let refused = long_visit(&mut steam, Action::Subscribe, &[1, 2, 3]).unwrap_err();
        assert_eq!(steam.said(), ["subscribe 2", "subscribe 3"]);
        let said = refused.to_string();
        assert!(
            said.contains("3: Steam refused it, access denied (15)"),
            "{said}"
        );
        assert!(!said.contains("2:"), "{said}");
        assert_eq!((steam.states[&1], steam.states[&2]), (HERE, HERE));
        assert!(
            steam.now < Duration::from_secs(10),
            "it does not wait for 3"
        );
    }

    #[test]
    fn an_update_steam_knows_of_is_left_to_it_and_the_others_are_asked_for_by_name() {
        let mut steam = MadeUp {
            brings_after: Some(Duration::from_secs(4)),
            ..MadeUp::default()
        };
        steam
            .states
            .extend([(1, HERE), (2, HERE | STATE_NEEDS_UPDATE), (3, HERE)]);
        let there: Happens = Box::new(|steam: &mut MadeUp| {
            steam.states.insert(2, HERE);
        });
        steam.happens.push((Duration::from_secs(12), there));
        let visited = long_visit(&mut steam, Action::Download, &[1, 2, 3]).unwrap();
        assert_eq!(steam.said(), ["fetch 1", "fetch 3"]);
        assert_eq!((visited.here, visited.of), (3, 3));

        let mut steam = MadeUp {
            refuses: vec![1, 2],
            ..MadeUp::default()
        };
        steam.states.extend([(1, HERE), (2, HERE)]);
        assert!(long_visit(&mut steam, Action::Download, &[1, 2]).is_err());
    }

    #[test]
    fn a_mod_is_unsubscribed_from_with_nothing_waited_for() {
        let mut steam = MadeUp::default();
        steam.states.insert(7, HERE);
        let visited = long_visit(&mut steam, Action::Unsubscribe, &[7]).unwrap();
        assert_eq!(steam.said(), ["unsubscribe 7"]);
        assert_eq!(visited.to_string(), "4 s");
    }

    #[test]
    fn answers_are_waited_for_while_they_come_and_what_steam_did_is_told_though_one_stays_out() {
        let at = Duration::from_secs;
        let mut steam = MadeUp {
            answers_at: [(1, at(10)), (2, at(18)), (3, at(26))].into(),
            ..MadeUp::default()
        };
        let mut done = Vec::new();
        let asked = &[1, 2, 3];
        let visited = visit(&mut steam, Action::Unsubscribe, asked, LONG, |id| {
            done.push(id)
        });
        assert_eq!(visited.unwrap().took.as_secs(), 27);
        assert_eq!(done, [1, 2, 3]);

        let mut steam = MadeUp {
            answers_at: [(1, at(10)), (2, Duration::MAX)].into(),
            refuses: vec![2],
            ..MadeUp::default()
        };
        steam.states.extend([(1, HERE), (2, HERE)]);
        let mut done = Vec::new();
        let visited = visit(&mut steam, Action::Unsubscribe, &[1, 2], LONG, |id| {
            done.push(id)
        });
        let said = visited.unwrap_err().to_string();
        assert!(said.contains("2: Steam did not confirm it"), "{said}");
        assert_eq!(done, [1]);
        assert_eq!(steam.now.as_secs(), 21);
    }

    #[test]
    fn steam_s_answer_has_the_size_of_its_platform() {
        let size = std::mem::size_of::<Answer>();
        assert_eq!(size, if cfg!(windows) { 16 } else { 12 });
    }

    #[test]
    fn the_library_is_found_in_the_game_s_plugins() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(library(tmp.path()), None);
        let plugins = tmp.path().join("RimWorldLinux_Data/Plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("libsteam_api.so"), "").unwrap();
        assert_eq!(library(tmp.path()), Some(plugins.join("libsteam_api.so")));
    }

    #[test]
    fn steam_s_own_copy_of_the_game_lends_its_library_before_the_copy_played() {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = |game: &str| {
            let at = tmp
                .path()
                .join(game)
                .join("RimWorldWin64_Data/Plugins/x86_64");
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("steam_api64.dll"), "").unwrap();
            at.join("steam_api64.dll")
        };
        let (steam, played) = (plugins("steam"), plugins("desktop"));
        let mut paths = crate::rimworld::paths::Paths {
            game: Some(tmp.path().join("desktop")),
            steam_game: Some(tmp.path().join("steam")),
            ..Default::default()
        };
        assert_eq!(library_of(&paths), Some(steam));
        paths.steam_game = None;
        assert_eq!(library_of(&paths), Some(played));
        paths.game = None;
        assert_eq!(library_of(&paths), None);
    }

    #[test]
    fn the_library_is_found_inside_a_mac_application_deeper_than_the_walk_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let inside = tmp
            .path()
            .join("RimWorldMac.app/Contents/Plugins/steam_api.bundle/Contents/MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("libsteam_api.dylib"), "").unwrap();
        assert_eq!(library(tmp.path()), Some(inside.join("libsteam_api.dylib")));
    }

    #[test]
    fn steam_is_started_by_the_oldest_way_the_library_has() {
        let having = |names: &'static [&'static str]| {
            move |symbol: &[u8]| {
                names
                    .iter()
                    .any(|name| symbol == format!("{name}\0").as_bytes())
            }
        };
        let unity = having(&["SteamAPI_Init", "SteamAPI_InitSafe"]);
        assert_eq!(start_with(unity), Some(Start::Plain));
        let waylith = having(&[
            "SteamAPI_InitFlat",
            "SteamAPI_InitSafe",
            "SteamInternal_SteamAPI_Init",
        ]);
        assert_eq!(start_with(waylith), Some(Start::Flat));
        assert_eq!(
            start_with(having(&["SteamAPI_InitSafe"])),
            Some(Start::Safe)
        );
        assert_eq!(start_with(having(&["SteamInternal_SteamAPI_Init"])), None);
    }

    #[test]
    fn steam_s_message_is_read_up_to_its_end() {
        let mut message = [0u8; 1024];
        assert_eq!(said_by_steam(&message), None);
        message[..17].copy_from_slice(b"No appID found. \0");
        assert_eq!(said_by_steam(&message).as_deref(), Some("No appID found."));
        assert_eq!(said_by_steam(&[b'x'; 1024]), None);
    }

    #[test]
    #[ignore = "needs RimWorld installed; RIMSTACK_STEAM_LIBRARY names its Steam library"]
    fn real_library_has_what_is_called() {
        let file = match std::env::var_os("RIMSTACK_STEAM_LIBRARY") {
            Some(file) => std::path::PathBuf::from(file),
            None => {
                let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
                let paths = crate::rimworld::paths::detect(
                    &home,
                    &crate::rimworld::paths::Overrides::from_env(),
                );
                library_of(&paths).unwrap()
            }
        };
        // SAFETY: loading runs no Steam code; symbols are only looked up.
        let steam = unsafe { libloading::Library::new(&file).unwrap() };
        assert!(start_of(&steam).is_some());
        assert!(workshop_interface(&steam).is_some());
        assert!(interface(&steam, "SteamAPI_SteamUtils_v").is_some());
        assert!(interface(&steam, "SteamAPI_SteamUser_v").is_some());
        for name in [
            &b"SteamAPI_RunCallbacks\0"[..],
            b"SteamAPI_Shutdown\0",
            b"SteamAPI_ISteamUGC_SubscribeItem\0",
            b"SteamAPI_ISteamUGC_UnsubscribeItem\0",
            b"SteamAPI_ISteamUGC_DownloadItem\0",
            b"SteamAPI_ISteamUGC_GetItemState\0",
            b"SteamAPI_ISteamUGC_GetItemDownloadInfo\0",
            b"SteamAPI_ISteamUser_BLoggedOn\0",
            b"SteamAPI_ISteamUtils_IsAPICallCompleted\0",
            b"SteamAPI_ISteamUtils_GetAPICallResult\0",
        ] {
            // SAFETY: looked up, never called.
            assert!(unsafe { steam.get::<unsafe extern "C" fn()>(name).is_ok() });
        }
    }
}
