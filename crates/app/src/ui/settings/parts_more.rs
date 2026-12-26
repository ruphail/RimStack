use super::line::{Line, Row, group, path, under, words};
use super::parts::{act, said};
use super::{Part, Settings};
use crate::reports::ReleaseSaid;
use crate::ui::button::Btn;
use crate::ui::controls::{Choice, Toggle};
use crate::ui::field::Field;
use crate::ui::prompt::{self, Line as Asked, Question};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, label};
use crate::words::put;
use crate::workspace::logs::day;
use gpui::{Context, IntoElement, ParentElement, Styled, Window, div};
use rimstack_core::{say, say_n};

const ISSUES: &str = "https://github.com/TheForgotten69/RimStack/issues";
const KEY_PAGE: &str = "https://steamcommunity.com/dev/apikey";
const LOGS_KEPT: [usize; 5] = [0, 5, 10, 25, 50];

impl Settings {
    pub(super) fn sort_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
        rows: &mut Vec<Row>,
    ) {
        let c = &theme.colours;
        let report = self.report.clone();
        rows.push(Row::Group(Part::Sorting, put(&say!("Rules"))));
        let community = report.community_rules;
        rows.push(Row::Line(
            Line::new(
                Part::Sorting,
                "community-rules",
                put(&say!("Community rules")),
            )
            .changed(!community, |s, _, cx| s.keep("communityRules", "on", cx))
            .held(
                Toggle::new(
                    "community-rules-toggle",
                    community,
                    put(&say!("Community databases used by Sort")),
                )
                .on_flip(act(cx, |s, on: bool, _, cx| {
                    s.keep("communityRules", if on { "on" } else { "off" }, cx)
                })),
            )
            .filled(),
        ));
        let hints = report.file_hints;
        rows.push(Row::Line(
            Line::new(Part::Sorting, "file-hints", put(&say!("Patch and def hints")))
                .tip(put(&say!("References between mods can suggest a load order. RimWorld loads all defs before applying patches, so these hints are optional.")))
                .changed(!hints, |s, _, cx| s.keep("fileHints", "on", cx))
                .held(Choice::new("file-hints-choice", said(&[say!("Display only"), say!("Use for sorting")]), usize::from(hints)).within(Self::choice_room(theme, window)).title(put(&say!("Patch and def hints"))).on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep("fileHints", if at == 1 { "on" } else { "off" }, cx)
                })))
                .filled(),
        ));

        rows.push(Row::Group(Part::Sorting, put(&say!("Community databases"))));
        let overview = crate::ui::order::read(cx).overview;
        let (mods, time) = overview
            .as_ref()
            .map_or((None, None), |o| (o.community_mods, o.community_time));
        let downloaded = match mods {
            Some(n) if n > 0 => (
                c.ink,
                put(&say_n!(
                    n,
                    "{} mod, published {}",
                    "{} mods, published {}",
                    day(time.unwrap_or_default().max(0) as u64)
                )),
            ),
            _ => (c.ink3, put(&say!("Not downloaded · 49 MB"))),
        };
        let (busy, current) = (self.community_busy, self.community_current);
        let fetch = match (busy, current, mods.is_some_and(|n| n > 0)) {
            (true, _, _) => put(&say!("Downloading…")),
            (false, true, _) => put(&say!("Up to date")),
            (false, false, true) => put(&say!("Update")),
            (false, false, false) => put(&say!("Download")),
        };
        rows.push(Row::Line(
            Line::new(Part::Sorting, "downloaded", put(&say!("Downloaded")))
                .tip(put(&say!("Download the databases below from GitHub.")))
                .held(label(theme, theme.body(), downloaded.0, downloaded.1))
                .held(
                    Btn::new("community-download", fetch)
                        .icon(if current { "check" } else { "download" })
                        .enabled(!busy && !current)
                        .on_click(cx.listener(|s, _, _, cx| s.download_community(cx))),
                )
                .filled(),
        ));
        for (at, database) in self.databases.iter().enumerate() {
            let id = database.id;
            rows.push(Row::Line(
                Line::new(Part::Sorting, "database", database.name.to_string())
                    .held(
                        Toggle::new(("database", at), database.on, database.name)
                            .dimmed(database.waiting)
                            .when_silent(database.waiting)
                            .on_flip(act(cx, move |s, on: bool, _, cx| {
                                s.problem = crate::ui::app(cx)
                                    .use_database(id, on)
                                    .err()
                                    .map(|e| e.sentence().clone());
                                cx.notify();
                            })),
                    )
                    .held(words(theme, c.ink, put(&database.used_for)))
                    .when_held(
                        database.updated > 0,
                        label(theme, theme.small(), c.ink2, day(database.updated)),
                    ),
            ));
        }
        if let Some(problem) = &self.community_problem {
            rows.push(Row::Under(
                Part::Sorting,
                under(
                    theme,
                    c.err,
                    theme.body(),
                    put(&say!("Not updated: {}", problem.inside())),
                ),
            ));
        }

        if report.rimsort {
            rows.push(Row::Group(Part::Sorting, put(&say!("RimSort"))));
            rows.push(Row::Line(
                Line::new(
                    Part::Sorting,
                    "rimsort",
                    put(&say!("Your rules and tags in RimSort")),
                )
                .tip(put(&say!(
                    "Copy rules and tags from RimSort without changing its files."
                )))
                .held(
                    Btn::new("rimsort-import", put(&say!("Import")))
                        .icon("download")
                        .on_click(cx.listener(|_, _, _, cx| {
                            let app = crate::ui::app(cx);
                            crate::jobs::run(
                                "RimSort import",
                                cx,
                                move || app.import_rimsort(),
                                |s, said, cx| {
                                    s.said.rimsort = put(&said);
                                    cx.notify();
                                },
                            );
                        })),
                )
                .held(words(theme, c.ink2, self.said.rimsort.clone())),
            ));
        }

        rows.push(Row::Group(Part::Sorting, put(&say!("Game version"))));
        let game = report.game_version.clone().unwrap_or_default();
        let aside = !game.is_empty() && report.version_aside_for.as_deref() == Some(game.as_str());
        let current = if !report.version_warnings {
            2
        } else {
            usize::from(aside)
        };
        rows.push(Row::Line(
            Line::new(Part::Sorting, "version-warnings", put(&say!("Game version mismatch")))
                .tip(put(&say!("Hide warnings until the next RimWorld update or ignore individual mods from their menus.")))
                .changed(!report.version_warnings || aside, |s, _, cx| s.version_warnings(0, cx))
                .held(Choice::new("version-choice", said(&[say!("Warn"), say!("Ignore for this version"), say!("Ignore")]), current).within(Self::choice_room(theme, window)).title(put(&say!("Game version mismatch"))).on_pick(act(cx, |s, at: usize, _, cx| {
                    s.version_warnings(at as i32, cx)
                })))
                .filled(),
        ));
        let trusted = overview
            .as_ref()
            .map(|o| o.trusted.clone())
            .unwrap_or_default();
        if !trusted.is_empty() {
            rows.push(Row::Under(
                Part::Sorting,
                group(
                    theme,
                    put(&say!("Marked as working on RimWorld {}", game.clone())),
                ),
            ));
            for (at, named) in trusted.into_iter().enumerate() {
                let id = named.mod_id;
                let tone = if named.trouble { c.err } else { c.ink3 };
                let note = format!(
                    "{}{}",
                    if named.trouble { "! " } else { "" },
                    put(&named.note)
                );
                rows.push(Row::Under(
                    Part::Sorting,
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::GAP)
                        .h(theme.sized(28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .sized_text(theme, theme.body())
                                .text_color(c.ink)
                                .child(named.name),
                        )
                        .child(label(theme, theme.small(), tone, note))
                        .child(Btn::new(("untrust", at), put(&say!("Remove"))).on_click(
                            move |_, _, cx| {
                                if let Some(id) = id {
                                    crate::ui::navigate::go(
                                        crate::ui::navigate::Go::Distrust(id),
                                        cx,
                                    );
                                }
                            },
                        ))
                        .into_any_element(),
                ));
            }
        }
    }

    pub(super) fn key_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
        rows: &mut Vec<Row>,
    ) {
        let c = &theme.colours;
        let key = self.key_shown().unwrap_or_default();
        rows.push(Row::Line(Line::new(Part::Key, "key-adds", put(&say!("Workshop search"))).held(words(theme, c.ink, put(&say!("Search works without a key. A key adds collections, more mods by the same author, votes, screenshots and mature mods."))))));
        rows.push(Row::Line(Line::new(Part::Key, "key-private", put(&say!("Key security"))).held(words(theme, c.warn, put(&say!("Never share this key. Anyone with it can view and cancel your Steam trade offers. RimStack saves it in the system credential store."))))));
        rows.push(Row::Line(
            Line::new(Part::Key, "key-get", put(&say!("Get a key")))
                .tip(put(&say!("Sign in and enter any domain name.")))
                .held(
                    Btn::new("key-page", put(&say!("Open Steam key page")))
                        .icon("external-link")
                        .on_click(|_, _, cx| cx.open_url(KEY_PAGE)),
                )
                .filled(),
        ));
        let state = match (key.available, key.stored) {
            (true, true) => (c.ok, put(&say!("Key saved."))),
            (true, false) => (c.ink3, put(&say!("No key saved."))),
            (false, _) => (
                c.err,
                put(&say!("Credential store unavailable. Cannot save a key.")),
            ),
        };
        let mut yours = Line::new(Part::Key, "key-yours", put(&say!("Your key")))
            .held(words(theme, state.0, state.1));
        if key.stored {
            yours = yours.held(
                Btn::new("key-forget", put(&say!("Remove saved key")))
                    .enabled(!key.checking)
                    .on_click(cx.listener(|s, _, _, cx| s.forget_key(cx))),
            );
        }
        rows.push(Row::Line(yours));
        if key.available {
            let typed = !self.fields.key.read(cx).text().is_empty();
            let field = Field {
                id: "key-field",
                text: &self.fields.key,
                icon: "",
                placeholder: put(&say!("Steam Web API key")),
                found: None,
                keys: None,
            };
            rows.push(Row::Line(
                Line::new(Part::Key, "key-type", put(&say!("Type a key")))
                    .held(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field.render(theme, window, cx)),
                    )
                    .held(
                        Btn::new("key-check", put(&say!("Check and keep")))
                            .primary()
                            .enabled(typed && !key.checking)
                            .on_click(cx.listener(|s, _, _, cx| s.check_key(cx))),
                    ),
            ));
        }
        if key.checking {
            rows.push(Row::Under(
                Part::Key,
                under(
                    theme,
                    c.ink3,
                    theme.small(),
                    put(&say!("Contacting Steam…")),
                ),
            ));
        }
        if let Some(note) = &key.note {
            rows.push(Row::Under(
                Part::Key,
                under(theme, c.err, theme.body(), put(note)),
            ));
        }
        let mature = self.report.show_mature;
        rows.push(Row::Line(
            Line::new(Part::Key, "mature", put(&say!("Show mature mods")))
                .tip(put(&say!(
                    "Requires a Steam key to identify mature content."
                )))
                .changed(mature, |s, _, cx| s.keep("showMature", "off", cx))
                .held(
                    Toggle::new("mature-toggle", mature, put(&say!("Show mature mods"))).on_flip(
                        act(cx, |s, on: bool, _, cx| {
                            s.keep("showMature", if on { "on" } else { "off" }, cx)
                        }),
                    ),
                )
                .filled(),
        ));
    }

    pub(super) fn rimstack_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
        rows: &mut Vec<Row>,
    ) {
        let c = &theme.colours;
        let report = self.report.clone();
        rows.push(Row::Group(Part::RimStack, put(&say!("Troubleshooting"))));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "verify", put(&say!("Game files")))
                .tip(put(&say!("Steam replaces missing or modified game files.")))
                .held(
                    Btn::new("verify-steam", put(&say!("Verify with Steam"))).on_click(
                        |_, _, cx| {
                            cx.open_url(&format!(
                                "steam://validate/{}",
                                rimstack_core::rimworld::paths::APP_ID
                            ))
                        },
                    ),
                )
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "mod-settings", put(&say!("Mod settings")))
                .tip(put(&say!("Move Mod_*.xml files from Config to a dated backup in the RimStack data folder. Mods will use default settings.")))
                .held(Btn::new("mod-settings-aside", put(&say!("Set aside…"))).danger().on_click(cx.listener(|s, _, window, cx| s.ask_mod_settings_aside(window, cx))))
                .held(div().flex_1().min_w_0().child(label(theme, theme.body(), c.ink2, self.said.mod_settings.clone()))),
        ));

        rows.push(Row::Group(Part::RimStack, put(&say!("Load order"))));
        let backup = report.backup.is_some();
        rows.push(Row::Line(
            Line::new(Part::RimStack, "original-list", put(&say!("Original load order")))
                .tip(put(&say!("Restore ModsConfig.xml.rimstack-original from before your first save. Click Save to apply it.")))
                .held(Btn::new("use-original", put(&say!("Use"))).enabled(backup).on_click(cx.listener(|_, _, _, cx| {
                    if let Some(ids) = crate::ui::app(cx).original_list() {
                        crate::ui::navigate::go(crate::ui::navigate::Go::UseList(ids), cx);
                    }
                })))
                .when_held(!backup, label(theme, theme.body(), c.ink3, put(&say!("None yet"))))
                .filled(),
        ));

        rows.push(Row::Group(Part::RimStack, put(&say!("Files"))));
        let kept = LOGS_KEPT
            .iter()
            .position(|n| *n == report.logs_kept)
            .unwrap_or(0);
        let mut options = said(&[say!("None")]);
        options.extend(LOGS_KEPT[1..].iter().map(|n| n.to_string().into()));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "logs-kept", put(&say!("Logs kept")))
                .tip(put(&say!("RimWorld keeps two logs. RimStack saves a copy after each session and removes the oldest first.")))
                .changed(report.logs_kept != 10, |s, _, cx| s.keep("logsKept", "10", cx))
                .held(Choice::new("logs-kept-choice", options, kept).within(Self::choice_room(theme, window)).title(put(&say!("Logs kept"))).on_pick(act(cx, |s, at: usize, _, cx| s.keep("logsKept", &LOGS_KEPT[at].to_string(), cx))))
                .held(div().flex_1().min_w_0().child(label(theme, theme.small(), c.ink2, put(&say_n!(report.logs_kept_now, "{} saved", "{} saved"))))),
        ));
        let room = self.held_room(theme, window);
        rows.push(Row::Line(
            Line::new(Part::RimStack, "data-folder", put(&say!("Data folder"))).held(path(
                "data-path",
                report.data_folder.clone(),
                c.ink,
                room,
                Some(("folder-open", put(&say!("Open folder")))),
                theme,
                window,
            )),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "settings-file", put(&say!("Settings"))).held(path(
                "settings-path",
                report.settings_file.clone(),
                c.ink,
                room,
                None,
                theme,
                window,
            )),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "diagnostics", put(&say!("Diagnostics"))).held(path(
                "diagnostics-path",
                report.diagnostics_file.clone(),
                c.ink,
                room,
                Some(("scroll-text", put(&say!("Open file")))),
                theme,
                window,
            )),
        ));

        rows.push(Row::Group(Part::RimStack, put(&say!("About"))));
        let (newer, problem) = match &self.release {
            Some(ReleaseSaid::Newer { version, page }) => {
                (Some((version.clone(), page.clone())), None)
            }
            Some(ReleaseSaid::Failed { problem }) => (None, Some(put(problem))),
            Some(ReleaseSaid::Latest {}) => (None, Some(put(&say!("No updates available")))),
            None => (None, None),
        };
        let busy = self.release_busy;
        let failed = matches!(self.release, Some(ReleaseSaid::Failed { .. }));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "version", put(&say!("Version")))
                .held(label(theme, theme.body(), c.ink, report.version.clone()))
                .held(
                    Btn::new(
                        "look-now",
                        if busy {
                            put(&say!("Checking GitHub…"))
                        } else {
                            put(&say!("Check now"))
                        },
                    )
                    .enabled(!busy)
                    .on_click(cx.listener(|s, _, _, cx| s.check_release(cx))),
                )
                .when_held_some(newer, |(version, page)| {
                    Btn::new("get-newer", put(&say!("Get {}", version)))
                        .primary()
                        .icon("external-link")
                        .on_click(move |_, _, cx| cx.open_url(&page))
                        .into_any_element()
                })
                .held(div().flex_1().min_w_0().child(label(
                    theme,
                    theme.small(),
                    if failed { c.err } else { c.ink2 },
                    problem.unwrap_or_default(),
                ))),
        ));
        let self_check = report.self_check;
        rows.push(Row::Line(
            Line::new(
                Part::RimStack,
                "self-check",
                put(&say!("Check for updates at startup")),
            )
            .tip(put(&say!(
                "Check GitHub at startup. Install updates manually."
            )))
            .changed(!self_check, |s, _, cx| s.keep("selfCheck", "on", cx))
            .held(
                Toggle::new(
                    "self-check-toggle",
                    self_check,
                    put(&say!("Check for updates at startup")),
                )
                .on_flip(act(cx, |s, on: bool, _, cx| {
                    s.keep("selfCheck", if on { "on" } else { "off" }, cx)
                })),
            )
            .filled(),
        ));
        let nightly = report.nightly_updates;
        rows.push(Row::Line(
            Line::new(Part::RimStack, "versions", put(&say!("Versions to look for")))
                .tip(put(&say!("Stable uses numbered releases. Nightly follows the main branch and may break. Nightly checks for commits since your build.")))
                .changed(nightly, |s, _, cx| s.keep("updates", "stable", cx))
                .held(Choice::new("versions-choice", said(&[say!("Stable"), say!("Nightly")]), usize::from(nightly)).within(Self::choice_room(theme, window)).title(put(&say!("Versions to look for"))).on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep("updates", ["stable", "nightly"][at], cx);
                    s.check_release(cx);
                })))
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "issues", put(&say!("Source and issues")))
                .held(
                    Btn::new("report-problem", put(&say!("Report a problem")))
                        .icon("external-link")
                        .tip(ISSUES)
                        .on_click(|_, _, cx| cx.open_url(ISSUES)),
                )
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "support", put(&say!("Support RimStack")))
                .held(
                    Btn::new("support-links", put(&say!("Donations and Discord")))
                        .icon("heart")
                        .icon_tone(c.err)
                        .opens(|below, window, cx| {
                            crate::ui::menu::open(below, crate::ui::support::menu(), window, cx)
                        }),
                )
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "licence", put(&say!("Licence"))).held(words(
                theme,
                c.ink,
                put(&say!("GNU General Public License, version 3 or later")),
            )),
        ));
        rows.push(Row::Line(
            Line::new(Part::RimStack, "icons", put(&say!("Icons"))).held(words(
                theme,
                c.ink,
                put(&say!("Lucide, ISC licence")),
            )),
        ));
    }

    fn version_warnings(&mut self, choice: i32, cx: &mut Context<Self>) {
        self.problem = crate::ui::app(cx)
            .version_warnings(choice)
            .err()
            .map(|e| e.sentence().clone());
        cx.notify();
    }

    fn ask_mod_settings_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let report = &self.report;
        let lines = vec![
            Asked::Text(put(&say!("Move all Mod_*.xml files from"))),
            Asked::Path(report.config_folder.clone().unwrap_or_default()),
            Asked::Text(put(&say!("to a dated mod-settings folder in"))),
            Asked::Path(report.data_folder.clone()),
            Asked::Text(put(&say!(
                "Mods will use default settings. Move the files back to restore yours."
            ))),
        ];
        let me = cx.entity().downgrade();
        let run = Box::new(move |_: &mut Window, cx: &mut gpui::App| {
            let _ = me.update(cx, |s, cx| {
                s.said.mod_settings = put(&crate::ui::app(cx).set_mod_settings_aside());
                cx.notify();
            });
        });
        let question = Question {
            title: put(&say!("Set aside mod settings")),
            lines,
            label: put(&say!("Set aside")),
            danger: false,
            run,
        };
        prompt::ask(question, window, cx);
    }
}

impl Line {
    fn when_held(self, shown: bool, held: impl IntoElement) -> Self {
        match shown {
            true => self.held(held),
            false => self,
        }
    }

    fn when_held_some<T>(self, value: Option<T>, held: impl FnOnce(T) -> gpui::AnyElement) -> Self {
        match value {
            Some(value) => self.held(held(value)),
            None => self,
        }
    }
}

trait Silent {
    fn when_silent(self, silent: bool) -> Self;
}

impl Silent for Toggle {
    fn when_silent(self, silent: bool) -> Self {
        if silent { self.silent() } else { self }
    }
}
