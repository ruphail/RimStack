use super::commands::{Command, Commands, Run};
use super::lists::Which;
use super::logs::View;
use super::settings::Part;
use super::shell::Shell;
use super::theme::{Theme, ThemeName};
use crate::words::put;
use gpui::{AppContext, Bounds, Context, Window, point, size};
use rimstack_core::base::sentence::Sentence;
use rimstack_core::say;
use std::rc::Rc;

const ISSUES: &str = "https://github.com/TheForgotten69/RimStack/issues";

fn command(name: String, group: &Sentence, keys: String, run: Run) -> Command {
    Command {
        name,
        group: put(group),
        keys,
        run,
    }
}

impl Shell {
    pub(crate) fn open_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.commands_now(cx);
        let shell = cx.entity().downgrade();
        self.commands = Some(cx.new(|cx| Commands::new(shell, commands, window, cx)));
        cx.notify();
    }

    /// Called by the `Commands` closed, once it holds itself as closing.
    pub(crate) fn close_commands(&mut self, cx: &mut Context<Self>) {
        let Some(closed) = self.commands.take() else {
            return;
        };
        if !cx.reduce_motion() {
            self.closing_commands = Some(closed.clone());
            cx.spawn(async move |shell, cx| {
                cx.background_executor().timer(super::motion::QUICK).await;
                let _ = shell.update(cx, |shell, cx| {
                    if shell.closing_commands.as_ref() == Some(&closed) {
                        shell.closing_commands = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(crate) fn found_mods(&self, text: &str, cx: &gpui::App) -> Vec<Command> {
        let found = self
            .sections
            .mods
            .read(cx)
            .list
            .read(cx)
            .found(text, 12, cx);
        found
            .into_iter()
            .map(|found| {
                let group = match found.active {
                    true => say!("Active mod"),
                    false => say!("Inactive mod"),
                };
                let id = found.mod_id;
                command(
                    found.name,
                    &group,
                    String::new(),
                    Rc::new(move |shell, _, cx| {
                        shell.go(crate::ui::section::Section::Mods, cx);
                        shell
                            .sections
                            .mods
                            .update(cx, |mods, cx| mods.show_mod(id, cx));
                    }),
                )
            })
            .collect()
    }

    fn commands_now(&self, cx: &gpui::App) -> Vec<Command> {
        let demo = self.demo;
        let app = super::app(cx);
        let folders = (!demo).then(|| app.settings_report());
        let mods = self.sections.mods.read(cx);
        let list = mods.list.read(cx);
        let mut all = Vec::new();
        let setting = say!("Setting");
        let settings: [(Sentence, Part); 27] = [
            (say!("RimWorld folder"), Part::Game),
            (say!("Config and saves folder"), Part::Game),
            (say!("Workshop mods folder"), Part::Game),
            (say!("Launch method"), Part::Game),
            (say!("Launch arguments"), Part::Game),
            (say!("Git for Workshop mods"), Part::Game),
            (say!("Theme"), Part::Appearance),
            (say!("Language"), Part::Appearance),
            (say!("Colours"), Part::Appearance),
            (say!("Font"), Part::Appearance),
            (say!("Text size"), Part::Appearance),
            (say!("Mod rows"), Part::Appearance),
            (say!("Motion"), Part::Appearance),
            (say!("Contrast"), Part::Appearance),
            (say!("First-run hints"), Part::Appearance),
            (say!("Workshop pages open in"), Part::Appearance),
            (say!("Community databases"), Part::Sorting),
            (say!("Game version mismatch"), Part::Sorting),
            (say!("Patch and def hints"), Part::Sorting),
            (say!("Compatible mods"), Part::Sorting),
            (say!("Steam Web API key"), Part::Key),
            (say!("Show mature mods"), Part::Key),
            (say!("Verify game files with Steam"), Part::RimStack),
            (say!("Set aside mod settings"), Part::RimStack),
            (say!("Original load order"), Part::RimStack),
            (say!("RimStack data folder"), Part::RimStack),
            (say!("Version and licence"), Part::RimStack),
        ];
        for (name, part) in settings {
            all.push(command(
                put(&name),
                &setting,
                String::new(),
                Rc::new(move |shell, _, cx| shell.show_settings(part, cx)),
            ));
        }
        let help = say!("Help");
        let game = say!("Game");
        let order = say!("Load order");
        let go_to = say!("Go to");
        let view = say!("View");
        let open = say!("Open");
        let filter = say!("Filter");
        let chosen = say!("Selected mod");
        let super::mods::Standing {
            dirty,
            can_undo,
            can_redo,
            ..
        } = list.session_standing().clone();
        let (errors, warnings) = list.problems();
        let mut push = |when: bool, name: Sentence, group: &Sentence, keys: Sentence, run: Run| {
            if when {
                all.push(command(put(&name), group, put(&keys), run));
            }
        };
        let none = Sentence::Plain(String::new());
        push(
            true,
            say!("Keyboard shortcuts"),
            &help,
            Sentence::Plain("?".into()),
            Rc::new(|shell, window, cx| shell.open_keys(window, cx)),
        );
        push(
            !demo,
            say!("Show setup tips again"),
            &help,
            none.clone(),
            Rc::new(|shell, _, cx| {
                super::keep_appearance("hintsSeen", "false", cx);
                shell.go(crate::ui::section::Section::Mods, cx);
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.start_hints(cx));
            }),
        );
        push(
            true,
            say!("Report a problem"),
            &help,
            none.clone(),
            Rc::new(|_, _, cx| cx.open_url(ISSUES)),
        );
        for (name, address) in super::support::links() {
            push(
                true,
                name,
                &help,
                none.clone(),
                Rc::new(move |_, _, cx| cx.open_url(address)),
            );
        }
        push(
            !demo && !self.hunt.active,
            say!("Find the broken mod"),
            &game,
            none.clone(),
            Rc::new(|shell, _, cx| shell.start_hunt(Vec::new(), cx)),
        );
        push(
            errors + warnings > 0,
            say!("All problems"),
            &order,
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Mods, cx);
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.open_problems(cx));
            }),
        );
        push(
            !demo,
            say!("Change history"),
            &help,
            none.clone(),
            Rc::new(|shell, window, cx| shell.open_popup(Which::History, window, cx)),
        );
        push(
            !demo,
            say!("Sort"),
            &order,
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Mods, cx);
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.preview_sort(cx));
            }),
        );
        push(
            dirty,
            say!("Save"),
            &order,
            say!("Ctrl + S"),
            Rc::new(|shell, _, cx| {
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.save(None, cx))
            }),
        );
        push(
            can_undo,
            say!("Undo"),
            &order,
            say!("Ctrl + Z"),
            Rc::new(|shell, _, cx| shell.sections.mods.update(cx, |mods, cx| mods.undo(cx))),
        );
        push(
            can_redo,
            say!("Redo"),
            &order,
            say!("Ctrl + Shift + Z"),
            Rc::new(|shell, _, cx| shell.sections.mods.update(cx, |mods, cx| mods.redo(cx))),
        );
        push(
            true,
            say!("Play"),
            &game,
            none.clone(),
            Rc::new(|shell, _, cx| shell.press_play(cx)),
        );
        push(
            errors + warnings > 0,
            say!("Next problem"),
            &order,
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Mods, cx);
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.next_problem(cx));
            }),
        );
        let packed = super::app(cx).library_if_read().is_some_and(|loaded| {
            let loaded = loaded.as_ref().as_ref();
            loaded.is_ok_and(|(library, _)| !library.engine().dds_loads_faster())
        });
        push(
            !demo && packed,
            say!("Compare with vanilla"),
            &order,
            none.clone(),
            Rc::new(|_, _, cx| {
                super::navigate::go(
                    super::navigate::Go::TextureConflicts(
                        crate::workspace::textures::conflict_list::Mode::Vanilla,
                        super::textures::conflicts::Narrow::Everything,
                    ),
                    cx,
                )
            }),
        );
        push(
            !demo,
            say!("Saved lists"),
            &order,
            none.clone(),
            Rc::new(|shell, window, cx| shell.open_popup(Which::Lists, window, cx)),
        );
        let backup = folders.as_ref().is_some_and(|f| f.backup.is_some());
        push(
            backup,
            say!("Restore original mod list"),
            &order,
            none.clone(),
            Rc::new(|shell, _, cx| {
                if let Some(ids) = super::app(cx).original_list() {
                    shell.go(crate::ui::section::Section::Mods, cx);
                    shell
                        .sections
                        .mods
                        .update(cx, |mods, cx| mods.use_list(ids, cx));
                }
            }),
        );
        if let Some(about) = mods.chosen_details().filter(|_| list.selected_count() == 1) {
            let name = about.name.clone();
            let toggle = match list.selected_on_active() {
                true => say!("Deactivate {}", name.clone()),
                false => say!("Activate {}", name.clone()),
            };
            push(
                !list.previewing(),
                toggle,
                &chosen,
                none.clone(),
                Rc::new(|shell, _, cx| {
                    shell
                        .sections
                        .mods
                        .update(cx, |mods, cx| mods.toggle_selected(cx))
                }),
            );
            let path = about.path.clone();
            push(
                !path.is_empty(),
                say!("Open folder for {}", name.clone()),
                &chosen,
                none.clone(),
                Rc::new(move |_, _, cx| cx.open_with_system(std::path::Path::new(&path))),
            );
            let folder = about.folder.clone();
            push(
                about.workshop,
                say!("Workshop page for {}", name.clone()),
                &chosen,
                none.clone(),
                Rc::new(move |_, _, cx| super::open_page(&super::workshop_page(&folder), cx)),
            );
            let package = about.package_id.clone();
            push(
                !package.is_empty(),
                say!("Copy package ID for {}", name),
                &chosen,
                none.clone(),
                Rc::new(move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(package.clone()))
                }),
            );
        }
        push(
            list.selected_id().is_some(),
            say!("Clear selection"),
            &chosen,
            say!("Esc"),
            Rc::new(|shell, _, cx| {
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.select(None, true, cx))
            }),
        );
        push(
            !demo,
            say!("Paste mod list"),
            &order,
            none.clone(),
            Rc::new(|shell, _, cx| shell.lists.update(cx, |lists, cx| lists.use_copied(cx))),
        );
        push(
            true,
            say!("Copy load order as text"),
            &order,
            none.clone(),
            Rc::new(|_, _, cx| {
                let listing = super::app(cx).listing(&super::order::read(cx).active);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(listing));
            }),
        );
        let filtered = |text: &'static str| -> Run {
            Rc::new(move |shell, _, cx| {
                shell.go(crate::ui::section::Section::Mods, cx);
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.filter_by(text, cx));
            })
        };
        push(
            errors > 0,
            say!("Mods with errors"),
            &filter,
            none.clone(),
            filtered("is:error"),
        );
        push(
            warnings > 0,
            say!("Mods with warnings"),
            &filter,
            none.clone(),
            filtered("is:warning"),
        );
        push(
            mods.conflicts() > 0,
            say!("Mods sharing textures"),
            &filter,
            none.clone(),
            filtered("is:conflict"),
        );
        push(
            super::counts::read(cx).behind > 0,
            say!("Mods with an update"),
            &filter,
            none.clone(),
            filtered("is:updated"),
        );
        push(
            true,
            say!("Mods with code"),
            &filter,
            none.clone(),
            filtered("has:code"),
        );
        push(
            true,
            say!("Local mods"),
            &filter,
            none.clone(),
            filtered("is:local"),
        );
        push(
            true,
            say!("Clear filter"),
            &filter,
            none.clone(),
            filtered(""),
        );
        push(
            !demo,
            say!("Rescan mod folders"),
            &say!("Mods"),
            none.clone(),
            Rc::new(|_, _, cx| {
                super::app(cx).rescan_soon();
            }),
        );
        push(
            !demo,
            say!("Update community rules"),
            &say!("Sorting"),
            none.clone(),
            Rc::new(|_, _, cx| {
                let app = super::app(cx);
                crate::jobs::run(
                    "community download",
                    cx,
                    move || app.download_databases(),
                    |_, done, cx| {
                        if let Err(problem) = done {
                            super::notices::say(
                                crate::words::said_of(&problem),
                                super::notices::Tone::Err,
                                cx,
                            );
                        }
                    },
                );
            }),
        );
        push(
            !demo,
            say!("Refresh saves"),
            &say!("Saves"),
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Saves, cx);
                if let Some(saves) = shell.sections.made::<crate::ui::saves::Saves>() {
                    saves.update(cx, |saves, cx| saves.reread(cx));
                }
            }),
        );
        push(
            !demo,
            say!("Reload log"),
            &say!("Logs"),
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Logs, cx);
                if let Some(logs) = shell.sections.made::<crate::ui::logs::Logs>() {
                    logs.update(cx, |logs, cx| logs.reread(cx));
                }
            }),
        );
        push(
            !demo,
            say!("Back up the newest save"),
            &say!("Saves"),
            none.clone(),
            Rc::new(|_, _, cx| {
                let app = super::app(cx);
                crate::jobs::spawn("save backup", move || app.back_up_save());
            }),
        );
        push(
            !demo,
            say!("Check for updates"),
            &say!("Downloads"),
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell.go(crate::ui::section::Section::Downloads, cx);
                let downloads = shell.downloads(cx);
                downloads.update(cx, |downloads, cx| downloads.check_updates(cx));
            }),
        );
        push(
            !demo,
            say!("Browse the Workshop"),
            &go_to,
            none.clone(),
            Rc::new(|shell, _, cx| shell.go(crate::ui::section::Section::Workshop, cx)),
        );
        let section = |at: crate::ui::section::Section| -> Run {
            Rc::new(move |shell, _, cx| shell.go(at, cx))
        };
        push(
            true,
            say!("Mods"),
            &go_to,
            say!("Ctrl + {}", crate::ui::section::Section::Mods.key_number()),
            section(crate::ui::section::Section::Mods),
        );
        push(
            true,
            say!("Workshop"),
            &go_to,
            say!(
                "Ctrl + {}",
                crate::ui::section::Section::Workshop.key_number()
            ),
            section(crate::ui::section::Section::Workshop),
        );
        push(
            true,
            say!("Downloads"),
            &go_to,
            say!(
                "Ctrl + {}",
                crate::ui::section::Section::Downloads.key_number()
            ),
            section(crate::ui::section::Section::Downloads),
        );
        push(
            true,
            say!("Textures"),
            &go_to,
            say!(
                "Ctrl + {}",
                crate::ui::section::Section::Textures.key_number()
            ),
            section(crate::ui::section::Section::Textures),
        );
        push(
            true,
            say!("Saves"),
            &go_to,
            say!("Ctrl + {}", crate::ui::section::Section::Saves.key_number()),
            section(crate::ui::section::Section::Saves),
        );
        push(
            true,
            say!("Search mod files"),
            &go_to,
            say!("Ctrl + Shift + F"),
            Rc::new(|shell, window, cx| {
                shell.go(crate::ui::section::Section::Find, cx);
                let find = shell.find(cx);
                find.update(cx, |find, cx| find.focus_search(window, cx));
            }),
        );
        for (name, view_at) in [
            (say!("Logs: errors"), View::Errors),
            (say!("Logs: mods"), View::Mods),
            (say!("Logs: full log"), View::Log),
        ] {
            push(
                true,
                name,
                &go_to,
                none.clone(),
                Rc::new(move |shell, _, cx| shell.show_logs(view_at, cx)),
            );
        }
        for (name, part) in [
            (say!("Settings: game and folders"), Part::Game),
            (say!("Settings: appearance"), Part::Appearance),
            (say!("Settings: sorting"), Part::Sorting),
            (say!("Settings: RimStack"), Part::RimStack),
        ] {
            push(
                true,
                name,
                &go_to,
                none.clone(),
                Rc::new(move |shell, _, cx| shell.show_settings(part, cx)),
            );
        }
        let current = cx.global::<Theme>().appearance.theme;
        for (name, theme) in [
            (say!("Theme: dark"), ThemeName::Dark),
            (say!("Theme: OLED"), ThemeName::Oled),
            (say!("Theme: light"), ThemeName::Light),
            (say!("Theme: Rim"), ThemeName::Rim),
        ] {
            push(
                current != theme,
                name,
                &view,
                none.clone(),
                Rc::new(move |_, _, cx| super::keep_appearance("theme", theme.name(), cx)),
            );
        }
        let hidden = mods.inactive_hidden();
        push(
            !demo,
            match hidden {
                true => say!("Show the inactive list"),
                false => say!("Hide the inactive list"),
            },
            &view,
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.toggle_hidden(cx))
            }),
        );
        push(
            !demo,
            match mods.inactive_by_category() {
                true => say!("Inactive mods by name"),
                false => say!("Inactive mods by category"),
            },
            &view,
            none.clone(),
            Rc::new(|shell, _, cx| {
                shell
                    .sections
                    .mods
                    .update(cx, |mods, cx| mods.toggle_inactive_order(cx))
            }),
        );
        let comfortable = cx.global::<Theme>().appearance.comfortable;
        let rows = match comfortable {
            true => say!("Compact rows"),
            false => say!("Comfortable rows"),
        };
        push(
            true,
            rows,
            &view,
            none.clone(),
            Rc::new(move |_, _, cx| {
                super::keep_appearance(
                    "comfortable",
                    if comfortable { "false" } else { "true" },
                    cx,
                )
            }),
        );
        let opened = |path: Option<String>| -> Option<Run> {
            let path = path.filter(|p| !p.is_empty())?;
            Some(Rc::new(move |_, _, cx| {
                cx.open_with_system(std::path::Path::new(&path))
            }))
        };
        if let Some(folders) = &folders {
            for (name, path) in [
                (say!("RimWorld folder"), folders.game.clone()),
                (say!("Workshop mods folder"), folders.workshop.clone()),
                (
                    say!("Config and saves folder"),
                    folders.config_folder.clone(),
                ),
                (say!("Game log"), folders.game_log.clone()),
                (
                    say!("RimStack data folder"),
                    Some(folders.data_folder.clone()),
                ),
            ] {
                if let Some(run) = opened(path) {
                    push(true, name, &open, none.clone(), run);
                }
            }
        }
        push(
            true,
            say!("RimWorld store page"),
            &open,
            none,
            Rc::new(|_, _, cx| {
                cx.open_url(&format!(
                    "steam://store/{}",
                    rimstack_core::rimworld::paths::APP_ID
                ))
            }),
        );
        all
    }

    pub(crate) fn open_popup(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let theme = cx.global::<Theme>().clone();
        let viewport = window.viewport_size();
        let below = match which {
            Which::Lists => Bounds::new(
                point(theme.sized(214.), theme.top_bar() - theme.control()),
                size(theme.sized(120.), theme.control()),
            ),
            Which::History => Bounds::new(
                point(
                    viewport.width - theme.sized(130.),
                    viewport.height - theme.strip(),
                ),
                size(theme.sized(120.), theme.strip()),
            ),
        };
        self.lists.update(cx, |lists, cx| {
            if !lists.is_open(which) {
                lists.toggle(which, below, window, cx)
            }
        });
    }

    pub(crate) fn show_settings(&mut self, part: Part, cx: &mut Context<Self>) {
        self.sections.start.part = part.index();
        self.go(crate::ui::section::Section::Settings, cx);
        if let Some(settings) = self.sections.made::<crate::ui::settings::Settings>() {
            settings.update(cx, |settings, cx| settings.show_part(part, cx));
        }
    }

    pub(crate) fn show_logs(&mut self, view: View, cx: &mut Context<Self>) {
        self.sections.start.view = view.index();
        self.go(crate::ui::section::Section::Logs, cx);
        if let Some(logs) = self.sections.made::<crate::ui::logs::Logs>() {
            logs.update(cx, |logs, cx| logs.show_view(view, cx));
        }
    }
}
