mod changed;
pub(super) mod coming;
mod commits;
mod copies;
pub mod list;
mod pack;
mod pane;
mod screen;
mod side;
mod tasks;
#[cfg(test)]
mod tests;

use super::page::Paging;
use super::text_field::TextField;
use super::theme::Theme;
use crate::changes::Changes;
use crate::jobs::Lane;
use crate::reports::SettingsReport;
use crate::workspace::changed::{NotesState, Only, SinceLaunch};
use crate::workspace::download_list::ListShown;
use crate::workspace::downloads::{Queue, Updates};
use crate::workspace::fetch::Asker;
use gpui::{AppContext, Context, Entity};
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::kept::settings::Switch;
use rimstack_core::mods::library::ModId;
use rimstack_core::sources::downloads::Replaceable;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(60);

/// A task waiting for the one before it: two would write the same SteamCMD folder.
struct Waiting {
    doing: String,
    updating: Option<ModId>,
    report_result: bool,
    work: Box<dyn FnOnce() -> crate::workspace::fetch::Done + Send>,
}

#[derive(Default)]
struct Tasks {
    running: bool,
    note: String,
    updating: Option<ModId>,
    cloning: Option<usize>,
    waiting: VecDeque<Waiting>,
}

struct Read {
    report: SettingsReport,
    replacements: Vec<Replaceable>,
    steamcmd: bool,
    list: ListShown,
}

const READS: Changes = Changes::SETTINGS
    .or(Changes::LANGUAGE)
    .or(Changes::FOLDERS)
    .or(Changes::LIBRARY)
    .or(Changes::COMMUNITY)
    .or(Changes::DOWNLOAD_LIST)
    .or(Changes::UPDATES)
    .or(Changes::LAUNCHES)
    .or(Changes::LOGS);

pub struct Downloads {
    demo: bool,
    /// The load order's mods its rules ask for that are not installed, as the Mods tab last told.
    needed: Rc<Vec<crate::workspace::load_order::ProblemSaid>>,
    report: Rc<SettingsReport>,
    updates: Updates,
    updates_busy: bool,
    /// The updates kept from the last check were read since RimStack started.
    updates_restored: bool,
    asked_of_steam: HashSet<String>,
    /// Workshop ids that have not come and that Play went on without: it does not wait for them
    /// again. Kept from one start of RimStack to the next.
    let_go: HashSet<String>,
    /// Play was pressed while updates were being looked for: Steam is asked for them as for the
    /// player.
    hurried: bool,
    /// Seconds since 1970 of the last time RimStack asked Steam for updates by itself.
    steam_asked_at: u64,
    /// Steam is being asked for updates by RimStack itself, and brings them.
    steam_asking: bool,
    /// Mods are about to be fetched from Git or with SteamCMD: their tasks are not queued yet.
    applying: bool,
    /// Why Steam did not take RimStack's own last ask for updates.
    steam_refused: Option<Sentence>,
    /// Why Steam's last download came to nothing, in its own words.
    steam_stuck: Option<String>,
    tried: u64,
    looked_up: Result<Queue, Error>,
    queue_busy: bool,
    pasted: Entity<TextField>,
    changed: SinceLaunch,
    fetched: std::sync::Arc<rimstack_core::sources::changes::ChangeNotes>,
    since_only: Only,
    since_reading: Lane,
    reading: Lane,
    notes_busy: bool,
    notes_state: Option<NotesState>,
    replacements: Vec<Replaceable>,
    steamcmd: bool,
    list: Rc<ListShown>,
    list_view: Entity<list::DownloadList>,
    tasks: Tasks,
    commits: commits::Opened,
    inactive_open: bool,
    since_open: bool,
    installed_open: bool,
    /// The cards folded against how they start, by their key.
    folded: HashSet<&'static str>,
    paging: Paging,
    side_paging: Paging,
    side: super::divider::SidePane,
    /// The changed mods' list, reached by Tab: the row its arrows are on, and where each row was
    /// last drawn, to scroll the one reached into view.
    changed_keys: gpui::FocusHandle,
    changed_at: usize,
    changed_drawn: Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
    pack: pack::PackCard,
}

