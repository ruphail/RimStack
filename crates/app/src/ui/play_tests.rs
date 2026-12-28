use super::made_up::made_up;
use super::shell::Shell;
use super::{Options, install};
use crate::workspace::load_order::Side;
use gpui::{AppContext, HeadlessAppContext, WindowHandle, size};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn opened() -> (tempfile::TempDir, HeadlessAppContext, WindowHandle<Shell>) {
    opened_with(|_| {})
}

/// As `opened`, once `prepare` has changed the made-up install or its settings.
fn opened_with(
    prepare: impl FnOnce(&crate::App),
) -> (tempfile::TempDir, HeadlessAppContext, WindowHandle<Shell>) {
    let (tmp, mut cx, shell) = just_opened(prepare);
    let started = Instant::now();
    while active(&mut cx, shell) == 0 {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the made-up mods were not read"
        );
        crate::ui::made_up::step(&cx);
    }
    (tmp, cx, shell)
}

/// The window is there, and the mods are not read yet.
fn just_opened(
    prepare: impl FnOnce(&crate::App),
) -> (tempfile::TempDir, HeadlessAppContext, WindowHandle<Shell>) {
    let (tmp, app) = made_up();
    crate::jobs::waiting_here(|| prepare(&app));
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(super::assets::Assets));
    let options = Options {
        still: true,
        ..Options::default()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    let shell = cx
        .open_window(size(super::WINDOW.0, super::WINDOW.1), |window, cx| {
            cx.new(|cx| Shell::new(&options, window, cx))
        })
        .unwrap();
    (tmp, cx, shell)
}

fn active(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>) -> usize {
    cx.update(|cx| {
        shell
            .read(cx)
            .map(|shell| {
                shell
                    .sections
                    .mods
                    .read(cx)
                    .list
                    .read(cx)
                    .count(Side::Active)
            })
            .unwrap()
    })
}

