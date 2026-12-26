use crate::ui::button::Btn;
use crate::ui::controls::Choice;
use crate::ui::theme::{Theme, ThemeName};

use crate::words::{count, put};
use gpui::{AnyElement, Context, IntoElement, Pixels, SharedString, Window};

use rimstack_core::say;

use super::FirstRun;

impl FirstRun {
    pub(super) fn content(
        &self,
        theme: &Theme,
        window: &Window,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let report = self.report.clone();
        let found = |what: String, place: Option<String>, sentence: bool, note: bool| {
            Self::found(theme, window, what, place, sentence, note, width)
        };
        let mut blocks = Vec::new();
        match self.step {
            0 => {
                let languages = self.languages.iter().map(|name| {
                    let chosen = report.language_in_use == *name;
                    let held = name.clone();
                    Btn::new(SharedString::from(format!("language-{name}")), name.clone())
                        .primary_if(chosen)
                        .on_click(cx.listener(move |first, _, _, cx| {
                            first.keep("language", &held, cx);
                            let app = crate::ui::app(cx);
                            crate::ui::speak(crate::words::Words::of(&app.speak()), cx);
                        }))
                        .into_any_element()
                });
                blocks.push(Self::block(
                    theme,
                    put(&say!("Interface")),
                    vec![Self::pick(
                        theme,
                        window,
                        put(&say!("Language")),
                        languages.collect(),
                        width,
                    )],
                ));
                let game = match &report.game_version {
                    Some(version) => format!("RimWorld {version}"),
                    None => "RimWorld".to_string(),
                };
                blocks.push(Self::block(
                    theme,
                    put(&say!("Game")),
                    vec![
                        found(game, report.game.clone(), false, false),
                        found(
                            put(&say!("Workshop mods")),
                            report.workshop.clone(),
                            false,
                            false,
                        ),
                        found(
                            put(&say!("Config and saves")),
                            report.config.clone(),
                            false,
                            false,
                        ),
                    ],
                ));
                let (active, inactive, problem) = &self.mods;
                let line = match problem.is_empty() {
                    true => found(
                        put(&say!(
                            "{} active mods, {} inactive",
                            count(*active),
                            count(*inactive)
                        )),
                        Some(put(&say!("unchanged"))),
                        true,
                        false,
                    ),
                    false => found(
                        put(&say!("Mods could not be read: {}", problem.clone())),
                        None,
                        true,
                        false,
                    ),
                };
                blocks.push(Self::block(
                    theme,
                    put(&say!("Current mod list")),
                    vec![line],
                ));
                let mut programs = Vec::new();
                match &report.git {
                    Some(version) => programs.push(found(
                        "Git".into(),
                        Some(put(&say!("version {}", version.clone()))),
                        true,
                        false,
                    )),
                    None => programs.push(found(
                        put(&say!("Install Git to check for updates to cloned mods.")),
                        None,
                        true,
                        true,
                    )),
                }
                match report.steamcmd {
                    true => programs.push(found(
                        "SteamCMD".into(),
                        Some(put(&say!("installed"))),
                        true,
                        false,
                    )),
                    false => programs.push(found(
                        put(&say!(
                            "Install SteamCMD from Downloads to get mods without subscribing."
                        )),
                        None,
                        true,
                        true,
                    )),
                }
                blocks.push(Self::block(theme, put(&say!("Programs")), programs));
            }
            1 => {
                if report.rimsort {
                    let on = self.with_rimsort;
                    let me = cx.entity().downgrade();
                    blocks.push(Self::block(
                        theme,
                        put(&say!("Import from RimSort")),
                        vec![Self::tick(
                            theme,
                            "rimsort".into(),
                            put(&say!("Your load order rules and tags")),
                            put(&say!("(RimSort files unchanged)")),
                            on,
                            move |_, cx| {
                                let _ = me.update(cx, |first, cx| {
                                    first.with_rimsort = !first.with_rimsort;
                                    cx.notify();
                                });
                            },
                        )],
                    ));
                }
                let ticks = self.databases.iter().map(|database| {
                    let mut detail = put(&database.used_for);
                    if database.updated > 0 {
                        detail = format!(
                            "{detail}, {}",
                            put(&say!(
                                "downloaded {}",
                                crate::workspace::logs::day(database.updated)
                            ))
                        );
                    }
                    let (id, on) = (database.id, database.on);
                    let me = cx.entity().downgrade();
                    Self::tick(
                        theme,
                        SharedString::from(format!("database-{id}")),
                        database.name.to_string(),
                        detail,
                        on,
                        move |_, cx| {
                            let _ = me.update(cx, |first, cx| {
                                if let Err(problem) = crate::ui::app(cx).use_database(id, !on) {
                                    crate::ui::notices::say(
                                        crate::words::said_of(&problem),
                                        crate::ui::notices::Tone::Err,
                                        cx,
                                    );
                                }
                                first.read(cx);
                            });
                        },
                    )
                });
                blocks.push(Self::block(
                    theme,
                    put(&say!("Community data")),
                    ticks.collect(),
                ));
            }
            2 => {
                let me = cx.entity().downgrade();
                let flip = |name: &'static str, on: bool| {
                    let me = me.clone();
                    move |_: &mut Window, cx: &mut gpui::App| {
                        let _ = me.update(cx, |first, cx| {
                            first.keep(name, if on { "off" } else { "on" }, cx)
                        });
                    }
                };
                blocks.push(Self::block(
                    theme,
                    put(&say!("Rules")),
                    vec![
                        found(
                            put(&say!(
                                "Mod rules and code dependencies always apply, including patches."
                            )),
                            None,
                            true,
                            true,
                        ),
                        Self::tick(
                            theme,
                            "community-rules".into(),
                            put(&say!("Community rules")),
                            put(&say!("Use player suggestions when mods lack load rules.")),
                            report.community_rules,
                            flip("communityRules", report.community_rules),
                        ),
                        Self::tick(
                            theme,
                            "file-hints".into(),
                            put(&say!("Patch and def hints")),
                            put(&say!("Load patches after the mods they change.")),
                            report.file_hints,
                            flip("fileHints", report.file_hints),
                        ),
                    ],
                ));
                blocks.push(Self::block(
                    theme,
                    put(&say!("Preview")),
                    vec![
                        found(put(&say!("Sort shows which mods would move and why.")), None, true, true),
                        found(put(&say!("The Load order tab shows all hints, even those excluded from sorting.")), None, true, true),
                    ],
                ));
            }
            3 => {
                blocks.extend(self.glance(theme, &report));
                let look = cx.global::<Theme>().appearance.clone();
                let names: Vec<SharedString> =
                    [say!("Rim"), say!("Dark"), say!("OLED"), say!("Light")]
                        .iter()
                        .map(|name| put(name).into())
                        .collect();
                let themes = [
                    ThemeName::Rim,
                    ThemeName::Dark,
                    ThemeName::Oled,
                    ThemeName::Light,
                ];
                let current = themes.iter().position(|t| *t == look.theme).unwrap_or(0);
                let sizes = [1.0_f32, 1.1, 1.25, 1.5];
                let size_at = sizes
                    .iter()
                    .position(|s| (s - look.text_scale).abs() < 0.03)
                    .unwrap_or(0);
                let rows = if look.comfortable {
                    2
                } else if look.large_rows {
                    1
                } else {
                    0
                };
                let in_steam = crate::ui::app(cx)
                    .prefs()
                    .flag("Appearance", "workshopInSteam")
                    .unwrap_or(false);
                let choice = |id: &'static str,
                              title: String,
                              options: Vec<SharedString>,
                              at: usize,
                              picked: fn(usize, &mut gpui::App)| {
                    Choice::new(id, options, at)
                        .title(title)
                        .on_pick(move |at, _, cx| picked(at, cx))
                        .into_any_element()
                };
                blocks.push(Self::block(
                    theme,
                    put(&say!("Appearance")),
                    vec![
                        Self::pick(
                            theme,
                            window,
                            put(&say!("Theme")),
                            vec![choice(
                                "first-theme",
                                put(&say!("Theme")),
                                names,
                                current,
                                |at, cx| {
                                    let theme = [
                                        ThemeName::Rim,
                                        ThemeName::Dark,
                                        ThemeName::Oled,
                                        ThemeName::Light,
                                    ][at];
                                    crate::ui::keep_appearance("theme", theme.name(), cx)
                                },
                            )],
                            width,
                        ),
                        Self::pick(
                            theme,
                            window,
                            put(&say!("Text size")),
                            vec![choice(
                                "first-size",
                                put(&say!("Text size")),
                                ["100%", "110%", "125%", "150%"]
                                    .map(SharedString::from)
                                    .to_vec(),
                                size_at,
                                |at, cx| {
                                    crate::ui::keep_appearance(
                                        "textScale",
                                        ["1", "1.1", "1.25", "1.5"][at],
                                        cx,
                                    )
                                },
                            )],
                            width,
                        ),
                        Self::pick(
                            theme,
                            window,
                            put(&say!("Mod rows")),
                            vec![choice(
                                "first-rows",
                                put(&say!("Mod rows")),
                                ["Compact", "Larger", "Comfortable"]
                                    .map(SharedString::from)
                                    .to_vec(),
                                rows,
                                |at, cx| {
                                    crate::ui::keep_appearance(
                                        "comfortable",
                                        if at == 2 { "true" } else { "false" },
                                        cx,
                                    );
                                    crate::ui::keep_appearance(
                                        "largeRows",
                                        if at == 1 { "true" } else { "false" },
                                        cx,
                                    );
                                },
                            )],
                            width,
                        ),
                        Self::pick(
                            theme,
                            window,
                            put(&say!("Workshop pages open in")),
                            vec![choice(
                                "first-pages",
                                put(&say!("Workshop pages open in")),
                                ["Browser", "Steam"].map(SharedString::from).to_vec(),
                                usize::from(in_steam),
                                |at, cx| {
                                    crate::ui::keep_appearance(
                                        "workshopInSteam",
                                        if at == 1 { "true" } else { "false" },
                                        cx,
                                    )
                                },
                            )],
                            width,
                        ),
                    ],
                ));
            }
            _ => {
                blocks.push(Self::block(
                    theme,
                    put(&say!("Using the mod list")),
                    vec![
                        found(
                            put(&say!(
                                "Click the problem count above the load order to see fixes."
                            )),
                            None,
                            true,
                            true,
                        ),
                        found(
                            put(&say!("Review the proposed load order before applying it.")),
                            None,
                            true,
                            true,
                        ),
                        found(
                            put(&say!(
                                "Save backs up ModsConfig.xml before applying changes."
                            )),
                            None,
                            true,
                            true,
                        ),
                    ],
                ));
            }
        }
        blocks
    }
}
