use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Seconds since 1970.
    pub time: u64,
    pub text: String,
}

/// A mod's newest change notes, as its Workshop page gave them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Seconds since 1970.
    pub at: u64,
    pub notes: Vec<Note>,
}

impl Asked {
    fn failed(&self) -> bool {
        self.notes.iter().any(|note| note.time == 0)
    }

    /// Whether the page was read after the version of `updated` was published.
    pub fn knows(&self, updated: u64) -> bool {
        self.at >= updated && !self.failed()
    }
}

/// By Workshop id.
pub type ChangeNotes = BTreeMap<String, Asked>;

/// Empty without a file that can be read: the notes are fetched again.
pub fn read_notes(file: &Path) -> ChangeNotes {
    let Ok(packed) = std::fs::File::open(file) else {
        return ChangeNotes::default();
    };
    let mut text = String::new();
    let read = flate2::read::GzDecoder::new(packed).read_to_string(&mut text);
    let read = read.map_err(|e| e.to_string());
    let notes = read.and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()));
    notes.unwrap_or_else(|problem| {
        crate::problem!("{}: {problem}", file.display());
        ChangeNotes::default()
    })
}

/// Gzipped JSON, without the failures.
pub fn write_notes(notes: &ChangeNotes, file: &Path) -> Result<(), crate::base::error::Error> {
    let kept: BTreeMap<_, _> = notes.iter().filter(|(_, asked)| !asked.failed()).collect();
    let text =
        serde_json::to_vec(&kept).map_err(|e| crate::base::error::Error::format(e.to_string()))?;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let packed = gzip.write_all(&text).and_then(|()| gzip.finish());
    let packed = packed.map_err(|e| crate::base::error::Error::file(file, e))?;
    crate::base::atomic_file::write(file, packed)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtLaunch {
    pub time: u64,
    pub workshop: HashMap<String, u64>,
}

impl AtLaunch {
    pub fn read(file: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
    }

    pub fn write(&self, file: &Path) -> Result<(), crate::base::error::Error> {
        let text = serde_json::to_string(self)
            .map_err(|e| crate::base::error::Error::format(e.to_string()))?;
        crate::base::atomic_file::write(file, text)
    }

    /// A mod that was not installed at the start is not an update.
    pub fn updated(&self, now: &HashMap<String, u64>) -> Vec<(String, u64)> {
        let changed = |(id, was): (&String, &u64)| {
            let newer = now.get(id).is_some_and(|time| time != was);
            newer.then(|| (id.clone(), *was))
        };
        let mut found: Vec<(String, u64)> = self.workshop.iter().filter_map(changed).collect();
        found.sort();
        found
    }
}

/// Gives the newest note even when none is newer: notes can lag behind the files.
pub fn worth_showing(all: &[Note], was: u64) -> &[Note] {
    let newer = all.iter().take_while(|note| note.time > was).count();
    &all[..newer.max(1).min(all.len())]
}

/// Without a record, a mod published after `last` counts, with `last` as its earlier time.
/// None when neither is known.
pub fn since(
    record: Option<&AtLaunch>,
    last: Option<u64>,
    now: &HashMap<String, u64>,
) -> Option<(u64, Vec<(String, u64)>)> {
    if let Some(record) = record {
        return Some((record.time, record.updated(now)));
    }
    let last = last?;
    let mut published: Vec<(String, u64)> = now
        .iter()
        .filter(|(_, at)| **at > last)
        .map(|(id, _)| (id.clone(), last))
        .collect();
    published.sort();
    Some((last, published))
}

fn plain(html: &str) -> String {
    let broken = html
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n");
    let mut text = String::new();
    let mut in_tag = false;
    for c in broken.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    crate::base::markup::unescaped(&text).trim().to_string()
}

/// Changes are counted from the newer of the last launch from here and the game's log,
/// which a start from Steam also writes.
pub fn counted_from(launched: Option<u64>, logged: Option<u64>) -> Option<u64> {
    launched.max(logged)
}

/// Format: each entry is a `<p id="…">` whose id is the update's time, newest first.
pub fn steam_notes(page: &str) -> Vec<Note> {
    let mut notes = Vec::new();
    let mut rest = page;
    while let Some(at) = rest.find("<p id=\"") {
        rest = &rest[at + 7..];
        let Some((id, after)) = rest.split_once("\">") else {
            break;
        };
        let Some((body, _)) = after.split_once("</p>") else {
            break;
        };
        if let Ok(time) = id.parse() {
            notes.push(Note {
                time,
                text: plain(body),
            });
        }
    }
    notes
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotesProblem {
    Refused,
    Failed(String),
}

/// Only the id is sent.
pub fn fetch_steam_notes(workshop_id: &str) -> Result<Vec<Note>, NotesProblem> {
    let url = format!("https://steamcommunity.com/sharedfiles/filedetails/changelog/{workshop_id}");
    let failed = |e: ureq::Error| NotesProblem::Failed(format!("steamcommunity.com: {e}"));
    let agent = crate::base::web::community_agent();
    let mut answer = agent.get(&url).call().map_err(failed)?;
    let status = answer.status().as_u16();
    if status == 429 {
        return Err(NotesProblem::Refused);
    }
    if !(200..300).contains(&status) {
        return Err(NotesProblem::Failed(format!(
            "steamcommunity.com: {status}"
        )));
    }
    let page = answer.body_mut().read_to_string().map_err(failed)?;
    Ok(steam_notes(&page))
}

/// What was already written to the diagnostics: the notes are read again at each look, and a
/// checkout RimStack does not run Git in answers the same each time.
static SAID: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

fn first_time(said: &str) -> bool {
    use crate::base::locks::Held;
    SAID.held().insert(said.to_string())
}

pub fn git_notes(checkout: &Path, since: u64) -> Vec<Note> {
    match crate::sources::git::commits_since(checkout, since) {
        Ok(commits) => commits
            .into_iter()
            .map(|(time, text)| Note { time, text })
            .collect(),
        Err(problem) => {
            let said = format!("{}: {problem}", checkout.display());
            if problem.kind() != crate::base::error::Kind::Refused && first_time(&said) {
                crate::problem!("{said}");
            }
            Vec::new()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetching {
    Under {
        done: usize,
    },
    /// `resume` is seconds since 1970.
    Waiting {
        done: usize,
        resume: u64,
    },
    /// A failure comes as one note with time 0, its text the problem.
    Fetched {
        id: String,
        asked: Asked,
    },
    GaveUp {
        done: usize,
    },
}

/// Steam's site gives 20 of these pages in ten minutes, however far apart they are asked for, and
/// answers 429 to the rest; asking meanwhile does not prolong that (measured 2026-12-13). What was
/// asked for before this call is not known, so a refusal is tried again each minute.
pub fn fetch_notes(
    asked: &[String],
    most: usize,
    fetch: &dyn Fn(&str) -> Result<Vec<Note>, NotesProblem>,
    pause: &dyn Fn(std::time::Duration),
    now: &dyn Fn() -> u64,
    tell: &mut dyn FnMut(Fetching),
) {
    const WINDOW: u64 = 10 * 60 + 30;
    const AGAIN: u64 = 60;
    let mut done = 0;
    let mut began = now();
    let mut refused = false;
    tell(Fetching::Under { done });
    while let Some(id) = asked.get(done) {
        let notes = match fetch(id) {
            Ok(mut all) => {
                all.truncate(most);
                all
            }
            Err(NotesProblem::Refused) => {
                let resume = began + WINDOW;
                let left = resume.saturating_sub(now());
                if left == 0 {
                    tell(Fetching::GaveUp { done });
                    return;
                }
                if !std::mem::replace(&mut refused, true) {
                    tell(Fetching::Waiting { done, resume });
                }
                pause(std::time::Duration::from_secs(left.min(AGAIN)));
                continue;
            }
            Err(NotesProblem::Failed(problem)) => vec![Note {
                time: 0,
                text: problem,
            }],
        };
        if std::mem::take(&mut refused) {
            began = now();
        }
        done += 1;
        tell(Fetching::Fetched {
            id: id.clone(),
            asked: Asked { at: now(), notes },
        });
        tell(Fetching::Under { done });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_with_a_checkout_is_written_down_once_a_run() {
        let said = "/mods/a-checkout-written-once: not a Git checkout";
        assert!(first_time(said));
        assert!(!first_time(said));
        assert!(first_time("/mods/another-checkout: not a Git checkout"));
    }

    /// What is told of `asked`, with the time it ended at, from a site that gives `most` pages in
    /// each `window` seconds from 1,000 on, and fails on "offline".
    fn told_by_a_site(asked: &[&str], most: u32, window: u64) -> (Vec<Fetching>, u64) {
        use std::cell::Cell;
        let clock = Cell::new(1_000);
        let given = Cell::new((1_000, 0));
        let fetch = |id: &str| {
            let (from, count) = match given.get() {
                (from, _) if clock.get() >= from + window => (clock.get(), 0),
                going => going,
            };
            if count == most {
                return Err(NotesProblem::Refused);
            }
            given.set((from, count + 1));
            match id {
                "offline" => Err(NotesProblem::Failed("offline".into())),
                _ => Ok([30, 20, 10]
                    .map(|time| Note {
                        time,
                        text: id.into(),
                    })
                    .to_vec()),
            }
        };
        let pause = |d: std::time::Duration| clock.set(clock.get() + d.as_secs());
        let asked: Vec<String> = asked.iter().map(|id| id.to_string()).collect();
        let mut told = Vec::new();
        fetch_notes(&asked, 2, &fetch, &pause, &|| clock.get(), &mut |f| {
            if !matches!(f, Fetching::Under { .. }) {
                told.push(f);
            }
        });
        (told, clock.get())
    }

    #[test]
    fn notes_are_fetched_without_a_pause_and_one_failure_does_not_stop_the_rest() {
        let (told, ended) = told_by_a_site(&["offline", "1"], 20, 600);
        assert_eq!(ended, 1_000);
        let fetched = |id: &str, notes: &[(u64, &str)]| Fetching::Fetched {
            id: id.into(),
            asked: Asked {
                at: 1_000,
                notes: notes
                    .iter()
                    .map(|&(time, text)| Note {
                        time,
                        text: text.into(),
                    })
                    .collect(),
            },
        };
        assert_eq!(
            told,
            [
                fetched("offline", &[(0, "offline")]),
                fetched("1", &[(30, "1"), (20, "1")])
            ]
        );
    }

    #[test]
    fn a_refusal_is_waited_out_each_time_and_given_up_once_the_site_should_have_answered() {
        let waits = |told: &[Fetching]| -> Vec<(usize, u64)> {
            let waits = told.iter().filter_map(|f| match f {
                Fetching::Waiting { done, resume } => Some((*done, *resume)),
                _ => None,
            });
            waits.collect()
        };
        let (told, ended) = told_by_a_site(&["1", "2", "3", "4", "5"], 2, 600);
        assert_eq!(waits(&told), [(2, 1_630), (4, 2_230)]);
        assert_eq!((told.len(), ended), (7, 2_200));

        let (told, ended) = told_by_a_site(&["1", "2"], 1, 9_999);
        assert_eq!(told.last(), Some(&Fetching::GaveUp { done: 1 }));
        assert_eq!((waits(&told).len(), ended), (1, 1_630));
    }

    #[test]
    fn fetched_notes_are_kept_gzipped_without_the_failures() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("change-notes.json.gz");
        assert!(read_notes(&file).is_empty());
        let asked = |time, text: &str| Asked {
            at: 50,
            notes: vec![Note {
                time,
                text: text.into(),
            }],
        };
        let good = asked(30, &"Fixed a thing. ".repeat(100));
        let notes = ChangeNotes::from([
            ("1".to_string(), good.clone()),
            ("2".to_string(), asked(0, "offline")),
            (
                "3".to_string(),
                Asked {
                    at: 50,
                    notes: Vec::new(),
                },
            ),
        ]);
        write_notes(&notes, &file).unwrap();
        assert!(std::fs::metadata(&file).unwrap().len() < 300);
        let back = read_notes(&file);
        assert_eq!(back.keys().collect::<Vec<_>>(), ["1", "3"]);
        assert_eq!(back["1"], good);
        std::fs::write(&file, "not gzip").unwrap();
        assert!(read_notes(&file).is_empty());

        assert!(good.knows(50) && !good.knows(51));
        assert!(back["3"].knows(50) && !notes["2"].knows(50));
    }

    #[test]
    fn the_notes_after_the_version_on_disk_are_shown_or_else_the_newest() {
        let note = |time| Note {
            time,
            text: String::new(),
        };
        let all = [note(30), note(20), note(10)];
        assert_eq!(worth_showing(&all, 15), &all[..2]);
        assert_eq!(worth_showing(&all, 99), &all[..1]);
        assert_eq!(worth_showing(&[], 0), &[]);
    }

    #[test]
    fn changes_are_counted_from_the_record_or_failing_that_from_the_last_start() {
        let times = |pairs: &[(&str, u64)]| -> HashMap<String, u64> {
            pairs.iter().map(|(id, at)| (id.to_string(), *at)).collect()
        };
        let now = times(&[("1", 50), ("2", 90), ("3", 120)]);
        let record = AtLaunch {
            time: 100,
            workshop: times(&[("1", 50), ("2", 60)]),
        };
        assert_eq!(
            since(Some(&record), Some(999), &now),
            Some((100, vec![("2".to_string(), 60)]))
        );
        assert_eq!(
            since(None, Some(80), &now),
            Some((80, vec![("2".to_string(), 80), ("3".to_string(), 80)]))
        );
        assert_eq!(since(None, None, &now), None);
    }

    const PAGE: &str = r#"<div class="changelog headline">Update: 12 Oct @ 10:17am</div>
<p id="1791825433">v3.0.0<br><br>Adds RimWorld 1.7 support &amp; <b>more</b>.</p>
<div class="commentsLink changeLog">Discuss</div>
<div class="changelog headline">Update: 3 Sep, 2025 @ 8:49am</div>
<p id="1756914561">v2.4.2 persists the tweak values</p>
<p id="not-a-time">left out</p>"#;

    #[test]
    fn a_change_notes_page_gives_its_entries_newest_first_as_plain_text() {
        let notes = steam_notes(PAGE);
        assert_eq!(notes.len(), 2);
        assert_eq!(
            notes[0],
            Note {
                time: 1791825433,
                text: "v3.0.0\n\nAdds RimWorld 1.7 support & more.".to_string()
            }
        );
        assert_eq!(notes[1].text, "v2.4.2 persists the tweak values");
        assert!(steam_notes("<html>no notes</html>").is_empty());
        assert!(steam_notes("<p id=\"12").is_empty());
    }

    #[test]
    fn a_mod_is_updated_when_its_version_on_disk_is_another_one() {
        let times = |pairs: &[(&str, u64)]| {
            pairs
                .iter()
                .map(|(id, t)| (id.to_string(), *t))
                .collect::<HashMap<_, _>>()
        };
        let before = AtLaunch {
            time: 100,
            workshop: times(&[("1", 10), ("2", 20), ("3", 30)]),
        };
        let now = times(&[("1", 10), ("2", 25), ("4", 40)]);
        assert_eq!(before.updated(&now), [("2".to_string(), 20)]);
    }

    #[test]
    fn the_record_of_a_launch_is_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kept/at-launch.json");
        assert_eq!(AtLaunch::read(&file), None);
        let record = AtLaunch {
            time: 7,
            workshop: [("9".to_string(), 3)].into(),
        };
        record.write(&file).unwrap();
        assert_eq!(AtLaunch::read(&file), Some(record));
    }
}
