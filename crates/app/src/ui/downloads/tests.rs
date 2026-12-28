// Most of these tests need the made-up install, which is Linux's alone.
#![cfg_attr(not(target_os = "linux"), allow(unused))]

use super::Downloads;
use crate::App;
use crate::ui::layout_checks::check_scene;
use crate::ui::shell::Shell;
use crate::ui::theme::Theme;
use crate::ui::widgets::watch::{self, Seen};
use crate::ui::{Options, install, prompt};
use gpui::{AppContext, Entity, HeadlessAppContext, Pixels, Size, WindowHandle, point, px, size};
use rimstack_core::mods::library::ModId;
use std::sync::Arc;
use std::time::{Duration, Instant};

impl Downloads {
    fn loaded(&self) -> bool {
        self.updates.checked.is_some() && !self.changed.items.is_empty() && self.list.count > 0
    }
}

fn demo(cx: &mut gpui::TestAppContext) -> (tempfile::TempDir, Options) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let app = App::new(
        path.join("home"),
        &path.join("settings"),
        &path.join("data"),
        Default::default(),
    );
    let options = Options {
        demo: true,
        section: crate::ui::section::Section::Downloads,
        ..Options::default()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    (root, options)
}

#[gpui::test]
fn a_question_closes_on_escape_or_a_click_beside_it_and_does_nothing(
    cx: &mut gpui::TestAppContext,
) {
    let (_root, options) = demo(cx);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(&options, window, cx));
    let downloads = shell.update(cx, |shell, cx| shell.downloads(cx));
    let ask = |cx: &mut gpui::VisualTestContext| {
        downloads.update_in(cx, |d, window, cx| {
            d.ask_unsubscribe(ModId::new(0, 7), "Old Roads".into(), window, cx)
        });
    };
    ask(cx);
    let (title, _, danger) = cx
        .update(|_, cx| prompt::shown(cx))
        .expect("the question is shown");
    assert_eq!(title, "Unsubscribe from Old Roads");
    assert!(
        danger,
        "unsubscribing deletes a folder: its answer is the danger one"
    );
    cx.simulate_keystrokes("escape");
    assert!(cx.update(|_, cx| prompt::shown(cx)).is_none());
    ask(cx);
    cx.simulate_click(point(px(2.), px(2.)), gpui::Modifiers::none());
    assert!(cx.update(|_, cx| prompt::shown(cx)).is_none());
}

#[gpui::test]
fn the_page_under_a_question_keeps_its_place(cx: &mut gpui::TestAppContext) {
    use gpui::{MouseMoveEvent, ScrollDelta, ScrollEvent};
    let (_root, options) = demo(cx);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(&options, window, cx));
    let theme = cx.update(|_, cx| cx.global::<Theme>().clone());
    cx.simulate_resize(size(theme.sized(700.), theme.sized(360.)));
    cx.run_until_parked();
    let downloads = shell.update(cx, |shell, cx| shell.downloads(cx));
    let over = point(theme.sized(300.), theme.sized(250.));
    let step = theme.sized(40.);
    let wheel = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_event(MouseMoveEvent {
            position: over,
            ..MouseMoveEvent::default()
        });
        let delta = ScrollDelta::Pixels(point(px(0.), -step));
        cx.simulate_event(ScrollEvent {
            position: over,
            delta,
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
    };
    let top = |cx: &mut gpui::VisualTestContext| {
        downloads.read_with(cx, |d, _| d.paging.scroll.borrow().top())
    };
    downloads.update_in(cx, |d, window, cx| {
        d.ask_unsubscribe(ModId::new(0, 7), "Old Roads".into(), window, cx)
    });
    cx.run_until_parked();
    wheel(cx);
    assert_eq!(top(cx), px(0.), "the question takes the wheel");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    wheel(cx);
    assert!(top(cx) > px(0.), "without it the wheel scrolls the page");
}

#[gpui::test]
fn the_download_list_asks_before_steamcmd_writes_the_mods_folder(cx: &mut gpui::TestAppContext) {
    let (_root, options) = demo(cx);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(&options, window, cx));
    let downloads = shell.update(cx, |shell, cx| shell.downloads(cx));
    downloads.update_in(cx, |d, window, cx| d.ask_download(window, cx));
    let (title, lines, danger) = cx
        .update(|_, cx| prompt::shown(cx))
        .expect("the question is shown");
    assert!(title.starts_with("Download"), "{title}");
    assert_eq!(lines.len(), 3);
    assert!(!danger);
}

#[gpui::test]
fn showing_a_mod_from_downloads_goes_to_the_mods_tab(cx: &mut gpui::TestAppContext) {
    let (_root, options) = demo(cx);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(&options, window, cx));
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.section()),
        crate::ui::section::Section::Downloads
    );
    let downloads = shell.update(cx, |shell, cx| shell.downloads(cx));
    downloads.update(cx, |_, cx| {
        crate::ui::navigate::go(crate::ui::navigate::Go::ShowMod(ModId::new(0, 3)), cx)
    });
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.section()),
        crate::ui::section::Section::Mods
    );
}

#[cfg(target_os = "linux")]
use crate::ui::made_up::made_up;

#[cfg(target_os = "linux")]
fn opened(
    text_scale: f32,
    window: &dyn Fn(&Theme) -> Size<Pixels>,
) -> (
    tempfile::TempDir,
    HeadlessAppContext,
    WindowHandle<Shell>,
    Entity<Downloads>,
) {
    opened_with(text_scale, window, |_, _| {})
}

