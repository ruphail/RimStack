use super::paths::{self, APP_ID};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Steam keeps appending to the file and only clears it when it restarts; a game's start
/// and end are the last lines it wrote for it.
const TAIL: u64 = 256 * 1024;

/// Steam's own record of the games it started, in `logs/gameprocess_log.txt`: the game is
/// running from `AppID 294100 adding PID … as a tracked process` until
/// `Remove 294100 from running list`.
pub fn game_running(home: &Path) -> bool {
    paths::steam_folders(home)
        .iter()
        .filter_map(|steam| tail(&steam.join("logs/gameprocess_log.txt")))
        .any(|text| running_in(&text))
}

/// What Steam's record of its downloads says of the game's, its mods among them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Downloads {
    /// Steam is downloading, or putting in place what it downloaded. A Steam that ended while it
    /// was at it leaves this said until it starts again: whether it runs is another matter.
    pub at_work: bool,
    /// Why the last download came to nothing, in Steam's own English, with the file it stumbled
    /// over where it names one.
    pub problem: Option<String>,
}

/// From `logs/content_log.txt`, where Steam writes each step of its downloads.
pub fn downloads(home: &Path) -> Downloads {
    let logs = paths::steam_folders(home);
    let mut read = logs
        .iter()
        .filter_map(|steam| tail(&steam.join("logs/content_log.txt")));
    read.next()
        .map(|text| downloads_in(&text))
        .unwrap_or_default()
}

/// The lines of `text` that say `said`, the newest first.
fn newest<'a>(text: &'a str, said: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines().rev().filter(move |line| line.contains(said))
}

fn downloads_in(text: &str) -> Downloads {
    let changed = format!("AppID {APP_ID} state changed : ");
    let finished = format!("AppID {APP_ID} scheduler finished : ");
    let canceled = format!("AppID {APP_ID} update canceled : ");
    let at_work = text.lines().rev().find_map(|line| {
        if line.contains(&changed) {
            Some(line.contains("Update Running"))
        } else if line.contains("] Client version: ") {
            // The first line Steam writes as it starts: what came before is over.
            Some(false)
        } else {
            None
        }
    });
    // Only what Steam wrote since it started tells why nothing comes now.
    let started = text.rfind("] Client version: ");
    let since = started.map_or(text, |at| &text[at..]);
    // `… : removed from schedule (result File locked, state 0x606)`. One that was only
    // interrupted goes on later, and tells nothing.
    let results = newest(since, &finished).filter_map(|line| {
        let (_, result) = line.split_once("(result ")?;
        Some(result.split_once(',')?.0.trim())
    });
    let mut told = results.filter(|result| *result != "Suspended");
    let result = told
        .next()
        .filter(|result| !matches!(*result, "No Error" | "OK"));
    let problem = result.map(|result| {
        let line = newest(since, &canceled).next();
        let line = line.filter(|line| line.contains(result));
        let file = line.and_then(|line| line.split('"').nth(1));
        match file {
            Some(file) => format!("{result} ({file})"),
            None => result.to_string(),
        }
    });
    Downloads {
        at_work: at_work.unwrap_or(false),
        problem,
    }
}