/// The button under a list cut at `first`: the rest, or back to `first` once `open`.
fn more(
    id: impl Into<gpui::ElementId>,
    open: bool,
    total: usize,
    first: usize,
    cx: &mut Context<Downloads>,
    toggle: impl Fn(&mut Downloads, &mut Context<Downloads>) + 'static,
) -> gpui::AnyElement {
    use gpui::{IntoElement, ParentElement, Styled};
    let said = match open {
        true => crate::words::put(&rimstack_core::say!("Show {}", first)),
        false => crate::words::put(&rimstack_core::say!("{} more", total - first)),
    };
    let button =
        super::widgets::Btn::new(id, said).on_click(cx.listener(move |d, _, _, cx| toggle(d, cx)));
    gpui::div().flex().child(button).into_any_element()
}

fn to_get(
    overview: &Option<Rc<crate::workspace::load_order::Overview>>,
) -> Vec<crate::workspace::load_order::ProblemSaid> {
    overview
        .as_ref()
        .map(|o| o.to_get.clone())
        .unwrap_or_default()
}

impl Downloads {
    fn tell_listed(&self, cx: &mut Context<Self>) {
        let fresh = super::listed::Listed {
            list: self.list.clone(),
            local_mods: self.report.local_mods.clone().unwrap_or_default(),
            steamcmd: self.steamcmd,
            notes: self.fetched.clone(),
            notes_busy: self.notes_busy,
            notes_label: self.ask_steam_label(),
        };
        super::listed::change(cx, fresh);
    }
}

impl Downloads {
    pub fn new(demo: bool, cx: &mut Context<Self>) -> Self {
        let theme = cx.global::<Theme>().clone();
        let pasted = cx.new(|cx| TextField::new(theme.body(), cx));
        cx.observe(&pasted, |_, _, cx| cx.notify()).detach();
        cx.subscribe(
            &pasted,
            |downloads, _, _: &super::text_field::Entered, cx| downloads.look_up(cx),
        )
        .detach();
        let order = super::order::order(cx);
        cx.observe(&order, |downloads, order, cx| {
            let needed = to_get(&order.read(cx).overview);
            if *downloads.needed != needed {
                downloads.needed = Rc::new(needed);
                cx.notify();
            }
        })
        .detach();
        cx.observe_self(|downloads, cx| downloads.tell_listed(cx))
            .detach();
        let reduce = theme.appearance.reduce_motion;
        let mut downloads = Self {
            demo,
            needed: Rc::new(to_get(&super::order::read(cx).overview)),
            report: Rc::default(),
            updates: Updates::default(),
            updates_busy: false,
            updates_restored: false,
            asked_of_steam: HashSet::new(),
            let_go: super::app(cx).played_without(),
            hurried: false,
            steam_asked_at: 0,
            steam_asking: false,
            applying: false,
            steam_refused: None,
            steam_stuck: None,
            tried: 0,
            looked_up: Ok(Queue::default()),
            queue_busy: false,
            pasted,
            changed: SinceLaunch::default(),
            fetched: Default::default(),
            since_only: Only::All,
            since_reading: Lane::default(),
            notes_busy: false,
            notes_state: None,
            replacements: Vec::new(),
            steamcmd: false,
            list: Rc::default(),
            list_view: cx.new(|cx| list::DownloadList::new(false, cx)),
            reading: Lane::default(),
            tasks: Tasks::default(),
            commits: Default::default(),
            inactive_open: false,
            since_open: false,
            installed_open: false,
            folded: HashSet::new(),
            paging: Paging::new(reduce),
            side_paging: Paging::new(reduce),
            side: super::divider::SidePane::new("Downloads", demo, cx),
            changed_keys: cx.focus_handle().tab_stop(true),
            changed_at: 0,
            changed_drawn: Rc::default(),
            pack: pack::PackCard::new(&theme, cx),
        };
        downloads.read(cx);
        if !demo {
            downloads.start_pack(cx);
            downloads.hear(cx);
            downloads.heard(Changes::LIBRARY | Changes::SETTINGS, cx);
            downloads.keep_time(cx);
        }
        downloads
    }