/// As `opened`, once `prepare` has changed the made-up install under its root, or its settings.
#[cfg(target_os = "linux")]
fn opened_with(
    text_scale: f32,
    window: &dyn Fn(&Theme) -> Size<Pixels>,
    prepare: impl FnOnce(&std::path::Path, &App),
) -> (
    tempfile::TempDir,
    HeadlessAppContext,
    WindowHandle<Shell>,
    Entity<Downloads>,
) {
    let (tmp, app) = made_up();
    crate::jobs::waiting_here(|| prepare(tmp.path(), &app));
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(crate::ui::assets::Assets));
    let options = Options {
        section: crate::ui::section::Section::Downloads,
        text_scale: Some(text_scale),
        ..Options::default()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    let shape = cx.update(|cx| window(cx.global::<Theme>()));
    let shell = cx
        .open_window(shape, |window, cx| {
            cx.new(|cx| Shell::new(&options, window, cx))
        })
        .unwrap();
    let downloads = cx
        .update(|cx| shell.update(cx, |shell, _, cx| shell.downloads(cx)))
        .unwrap();
    let started = Instant::now();
    while !cx.update(|cx| downloads.read(cx).loaded()) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "Downloads did not read the made-up install"
        );
        crate::ui::made_up::step(&cx);
    }
    cx.run_until_parked();
    (tmp, cx, shell, downloads)
}

/// Downloads drawn again once it has read everything: the frames before showed less.
#[cfg(target_os = "linux")]
fn drawn(
    text_scale: f32,
    window: &dyn Fn(&Theme) -> Size<Pixels>,
    side: Option<Pixels>,
) -> Vec<Seen> {
    let (_tmp, mut cx, shell, downloads) = opened(text_scale, window);
    if let Some(side) = side {
        cx.update(|cx| downloads.update(cx, |d, cx| d.side.set(side, cx)));
        cx.run_until_parked();
    }
    drawn_again(&mut cx, shell, &downloads)
}

#[cfg(target_os = "linux")]
fn drawn_again(
    cx: &mut HeadlessAppContext,
    shell: WindowHandle<Shell>,
    downloads: &Entity<Downloads>,
) -> Vec<Seen> {
    watch::start();
    cx.update(|cx| downloads.update(cx, |_, cx| cx.notify()));
    cx.update_window(shell.into(), |_, window, cx| {
        // Every view drawn whole: one gpui-fast keeps from the last frame tells no texts.
        window.refresh();
        window.draw(cx).clear(cx)
    })
    .unwrap();
    watch::take()
}

#[cfg(target_os = "linux")]
#[test]
fn the_made_up_install_shows_its_updates_changes_and_list_and_the_tab_counts_them() {
    let (_tmp, mut cx, shell, downloads) =
        opened(1.0, &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1));
    let (active, changed, listed) = cx.update(|cx| {
        let d = downloads.read(cx);
        (
            d.updates.items.iter().filter(|row| row.active).count(),
            d.changed.items.len(),
            d.list.count,
        )
    });
    assert_eq!((active, changed, listed), (2, 3, 3));
    let (by_steamcmd, untracked, unanswered) = cx.update(|cx| {
        let updates = &downloads.read(cx).updates;
        let names = |rows: &[rimstack_core::sources::downloads::Named]| {
            rows.iter().map(|row| row.name.clone()).collect::<Vec<_>>()
        };
        let by_steamcmd: Vec<String> = updates.by_steamcmd().map(|row| row.name.clone()).collect();
        (
            by_steamcmd,
            names(&updates.untracked),
            names(&updates.unanswered),
        )
    });
    assert_eq!(by_steamcmd, ["SteamCMD Fixture Epsilon"]);
    assert_eq!(
        (untracked.as_slice(), unanswered.as_slice()),
        (
            ["SteamCMD Fixture Zeta".to_string()].as_slice(),
            ["SteamCMD Fixture Eta".to_string()].as_slice()
        )
    );
    let behind = cx
        .update(|cx| shell.read(cx).map(|shell| shell.behind(cx)))
        .unwrap();
    assert_eq!(behind, 2, "the Downloads tab counts the active mods behind");
}