#[test]
fn the_search_for_the_broken_mod_halves_the_list_and_gives_it_back() {
    let (_tmp, mut cx, shell) = opened();
    let all = active(&mut cx, shell);
    shell
        .update(&mut cx, |shell, _, cx| shell.start_hunt(Vec::new(), cx))
        .unwrap();
    cx.run_until_parked();
    let (hunting, asking) = cx.update(|cx| {
        let shell = shell.read(cx).unwrap();
        (shell.hunt.active, shell.hunt.asking)
    });
    assert!(hunting && asking);
    assert!(active(&mut cx, shell) < all, "a round deactivates suspects");
    shell
        .update(&mut cx, |shell, _, cx| shell.answer_hunt(true, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| shell.read(cx).unwrap().hunt.active));
    shell
        .update(&mut cx, |shell, _, cx| shell.end_hunt(false, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!cx.update(|cx| shell.read(cx).unwrap().hunt.active));
    assert_eq!(
        active(&mut cx, shell),
        all,
        "the list the search began with comes back"
    );
}

#[test]
fn the_search_goes_on_to_what_conflicts_with_the_mod_it_found() {
    let (_tmp, mut cx, shell) = opened();
    let all = active(&mut cx, shell);
    shell
        .update(&mut cx, |shell, _, cx| shell.start_hunt(Vec::new(), cx))
        .unwrap();
    cx.run_until_parked();
    for _ in 0..20 {
        if !cx.update(|cx| shell.read(cx).unwrap().hunt.asking) {
            break;
        }
        shell
            .update(&mut cx, |shell, _, cx| shell.answer_hunt(false, cx))
            .unwrap();
        cx.run_until_parked();
    }
    let found = cx.update(|cx| shell.read(cx).unwrap().hunt.found.clone());
    assert!(!found.is_empty());
    shell
        .update(&mut cx, |shell, _, cx| shell.hunt_with_found(cx))
        .unwrap();
    cx.run_until_parked();
    let (kept, listed) = cx.update(|cx| {
        let hunt = &shell.read(cx).unwrap().hunt;
        assert!(hunt.asking && hunt.tests_kept_alone);
        (hunt.kept.clone(), hunt.list.len())
    });
    assert_eq!(kept, [found]);
    assert_eq!(active(&mut cx, shell), listed);
    shell
        .update(&mut cx, |shell, _, cx| shell.answer_hunt(true, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| shell.read(cx).unwrap().hunt.kept_break_alone));
    shell
        .update(&mut cx, |shell, _, cx| shell.end_hunt(false, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(active(&mut cx, shell), all);
}

#[test]
fn the_search_bar_fits_in_each_of_its_states() {
    use super::layout_checks::check_scene;
    use super::widgets::watch;
    use crate::workspace::search::Hunt;
    let name = || "Vanilla Expanded Framework".to_string();
    let states = [
        (
            "a round",
            Hunt {
                active: true,
                asking: true,
                rounds: 11,
                suspects: 1_900,
                kept: vec![name()],
                ..Hunt::default()
            },
        ),
        (
            "a mod found",
            Hunt {
                active: true,
                found: name(),
                ..Hunt::default()
            },
        ),
        (
            "a conflict found",
            Hunt {
                active: true,
                found: name(),
                kept: vec![name()],
                ..Hunt::default()
            },
        ),
        (
            "the kept mod broken alone",
            Hunt {
                active: true,
                kept: vec![name()],
                kept_break_alone: true,
                ..Hunt::default()
            },
        ),
    ];
    for (state, hunt) in states {
        let smallest = |theme: &super::theme::Theme| size(theme.sized(1000.), theme.sized(560.));
        check_scene(state, 50, &smallest, |text_scale, window| {
            let (_tmp, app) = made_up();
            let text = crate::ui::made_up::text_system();
            let mut cx =
                HeadlessAppContext::with_asset_source(text, Arc::new(super::assets::Assets));
            let options = Options {
                demo: true,
                still: true,
                text_scale: Some(text_scale),
                ..Options::default()
            };
            cx.update(|cx| install(Arc::new(app), &options, cx));
            let shape = cx.update(|cx| window(cx.global::<super::theme::Theme>()));
            watch::start();
            let shell = cx
                .open_window(shape, |window, cx| {
                    cx.new(|cx| {
                        let mut shell = Shell::new(&options, window, cx);
                        shell.hunt = hunt.clone();
                        shell
                    })
                })
                .unwrap();
            cx.update_window(shell.into(), |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
            let seen = watch::take();
            assert!(
                seen.iter()
                    .any(|s| ["Stop", "Original list"].contains(&s.text.as_ref())),
                "{state}: the bar is not drawn"
            );
            seen
        });
    }
}

/// A quarter of a second goes by in the window, and a moment for the jobs.
fn passes(cx: &mut HeadlessAppContext) {
    cx.advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(5));
}

fn until(
    cx: &mut HeadlessAppContext,
    shell: WindowHandle<Shell>,
    what: &str,
    done: impl Fn(&Shell, &gpui::App) -> bool,
) {
    let started = Instant::now();
    while !cx.update(|cx| done(shell.read(cx).unwrap(), cx)) {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        passes(cx);
    }
}

fn press(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>) {
    shell
        .update(cx, |shell, _, cx| shell.press_play(cx))
        .unwrap();
}

/// The starts noted, the newest last: in a test no game runs.
fn starts(cx: &gpui::App) -> Vec<rimstack_core::kept::launches::Launch> {
    rimstack_core::kept::launches::read(&super::app(cx).launches_file())
}

/// The game was started with the made-up list before: what is wrong in it is known.
fn started_once(app: &crate::App) {
    let _list = crate::workspace::load_order::LoadOrder::read(app, true, None);
    app.record_launch();
}

fn steam(app: &crate::App, at_work: bool) {
    let steam = crate::workspace::fetch::StandIn {
        at_work,
        ..Default::default()
    };
    *app.steam_stand_in.lock().unwrap() = Some(steam);
}

/// The seventh of the made-up mods asks to load after the sixth, and comes before it at first.
fn in_order(list: &[String]) -> bool {
    let at = |id: &str| list.iter().position(|m| m == id);
    at("fixture.mod006") < at("fixture.mod007")
}

/// The box below Play asks, and nothing is waited for.
fn asks(shell: &Shell) -> bool {
    shell.before_play && shell.readying.is_none()
}

fn drawn(
    cx: &mut HeadlessAppContext,
    shell: WindowHandle<Shell>,
) -> Vec<super::widgets::watch::Seen> {
    super::widgets::watch::start();
    cx.update_window(shell.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx)
    })
    .unwrap();
    super::widgets::watch::take()
}

/// Clicks where `text` is drawn.
fn click(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>, text: &str) {
    use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let drawn = drawn(cx, shell);
    let Some(on) = drawn.iter().rfind(|s| s.text == text) else {
        panic!("{text} is not drawn");
    };
    let at = on.bounds.center();
    cx.update_window(shell.into(), |_, window, cx| {
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Play's box is closed, and nothing is waited for.
fn shut(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>) -> bool {
    cx.update(|cx| {
        let shell = shell.read(cx).unwrap();
        !shell.before_play && shell.readying.is_none()
    })
}

/// The box below Play says that the file was changed outside RimStack, and offers its list.
fn offers_file(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>) -> bool {
    let said = rimstack_core::rimworld::modsconfig::changed_outside();
    let said = crate::words::said_of(&said);
    let drawn = drawn(cx, shell);
    drawn.iter().any(|s| s.text == said.as_str())
}

/// The load order without one of its mods, not saved yet.
fn taken_out(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>, id: &str) -> Vec<String> {
    let app = cx.update(|cx| super::app(cx));
    let (all, fewer) = {
        let session = app.session();
        let all = session.current();
        let kept: Vec<String> = all.iter().filter(|other| *other != id).cloned().collect();
        (all.len(), kept)
    };
    assert_eq!(fewer.len() + 1, all, "{id} is not in the load order");
    shell
        .update(cx, |shell, _, cx| {
            let mods = shell.sections.mods.clone();
            mods.update(cx, |mods, cx| mods.use_list(fewer.clone(), cx));
        })
        .unwrap();
    until(cx, shell, "the change was not noticed", |_, cx| {
        crate::ui::around::read(cx).dirty
    });
    fewer
}

/// ModsConfig.xml as something outside RimStack leaves it: without the lines that hold `gone`.
fn written_outside(app: &crate::App, gone: &str) {
    // The times of files are told apart by the millisecond.
    std::thread::sleep(Duration::from_millis(20));
    let file = app.paths().mods_config().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let left: Vec<&str> = text.lines().filter(|line| !line.contains(gone)).collect();
    assert!(left.len() < text.lines().count());
    std::fs::write(&file, left.join("\n")).unwrap();
}

/// Play was started with the load order sorted and saved, and says nothing any more.
fn played_in_order(cx: &mut HeadlessAppContext, shell: WindowHandle<Shell>) -> Vec<String> {
    until(cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 2
    });
    let app = cx.update(|cx| super::app(cx));
    let last = cx.update(|cx| starts(cx)).pop().unwrap().ids;
    assert!(in_order(&last), "the load order was not sorted");
    assert!(!app.session().is_dirty());
    assert_eq!(app.session().saved(), last);
    assert!(in_order(&app.mods_config_list().unwrap()));
    assert!(shut(cx, shell), "Play's box is still open");
    last
}

#[test]
fn play_shows_what_is_in_its_way_before_starting() {
    let (_tmp, mut cx, shell) = opened();
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    let ways = cx.update(|cx| crate::ui::around::read(cx).in_the_way);
    assert!(!ways.is_empty(), "the made-up load order has an error");
    assert!(cx.update(|cx| starts(cx)).is_empty());
}

#[test]
fn one_press_of_play_sorts_the_load_order_saves_it_and_starts_the_game() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let app = cx.update(|cx| super::app(cx));
    assert!(!in_order(app.session().saved()));
    press(&mut cx, shell);
    played_in_order(&mut cx, shell);
}

#[test]
fn play_pressed_before_the_mods_are_read_waits_for_them() {
    let (_tmp, mut cx, shell) = just_opened(started_once);
    assert_eq!(active(&mut cx, shell), 0);
    press(&mut cx, shell);
    played_in_order(&mut cx, shell);
}

#[test]
fn with_sorting_left_to_the_player_play_says_what_it_would_move() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        app.keep_setting("sortBeforePlay", "off").unwrap();
    });
    until(&mut cx, shell, "the moves were not counted", |_, cx| {
        crate::ui::around::read(cx).sort_pending
    });
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(drawn(&mut cx, shell).iter().any(|s| s.text == "Sort first"));
    let app = cx.update(|cx| super::app(cx));
    assert!(!in_order(app.session().saved()));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);

    // On again, the same press sorts.
    app.keep_setting("sortBeforePlay", "on").unwrap();
    until(&mut cx, shell, "the setting was not followed", |_, cx| {
        !crate::ui::around::read(cx).sort_pending
    });
    shell
        .update(&mut cx, |shell, _, cx| shell.stop_waiting(cx))
        .unwrap();
    press(&mut cx, shell);
    played_in_order(&mut cx, shell);
}

