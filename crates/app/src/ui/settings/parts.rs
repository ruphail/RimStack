use super::line::{Line, Row, path, words};
use super::{Part, Settings};
use crate::ui::button::{Btn, Chip};
use crate::ui::controls::{Choice, Slide, Toggle};
use crate::ui::menu::{self, Entry};
use crate::ui::theme::{Theme, ThemeName};
use crate::ui::widgets::label;
use crate::words::{count, put};
use gpui::{App, Context, ParentElement, SharedString, Styled, Window, div};
use rimstack_core::{say, say_n};

pub(super) fn act<T: 'static>(
    cx: &Context<Settings>,
    f: impl Fn(&mut Settings, T, &mut Window, &mut Context<Settings>) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let me = cx.entity().downgrade();
    move |value, window, cx| {
        let _ = me.update(cx, |settings, cx| f(settings, value, window, cx));
    }
}

pub(super) fn said(options: &[rimstack_core::base::sentence::Sentence]) -> Vec<SharedString> {
    options.iter().map(|o| put(o).into()).collect()
}

impl Settings {
    pub(super) fn game_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
        rows: &mut Vec<Row>,
    ) {
        let c = &theme.colours;
        let report = self.report.clone();
        rows.push(Row::Group(Part::Game, put(&say!("Folders"))));
        rows.push(Row::Note(
            Part::Game,
            put(&say!(
                "Clear a folder path to use the Steam location again."
            )),
        ));
        let version = report
            .game_version
            .as_ref()
            .map(|v| put(&say!("version {}", v.clone())))
            .unwrap_or_default();
        rows.push(Row::Line(self.folder(
            0,
            put(&say!("RimWorld")),
            version,
            theme,
            window,
            cx,
        )));
        rows.push(Row::Line(self.folder(
            1,
            put(&say!("Config and saves")),
            String::new(),
            theme,
            window,
            cx,
        )));
        rows.push(Row::Line(self.folder(
            2,
            put(&say!("Workshop mods")),
            String::new(),
            theme,
            window,
            cx,
        )));

        rows.push(Row::Group(Part::Game, put(&say!("Play"))));
        let options = said(&[say!("Through Steam"), say!("Direct")]);
        if report.sandboxed {
            rows.push(Row::Line(
                Line::new(Part::Game, "launch", put(&say!("Launch method")))
                    .tip(put(&say!(
                        "Play uses Steam to launch RimWorld outside the Flatpak sandbox."
                    )))
                    .held(label(theme, theme.body(), c.ink, options[0].clone())),
            ));
        } else {
            rows.push(Row::Line(
                Line::new(Part::Game, "launch", put(&say!("Launch method")))
                    .tip(put(&say!("Use Direct for a non-Steam installation.")))
                    .changed(report.launch_directly, |s, _, cx| {
                        s.keep("launch", "steam", cx)
                    })
                    .held(
                        Choice::new(
                            "launch-choice",
                            options,
                            usize::from(report.launch_directly),
                        )
                        .within(Self::choice_room(theme, window))
                        .title(put(&say!("Launch method")))
                        .on_pick(act(cx, |s, at: usize, _, cx| {
                            s.keep("launch", if at == 1 { "direct" } else { "steam" }, cx)
                        })),
                    )
                    .filled(),
            ));
        }
        let launch = crate::ui::field::Field {
            id: "launch-arguments",
            text: &self.fields.launch,
            icon: "",
            placeholder: put(&say!("None")),
            found: None,
            keys: None,
        };
        rows.push(Row::Line(
            Line::new(Part::Game, "launch-arguments", put(&say!("Launch arguments")))
                .tip(put(&say!("Steam launch options work here too, including -logfile, -popupwindow and -savedatafolder=…")))
                .changed(report.launch_arguments.as_deref().is_some_and(|a| !a.is_empty()), |s, _, cx| {
                    s.fields.launch.update(cx, |field, cx| field.set_text("", cx));
                    s.keep("launchArguments", "", cx);
                })
                .held(div().flex_1().min_w_0().child(launch.render(theme, window, cx))),
        ));
        let sorts = report.sort_before_play;
        rows.push(Row::Line(
            Line::new(Part::Game, "sort-before-play", put(&say!("Sort before playing")))
                .tip(put(&say!("Play sorts the load order and saves it before it starts RimWorld. With this off, Play tells you when sorting would move mods, and leaves it to you.")))
                .changed(!sorts, |s, _, cx| s.keep("sortBeforePlay", "", cx))
                .held(Toggle::new("sort-before-play-toggle", sorts, put(&say!("Sort before playing"))).on_flip(act(cx, |s, on: bool, _, cx| s.keep("sortBeforePlay", if on { "on" } else { "off" }, cx))))
                .filled(),
        ));

        rows.push(Row::Group(Part::Game, put(&say!("Load order"))));
        let file = report.mods_config.clone();
        let room = self.held_room(theme, window);
        rows.push(Row::Line(
            Line::new(Part::Game, "mods-config", put(&say!("File")))
                .tip(put(&say!("Save writes the active mod list here.")))
                .held(path(
                    "mods-config-path",
                    file.clone().unwrap_or_else(|| put(&say!("Not found"))),
                    if file.is_some() { c.ink } else { c.err },
                    room,
                    None,
                    theme,
                    window,
                )),
        ));
        let copies = match report.backup.is_some() {
            true => ".rimstack-backup, .rimstack-original".to_string(),
            false => put(&say!("None yet")),
        };
        rows.push(Row::Line(
            Line::new(Part::Game, "copies", put(&say!("Backups")))
                .tip(put(&say!("The backup holds the previous save. The original keeps the file from before your first save.")))
                .held(words(theme, if report.backup.is_some() { c.ink } else { c.ink3 }, copies)),
        ));

        rows.push(Row::Group(Part::Game, put(&say!("Updates"))));
        let auto = report.auto_updates;
        rows.push(Row::Line(
            Line::new(Part::Game, "auto-updates", put(&say!("Update automatically")))
                .tip(put(&say!("Update Workshop, SteamCMD and Git mods on schedule. Steam only receives Workshop IDs. Git skips mods with local changes and waits for the game to close.")))
                .changed(auto, |s, _, cx| s.keep("autoUpdates", "off", cx))
                .held(Toggle::new("auto-updates-toggle", auto, put(&say!("Update automatically"))).on_flip(act(cx, |s, on: bool, _, cx| s.keep("autoUpdates", if on { "on" } else { "off" }, cx))))
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::Game, "update-every", put(&say!("Frequency")))
                .tip(put(&say!("How often to check for updates.")))
                .changed(report.update_every_set, |s, _, cx| {
                    s.keep("updateEvery", "", cx)
                })
                .held(
                    Choice::new(
                        "update-every-choice",
                        said(&report.update_every),
                        report.update_every_at,
                    )
                    .within(Self::choice_room(theme, window))
                    .title(put(&say!("Frequency")))
                    .on_pick(act(cx, |s, at: usize, _, cx| s.keep_update_every(at, cx))),
                )
                .filled(),
        ));
        let follows = report.pack_applies;
        rows.push(Row::Line(
            Line::new(Part::Game, "pack-applies", put(&say!("Follow the modpack by itself")))
                .tip(put(&say!("While the game is closed, the changes the Modpack card ticks are made as soon as RimStack sees them: a new mod is subscribed to in Steam and joins the load order, a mod that left is taken out of it and unsubscribed from, and the load order is saved unless it holds unsaved changes of your own. A change the pack's author says is not safe mid-save waits on the card for you.")))
                .changed(!follows, |s, _, cx| s.keep("packApplies", "", cx))
                .held(Toggle::new("pack-applies-toggle", follows, put(&say!("Follow the modpack by itself"))).on_flip(act(cx, |s, on: bool, _, cx| s.keep("packApplies", if on { "on" } else { "off" }, cx))))
                .filled(),
        ));
        let git = match &report.git {
            Some(version) => (c.ink, put(&say!("Installed, version {}", version.clone()))),
            None => (
                c.err,
                put(&say!("Install Git to check and update cloned mods")),
            ),
        };
        rows.push(Row::Line(
            Line::new(Part::Game, "git", put(&say!("Git")))
                .tip(put(&say!(
                    "RimStack uses the local Git installation to update cloned mods."
                )))
                .held(words(theme, git.0, git.1)),
        ));
        let for_workshop = report.git_for_workshop;
        rows.push(Row::Line(
            Line::new(Part::Game, "git-for-workshop", put(&say!("Git for Workshop mods")))
                .tip(put(&say!("Check now uses Steam for Workshop mods and Git for local clones. Enable this to run git fetch in Workshop clones too.")))
                .changed(for_workshop, |s, _, cx| s.keep("gitForWorkshop", "off", cx))
                .held(Toggle::new("git-for-workshop-toggle", for_workshop, put(&say!("Git for Workshop mods"))).on_flip(act(cx, |s, on: bool, _, cx| s.keep("gitForWorkshop", if on { "on" } else { "off" }, cx))))
                .filled(),
        ));
    }

    pub(super) fn look_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
        rows: &mut Vec<Row>,
    ) {
        let c = &theme.colours;
        let look = theme.appearance.clone();
        let prefs = &self.prefs;
        let report = self.report.clone();
        rows.push(Row::Group(Part::Appearance, put(&say!("Window"))));
        let themes = [
            ThemeName::Rim,
            ThemeName::Dark,
            ThemeName::Oled,
            ThemeName::Light,
        ];
        let labels = said(&[say!("Rim"), say!("Dark"), say!("OLED"), say!("Light")]);
        let current = themes.iter().position(|t| *t == look.theme).unwrap_or(0);
        rows.push(Row::Line(
            Line::new(Part::Appearance, "theme", put(&say!("Theme")))
                .changed(look.theme != ThemeName::Rim, |s, _, cx| {
                    s.keep_look("theme", "rim", cx)
                })
                .held(
                    Choice::new("theme-choice", labels.clone(), current)
                        .within(Self::choice_room(theme, window))
                        .title(put(&say!("Theme")))
                        .on_pick(act(cx, move |s, at: usize, _, cx| {
                            s.keep_look("theme", themes[at].name(), cx)
                        })),
                )
                .filled(),
        ));

        let in_use = match report.language.is_some() {
            true => report.language_in_use.clone(),
            false => put(&say!("{} (system)", report.language_in_use.clone())),
        };
        let languages = self.languages.clone();
        let translated = crate::words::translated();
        let language = Line::new(Part::Appearance, "language", put(&say!("Language")))
            .tip(put(&say!("Edit translations to override the defaults. Leave a field blank to keep its original text.")))
            .held(Btn::new("language-menu", in_use).opens(act(cx, move |_, at: gpui::Bounds<gpui::Pixels>, window, cx| {
                let me = cx.entity().downgrade();
                let pick = |name: String| {
                    let me = me.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = me.update(cx, |s, cx| s.use_language(&name, cx));
                    }
                };
                let mut entries: Vec<Entry> = vec![Entry::item(put(&say!("System language")), pick(String::new())).into()];
                entries.extend(languages.iter().map(|name| Entry::item(name.clone(), pick(name.clone())).into()));
                menu::open(at, entries, window, cx);
            })));
        let language = match report.english {
            true => language,
            false => language.held(
                Chip::new(match translated > 0 {
                    true => put(&say!("{} texts translated", count(translated))),
                    false => put(&say!("Not translated yet")),
                })
                .tone(if translated > 0 { c.ink2 } else { c.warn }),
            ),
        };
        rows.push(Row::Line(
            language
                .held(
                    Btn::new("edit-translations", put(&say!("Edit translations")))
                        .icon("external-link")
                        .tip(put(&say!("Save the file to apply your changes.")))
                        .on_click(cx.listener(|s, _, _, cx| s.start_language(cx))),
                )
                .held(div().flex_1().min_w_0().child(label(
                    theme,
                    theme.body(),
                    c.err,
                    self.said.language.clone(),
                ))),
        ));

        let own_on = prefs.flag("Appearance", "ownColours").unwrap_or(false);
        let theme_label = labels[current].clone();
        let own = put(&match look.own.len() {
            0 => say!("None for {}", theme_label.to_string()),
            n => say!("{} for {}", n, theme_label.to_string()),
        });
        let short = self.short_contrast(&look);
        let mut own_line = Line::new(Part::Appearance, "own-colours", put(&say!("Colours")))
            .tip(put(&say!("Save theme.json to apply your colours.")))
            .changed(own_on, |s, _, cx| s.keep_look("ownColours", "false", cx))
            .held(
                Toggle::new("own-colours-toggle", own_on, put(&say!("Colours"))).on_flip(act(
                    cx,
                    |s, on: bool, _, cx| {
                        s.keep_look("ownColours", if on { "true" } else { "false" }, cx)
                    },
                )),
            )
            .held(Chip::new(own));
        if own_on && !look.own.is_empty() && !short.is_empty() {
            let tip = short
                .iter()
                .map(|pair| {
                    put(&say!(
                        "{} {}, needs {}",
                        put(&rimstack_core::base::sentence::Sentence::named(pair.what)),
                        format!("{:.1}", pair.found),
                        pair.needed.to_string()
                    ))
                })
                .collect::<Vec<_>>()
                .join("\n");
            own_line = own_line.held(
                Chip::new(put(&say_n!(
                    short.len(),
                    "{} colour pair has low contrast",
                    "{} colour pairs have low contrast"
                )))
                .tone(c.warn)
                .icon("triangle-alert")
                .tip(tip),
            );
        }
        rows.push(Row::Line(
            own_line
                .held(
                    Btn::new("edit-theme", put(&say!("Edit theme.json")))
                        .icon("external-link")
                        .tip(put(&say!("Save the file to apply your colours.")))
                        .on_click(cx.listener(|s, _, _, cx| s.start_own_theme(cx))),
                )
                .held(div().flex_1().min_w_0().child(label(
                    theme,
                    theme.body(),
                    c.err,
                    self.said.own_theme.clone(),
                ))),
        ));

        let font = report.font.clone().filter(|f| !f.is_empty());
        rows.push(Row::Line(
            Line::new(Part::Appearance, "font", put(&say!("Font")))
                .changed(font.is_some(), |s, _, cx| s.use_font("", cx))
                .held(self.font_picker(
                    font.unwrap_or_else(|| put(&say!("System font"))),
                    theme,
                    window,
                    cx,
                ))
                .filled(),
        ));

        let reading = format!("{}%", (look.text_scale * 100.).round());
        rows.push(Row::Line(
            Line::new(Part::Appearance, "text-size", put(&say!("Text size")))
                .tip(put(&say!("Rows and controls scale with the text.")))
                .changed(look.text_scale != 1.0, |s, _, cx| {
                    s.keep_look("textScale", "1", cx)
                })
                .held(
                    Slide::new("text-size-slide", (0.85, 1.6, 0.05), look.text_scale)
                        .said(put(&say!("Text size")), reading.clone())
                        .on_move(act(cx, |s, value: f32, _, cx| {
                            s.keep_look(
                                "textScale",
                                &format!("{}", (value * 100.).round() / 100.),
                                cx,
                            )
                        })),
                )
                .held(label(theme, theme.body(), c.ink2, reading))
                .filled(),
        ));
        let rows_at = if look.comfortable {
            2
        } else {
            usize::from(look.large_rows)
        };
        rows.push(Row::Line(
            Line::new(Part::Appearance, "mod-rows", put(&say!("Mod rows")))
                .tip(put(&say!("Roomy adds space between rows. With pictures shows a preview beside each active mod.")))
                .changed(!look.comfortable || look.large_rows, |s, _, cx| {
                    s.keep_look("comfortable", "true", cx);
                    s.keep_look("largeRows", "false", cx);
                })
                .held(Choice::new("mod-rows-choice", said(&[say!("Compact"), say!("Roomy"), say!("With pictures")]), rows_at).within(Self::choice_room(theme, window)).title(put(&say!("Mod rows"))).on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep_look("comfortable", if at == 2 { "true" } else { "false" }, cx);
                    s.keep_look("largeRows", if at == 1 { "true" } else { "false" }, cx);
                })))
                .filled(),
        ));
        if look.comfortable {
            let title = put(&say!("Pictures of inactive mods"));
            rows.push(Row::Line(
                Line::new(Part::Appearance, "inactive-pictures", title.clone())
                    .tip(put(&say!("A preview beside each inactive mod.")))
                    .changed(look.inactive_pictures, |s, _, cx| {
                        s.keep_look("inactivePictures", "false", cx)
                    })
                    .held(
                        Choice::new(
                            "inactive-pictures-choice",
                            said(&[say!("Shown"), say!("Hidden")]),
                            usize::from(!look.inactive_pictures),
                        )
                        .within(Self::choice_room(theme, window))
                        .title(title)
                        .on_pick(act(cx, |s, at: usize, _, cx| {
                            s.keep_look("inactivePictures", ["true", "false"][at], cx)
                        })),
                    )
                    .filled(),
            ));
        }
        let dim = report.dim_left_out;
        rows.push(Row::Line(
            Line::new(
                Part::Appearance,
                "left-out",
                put(&say!("Lists with no matches")),
            )
            .tip(put(&say!("You can still drag mods into a dimmed list.")))
            .changed(!dim, |s, _, cx| s.keep("dimLeftOut", "on", cx))
            .held(
                Choice::new(
                    "left-out-choice",
                    said(&[say!("Dimmed"), say!("Hidden")]),
                    usize::from(!dim),
                )
                .within(Self::choice_room(theme, window))
                .title(put(&say!("Lists with no matches")))
                .on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep("dimLeftOut", ["on", "off"][at], cx)
                })),
            )
            .filled(),
        ));

        let tag_headings = report.tag_headings;
        rows.push(Row::Line(
            Line::new(Part::Appearance, "tag-headings", put(&say!("Tag headings")))
                .tip(put(&say!("Show headings to group mods by first tag within each category. This also affects sorting.")))
                .changed(!tag_headings, |s, _, cx| s.keep("tagHeadings", "on", cx))
                .held(Choice::new("tag-headings-choice", said(&[say!("Shown"), say!("Hidden")]), usize::from(!tag_headings)).within(Self::choice_room(theme, window)).title(put(&say!("Tag headings"))).on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep("tagHeadings", ["on", "off"][at], cx)
                })))
                .filled(),
        ));

        rows.push(Row::Group(Part::Appearance, put(&say!("Accessibility"))));
        rows.push(Row::Line(
            Line::new(Part::Appearance, "motion", put(&say!("Motion")))
                .tip(put(&say!("Reduced motion turns off animations.")))
                .changed(look.reduce_motion, |s, _, cx| {
                    s.keep_look("reduceMotion", "false", cx)
                })
                .held(
                    Choice::new(
                        "motion-choice",
                        said(&[say!("Full"), say!("Reduced")]),
                        usize::from(look.reduce_motion),
                    )
                    .within(Self::choice_room(theme, window))
                    .title(put(&say!("Motion")))
                    .on_pick(act(cx, |s, at: usize, _, cx| {
                        s.keep_look("reduceMotion", if at == 1 { "true" } else { "false" }, cx)
                    })),
                )
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::Appearance, "contrast", put(&say!("Contrast")))
                .tip(put(&say!(
                    "High contrast strengthens text and lines and outlines panels."
                )))
                .changed(look.high_contrast, |s, _, cx| {
                    s.keep_look("highContrast", "false", cx)
                })
                .held(
                    Choice::new(
                        "contrast-choice",
                        said(&[say!("Normal"), say!("High")]),
                        usize::from(look.high_contrast),
                    )
                    .within(Self::choice_room(theme, window))
                    .title(put(&say!("Contrast")))
                    .on_pick(act(cx, |s, at: usize, _, cx| {
                        s.keep_look("highContrast", if at == 1 { "true" } else { "false" }, cx)
                    })),
                )
                .filled(),
        ));
        rows.push(Row::Line(
            Line::new(Part::Appearance, "hints", put(&say!("First-run hints")))
                .tip(put(&say!("Show tips for problems, sorting and saving.")))
                .held(
                    Btn::new("hints-again", put(&say!("Show again")))
                        .on_click(cx.listener(|s, _, _, cx| s.say_hints(cx))),
                )
                .filled(),
        ));

        rows.push(Row::Group(Part::Appearance, put(&say!("Links"))));
        let in_steam = prefs.flag("Appearance", "workshopInSteam").unwrap_or(false);
        rows.push(Row::Line(
            Line::new(
                Part::Appearance,
                "workshop-in",
                put(&say!("Workshop pages open in")),
            )
            .changed(in_steam, |s, _, cx| {
                s.keep_look("workshopInSteam", "false", cx)
            })
            .held(
                Choice::new(
                    "workshop-in-choice",
                    said(&[say!("Browser"), say!("Steam")]),
                    usize::from(in_steam),
                )
                .within(Self::choice_room(theme, window))
                .title(put(&say!("Workshop pages open in")))
                .on_pick(act(cx, |s, at: usize, _, cx| {
                    s.keep_look(
                        "workshopInSteam",
                        if at == 1 { "true" } else { "false" },
                        cx,
                    )
                })),
            )
            .filled(),
        ));
    }

    fn short_contrast(
        &self,
        look: &crate::ui::theme::Appearance,
    ) -> Vec<crate::reports::ShortContrast> {
        let names = [
            "win",
            "panel",
            "bar",
            "ink",
            "ink2",
            "ink3",
            "accent",
            "accentInk",
            "focus",
            "fieldLine",
            "warn",
            "err",
            "ok",
        ];
        let shown: serde_json::Map<String, serde_json::Value> = names
            .iter()
            .filter_map(|name| Some((name.to_string(), look.colour_text(name)?.into())))
            .collect();
        crate::workspace::short_contrast(&shown)
    }
}