/// The pack as an earlier look kept it: Alpha is in it and in the list; Beta left it; Delta came
/// in and is installed; one more came in that is not installed; Epsilon was left out of the list
/// before. Gamma, in the list, is the player's own.
#[cfg(target_os = "linux")]
fn a_kept_pack(root: &std::path::Path) {
    use rimstack_core::sources::pack::{PROGRESSION, Pack, Snapshot};
    let text = |s: &&str| s.to_string();
    let members = [
        ("3000000001", "Core"),
        ("3000000004", "Core"),
        ("3200000001", "Content"),
        ("3100000009", "Content"),
    ];
    let kept = Snapshot {
        pack: Pack {
            members: members
                .iter()
                .map(|(id, collection)| (id.to_string(), collection.to_string()))
                .collect(),
            collections: Default::default(),
        },
        at: 10,
        roots: PROGRESSION.iter().map(text).collect(),
        fresh: ["3000000004", "3100000009"].iter().map(text).collect(),
        leaving: [("3000000002".to_string(), "Core".to_string())].into(),
        titles: [("3100000009".to_string(), "Not Yet Here".to_string())].into(),
        ..Snapshot::default()
    };
    kept.write(&root.join("data/RimStack/pack.json")).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn the_packs_changes_are_made_from_the_card_in_one_step_and_a_missing_mod_is_asked_for() {
    use rimstack_core::sources::pack::plan::Why;
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    // The pack is not followed by itself: its changes wait for the player.
    let by_hand = |root: &std::path::Path, app: &App| {
        a_kept_pack(root);
        app.keep_setting("packApplies", "off").unwrap();
    };
    let (tmp, mut cx, shell, downloads) = opened_with(1.0, &first, by_hand);
    let wait = |cx: &mut HeadlessAppContext, what: &str, done: &dyn Fn(&gpui::App) -> bool| {
        let started = Instant::now();
        while !cx.update(|cx| done(cx)) {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            crate::ui::made_up::step(cx);
        }
    };
    wait(&mut cx, "the pack was not looked at", &|cx| {
        downloads.read(cx).pack_shown().is_some()
    });
    let shown = |cx: &mut HeadlessAppContext| -> Vec<(String, Why, bool, bool)> {
        cx.update(|cx| downloads.read(cx).pack_shown().unwrap_or_default())
    };
    let row =
        |id: &str, why: Why, ticked: bool, awaited: bool| (id.to_string(), why, ticked, awaited);
    assert_eq!(
        shown(&mut cx),
        vec![
            row("3000000002", Why::LeftThePack, true, false),
            row("3100000009", Why::NewInPack, true, false),
            row("3000000004", Why::NewInPack, true, false),
            row("3200000001", Why::NotInYourList, false, false),
            row("3000000003", Why::NotInPack, false, false),
        ]
    );
    let waiting = |cx: &mut HeadlessAppContext| cx.update(|cx| crate::ui::counts::read(cx).pack);
    assert_eq!(
        waiting(&mut cx),
        3,
        "the other tabs are told of the changes"
    );
    let before = cx.update(|cx| crate::ui::app(cx).session().current().to_vec());
    assert!(before.contains(&"fixture.workshop1".to_string()));

    // Epsilon is ticked too, among those only shown; then everything is applied.
    cx.update(|cx| downloads.update(cx, |d, cx| d.tick_in_pack("3200000001", true, cx)));
    cx.update(|cx| downloads.update(cx, |d, cx| d.apply_pack(cx)));
    wait(&mut cx, "the load order did not take the change", &|cx| {
        let now = crate::ui::app(cx).session().current().to_vec();
        now.contains(&"fixture.workshop3".to_string())
    });
    let now = cx.update(|cx| crate::ui::app(cx).session().current().to_vec());
    let holds = |id: &str| now.contains(&id.to_string());
    assert!(!holds("fixture.workshop1"), "Beta left the list");
    assert!(holds("fixture.workshop3") && holds("fixture.steamcmd0"));
    assert!(holds("fixture.workshop0") && holds("fixture.workshop2"));
    assert_eq!(now.len(), before.len() + 1);
    let named = [
        "fixture.workshop1",
        "fixture.workshop3",
        "fixture.steamcmd0",
    ];
    let others = |list: &[String]| -> Vec<String> {
        let kept = list.iter().filter(|id| !named.contains(&id.as_str()));
        kept.cloned().collect()
    };
    assert_eq!(others(&now), others(&before), "no other mod moved");
    assert!(cx.update(|cx| crate::ui::app(cx).session().is_dirty()));

    // The mod that is not installed is on the download list and asked for; it stays on the
    // card as awaited, and what was done has left it.
    let listed = cx.update(|cx| crate::ui::app(cx).listed_ids());
    assert!(listed.contains(&"3100000009".to_string()), "{listed:?}");
    wait(&mut cx, "the download was not asked about", &|cx| {
        prompt::shown(cx).is_some()
    });
    assert_eq!(
        shown(&mut cx),
        vec![
            row("3100000009", Why::NewInPack, true, true),
            row("3000000003", Why::NotInPack, false, false),
        ]
    );
    assert_eq!(waiting(&mut cx), 0, "its download asks nothing more");
    let tab = cx
        .update(|cx| shell.read(cx).map(|shell| shell.behind(cx)))
        .unwrap();
    assert_eq!(
        tab, 2,
        "the updates are counted apart from the pack's changes"
    );

    // The mod arrives in the game's Mods folder, as SteamCMD leaves it or Steam and a link
    // do: it joins the load order with nothing more asked, and the card is done with it.
    let folder = tmp.path().join("fx/game/Mods/3100000009");
    std::fs::create_dir_all(folder.join("About")).unwrap();
    let about = "<ModMetaData><packageId>Late.Arrival</packageId><name>Not Yet Here</name><supportedVersions><li>1.6</li></supportedVersions></ModMetaData>";
    std::fs::write(folder.join("About/About.xml"), about).unwrap();
    let with_it = now.len() + 1;
    cx.update(|cx| crate::ui::app(cx).rescan_soon());
    wait(
        &mut cx,
        "the mod that arrived did not join the list",
        &|cx| {
            let now = crate::ui::app(cx).session().current().to_vec();
            now.contains(&"late.arrival".to_string())
        },
    );
    let now = cx.update(|cx| crate::ui::app(cx).session().current().to_vec());
    assert_eq!(now.len(), with_it);
    wait(
        &mut cx,
        "the card still shows the mod that arrived",
        &|cx| {
            let shown = downloads.read(cx).pack_shown().unwrap_or_default();
            shown.iter().all(|row| row.0 != "3100000009")
        },
    );
    assert_eq!(waiting(&mut cx), 0);
}

/// Followed by itself, as it is at first, the pack's ticked changes are made and saved with
/// nothing asked: Beta leaves the saved list and Delta joins it. Epsilon, only shown, is left as
/// it was, and the mod that is not installed waits on the card, with no Steam here to subscribe
/// to it and no SteamCMD download started unasked.
#[cfg(target_os = "linux")]
#[test]
fn the_pack_followed_by_itself_is_saved_at_once_and_what_it_does_not_make_waits_on_the_card() {
    use rimstack_core::sources::pack::plan::Why;
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let holds = |root: &std::path::Path, id: &str| {
        let text = std::fs::read_to_string(root.join("fx/config/Config/ModsConfig.xml")).unwrap();
        text.contains(&format!("<li>{id}</li>"))
    };
    let before = |root: &std::path::Path, _: &App| {
        a_kept_pack(root);
        assert!(holds(root, "fixture.workshop1") && !holds(root, "fixture.workshop3"));
    };
    let (tmp, mut cx, _shell, downloads) = opened_with(1.0, &first, before);
    let wait = |cx: &mut HeadlessAppContext, what: &str, done: &dyn Fn(&gpui::App) -> bool| {
        let started = Instant::now();
        while !cx.update(|cx| done(cx)) {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            crate::ui::made_up::step(cx);
        }
    };
    let saved = |id: &str| holds(tmp.path(), id);
    let said = |cx: &mut HeadlessAppContext| cx.update(|cx| downloads.read(cx).pack_said());
    let done = "Followed by itself and saved: 1 activated, 1 deactivated.";
    wait(&mut cx, "the pack's change was not saved", &|cx| {
        downloads
            .read(cx)
            .pack_said()
            .0
            .iter()
            .any(|line| line == done)
    });
    assert!(!saved("fixture.workshop1"), "Beta left the saved list");
    assert!(saved("fixture.workshop3"), "Delta joined it");
    assert!(
        !saved("fixture.steamcmd0"),
        "Epsilon, only shown, was left out"
    );
    assert!(saved("fixture.workshop0") && saved("fixture.workshop2"));
    assert!(!cx.update(|cx| crate::ui::app(cx).session().is_dirty()));
    let (lines, held) = said(&mut cx);
    assert!(!held, "the game is closed");
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("1 mod put on the download list")),
        "{lines:?}"
    );
    assert!(
        cx.update(|cx| prompt::shown(cx)).is_none(),
        "nothing is asked"
    );

    // The look after the save takes nothing more: what is left waits, as the card shows it.
    let row =
        |id: &str, why: Why, ticked: bool, awaited: bool| (id.to_string(), why, ticked, awaited);
    let left = vec![
        row("3100000009", Why::NewInPack, true, true),
        row("3200000001", Why::NotInYourList, false, false),
        row("3000000003", Why::NotInPack, false, false),
    ];
    wait(&mut cx, "the card did not settle", &|cx| {
        downloads.read(cx).pack_shown().unwrap_or_default() == left
    });
    let kept =
        rimstack_core::sources::pack::Snapshot::read(&tmp.path().join("data/RimStack/pack.json"))
            .unwrap();
    assert!(kept.leaving.is_empty() && kept.unsubscribe.contains("3000000002"));
    for _ in 0..50 {
        crate::ui::made_up::step(&cx);
    }
    assert!(!cx.update(|cx| crate::ui::app(cx).session().is_dirty()));
    assert_eq!(
        cx.update(|cx| downloads.read(cx).pack_shown().unwrap_or_default()),
        left
    );
}