/// Play pressed while Steam is at work, and its box open.
fn waiting_for_steam() -> (tempfile::TempDir, HeadlessAppContext, WindowHandle<Shell>) {
    let (tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        steam(app, true);
    });
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        shell.before_play
    });
    for _ in 0..40 {
        passes(&mut cx);
    }
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
    (tmp, cx, shell)
}

#[test]
fn play_waits_while_steam_is_at_work_and_then_starts_the_game_by_itself() {
    let (_tmp, mut cx, shell) = waiting_for_steam();
    let drawn = drawn(&mut cx, shell);
    for text in ["Waiting", "Steam is downloading for RimWorld…"] {
        assert!(drawn.iter().any(|s| s.text == text), "{text} is not drawn");
    }
    steam(&cx.update(|cx| super::app(cx)), false);
    played_in_order(&mut cx, shell);
}

#[test]
fn play_now_does_not_wait_for_steam_and_still_sorts() {
    let (_tmp, mut cx, shell) = waiting_for_steam();
    click(&mut cx, shell, "Play now");
    played_in_order(&mut cx, shell);
    for _ in 0..20 {
        passes(&mut cx);
    }
    assert_eq!(cx.update(|cx| starts(cx)).len(), 2, "started twice");
}

#[test]
fn play_now_saves_what_the_player_chose_to_save() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        steam(app, true);
    });
    let fewer = taken_out(&mut cx, shell, "fixture.mod030");
    press(&mut cx, shell);
    click(&mut cx, shell, "Save and play");
    until(&mut cx, shell, "Play does not wait", |shell, _| {
        shell.before_play && shell.readying.is_some()
    });
    click(&mut cx, shell, "Play now");
    let last = played_in_order(&mut cx, shell);
    assert_eq!(last.len(), fewer.len());
}