    fn hear(&self, cx: &mut Context<Self>) {
        super::hear(cx, READS, Self::heard);
    }

    /// What Downloads shows of the `App` beside the updates and the changes, read off the
    /// window's thread: the library may still be being read. The demo shows no list and no
    /// SteamCMD.
    fn read(&mut self, cx: &mut Context<Self>) {
        let app = super::app(cx);
        self.reading.run(
            "downloads read",
            cx,
            move |_| Read {
                report: app.settings_report(),
                replacements: app.replaceable(),
                steamcmd: app.steamcmd().is_some(),
                list: app.list_shown(),
            },
            |downloads, read, cx| {
                downloads.report = Rc::new(read.report);
                downloads.replacements = read.replacements;
                downloads.steamcmd = read.steamcmd;
                downloads.list = Rc::new(read.list);
                downloads.ask_for_missing(cx);
                cx.notify();
            },
        );
    }

    fn heard(&mut self, changes: Changes, cx: &mut Context<Self>) {
        if changes.contains(Changes::SETTINGS) {
            self.tick(cx);
        }
        let read = Changes::SETTINGS
            | Changes::LANGUAGE
            | Changes::FOLDERS
            | Changes::LIBRARY
            | Changes::COMMUNITY
            | Changes::DOWNLOAD_LIST;
        if changes.contains(read) {
            self.read(cx);
        }
        if changes.contains(Changes::LIBRARY) {
            self.commits.clear();
        } else if changes.contains(Changes::UPDATES) {
            self.reread_commits(cx);
        }
        if changes.contains(Changes::LIBRARY | Changes::UPDATES) {
            self.restore_updates(cx);
        }
        if changes.contains(Changes::LIBRARY) {
            self.pack_disk_changed(cx);
        }
        if changes.contains(Changes::LIBRARY | Changes::UPDATES | Changes::LAUNCHES | Changes::LOGS)
        {
            self.read_since(cx);
        }
    }