/// Waits until `done`, moving the window's clock on.
#[cfg(target_os = "linux")]
fn wait(cx: &mut HeadlessAppContext, what: &str, done: &dyn Fn(&gpui::App) -> bool) {
    let started = Instant::now();
    while !cx.update(|cx| done(cx)) {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        crate::ui::made_up::step(cx);
    }
}

#[cfg(target_os = "linux")]
fn coming(cx: &mut HeadlessAppContext, downloads: &Entity<Downloads>) -> super::coming::Coming {
    cx.update(|cx| downloads.update(cx, |d, cx| d.coming(cx)))
}

/// Play waits for the active mods Steam was asked to update, until it goes on without them.
#[cfg(target_os = "linux")]
#[test]
fn play_waits_for_the_updates_asked_for_and_for_no_others() {
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let (_tmp, mut cx, _shell, downloads) = opened(1.0, &first);
    wait(&mut cx, "the kept updates were not read", &|cx| {
        downloads.read(cx).updates_restored
    });
    assert!(!coming(&mut cx, &downloads).brings(), "none was asked for");
    let active: Vec<String> = cx.update(|cx| {
        downloads.update(cx, |d, _| {
            let all: Vec<String> = d.updates.by_steam().map(|row| row.id.clone()).collect();
            d.asked_of_steam.extend(all);
            let active = d.updates.by_steam().filter(|row| row.active);
            active.map(|row| row.id.clone()).collect()
        })
    });
    assert!(!active.is_empty());
    let found = coming(&mut cx, &downloads);
    assert_eq!(found.updates, active);
    assert_eq!(found.said().len(), 1);

    // A check that failed for a part leaves the rest to come; one that reached nobody does not.
    for (unreached, waits) in [(false, true), (true, false)] {
        cx.update(|cx| {
            downloads.update(cx, |d, _| {
                d.updates.problem = Some("Steam did not answer".into());
                d.updates.unreached = unreached;
            })
        });
        assert_eq!(coming(&mut cx, &downloads).brings(), waits);
    }
    cx.update(|cx| downloads.update(cx, |d, _| d.updates.unreached = false));

    cx.update(|cx| downloads.update(cx, |d, cx| d.go_without(cx)));
    assert!(!coming(&mut cx, &downloads).brings());
    let app = cx.update(|cx| crate::ui::app(cx));
    let mut let_go: std::collections::HashSet<String> = active.into_iter().collect();
    assert_eq!(app.played_without(), let_go, "forgotten at the next start");

    // Steam asked for mods Play does not wait for keeps only a game it is to start itself.
    cx.update(|cx| downloads.update(cx, |d, _| d.steam_asking = true));
    for (launch, waits) in [("direct", false), ("steam", true)] {
        app.keep_setting("launch", launch).unwrap();
        let found = coming(&mut cx, &downloads);
        assert!(!found.asking);
        assert_eq!(!found.held_said().is_empty(), waits, "{launch}");
    }

    // Brought since, they are waited for again at their next update, with no pack to ask about.
    let none_due = || crate::workspace::downloads::Updates {
        checked: Some(1),
        ..Default::default()
    };
    cx.update(|cx| downloads.update(cx, |d, cx| d.show_updates(none_due(), cx)));
    assert!(app.played_without().is_empty());

    // So are those brought while RimStack was closed. A mod that is not here may still be missing
    // from the pack.
    let absent = "3999999999".to_string();
    let_go.insert(absent.clone());
    cx.update(|cx| {
        downloads.update(cx, |d, cx| {
            d.let_go = let_go;
            d.show_updates(none_due(), cx);
        })
    });
    assert_eq!(app.played_without(), [absent].into_iter().collect());
}