#[test]
fn the_saved_list_is_played_as_it_is_once_steam_is_done() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        steam(app, true);
    });
    let app = cx.update(|cx| super::app(cx));
    let saved = app.session().saved().to_vec();
    let fewer = taken_out(&mut cx, shell, "fixture.mod030");
    press(&mut cx, shell);
    click(&mut cx, shell, "Play with the saved list");
    for _ in 0..40 {
        passes(&mut cx);
    }
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1, "Steam is at work");
    steam(&app, false);
    until(&mut cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 2
    });
    assert_eq!(cx.update(|cx| starts(cx)).pop().unwrap().ids, saved);
    assert_eq!(app.mods_config_list().unwrap(), saved);
    assert_eq!(app.session().current(), fewer, "the change is still there");
}

#[test]
fn play_told_to_stop_waiting_starts_nothing() {
    let (_tmp, mut cx, shell) = waiting_for_steam();
    click(&mut cx, shell, "Stop waiting");
    assert!(shut(&mut cx, shell), "Play still waits");
    assert!(drawn(&mut cx, shell).iter().any(|s| s.text == "Play"));
    steam(&cx.update(|cx| super::app(cx)), false);
    for _ in 0..60 {
        passes(&mut cx);
    }
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
    let app = cx.update(|cx| super::app(cx));
    assert!(!in_order(app.session().saved()));

    // Pressed again, it plays.
    press(&mut cx, shell);
    played_in_order(&mut cx, shell);
}