    fn keep_time(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |downloads, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if downloads
                    .update(cx, |downloads, cx| downloads.tick(cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    fn by_itself(&self, cx: &Context<Self>) -> bool {
        super::app(cx).settings().switch(Switch::AutoUpdates)
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.pack_tick(cx);
        if !self.by_itself(cx) || self.updates_busy {
            return;
        }
        let every = super::app(cx).settings().update_every_minutes() * 60;
        let last = self.updates.checked.unwrap_or(0).max(self.tried);
        if crate::workspace::now_secs().saturating_sub(last) >= every {
            self.tried = crate::workspace::now_secs();
            self.check_updates(cx);
        }
    }

    fn restore_updates(&mut self, cx: &mut Context<Self>) {
        let app = super::app(cx);
        crate::jobs::run(
            "updates restore",
            cx,
            move || (app.kept_updates(), app.steam_problem()),
            |downloads, (kept, stuck), cx| {
                downloads.updates_restored = true;
                downloads.steam_stuck = stuck;
                let Some(mut kept) = kept.filter(|_| !downloads.updates_busy) else {
                    return;
                };
                if kept.checked == downloads.updates.checked {
                    kept.problem = downloads.updates.problem.clone();
                    kept.unreached = downloads.updates.unreached;
                }
                downloads.show_updates(kept, cx);
            },
        );
    }

    fn show_updates(&mut self, updates: Updates, cx: &mut Context<Self>) {
        let behind: HashSet<&String> = updates.items.iter().map(|row| &row.id).collect();
        self.asked_of_steam.retain(|id| behind.contains(id));
        // Until the pack was looked at nobody knows which of its mods are missing: only a mod that
        // is here, or was behind until now, has come for sure.
        if updates.checked.is_some() {
            let app = super::app(cx);
            let (missing, known) = (self.pack_missing(), self.pack_known());
            let was: HashSet<&String> = self.updates.items.iter().map(|row| &row.id).collect();
            let read = app.library_if_read();
            let here = |id: &String| match read.as_deref() {
                Some(Ok((library, _))) => library.installed.iter().any(|m| m.folder == *id),
                _ => false,
            };
            self.let_go.retain(|id| {
                let may_miss = !known && !was.contains(id) && !here(id);
                behind.contains(id) || missing.contains(id) || may_miss
            });
            app.keep_played_without(&self.let_go);
        }
        let active = updates.items.iter().filter(|row| row.active).count();
        self.updates = updates;
        super::counts::change(cx, |counts| counts.behind = active);
        cx.notify();
    }

    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.updates_busy || self.demo {
            return;
        }
        self.updates_busy = true;
        let app = super::app(cx);
        crate::jobs::run(
            "updates check",
            cx,
            move || {
                let checked = app.check_updates();
                app.publish(Changes::UPDATES);
                checked
            },
            |downloads, checked, cx| {
                downloads.updates_busy = false;
                let asker = match std::mem::take(&mut downloads.hurried) {
                    true => Asker::Player,
                    false => Asker::RimStack,
                };
                match checked {
                    Ok(updates) => {
                        downloads.show_updates(updates, cx);
                        if downloads.by_itself(cx) {
                            downloads.apply(asker, cx);
                        }
                    }
                    Err(problem) => {
                        let failed = Updates {
                            problem: Some(problem.sentence().clone()),
                            ..Updates::default()
                        };
                        downloads.show_updates(failed, cx);
                    }
                }
            },
        );
        cx.notify();
    }

    pub fn look_up(&mut self, cx: &mut Context<Self>) {
        let pasted = self.pasted.read(cx).text().trim().to_string();
        if self.queue_busy || self.demo || pasted.is_empty() {
            return;
        }
        self.queue_busy = true;
        let app = super::app(cx);
        crate::jobs::run(
            "look up",
            cx,
            move || app.look_up(&pasted),
            |downloads, looked_up, cx| {
                downloads.looked_up = looked_up;
                downloads.queue_busy = false;
                cx.notify();
            },
        );
        cx.notify();
    }

    fn read_since(&mut self, cx: &mut Context<Self>) {
        let app = super::app(cx);
        self.since_reading.run(
            "changed since launch",
            cx,
            move |_| {
                app.fetched_notes();
                app.since_launch()
            },
            |downloads, changed, cx| {
                downloads.fetched = super::app(cx).fetched_notes();
                let count = changed.items.len();
                downloads.changed = changed;
                super::counts::change(cx, |counts| counts.changed_since = count);
                cx.notify();
            },
        );
    }

    pub fn keep_setting(&mut self, name: &str, value: &str, cx: &mut Context<Self>) {
        if let Err(problem) = super::app(cx).keep_setting(name, value) {
            rimstack_core::problem!("{problem}");
        }
    }

    pub fn ignore_replacement(&mut self, id: Option<ModId>, cx: &mut Context<Self>) {
        if let Err(problem) = super::app(cx).ignore_replacement(id) {
            rimstack_core::problem!("{problem}");
        }
    }

    fn fold(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if !self.folded.remove(key) {
            self.folded.insert(key);
        }
        cx.notify();
    }

    fn is_folded(&self, key: &'static str, starts_folded: bool) -> bool {
        self.folded.contains(key) != starts_folded
    }

    fn needed(&self) -> Rc<Vec<crate::workspace::load_order::ProblemSaid>> {
        self.needed.clone()
    }
}