/// Where the last check for updates reached nobody Play waits for none, and Steam is not asked
/// for any: it would bring them while the game starts.
#[cfg(target_os = "linux")]
#[test]
fn steam_is_asked_only_for_updates_play_waits_for() {
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let (_tmp, mut cx, _shell, downloads) = opened(1.0, &first);
    wait(&mut cx, "the kept updates were not read", &|cx| {
        downloads.read(cx).updates_restored
    });
    let app = cx.update(|cx| crate::ui::app(cx));
    *app.steam_stand_in.lock().unwrap() = Some(Default::default());
    let asked = || {
        let steam = app.steam_stand_in.lock().unwrap();
        steam.as_ref().unwrap().asked.clone()
    };
    let play_asks = |cx: &mut HeadlessAppContext, unreached: bool| {
        cx.update(|cx| {
            downloads.update(cx, |d, cx| {
                // Git's and SteamCMD's mods wait for the task before them.
                d.tasks.running = true;
                d.updates.unreached = unreached;
                d.apply(crate::workspace::fetch::Asker::Player, cx);
            })
        });
    };
    play_asks(&mut cx, true);
    for _ in 0..50 {
        crate::ui::made_up::step(&cx);
    }
    assert!(asked().is_empty(), "{:?}", asked());
    play_asks(&mut cx, false);
    wait(&mut cx, "Steam was not asked", &|_| !asked().is_empty());
}

/// RimStack closed and opened again: the card starts anew from what is on the disk.
#[cfg(target_os = "linux")]
fn started_again(cx: &mut HeadlessAppContext, downloads: &Entity<Downloads>) {
    cx.update(|cx| {
        let theme = cx.global::<Theme>().clone();
        downloads.update(cx, |d, cx| {
            d.pack = super::pack::PackCard::new(&theme, cx);
            d.start_pack(cx);
        })
    });
}

/// Beta left the pack and the player unticked it to keep it. Followed by itself, the pack's other
/// changes are made at the next start and Beta stays, on the card and in the saved list, until it
/// is ticked again.
#[cfg(target_os = "linux")]
#[test]
fn a_change_unticked_stays_unticked_when_rimstack_starts_again() {
    use rimstack_core::sources::pack::plan::Why;
    const BETA: &str = "3000000002";
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let by_hand = |root: &std::path::Path, app: &App| {
        a_kept_pack(root);
        app.keep_setting("packApplies", "off").unwrap();
    };
    let (tmp, mut cx, _shell, downloads) = opened_with(1.0, &first, by_hand);
    let saved = |id: &str| {
        let file = tmp.path().join("fx/config/Config/ModsConfig.xml");
        let text = std::fs::read_to_string(file).unwrap();
        text.contains(&format!("<li>{id}</li>"))
    };
    let beta = |cx: &gpui::App| {
        let shown = downloads.read(cx).pack_shown()?;
        shown.into_iter().find(|row| row.0 == BETA)
    };
    wait(&mut cx, "the pack was not looked at", &|cx| {
        beta(cx).is_some()
    });
    cx.update(|cx| downloads.update(cx, |d, cx| d.tick_in_pack(BETA, false, cx)));
    for _ in 0..20 {
        crate::ui::made_up::step(&cx);
    }

    cx.update(|cx| {
        crate::ui::app(cx)
            .keep_setting("packApplies", "on")
            .unwrap()
    });
    started_again(&mut cx, &downloads);
    wait(&mut cx, "the pack's other change was not made", &|_| {
        saved("fixture.workshop3")
    });
    for _ in 0..50 {
        crate::ui::made_up::step(&cx);
    }
    assert!(saved("fixture.workshop1"), "Beta, unticked, was taken away");
    let row = (BETA.to_string(), Why::LeftThePack, false, false);
    assert_eq!(cx.update(|cx| beta(cx)), Some(row), "it waits on the card");

    // Ticked again, that is kept too: Beta leaves at the next start.
    cx.update(|cx| downloads.update(cx, |d, cx| d.tick_in_pack(BETA, true, cx)));
    for _ in 0..20 {
        crate::ui::made_up::step(&cx);
    }
    started_again(&mut cx, &downloads);
    wait(&mut cx, "Beta, ticked again, did not leave", &|_| {
        !saved("fixture.workshop1")
    });
}

/// A pack of two mods, one in the list and one not installed, followed by itself on a computer
/// with Steam; `prepare` changes what is kept of it, and `refuses` is what Steam answers.
#[cfg(target_os = "linux")]
fn followed_with_steam(
    refuses: bool,
    prepare: impl FnOnce(&mut rimstack_core::sources::pack::Snapshot, &App),
) -> (
    tempfile::TempDir,
    HeadlessAppContext,
    WindowHandle<Shell>,
    Entity<Downloads>,
) {
    use rimstack_core::sources::pack::Snapshot;
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let (tmp, mut cx, shell, downloads) = opened_with(1.0, &first, |root, app| {
        a_kept_pack(root);
        let file = root.join("data/RimStack/pack.json");
        let mut kept = Snapshot::read(&file).unwrap();
        let two = |id: &String| ["3000000001", MISSING].contains(&id.as_str());
        kept.pack.members.retain(|id, _| two(id));
        kept.leaving.clear();
        kept.fresh.clear();
        prepare(&mut kept, app);
        kept.write(&file).unwrap();
        std::fs::create_dir_all(root.join("home/.local/share/Steam/steamapps")).unwrap();
        app.reread_folders();
        assert!(app.paths().steam);
        *app.steam_stand_in.lock().unwrap() = Some(crate::workspace::fetch::StandIn {
            refuses,
            ..Default::default()
        });
    });
    wait(&mut cx, "the download list was not read", &|cx| {
        downloads.read(cx).list.action.subscribe
    });
    (tmp, cx, shell, downloads)
}

/// A mod of the pack that is not installed.
#[cfg(target_os = "linux")]
const MISSING: &str = "3100000009";