#[test]
fn changes_not_saved_are_asked_about_before_they_are_sorted_saved_and_played() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let fewer = taken_out(&mut cx, shell, "fixture.mod030");
    press(&mut cx, shell);
    for _ in 0..20 {
        passes(&mut cx);
    }
    assert!(cx.update(|cx| asks(shell.read(cx).unwrap())));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
    click(&mut cx, shell, "Save and play");
    let last = played_in_order(&mut cx, shell);
    assert_eq!(last.len(), fewer.len());
}

#[test]
fn a_list_the_game_emptied_is_not_played_unasked() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        let file = app.paths().mods_config().unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let active = text.split("</activeMods>").next().unwrap().lines();
        let ids = active.filter_map(|line| line.trim().strip_prefix("<li>")?.strip_suffix("</li>"));
        let ids: Vec<String> = ids.map(String::from).collect();
        rimstack_core::kept::launches::record(&app.launches_file(), &ids, None, 1).unwrap();
        written_outside(app, "<li>fixture.");
    });
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(cx.update(|cx| shell.read(cx).unwrap().emptied.is_some()));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
}

#[test]
fn a_list_the_game_emptied_while_rimstack_is_open_is_not_played_unasked() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    press(&mut cx, shell);
    let last = played_in_order(&mut cx, shell);
    let app = cx.update(|cx| super::app(cx));
    written_outside(&app, "<li>fixture.");
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(cx.update(|cx| shell.read(cx).unwrap().emptied.is_some()));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 2);

    // The list RimStack still shows is the whole one.
    click(&mut cx, shell, "Save and play");
    until(&mut cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 3
    });
    assert_eq!(cx.update(|cx| starts(cx)).pop().unwrap().ids, last);
    assert_eq!(app.mods_config_list().unwrap(), last);
}

#[test]
fn a_list_changed_outside_rimstack_is_asked_about_and_played_when_chosen() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let app = cx.update(|cx| super::app(cx));
    let all = app.session().saved().len();
    written_outside(&app, "<li>fixture.mod030<");
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
    click(&mut cx, shell, "Use file version");
    let last = played_in_order(&mut cx, shell);
    assert_eq!(last.len() + 1, all);
    assert!(!last.iter().any(|id| id == "fixture.mod030"));
}

#[test]
fn a_list_that_cannot_be_read_is_told_of_before_it_is_played() {
    let (_tmp, mut cx, shell) = just_opened(|app| {
        let file = app.paths().mods_config().unwrap();
        std::fs::write(file, "<ModsConfigData>").unwrap();
    });
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    let around = cx.update(|cx| crate::ui::around::read(cx));
    assert_eq!(around.in_the_way.len(), 1, "{:?}", around.in_the_way);
    assert!(cx.update(|cx| starts(cx)).is_empty());
}

#[test]
fn a_list_damaged_while_rimstack_is_open_is_told_of_and_played_once_it_is_whole() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let app = cx.update(|cx| super::app(cx));
    let file = app.paths().mods_config().unwrap();
    let whole = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "<ModsConfigData>").unwrap();
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    let around = cx.update(|cx| crate::ui::around::read(cx));
    assert_eq!(around.in_the_way.len(), 1, "{:?}", around.in_the_way);
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);

    std::fs::write(&file, whole).unwrap();
    press(&mut cx, shell);
    assert!(shut(&mut cx, shell));
    press(&mut cx, shell);
    played_in_order(&mut cx, shell);
}

