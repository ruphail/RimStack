use super::surface_tests::{draw, look_at};
use super::tests::{Opened, first_window, opened, opened_with, settle};
use super::two::Look;

fn focused_key(opened: &mut Opened) -> String {
    opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        list.owner(view.survey.focus).key.clone()
    })
}

#[test]
fn a_focus_kept_through_a_read_that_drops_a_version_still_draws() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.set_look(Look::Wipe, cx)));
    let versions = |opened: &mut Opened| {
        opened.cx.update(|cx| {
            let list = opened.view.read(cx).list().unwrap().clone();
            let rocket = list
                .entries
                .iter()
                .find(|e| e.item.key == "things/item/rocket");
            list.textures[rocket.unwrap().item.members[0]]
                .texture
                .versions
                .len()
        })
    };
    let before = versions(&mut opened);
    let gone = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-038/Textures/Things/Item/Rocket.png");
    std::fs::remove_file(gone).unwrap();
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    opened.cx.update(|_| app.textures_changed());
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        let list = view.read(cx).list().unwrap().clone();
        let rocket = list
            .entries
            .iter()
            .find(|e| e.item.key == "things/item/rocket");
        list.textures[rocket.unwrap().item.members[0]]
            .texture
            .versions
            .len()
            < before
    });
    draw(&mut opened);
    assert_eq!(focused_key(&mut opened), "fixture.mod035");
}

/// Fixture 036 has the dog's south side alone, which is not the set's first.
fn south_of_036(root: &std::path::Path) {
    let at = root.join("fx/game/Mods/fixture-036/Textures/Things/Pawn/Dog_south.png");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 90, 40, 255]))
        .save(at)
        .unwrap();
}

#[test]
fn a_mod_focused_is_the_one_used_on_every_side_it_has() {
    let mut opened = opened_with(1.0, &first_window, false, &south_of_036);
    look_at(&mut opened, "things/pawn/dog*");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod036", cx);
            view.use_focused(cx);
        })
    });
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).undo_ready());
    let pawn = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn");
    assert!(!pawn.join("Dog_south.png").exists(), "036's south is used");
    assert!(pawn.join("Dog_north.png").exists(), "036 has no north");
}

#[test]
fn a_version_is_numbered_with_the_digit_that_uses_it() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    draw(&mut opened);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    let seen: Vec<String> = crate::ui::widgets::watch::take()
        .into_iter()
        .map(|s| s.text.to_string())
        .collect();
    let place = opened.cx.update(|cx| {
        let list = opened.view.read(cx).list().unwrap().clone();
        let owner = list
            .owners
            .iter()
            .find(|o| o.key == "fixture.mod035")
            .unwrap();
        (owner.place.unwrap() + 1).to_string()
    });
    assert!(!seen.contains(&place), "{seen:?}");
    for digit in ["1", "2", "3", "4"] {
        assert!(seen.iter().any(|s| s == digit), "{digit} in {seen:?}");
    }
}

#[test]
fn a_read_that_adds_a_version_after_the_opacity_was_read_lists_it() {
    let mut opened = opened(1.0, &first_window, false);
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).faint.is_some());
    let added = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-037/Textures/Things/Item/Rocket.png");
    std::fs::create_dir_all(added.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([1, 2, 3, 255]))
        .save(added)
        .unwrap();
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    app.textures_changed();
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        let list = view.read(cx).list().unwrap().clone();
        let rocket = list
            .entries
            .iter()
            .find(|e| e.item.key == "things/item/rocket");
        list.textures[rocket.unwrap().item.members[0]]
            .texture
            .versions
            .len()
            == 5
    });
    draw(&mut opened);
}

fn replace_list(
    opened: &mut Opened,
    change: impl FnOnce(&mut crate::workspace::textures::conflict_list::ConflictList),
) {
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, _| {
            let mut list = view.list.clone().unwrap();
            change(std::sync::Arc::make_mut(&mut list));
            view.list = Some(list);
            view.relist();
        })
    });
}

#[test]
fn a_texture_kept_while_the_list_was_read_again_is_the_one_marked() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
    replace_list(&mut opened, |list| list.entries.reverse());
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).undo_ready());
    let states: Vec<(String, bool)> = opened.cx.update(|cx| {
        let list = opened.view.read(cx).list().unwrap().clone();
        list.entries
            .iter()
            .map(|e| (e.item.key.clone(), e.state.is_reviewed()))
            .collect()
    });
    for (key, reviewed) in states {
        assert_eq!(reviewed, key == "things/item/rocket", "{key}");
    }
}

