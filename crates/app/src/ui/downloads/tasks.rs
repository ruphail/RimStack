//! What Downloads asks of Steam, SteamCMD and Git: one at a time, in the order asked, since two
//! would write the same SteamCMD folder. And the change notes, read from the Workshop.

use super::{Downloads, Waiting};
use crate::ui::prompt::{self, Answer, Line, Question};
use crate::words::put;
use crate::workspace::changed::{MOST_ASKED, MOST_NOTES, NotesState, notes_wanted};
use crate::workspace::fetch::{Asker, Done, SteamAsk, UnsubscribeTarget};
use crate::workspace::now_secs;
use gpui::{Context, Window};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::library::ModId;
use rimstack_core::sources::changes::{self, Fetching};
use rimstack_core::sources::downloads::Behind;
use rimstack_core::{say, say_n};

/// Seconds between RimStack's own asks for updates. Steam updates its mods by itself about every
/// 45 minutes; asked by name it does so at once, and stops what it is downloading for that.
const ASK_FOR_UPDATES_EVERY: u64 = 30 * 60;

const COUNT_DOWN_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

impl Downloads {
    pub(super) fn task(
        &mut self,
        doing: Sentence,
        updating: Option<ModId>,
        work: impl FnOnce() -> Done + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.demo {
            return;
        }
        self.enqueue(
            Waiting {
                doing: put(&doing),
                updating,
                report_result: false,
                work: Box::new(work),
            },
            cx,
        );
    }

    fn enqueue(&mut self, waits: Waiting, cx: &mut Context<Self>) {
        match self.tasks.running {
            true => self.tasks.waiting.push_back(waits),
            false => self.start(waits, cx),
        }
    }

    fn start(&mut self, waits: Waiting, cx: &mut Context<Self>) {
        self.tasks.running = true;
        self.tasks.note = waits.doing;
        self.tasks.updating = waits.updating;
        let report_result = waits.report_result;
        crate::jobs::run(
            "download task",
            cx,
            waits.work,
            move |downloads, done, cx| {
                let failed = done.note.is_err();
                downloads.finish(done, cx);
                if report_result {
                    use crate::ui::notices::{self, Tone};
                    let tone = if failed { Tone::Err } else { Tone::Ok };
                    notices::say(downloads.tasks.note.clone(), tone, cx);
                }
                if let Some(next) = downloads.tasks.waiting.pop_front() {
                    downloads.start(next, cx);
                }
            },
        );
        cx.notify();
    }

    fn finish(&mut self, done: Done, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        if done.wrote {
            app.rescan_soon();
        }
        self.tasks.note = match done.note {
            Ok(did) => {
                let said = put(&did);
                app.note(did, String::new());
                said
            }
            Err(problem) => put(problem.sentence()),
        };
        self.steamcmd = app.steamcmd().is_some();
        self.tasks.updating = None;
        if self.tasks.cloning.take().is_some()
            && let Ok(queue) = &mut self.looked_up
        {
            rimstack_core::sources::downloads::recheck(&mut queue.repositories);
        }
        self.tasks.running = false;
        cx.notify();
    }

    fn ask_steam(&mut self, what: SteamAsk, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let app = crate::ui::app(cx);
        self.task(
            say!("Contacting Steam…"),
            None,
            move || match what {
                SteamAsk::Subscribe => app.subscribe(&ids),
                _ => app.ask_steam(what, &ids, Asker::Player),
            },
            cx,
        );
    }

    pub fn update_in_steam(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.updates.by_steam().map(|row| row.id.clone()).collect();
        self.asked_of_steam.extend(ids.iter().cloned());
        self.ask_steam(SteamAsk::Download, ids, cx);
    }