/// What Steam was asked for so far, after a minute's tick and the look it takes, if any.
#[cfg(target_os = "linux")]
fn asked_by_now(cx: &mut HeadlessAppContext, downloads: &Entity<Downloads>) -> Vec<String> {
    use crate::workspace::pack::From;
    cx.update(|cx| downloads.update(cx, |d, cx| d.pack_tick(cx)));
    cx.update(|cx| downloads.update(cx, |d, cx| d.check_pack(From::Kept, cx)));
    for _ in 0..50 {
        crate::ui::made_up::step(cx);
    }
    let app = cx.update(|cx| crate::ui::app(cx));
    let steam = app.steam_stand_in.lock().unwrap();
    steam.as_ref().unwrap().asked.clone()
}

/// Play waits for a new mod of the pack that Steam has yet to bring, and says why where Steam
/// refused it.
#[cfg(target_os = "linux")]
#[test]
fn play_waits_for_a_new_mod_of_the_pack_until_it_goes_on_without_it() {
    for refuses in [false, true] {
        let (_tmp, mut cx, _shell, downloads) = followed_with_steam(refuses, |kept, _| {
            kept.fresh.insert(MISSING.to_string());
            kept.awaited.insert(MISSING.to_string());
        });
        assert!(!asked_by_now(&mut cx, &downloads).is_empty());
        let found = coming(&mut cx, &downloads);
        assert_eq!(found.new, [MISSING]);
        assert_eq!(found.problem.is_some(), refuses);
        cx.update(|cx| downloads.update(cx, |d, cx| d.go_without(cx)));
        assert!(coming(&mut cx, &downloads).new.is_empty());
    }
}

/// An earlier run of RimStack could not ask Steam for a new mod of the pack, and was closed. The
/// next one asks by itself, and again once the wait after a refusal is over; so it does after
/// Steam has taken it, while the mod has not come.
#[cfg(target_os = "linux")]
#[test]
fn a_mod_steam_was_not_asked_for_is_asked_for_when_rimstack_starts_again() {
    let (_tmp, mut cx, _shell, downloads) = followed_with_steam(true, |kept, _| {
        kept.fresh.insert(MISSING.to_string());
        kept.awaited.insert(MISSING.to_string());
    });
    let subscribe = format!("subscribe {MISSING}");
    for _ in 0..3 {
        let asked = asked_by_now(&mut cx, &downloads);
        assert_eq!(asked, [&*subscribe], "refused, not asked before its time");
    }
    let (said, _) = cx.update(|cx| downloads.read(cx).pack_said());
    let again = |line: &String| line.contains("RimStack asks Steam again in a few minutes");
    assert!(said.iter().any(again), "{said:?}");

    let app = cx.update(|cx| crate::ui::app(cx));
    *app.steam_stand_in.lock().unwrap() = Some(Default::default());
    cx.update(|cx| downloads.update(cx, |d, _| d.steam_may_be_asked_again()));
    for _ in 0..3 {
        let asked = asked_by_now(&mut cx, &downloads);
        assert_eq!(asked, [&*subscribe], "taken, not asked before its time");
    }
    cx.update(|cx| downloads.update(cx, |d, _| d.steam_may_be_asked_again()));
    for _ in 0..3 {
        let asked = asked_by_now(&mut cx, &downloads);
        assert_eq!(asked, [&*subscribe, &*subscribe], "it has not come");
    }
}

/// A new mod of the pack was asked of Steam and has not come yet: the card says that it comes by
/// itself, with no Apply and no change counted. Unticked, it is a choice to apply.
#[cfg(target_os = "linux")]
#[test]
fn a_mod_on_its_way_from_steam_asks_nothing_of_the_player() {
    let (_tmp, mut cx, _shell, downloads) = followed_with_steam(false, |kept, _| {
        kept.fresh.insert(MISSING.to_string());
        kept.awaited.insert(MISSING.to_string());
    });
    let asked = asked_by_now(&mut cx, &downloads);
    assert_eq!(asked, [format!("subscribe {MISSING}")]);
    let card = |cx: &mut HeadlessAppContext| {
        cx.update(|cx| {
            let d = downloads.read(cx);
            let counted = crate::ui::counts::read(cx).pack;
            (d.pack_said().0, d.pack_applies(), counted)
        })
    };
    let (said, applies, counted) = card(&mut cx);
    let comes = |line: &String| line.starts_with("1 mod is on its way from Steam");
    assert!(said.iter().any(comes), "{said:?}");
    assert_eq!((applies, counted), (false, 0));
    cx.update(|cx| downloads.update(cx, |d, cx| d.tick_in_pack(MISSING, false, cx)));
    let (said, applies, _) = card(&mut cx);
    assert!(said.is_empty() && applies, "{said:?}");
}