#[test]
fn a_preference_planned_before_the_list_was_read_again_is_shown_and_done() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/pawn/dog*");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            view.start_preferring(cx);
        })
    });
    replace_list(&mut opened, |list| list.entries.reverse());
    draw(&mut opened);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    let seen = crate::ui::widgets::watch::take();
    let said: Vec<&str> = seen.iter().map(|s| s.text.as_ref()).collect();
    assert!(said.contains(&"things/item/rocket"), "{said:?}");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.prefer(cx)));
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).undo_ready());
    let pawn = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn");
    assert!(!pawn.join("Dog_north.png").exists());
    let archived = opened._tmp.path().join("fx/game/Mods/fixture-036");
    assert!(
        archived.join("Assets.zip.stamps").is_file(),
        "the rocket in 036's archive is covered"
    );
}

fn drawn_files(opened: &mut Opened) -> Vec<String> {
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    let held = std::fs::read_dir(app.data_dir().join("cache"));
    let mut names: Vec<String> = held
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("drawn-texture-"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_read_that_finds_nothing_changed_keeps_the_pictures_drawn() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let before = drawn_files(&mut opened);
    assert!(!before.is_empty());
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    app.textures_changed();
    opened.cx.run_until_parked();
    assert_eq!(drawn_files(&mut opened), before);
}

#[test]
fn pictures_drawn_before_the_program_started_are_forgotten() {
    let mut opened = opened_with(1.0, &first_window, false, &|root: &std::path::Path| {
        let cache = root.join("data/RimStack/cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("drawn-texture-0000000000000000.png"), b"old").unwrap();
    });
    look_at(&mut opened, "things/item/rocket");
    let drawn = drawn_files(&mut opened);
    assert!(
        !drawn.contains(&"drawn-texture-0000000000000000.png".to_string()),
        "{drawn:?}"
    );
}

#[test]
fn textures_brought_back_from_the_history_are_renamed_off_the_window_s_thread() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/pawn/dog*");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            view.use_focused(cx);
        })
    });
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).undo_ready());
    let gone = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn/Dog_north.png");
    assert!(!gone.exists());
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    let line = app
        .history()
        .into_iter()
        .find(|l| !l.undo.is_empty())
        .unwrap();
    let shell = opened._shell;
    opened
        .cx
        .update_window(shell.into(), |shell, window, cx| {
            let lists = shell
                .downcast::<crate::ui::shell::Shell>()
                .unwrap()
                .read(cx)
                .lists
                .clone();
            lists.update(cx, |lists, cx| lists.revert(&line, window, cx));
        })
        .unwrap();
    opened.cx.run_until_parked();
    assert!(gone.exists());
}

#[test]
fn every_texture_listed_is_kept_at_once_and_undone_at_once() {
    let mut opened = opened(1.0, &first_window, false);
    let view = opened.view.clone();
    let listed = opened.cx.update(|cx| view.read(cx).listed().len());
    assert!(listed > 1);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.keep_listed(cx)));
    let waited = view.clone();
    settle(&mut opened.cx, move |cx| waited.read(cx).undo_ready());
    let reviewed = |opened: &mut Opened| {
        opened
            .cx
            .update(|cx| opened.view.read(cx).list().unwrap().reviewed)
    };
    assert_eq!(reviewed(&mut opened), listed);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.undo_last(cx)));
    let waited = view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).list().is_some_and(|l| l.reviewed == 0)
    });
}

#[test]
fn versions_of_different_sizes_are_told_apart() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("", cx);
            view.set_look(Look::Difference, cx);
        })
    });
    let waited = view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).difference.is_some()
    });
    let read = opened.cx.update(|cx| {
        let found = view.read(cx).difference.as_ref().unwrap();
        found.1.as_ref().map(|_| ()).map_err(Clone::clone)
    });
    assert!(read.is_ok(), "{read:?}");
    draw(&mut opened);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    let seen = crate::ui::widgets::watch::take();
    assert!(
        !seen
            .iter()
            .any(|s| s.text.as_ref() == "Difference needs two versions of the same size")
    );
}

#[test]
fn ctrl_and_the_wheel_zoom_the_versions() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    draw(&mut opened);
    let room = opened
        .cx
        .update(|cx| opened.view.read(cx).survey.room.get());
    let over = room.center();
    let wheel = |opened: &mut Opened, up: bool, control: bool| {
        let event = gpui::ScrollEvent {
            position: over,
            delta: gpui::ScrollDelta::Lines(gpui::point(0., if up { 1. } else { -1. })),
            modifiers: gpui::Modifiers {
                control,
                ..Default::default()
            },
            ..Default::default()
        };
        opened
            .cx
            .update_window(opened._shell.into(), |_, window, cx| {
                window.dispatch_event(gpui::PlatformInput::Scroll(event), cx);
            })
            .unwrap();
        opened.cx.run_until_parked();
        opened.cx.update(|cx| opened.view.read(cx).survey.zoom)
    };
    assert_eq!(wheel(&mut opened, true, false), 0.);
    assert_eq!(wheel(&mut opened, true, true), 1.);
    assert_eq!(wheel(&mut opened, true, true), 2.);
    assert_eq!(wheel(&mut opened, false, true), 1.);
    assert_eq!(wheel(&mut opened, false, true), 0.);
}