fn tail(file: &Path) -> Option<String> {
    let mut file = std::fs::File::open(file).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))
        .ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn running_in(text: &str) -> bool {
    let started = format!("AppID {APP_ID} adding PID ");
    let ended = format!("Remove {APP_ID} from running list");
    let last = text.lines().rev().find_map(|line| {
        if line.contains(&started) {
            Some(true)
        } else if line.contains(&ended) {
            Some(false)
        } else {
            None
        }
    });
    last.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str =
        "[2026-11-15 00:02:13] AppID 294100 adding PID 2639419 as a tracked process
[2026-11-15 00:02:13] SSGL: InternalUpdateClientGame indicates change to games list
[2026-11-15 00:02:14] SSGL: change [294100] LCT 1073852875->0
";
    const ENDED: &str =
        "[2026-11-15 00:02:16] AppID 294100 no longer tracking PID 2639419, exit code -1
[2026-11-15 00:02:16] Remove 294100 from running list
";

    #[test]
    fn the_last_start_or_end_steam_wrote_for_the_game_decides() {
        assert!(running_in(STARTED));
        assert!(!running_in(&format!("{STARTED}{ENDED}")));
        assert!(running_in(&format!("{STARTED}{ENDED}{STARTED}")));
        assert!(!running_in(""));
        let other = "[2026-11-15 00:03:00] AppID 730 adding PID 12 as a tracked process\n";
        assert!(!running_in(&format!("{STARTED}{ENDED}{other}")));
    }

    #[test]
    fn steam_is_at_work_from_the_start_of_a_download_to_its_end() {
        let queued = "[2026-12-25 17:16:59] AppID 294100 state changed : Fully Installed,Update Queued,App Running,\n";
        let running = "[2026-12-25 17:16:59] AppID 294100 state changed : Fully Installed,Update Queued,Update Running,App Running,
[2026-12-25 17:17:02] AppID 294100 Workshop update changed : Running Update,Downloading,Staging,\n";
        let finished = "[2026-12-25 17:17:03] AppID 294100 state changed : Fully Installed,App Running,
[2026-12-25 17:17:03] AppID 294100 scheduler finished : removed from schedule (result No Error, state 0x200c) \n";
        let other =
            "[2026-12-25 17:18:00] AppID 730 state changed : Update Queued,Update Running,\n";
        let at_work = |text: &str| downloads_in(text).at_work;
        assert!(!at_work("") && !at_work(queued));
        assert!(at_work(&format!("{queued}{running}")));
        assert!(!at_work(&format!("{queued}{running}{finished}{other}")));
        let anew = "[2026-12-25 17:20:00] Client version: 1797911173\n";
        assert!(!at_work(&format!("{queued}{running}{anew}")), "it ended");
        assert!(at_work(&format!("{queued}{running}{anew}{running}")));
        assert_eq!(downloads_in(finished), Downloads::default());
    }

    /// As from Dec 16 to 22, while another program held a file of the game's.
    #[test]
    fn why_a_download_came_to_nothing_is_told_until_one_is_done_or_steam_starts_again() {
        let locked = "[2026-12-21 17:03:11] AppID 294100 update canceled : File commit failed: failed to move out file (File locked) \"C:\\Steam\\steamapps\\common\\RimWorld\\Assets.zip\"
[2026-12-21 17:03:11] AppID 294100 scheduler finished : removed from schedule (result File locked, state 0x606) \n";
        let interrupted = "[2026-12-21 17:03:20] AppID 294100 update canceled : Disabled (Suspended)
[2026-12-21 17:03:20] AppID 294100 scheduler finished : staying in schedule (result Suspended, state 0x240e) \n";
        let done = "[2026-12-22 09:24:03] AppID 294100 scheduler finished : removed from schedule (result No Error, state 0xc) \n";
        let offline = "[2026-12-22 10:00:00] AppID 294100 scheduler finished : removed from schedule (result No connection, state 0xc) \n";
        let problem = |text: &str| downloads_in(text).problem;
        let named = "File locked (C:\\Steam\\steamapps\\common\\RimWorld\\Assets.zip)";
        assert_eq!(problem(locked).as_deref(), Some(named));
        let after = format!("{locked}{interrupted}");
        assert_eq!(problem(&after), Some("File locked".to_string()));
        assert_eq!(problem(&format!("{after}{done}")), None);
        let offline = problem(&format!("{after}{done}{offline}"));
        assert_eq!(offline.as_deref(), Some("No connection"));
        let anew = "[2026-12-23 08:00:00] Client version: 1797911173\n";
        assert_eq!(problem(&format!("{locked}{anew}")), None);
        assert_eq!(problem(&format!("{anew}{locked}")).as_deref(), Some(named));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_game_started_by_steam_is_seen_from_its_log_in_the_home() {
        let tmp = tempfile::tempdir().unwrap();
        let logs = tmp.path().join(".local/share/Steam/logs");
        std::fs::create_dir_all(&logs).unwrap();
        assert!(!game_running(tmp.path()));
        let padding = "[2026-11-15 00:00:00] SSGL: change\n".repeat(20_000);
        std::fs::write(
            logs.join("gameprocess_log.txt"),
            format!("{padding}{STARTED}"),
        )
        .unwrap();
        assert!(game_running(tmp.path()));
        std::fs::write(
            logs.join("gameprocess_log.txt"),
            format!("{STARTED}{ENDED}"),
        )
        .unwrap();
        assert!(!game_running(tmp.path()));
    }
}