/// One mod waited for Steam already, and one is new in the pack: one visit asks for both, and a
/// single line counts what was saved. The new one is not put on the download list, which would
/// offer SteamCMD for it; one that is there from an earlier RimStack leaves it as it comes.
#[cfg(target_os = "linux")]
#[test]
fn mods_that_come_one_after_the_other_are_asked_for_at_once_and_counted_in_one_line() {
    const SECOND: &str = "3100000010";
    const ONE_SAVED: &str = "Followed by itself and saved: 1 activated, 0 deactivated.";
    const BOTH_SAVED: &str = "Followed by itself and saved: 2 activated, 0 deactivated.";
    let (tmp, mut cx, _shell, downloads) = followed_with_steam(true, |kept, app| {
        kept.pack.members.insert(SECOND.into(), "Core".into());
        kept.fresh.insert(MISSING.to_string());
        kept.fresh.insert(SECOND.to_string());
        kept.awaited.insert(MISSING.to_string());
        app.add_pack_to_list(&[(MISSING.to_string(), "Not Yet Here".to_string())]);
    });
    let asked = asked_by_now(&mut cx, &downloads);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let both = |line: &String| line.contains(MISSING) && line.contains(SECOND);
    assert!(asked.iter().all(both), "{asked:?}");
    let listed = |cx: &mut HeadlessAppContext, id: &str| {
        let ids = cx.update(|cx| crate::ui::app(cx).listed_ids());
        ids.iter().any(|listed| listed == id)
    };
    assert!(listed(&mut cx, MISSING) && !listed(&mut cx, SECOND));

    let comes = |cx: &mut HeadlessAppContext, id: &str, package: &str| {
        let folder = tmp.path().join("fx/game/Mods").join(id).join("About");
        std::fs::create_dir_all(&folder).unwrap();
        let about = format!(
            "<ModMetaData><packageId>{package}</packageId><name>{package}</name><supportedVersions><li>1.6</li></supportedVersions></ModMetaData>"
        );
        std::fs::write(folder.join("About.xml"), about).unwrap();
        cx.update(|cx| crate::ui::app(cx).rescan_soon());
    };
    let counted = |cx: &gpui::App| -> Vec<String> {
        let (said, _) = downloads.read(cx).pack_said();
        let of_saves = |line: &String| line.starts_with("Followed by itself and saved");
        said.into_iter().filter(of_saves).collect()
    };
    comes(&mut cx, MISSING, "Late.Arrival");
    wait(&mut cx, "the first did not join the list", &|cx| {
        counted(cx) == [ONE_SAVED]
    });
    assert!(!listed(&mut cx, MISSING), "nothing is left to download");
    comes(&mut cx, SECOND, "Later.Arrival");
    wait(&mut cx, "the second did not join the list", &|cx| {
        counted(cx) == [BOTH_SAVED]
    });
}

/// What Apply asks of Steam is not asked again by the pack followed by itself a minute later.
#[cfg(target_os = "linux")]
#[test]
fn a_mod_chosen_by_hand_is_asked_of_steam_once() {
    let (_tmp, mut cx, _shell, downloads) = followed_with_steam(false, |_, _| {});
    assert!(asked_by_now(&mut cx, &downloads).is_empty(), "only shown");
    cx.update(|cx| {
        downloads.update(cx, |d, cx| {
            d.tick_in_pack(MISSING, true, cx);
            d.apply_pack(cx);
        })
    });
    let once = [format!("subscribe {MISSING}")];
    for _ in 0..3 {
        assert_eq!(asked_by_now(&mut cx, &downloads), once);
    }
    let listed = cx.update(|cx| crate::ui::app(cx).listed_ids());
    assert!(
        !listed.contains(&MISSING.to_string()),
        "Steam brings it: {listed:?}"
    );
}

/// The mod that waits is unticked when RimStack starts, and another change is followed. Ticked
/// again, it is asked for.
#[cfg(target_os = "linux")]
#[test]
fn a_mod_ticked_again_is_asked_of_steam_whatever_was_followed_before() {
    use rimstack_core::sources::pack::Snapshot;
    const DELTA: &str = "3000000004";
    let (tmp, mut cx, _shell, downloads) = followed_with_steam(false, |kept, app| {
        kept.pack.members.insert(DELTA.into(), "Core".into());
        kept.fresh.insert(MISSING.to_string());
        kept.awaited.insert(MISSING.to_string());
        app.keep_pack_unticked(vec![MISSING.to_string()]);
    });
    assert!(asked_by_now(&mut cx, &downloads).is_empty(), "unticked");
    let file = tmp.path().join("data/RimStack/pack.json");
    crate::jobs::waiting_here(|| {
        let mut kept = Snapshot::read(&file).unwrap();
        kept.fresh.insert(DELTA.to_string());
        kept.write(&file).unwrap();
    });
    assert!(asked_by_now(&mut cx, &downloads).is_empty());
    let list = tmp.path().join("fx/config/Config/ModsConfig.xml");
    let list = std::fs::read_to_string(list).unwrap();
    assert!(list.contains("fixture.workshop3"), "Delta was followed");
    cx.update(|cx| downloads.update(cx, |d, cx| d.tick_in_pack(MISSING, true, cx)));
    assert_eq!(asked_by_now(&mut cx, &downloads).len(), 1);
}

/// The game emptied its list. Followed by itself, the pack changes nothing in what is left of it
/// and the card says what it waits for; once the list is back, the changes are made.
#[cfg(target_os = "linux")]
#[test]
fn the_pack_followed_by_itself_waits_for_the_whole_list_to_be_back() {
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let (mut whole, mut emptied) = (String::new(), String::new());
    let (tmp, mut cx, _shell, downloads) = opened_with(1.0, &first, |root, app| {
        a_kept_pack(root);
        let list = root.join("fx/config/Config/ModsConfig.xml");
        whole = std::fs::read_to_string(&list).unwrap();
        let (from, to) = ("<activeMods>", "</activeMods>");
        let (before, rest) = whole.split_once(from).unwrap();
        let (_, after) = rest.split_once(to).unwrap();
        emptied = format!("{before}{from}<li>ludeon.rimworld</li>{to}{after}");
        std::fs::write(&list, &emptied).unwrap();
        app.reread_folders();
    });
    let list = tmp.path().join("fx/config/Config/ModsConfig.xml");
    let says = |cx: &gpui::App| downloads.read(cx).pack_said();
    wait(&mut cx, "the pack was not looked at", &|cx| says(cx).1);
    for _ in 0..50 {
        crate::ui::made_up::step(&cx);
    }
    assert_eq!(std::fs::read_to_string(&list).unwrap(), emptied);
    assert!(cx.update(|cx| says(cx)).0.is_empty());

    // Not followed by itself any more, nothing waits.
    let follows = |cx: &mut gpui::App, on: &str| {
        let kept = crate::ui::app(cx).keep_setting("packApplies", on);
        kept.unwrap();
        downloads.update(cx, |d, cx| d.pack_tick(cx));
    };
    cx.update(|cx| follows(cx, "off"));
    wait(&mut cx, "the card still says it waits", &|cx| !says(cx).1);
    cx.update(|cx| {
        follows(cx, "on");
        downloads.update(cx, |d, cx| {
            d.check_pack(crate::workspace::pack::From::Kept, cx)
        });
    });
    wait(&mut cx, "the pack does not wait again", &|cx| says(cx).1);

    std::fs::write(&list, &whole).unwrap();
    cx.update(|cx| crate::jobs::waiting_here(|| crate::ui::app(cx).reread_folders()));
    cx.update(|cx| downloads.update(cx, |d, cx| d.pack_tick(cx)));
    wait(&mut cx, "the changes were not made", &|cx| {
        let done = "Followed by itself and saved: 1 activated, 1 deactivated.";
        says(cx).0.iter().any(|line| line == done) && !says(cx).1
    });
}