#[test]
fn a_saved_list_changed_outside_is_told_of_before_it_is_played_as_it_is() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let app = cx.update(|cx| super::app(cx));
    let fewer = taken_out(&mut cx, shell, "fixture.mod030");
    written_outside(&app, "<li>fixture.mod031<");
    press(&mut cx, shell);
    assert!(!offers_file(&mut cx, shell), "nobody has looked at it yet");
    click(&mut cx, shell, "Play with the saved list");
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(offers_file(&mut cx, shell));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);

    // Closed and opened again, it still says so.
    press(&mut cx, shell);
    assert!(shut(&mut cx, shell));
    press(&mut cx, shell);
    assert!(offers_file(&mut cx, shell));
    click(&mut cx, shell, "Play with the saved list");
    until(&mut cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 2
    });
    let last = cx.update(|cx| starts(cx)).pop().unwrap().ids;
    assert_eq!(app.mods_config_list().unwrap(), last);
    assert!(!last.iter().any(|id| id == "fixture.mod031"));
    assert_eq!(app.session().current(), fewer, "the change is still there");
}

#[test]
fn a_change_taken_back_while_play_waits_leaves_the_file_to_be_asked_about() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        steam(app, true);
    });
    let app = cx.update(|cx| super::app(cx));
    taken_out(&mut cx, shell, "fixture.mod030");
    press(&mut cx, shell);
    click(&mut cx, shell, "Save and play");
    for _ in 0..8 {
        passes(&mut cx);
    }
    written_outside(&app, "<li>fixture.mod031<");
    shell
        .update(&mut cx, |shell, _, cx| {
            let mods = shell.sections.mods.clone();
            mods.update(cx, |mods, cx| mods.undo(cx));
        })
        .unwrap();
    assert!(!app.session().is_dirty(), "the change was not taken back");
    steam(&app, false);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(offers_file(&mut cx, shell));
    assert_eq!(cx.update(|cx| starts(cx)).len(), 1);
}

#[test]
fn use_file_version_does_not_ask_again_about_the_errors_its_box_told_of() {
    let (_tmp, mut cx, shell) = opened();
    let app = cx.update(|cx| super::app(cx));
    written_outside(&app, "<li>fixture.mod030<");
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(cx.update(|cx| crate::ui::around::read(cx).errors));
    click(&mut cx, shell, "Use file version");
    until(&mut cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 1
    });
    let last = cx.update(|cx| starts(cx)).pop().unwrap().ids;
    assert!(!last.iter().any(|id| id == "fixture.mod030"));
}

#[test]
fn a_round_of_the_search_is_not_traded_for_a_list_changed_outside() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    let app = cx.update(|cx| super::app(cx));
    written_outside(&app, "<li>fixture.mod030<");
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    assert!(offers_file(&mut cx, shell));
    click(&mut cx, shell, "Find the broken mod");
    until(&mut cx, shell, "the search did not begin", |shell, cx| {
        shell.hunt.asking && crate::ui::around::read(cx).dirty
    });
    press(&mut cx, shell);
    assert!(cx.update(|cx| asks(shell.read(cx).unwrap())));
    assert!(!offers_file(&mut cx, shell));
}

#[test]
fn play_anyway_waits_for_steam_and_does_not_ask_the_same_again() {
    let (_tmp, mut cx, shell) = opened();
    press(&mut cx, shell);
    until(&mut cx, shell, "Play's box did not open", |shell, _| {
        asks(shell)
    });
    let app = cx.update(|cx| super::app(cx));
    steam(&app, true);
    click(&mut cx, shell, "Play anyway");
    for _ in 0..40 {
        passes(&mut cx);
    }
    assert!(cx.update(|cx| starts(cx)).is_empty(), "Steam is at work");
    steam(&app, false);
    until(&mut cx, shell, "the game was not started", |_, cx| {
        starts(cx).len() == 1
    });
    assert!(shut(&mut cx, shell));
}