    /// What is behind is updated, each from where it came. By RimStack itself, or as the player
    /// waits to play: then Steam is opened wherever it is closed, and asked only for what Play
    /// waits for.
    pub(super) fn apply(&mut self, asker: Asker, cx: &mut Context<Self>) {
        // What is still behind then is asked for again.
        let due = now_secs().saturating_sub(self.steam_asked_at) >= ASK_FOR_UPDATES_EVERY;
        // With Steam out of reach at the last check Play waits for none.
        let reached = !self.updates.unreached;
        let awaited = |row: &&Behind| row.active && reached && !self.let_go.contains(&row.id);
        let wanted = |row: &&Behind| due && (asker == Asker::RimStack || awaited(row));
        let behind = self.updates.by_steam().filter(wanted);
        let ids: Vec<String> = behind.map(|row| row.id.clone()).collect();
        // What waits its turn already is not put in the queue once more.
        let queued = self.tasks.running || self.applying;
        let (copies, checkouts): (Vec<String>, Vec<ModId>) = match queued {
            true => Default::default(),
            false => {
                let copies = self.updates.copies_by_itself();
                let checkouts = self.updates.checkouts.iter();
                let checkouts = checkouts.filter(|c| c.due() && !c.workshop);
                (
                    copies.map(|row| row.id.clone()).collect(),
                    checkouts.map(|c| c.mod_id).collect(),
                )
            }
        };
        if ids.is_empty() && checkouts.is_empty() && copies.is_empty() {
            return;
        }
        let asks = !ids.is_empty();
        self.steam_asking |= asks;
        let fetches = !(checkouts.is_empty() && copies.is_empty());
        self.applying |= fetches;
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "updates applied",
            cx,
            move || app.game_running(),
            move |downloads, running, cx| {
                downloads.applying &= !fetches;
                // Nothing is fetched while the game runs: it would slow the game down, and the
                // next check after it closes asks again.
                if running {
                    downloads.steam_asking &= !asks;
                    return;
                }
                for id in checkouts {
                    downloads.update_from_git(id, cx);
                }
                downloads.update_copies(copies, cx);
                downloads.ask_for_updates(ids, asker, cx);
            },
        );
    }

    /// RimStack asks Steam for the mods that are behind, in a job of its own: it may last
    /// minutes, and nothing else has to wait for it.
    fn ask_for_updates(&mut self, ids: Vec<String>, asker: Asker, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.steam_asked_at = now_secs();
        let app = crate::ui::app(cx);
        crate::jobs::run(
            "updates asked of Steam",
            cx,
            move || (app.update_by_itself(&ids, asker), ids),
            |downloads, (took, ids), cx| {
                downloads.steam_asking = false;
                if took.is_ok() {
                    downloads.asked_of_steam.extend(ids);
                } else {
                    // The next check asks again.
                    downloads.steam_asked_at = 0;
                }
                downloads.steam_refused = took.err().map(|why| why.sentence().clone());
                cx.notify();
            },
        );
    }

    pub(super) fn answer(
        &self,
        run: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Answer {
        let me = cx.entity().downgrade();
        Box::new(move |_, cx| {
            let _ = me.update(cx, run);
        })
    }

    pub fn ask_install_steamcmd(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.report.steamcmd_folder.clone();
        let lines = vec![
            Line::Text(put(&say!("Download SteamCMD from Valve to"))),
            Line::Path(folder),
            Line::Text(put(&say!(
                "SteamCMD has its own home folder and settings here."
            ))),
        ];
        let title = put(&say!("Install SteamCMD"));
        let run = self.answer(Self::install_steamcmd, cx);
        prompt::ask(
            Question {
                title,
                lines,
                label: put(&say!("Install")),
                danger: false,
                run,
            },
            window,
            cx,
        );
    }

    pub fn ask_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Counted on the list itself: what is shown of it may be a moment behind.
        let count = crate::ui::app(cx).listed_ids().len();
        let folder = self.report.local_mods.clone().unwrap_or_default();
        let lines = vec![
            Line::Text(put(&say!("RimStack downloads each mod to the Mods folder"))),
            Line::Path(folder),
            Line::Text(put(&say!("Steam does not update mods installed this way."))),
        ];
        let title = put(&say_n!(
            count,
            "Download {} mod with SteamCMD",
            "Download {} mods with SteamCMD"
        ));
        let run = self.answer(Self::download_wanted, cx);
        prompt::ask(
            Question {
                title,
                lines,
                label: put(&say!("Download")),
                danger: false,
                run,
            },
            window,
            cx,
        );
    }

    pub fn ask_clone(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = self
            .looked_up
            .as_ref()
            .ok()
            .and_then(|queue| queue.repositories.get(at))
            .cloned()
        else {
            return;
        };
        let lines = vec![
            Line::Text(put(&say!("Clone from"))),
            Line::Path(repository.link),
            Line::Text(put(&say!("To"))),
            Line::Path(repository.into.unwrap_or_default()),
        ];
        let title = put(&say!("Clone {}", repository.name));
        let run = self.answer(move |d, cx| d.clone_repository(at, cx), cx);
        prompt::ask(
            Question {
                title,
                lines,
                label: put(&say!("Clone")),
                danger: false,
                run,
            },
            window,
            cx,
        );
    }

    pub fn ask_unsubscribe(
        &mut self,
        mod_id: ModId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = crate::ui::app(cx);
        let path = app.mod_path(mod_id).unwrap_or_default();
        let targets = app.unsubscribe_targets(&[mod_id]);
        let lines = vec![
            Line::Text(put(&say!(
                "Steam must be running. Unsubscribing deletes this mod folder."
            ))),
            Line::Path(path),
        ];
        let title = put(&say!("Unsubscribe from {}", name));
        let run = self.answer(move |d, cx| d.unsubscribe(targets, cx), cx);
        prompt::ask(
            Question {
                title,
                lines,
                label: put(&say!("Unsubscribe")),
                danger: true,
                run,
            },
            window,
            cx,
        );
    }

    pub fn subscribe_wanted(&mut self, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        let count = app.listed_ids().len();
        if count > 0 {
            self.task(
                say!("Subscribing to {} in Steam…", count),
                None,
                move || app.subscribe_listed(),
                cx,
            );
        }
    }

    pub fn download_wanted(&mut self, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        let count = app.listed_ids().len();
        if count > 0 {
            self.task(
                say!("Downloading {} with SteamCMD…", count),
                None,
                move || app.download_listed(),
                cx,
            );
        }
    }

    pub(crate) fn unsubscribe(&mut self, targets: Vec<UnsubscribeTarget>, cx: &mut Context<Self>) {
        if self.demo {
            return;
        }
        let app = crate::ui::app(cx);
        let batch = app.queue_unsubscribe(targets);
        if !batch.is_empty() {
            self.enqueue(
                Waiting {
                    doing: put(&say_n!(
                        batch.len(),
                        "Unsubscribing from {} mod…",
                        "Unsubscribing from {} mods…"
                    )),
                    updating: None,
                    report_result: true,
                    work: Box::new(move || app.unsubscribe(batch)),
                },
                cx,
            );
        }
    }

    pub fn subscribe(&mut self, workshop_id: String, cx: &mut Context<Self>) {
        self.ask_steam(SteamAsk::Subscribe, vec![workshop_id], cx);
    }

    pub fn redownload(&mut self, id: ModId, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        self.task(
            say!("Downloading again with SteamCMD…"),
            None,
            move || app.redownload(id),
            cx,
        );
    }

    pub fn update_from_git(&mut self, id: ModId, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        self.task(
            say!("Updating from Git…"),
            Some(id),
            move || app.update_checkout(id),
            cx,
        );
    }

    pub fn freeze(&mut self, id: ModId, commit: Option<String>, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        self.task(say!("Freezing…"), None, move || app.freeze(id, commit), cx);
    }

    pub fn follow_updates(&mut self, id: ModId, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        self.task(
            say!("Unfreezing…"),
            None,
            move || app.follow_updates(id),
            cx,
        );
    }

    pub fn clone_repository(&mut self, at: usize, cx: &mut Context<Self>) {
        let link = self
            .looked_up
            .as_ref()
            .ok()
            .and_then(|queue| queue.repositories.get(at))
            .map(|r| r.link.clone());
        let Some(link) = link else {
            return;
        };
        self.tasks.cloning = Some(at);
        let app = crate::ui::app(cx);
        self.task(
            say!("Cloning {}…", link.clone()),
            None,
            move || app.clone_repository(&link),
            cx,
        );
    }

    pub fn install_steamcmd(&mut self, cx: &mut Context<Self>) {
        let app = crate::ui::app(cx);
        self.task(
            say!("Installing SteamCMD…"),
            None,
            move || app.install_steamcmd(),
            cx,
        );
    }

    pub fn fetch_since_notes(&mut self, cx: &mut Context<Self>) {
        let mut asked = notes_wanted(&self.changed, &self.fetched);
        asked.truncate(MOST_ASKED);
        self.fetch_notes(asked, cx);
    }

    pub fn fetch_notes_of(
        &mut self,
        id: rimstack_core::mods::library::ModId,
        cx: &mut Context<Self>,
    ) {
        if let Some(workshop) = super::super::app(cx).workshop_id(id) {
            self.fetch_notes(vec![workshop], cx);
        }
    }

    /// The minutes left until `resume` are in the button's text.
    fn count_down(&self, resume: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |downloads, cx| {
            while now_secs() < resume {
                cx.background_executor().timer(COUNT_DOWN_EVERY).await;
                if downloads.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn fetch_notes(&mut self, asked: Vec<String>, cx: &mut Context<Self>) {
        if self.notes_busy || self.demo || asked.is_empty() {
            return;
        }
        self.notes_busy = true;
        let (tell, mut told) = futures::channel::mpsc::unbounded();
        let count = asked.len();
        let app = crate::ui::app(cx);
        crate::jobs::spawn("change notes", move || {
            let mut said = |fetching| {
                if let Fetching::Fetched { id, asked } = &fetching {
                    app.keep_fetched_notes(id.clone(), asked.clone());
                }
                let _ = tell.unbounded_send(Some(fetching));
            };
            changes::fetch_notes(
                &asked,
                MOST_NOTES,
                &changes::fetch_steam_notes,
                &std::thread::sleep,
                &now_secs,
                &mut said,
            );
            let _ = tell.unbounded_send(None);
        });
        cx.spawn(async move |downloads, cx| {
            use futures::StreamExt;
            while let Some(heard) = told.next().await {
                let going = downloads.update(cx, |downloads, cx| {
                    let state = |done, resume, refused| NotesState {
                        done,
                        asked: count,
                        resume,
                        refused,
                    };
                    match heard {
                        Some(Fetching::Under { done }) => {
                            downloads.notes_state = Some(state(done, 0, false))
                        }
                        Some(Fetching::Waiting { done, resume }) => {
                            downloads.notes_state = Some(state(done, resume, false));
                            downloads.count_down(resume, cx);
                        }
                        Some(Fetching::GaveUp { done }) => {
                            downloads.notes_state = Some(state(done, 0, true));
                            crate::ui::notices::say(
                                put(&say_n!(
                                    count,
                                    "Requested change notes for {} mod. Steam returned notes for {} after retries.",
                                    "Requested change notes for {} mods. Steam returned notes for {} after retries.",
                                    done
                                )),
                                crate::ui::notices::Tone::Err,
                                cx,
                            );
                        }
                        Some(Fetching::Fetched { .. }) => {
                            downloads.fetched = crate::ui::app(cx).fetched_notes();
                        }
                        None => downloads.notes_busy = false,
                    }
                    cx.notify();
                });
                if going.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }
}