#[cfg(target_os = "linux")]
#[test]
fn downloads_fits_the_first_window_at_every_text_size() {
    check_scene(
        "Downloads, first window",
        30,
        &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1),
        |text_scale, window| drawn(text_scale, window, None),
    );
}

#[cfg(target_os = "linux")]
#[test]
fn downloads_fits_the_smallest_window_at_every_text_size() {
    check_scene(
        "Downloads, smallest window",
        30,
        &|theme| size(theme.sized(1000.), theme.sized(560.)),
        |text_scale, window| drawn(text_scale, window, None),
    );
}

#[cfg(target_os = "linux")]
#[test]
fn downloads_fits_the_first_window_with_its_side_pane_at_its_least() {
    check_scene(
        "Downloads, first window, side pane at its least",
        30,
        &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1),
        |text_scale, window| drawn(text_scale, window, Some(px(0.))),
    );
}

#[cfg(target_os = "linux")]
fn show_commits(cx: &mut HeadlessAppContext, downloads: &Entity<Downloads>) -> ModId {
    let id = cx.update(|cx| {
        downloads.update(cx, |d, cx| {
            let id = d.first_behind().unwrap();
            d.toggle_commits(id, cx);
            id
        })
    });
    let started = Instant::now();
    while !cx.update(|cx| downloads.read(cx).commits.contains_key(&id)) {
        assert!(started.elapsed() < Duration::from_secs(20), "no commits");
        crate::ui::made_up::step(cx);
    }
    id
}

#[cfg(target_os = "linux")]
#[test]
fn a_git_mod_behind_opens_the_commits_its_update_brings() {
    let (_tmp, mut cx, _shell, downloads) =
        opened(1.0, &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1));
    let id = show_commits(&mut cx, &downloads);
    let texts: Vec<String> = cx.update(|cx| {
        let notes = &downloads.read(cx).commits[&id];
        notes.iter().map(|note| note.text.clone()).collect()
    });
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert_eq!(texts[0], "Fix an error on loading an old save");
    cx.update(|cx| downloads.update(cx, |d, cx| d.toggle_commits(id, cx)));
    assert!(cx.update(|cx| downloads.read(cx).commits.is_empty()));
}

#[cfg(target_os = "linux")]
#[test]
fn downloads_fits_the_smallest_window_with_commits_shown() {
    check_scene(
        "Downloads, commits shown, smallest window",
        30,
        &|theme| size(theme.sized(1000.), theme.sized(560.)),
        |text_scale, window| {
            let (_tmp, mut cx, shell, downloads) = opened(text_scale, window);
            show_commits(&mut cx, &downloads);
            drawn_again(&mut cx, shell, &downloads)
        },
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_side_pane_moves_by_its_keys_and_keeps_its_width() {
    let (_tmp, mut cx, shell, downloads) =
        opened(1.0, &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1));
    let theme = cx.update(|cx| cx.global::<Theme>().clone());
    let left = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("left").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let shown = cx
        .update_window(shell.into(), |_, window, cx| {
            downloads.update(cx, |d, cx| {
                let shown = d.side_shown(&theme, window).unwrap();
                d.side.nudge(&left, shown, cx);
                d.side_shown(&theme, window)
            })
        })
        .unwrap();
    let wider = crate::ui::divider::SidePane::first(&theme) + theme.sized(24.);
    assert_eq!(shown, Some(wider), "Left widens the pane on the right");
    cx.advance_clock(crate::ui::divider::SETTLED * 2);
    cx.run_until_parked();
    let kept = cx.update(|cx| crate::ui::app(cx).side_pane("Downloads"));
    assert_eq!(kept, Some(f32::from(wider).round()));
}

#[cfg(target_os = "linux")]
#[test]
fn a_mod_sent_to_steam_leaves_the_updates_once_steam_has_downloaded_it() {
    let (tmp, mut cx, _shell, downloads) =
        opened(1.0, &|_| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1));
    let id = cx.update(|cx| {
        downloads.update(cx, |d, _| {
            let id = d.updates.by_steam().next().unwrap().id.clone();
            d.asked_of_steam.insert(id.clone());
            id
        })
    });
    let look = |cx: &mut HeadlessAppContext, looks: u32| {
        for _ in 0..looks * crate::ui::game::HIDDEN_LOOKS_ONE_IN {
            cx.advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
        }
    };
    look(&mut cx, 1);
    let record = tmp.path().join("fx/steam/workshop/appworkshop_294100.acf");
    let text = std::fs::read_to_string(&record).unwrap();
    let at = text.find(&format!("\"{id}\"")).unwrap();
    let field = at + text[at..].find("\"timeupdated\"").unwrap();
    let value = field + text[field..].find('\n').unwrap();
    let now = crate::workspace::now_secs();
    let rewritten = format!(
        "{}\"timeupdated\"\t\t\"{now}\"{}",
        &text[..field],
        &text[value..]
    );
    std::fs::write(&record, rewritten).unwrap();
    look(&mut cx, 3);
    cx.update(|cx| {
        let d = downloads.read(cx);
        assert!(!d.asked_of_steam.contains(&id), "still sent to Steam");
        assert!(d.updates.by_steam().all(|row| row.id != id));
    });
}