#[test]
fn what_came_before_play_now_is_read() {
    let (tmp, mut cx, shell) = waiting_for_steam();
    let about = tmp.path().join("fx/game/Mods/came-late/About");
    std::fs::create_dir_all(&about).unwrap();
    let said = "<ModMetaData><packageId>Came.Late</packageId><name>Came Late</name></ModMetaData>";
    std::fs::write(about.join("About.xml"), said).unwrap();
    click(&mut cx, shell, "Play now");
    played_in_order(&mut cx, shell);
    let app = cx.update(|cx| super::app(cx));
    let read = crate::jobs::waiting_here(|| match &*app.library() {
        Ok((library, _)) => {
            let mut installed = library.installed.iter();
            installed.any(|m| m.path.ends_with("came-late"))
        }
        Err(_) => false,
    });
    assert!(read, "the mods were not read again");
}

#[test]
fn a_steam_that_may_be_at_what_play_went_on_without_is_waited_for_only_shortly() {
    let (_tmp, mut cx, shell) = opened_with(|app| {
        started_once(app);
        steam(app, true);
        app.keep_played_without(&["3999999999".to_string()].into());
    });
    press(&mut cx, shell);
    // Quarters of a second, those in which mods are read left out.
    let mut waited = 0;
    while cx.update(|cx| starts(cx)).len() < 2 {
        let reads = cx.update(|cx| {
            let work = crate::ui::around::read(cx).mods_work;
            super::app(cx).reading_mods() || !work.is_empty()
        });
        waited += u32::from(!reads);
        assert!(waited < 4 * 170, "it had the three minutes of any other");
        passes(&mut cx);
    }
}

#[test]
fn the_box_closes_once_what_it_asked_about_is_settled() {
    let (_tmp, mut cx, shell) = opened_with(started_once);
    taken_out(&mut cx, shell, "fixture.mod030");
    press(&mut cx, shell);
    assert!(cx.update(|cx| asks(shell.read(cx).unwrap())));
    shell
        .update(&mut cx, |shell, _, cx| {
            let mods = shell.sections.mods.clone();
            mods.update(cx, |mods, cx| mods.save(None, cx));
        })
        .unwrap();
    until(&mut cx, shell, "the box is still open", |shell, _| {
        !shell.before_play
    });
    taken_out(&mut cx, shell, "fixture.mod031");
    assert!(shut(&mut cx, shell), "the box opened by itself");
}

#[test]
fn what_play_waits_for_fits_at_every_text_size() {
    use super::layout_checks::check_scene;
    use super::theme::Theme;
    use super::widgets::watch::{self, Seen};
    use gpui::{Pixels, Size};
    let scene = |open: Option<&str>, text_scale: f32, window: &dyn Fn(&Theme) -> Size<Pixels>| {
        let (_tmp, app) = made_up();
        let text = crate::ui::made_up::text_system();
        let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(super::assets::Assets));
        let options = Options {
            demo: true,
            still: true,
            text_scale: Some(text_scale),
            open: open.map(String::from),
            ..Options::default()
        };
        cx.update(|cx| install(Arc::new(app), &options, cx));
        let shape = cx.update(|cx| window(cx.global::<Theme>()));
        watch::start();
        let shell = cx
            .open_window(shape, |window, cx| {
                cx.new(|cx| Shell::new(&options, window, cx))
            })
            .unwrap();
        cx.update_window(shell.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        watch::take()
    };
    let smallest = |theme: &Theme| size(theme.sized(1000.), theme.sized(560.));
    check_scene("Play waits", 5, &smallest, |text_scale, window| {
        // The box is drawn over the page: what is on that is left out.
        let page = scene(None, text_scale, window);
        let on_page = |seen: &Seen| {
            let mut page = page.iter();
            page.any(|other| other.text == seen.text && other.bounds == seen.bounds)
        };
        let seen = scene(Some("waiting"), text_scale, window).into_iter();
        let seen: Vec<Seen> = seen.filter(|seen| !on_page(seen)).collect();
        for text in ["Waiting", "Play now", "Stop waiting"] {
            assert!(seen.iter().any(|s| s.text == text), "{text} is not drawn");
        }
        seen
    });
}

#[test]
fn ctrl_k_finds_a_command_by_its_words_and_runs_it() {
    let (_tmp, mut cx, shell) = opened();
    shell
        .update(&mut cx, |shell, window, cx| shell.open_commands(window, cx))
        .unwrap();
    let commands = cx.update(|cx| shell.read(cx).unwrap().commands.clone().unwrap());
    cx.update(|cx| {
        commands.update(cx, |commands, cx| commands.type_text("sort load", cx));
    });
    cx.update_window(shell.into(), |_, window, cx| {
        commands.update(cx, |commands, cx| commands.run_first(window, cx));
    })
    .unwrap();
    let (closed, previewing) = cx.update(|cx| {
        let shell = shell.read(cx).unwrap();
        (
            shell.commands.is_none(),
            shell.sections.mods.read(cx).list.read(cx).previewing(),
        )
    });
    assert!(closed && previewing, "Sort was run");
}

fn first_run(
    text_scale: f32,
    window: &dyn Fn(&super::theme::Theme) -> gpui::Size<gpui::Pixels>,
    step: usize,
) -> (tempfile::TempDir, HeadlessAppContext, WindowHandle<Shell>) {
    let (tmp, app) = made_up();
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(super::assets::Assets));
    let options = Options {
        still: true,
        first: true,
        step,
        text_scale: Some(text_scale),
        ..Options::default()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    let shape = cx.update(|cx| window(cx.global::<super::theme::Theme>()));
    let shell = cx
        .open_window(shape, |window, cx| {
            cx.new(|cx| Shell::new(&options, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    (tmp, cx, shell)
}

#[test]
fn start_ends_the_first_run_and_keeps_the_setup_done() {
    let (_tmp, mut cx, shell) = first_run(1.0, &|_| size(super::WINDOW.0, super::WINDOW.1), 4);
    let first = cx.update(|cx| shell.read(cx).unwrap().first_run.clone().unwrap());
    cx.update(|cx| first.update(cx, |first, cx| first.press_start(cx)));
    cx.run_until_parked();
    assert!(cx.update(|cx| shell.read(cx).unwrap().first_run.is_none()));
    assert!(cx.update(|cx| super::app(cx).settings_report().setup_done));
}

#[test]
fn every_step_of_the_first_run_fits_at_every_text_size() {
    use super::layout_checks::check_scene;
    use super::widgets::watch;
    for step in 0..5 {
        let scene =
            move |text_scale: f32,
                  window: &dyn Fn(&super::theme::Theme) -> gpui::Size<gpui::Pixels>| {
                let (_tmp, mut cx, shell) = first_run(text_scale, window, step);
                watch::start();
                let first = cx.update(|cx| shell.read(cx).unwrap().first_run.clone().unwrap());
                cx.update(|cx| first.update(cx, |_, cx| cx.notify()));
                cx.update_window(shell.into(), |_, window, cx| window.draw(cx).clear(cx))
                    .unwrap();
                watch::take()
            };
        let smallest = |theme: &super::theme::Theme| size(theme.sized(1000.), theme.sized(560.));
        check_scene(&format!("first run step {step}"), 5, &smallest, scene);
    }
}

#[test]
fn the_list_offered_after_the_game_emptied_its_own_is_taken_when_pressed() {
    let (_tmp, mut cx, shell) = opened();
    let ids = vec!["ludeon.rimworld".to_string()];
    assert!(active(&mut cx, shell) > ids.len());
    shell
        .update(&mut cx, |shell, _, cx| {
            shell.heard_game(&super::game::Told::ResetByGame(ids), cx)
        })
        .unwrap();
    click(&mut cx, shell, "Restore last list");
    assert_eq!(active(&mut cx, shell), 1);
}
