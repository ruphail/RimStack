use super::tests::{Opened, first_window, opened, settle};
use crate::workspace::textures::conflict_list::{ByReview, Filters, State};

fn key_looked_at(opened: &mut Opened) -> String {
    opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        list.entries[view.listed()[view.chosen]].item.key.clone()
    })
}

fn look_at(opened: &mut Opened, key: &str) {
    let view = opened.view.clone();
    let key = key.to_string();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            let list = view.list().unwrap().clone();
            let at = view
                .listed()
                .iter()
                .position(|&e| list.entries[e].item.key == key);
            view.look_at(at.unwrap(), cx);
        })
    });
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        view.read(cx).survey.drawn.is_some()
    });
}

fn state_of(opened: &mut Opened, key: &str) -> State {
    opened.cx.update(|cx| {
        let list = opened.view.read(cx).list().unwrap().clone();
        let entry = list.entries.iter().find(|e| e.item.key == key).unwrap();
        entry.state.clone()
    })
}

fn draw(opened: &mut Opened) {
    let view = opened.view.clone();
    opened.cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            window.draw(cx).clear(cx)
        })
        .unwrap();
    opened.cx.run_until_parked();
}

fn texts(opened: &mut Opened) -> Vec<String> {
    draw(opened);
    crate::ui::widgets::watch::start();
    draw(opened);
    let seen = crate::ui::widgets::watch::take();
    seen.into_iter().map(|s| s.text.to_string()).collect()
}

#[test]
fn keep_current_marks_reviewed_and_moves_on() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).chosen == 1);
    assert!(state_of(&mut opened, "things/item/rocket").is_reviewed());
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn reviewing_the_last_filtered_texture_shows_the_list_done() {
    let mut opened = opened(1.0, &first_window, false);
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.set_filters(
                Filters {
                    sizes: true,
                    ..Filters::default()
                },
                cx,
            )
        })
    });
    look_at(&mut opened, "things/item/rocket");
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| waited.read(cx).done());
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t.starts_with("Reviewed ")), "{said:?}");
    assert!(said.iter().any(|t| t == "Clear filters"), "{said:?}");
}

#[test]
fn undo_after_use_restores_exactly_that_change() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/pawn/dog*");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            view.use_focused(cx)
        })
    });
    let side = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn/Dog_north.png");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| waited.read(cx).undo_ready());
    assert!(!side.exists());
    let other = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Item/Rocket.png");
    assert!(other.exists());
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.undo_last(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| !waited.read(cx).undo_ready());
    let side_again = side.clone();
    settle(&mut opened.cx, move |_| side_again.exists());
    assert!(other.exists());
}

#[test]
fn a_version_under_another_mod_s_archive_is_copied_into_it_and_undo_takes_the_copy_away() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.focus_on("fixture.mod038", cx)));
    let said = texts(&mut opened);
    assert!(
        said.iter()
            .any(|t| t.contains("Copies it into Fixture Mod 036")),
        "{said:?}"
    );
    let mods = opened._tmp.path().join("fx/game/Mods");
    let rocket = "Textures/Things/Item/Rocket.png";
    let (own, chosen) = (
        mods.join("fixture-036").join(rocket),
        mods.join("fixture-038").join(rocket),
    );
    let own_bytes = std::fs::read(&own).unwrap();
    let stamps = mods.join("fixture-036/Assets.zip.stamps");
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.use_focused(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| waited.read(cx).undo_ready());
    assert_eq!(
        std::fs::read(&own).unwrap(),
        std::fs::read(&chosen).unwrap()
    );
    assert!(stamps.is_file());
    let in_use = opened.cx.update(|cx| {
        let list = opened.view.read(cx).list().unwrap().clone();
        let t = list
            .textures
            .iter()
            .find(|t| t.texture.name == "things/item/rocket")
            .unwrap();
        list.owner(t.texture.versions[t.texture.in_use].owner)
            .key
            .clone()
    });
    assert_eq!(in_use, "fixture.mod038");

    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.undo_last(cx)));
    let gone = stamps.clone();
    settle(&mut opened.cx, move |_| !gone.exists());
    assert_eq!(std::fs::read(&own).unwrap(), own_bytes);
}

#[test]
fn difference_names_the_version_focused_and_the_one_in_use() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            view.set_look(super::two::Look::Difference, cx)
        })
    });
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).difference.is_some()
    });
    let said = texts(&mut opened);
    assert!(
        said.iter().any(|t| t.contains("Fixture Mod 038")
            && t.contains("Fixture Mod 035")
            && t.contains("pixels differ")),
        "{said:?}"
    );
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.set_look(super::two::Look::Wipe, cx)));
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t == "Fixture Mod 038"), "{said:?}");
}

#[test]
fn a_version_is_opened_from_its_menu_and_its_folder_where_it_has_one() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let sources = opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        let entry = &list.entries[view.listed()[view.chosen]];
        let versions = &list.textures[entry.item.members[0]].texture.versions;
        let named = |v: &rimstack_core::mods::versions::Version| list.owner(v.owner).name.clone();
        versions
            .iter()
            .map(|v| (named(v), v.files.is_empty()))
            .collect::<Vec<_>>()
    });
    assert!(
        sources.iter().any(|(_, packed_only)| *packed_only),
        "{sources:?}"
    );
    for (version, (name, packed_only)) in sources.into_iter().enumerate() {
        let view = opened.view.clone();
        let texts = opened
            .cx
            .update_window(opened._shell.into(), |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.open_menu(0, version, gpui::Point::default(), window, cx)
                });
                crate::ui::menu::texts(cx)
            })
            .unwrap();
        match packed_only {
            true => assert_eq!(
                texts,
                [name.as_str(), "Open image"],
                "only packed: no folder"
            ),
            false => assert_eq!(texts, [name.as_str(), "Open image", "Open folder"]),
        }
    }
}

fn keep(opened: &mut Opened) {
    let view = opened.view.clone();
    let place = opened.cx.update(|cx| view.read(cx).chosen);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
    settle(&mut opened.cx, move |cx| {
        let view = view.read(cx);
        view.chosen != place || view.done()
    });
}

#[test]
fn a_reviewed_texture_says_what_was_chosen_and_is_reviewed_again() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    look_at(&mut opened, "things/item/rocket");
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t.starts_with("You chose ")), "{said:?}");
    assert!(said.iter().any(|t| t == "Review again"), "{said:?}");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.review_again(cx)));
    settle(&mut opened.cx, move |cx| {
        let list = view.read(cx).list().unwrap().clone();
        let rocket = list
            .entries
            .iter()
            .find(|e| e.item.key == "things/item/rocket");
        rocket.unwrap().state == State::New
    });
    assert_eq!(key_looked_at(&mut opened), "things/item/rocket");
    let said = texts(&mut opened);
    assert!(!said.iter().any(|t| t == "Review again"), "{said:?}");
}

#[test]
fn among_the_reviewed_keeping_moves_to_the_next_listed() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    keep(&mut opened);
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.set_filters(
                Filters {
                    by_review: ByReview::Reviewed,
                    ..Filters::default()
                },
                cx,
            )
        })
    });
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    assert!(!opened.cx.update(|cx| view.read(cx).done()));
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn deciding_a_reviewed_texture_again_moves_on_without_ending_the_list() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    keep(&mut opened);
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    let view = opened.view.clone();
    assert!(!opened.cx.update(|cx| view.read(cx).done()));
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn reviewed_again_among_the_reviewed_leaves_the_list_for_the_next() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    keep(&mut opened);
    keep(&mut opened);
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.set_filters(
                Filters {
                    by_review: ByReview::Reviewed,
                    ..Filters::default()
                },
                cx,
            )
        })
    });
    look_at(&mut opened, "things/item/rocket");
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.review_again(cx)));
    let waited = view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).listed().len() == 1
    });
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn a_side_clicked_is_shown_alone_and_used_alone() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/pawn/dog*");
    let view = opened.view.clone();
    let (north, other) = opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            let (entry, list) = view.survey.of.clone().unwrap();
            let members = &list.entries[entry].item.members;
            let north = members
                .iter()
                .position(|&t| list.textures[t].texture.name.ends_with("_north"))
                .unwrap();
            (north, view.survey.focus)
        })
    });
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.open_version(other, north, cx)));
    assert_eq!(opened.cx.update(|cx| view.read(cx).full_shown().len()), 1);
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t == "Use for North only"), "{said:?}");
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.use_member(north, other, cx)));
    let pawn = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn");
    let gone = pawn.join("Dog_north.png");
    settle(&mut opened.cx, move |_| !gone.exists());
    assert!(pawn.join("Dog_south.png").exists() && pawn.join("Dog_east.png").exists());
    let waited = view.clone();
    settle(&mut opened.cx, move |cx| {
        let list = waited.read(cx).list().unwrap().clone();
        let dog = list
            .entries
            .iter()
            .position(|e| e.item.key == "things/pawn/dog*");
        list.in_use_owners(dog.unwrap()).len() == 2
    });
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn full_screen_side_by_side_keeps_and_moves_on_in_full_screen() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.full_screen_once_drawn(cx);
            view.set_side_by_side(true, cx);
        })
    });
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t.starts_with("Keep ")), "{said:?}");
    assert!(said.iter().any(|t| t == "Fixture Mod 036"), "{said:?}");
    keep(&mut opened);
    assert!(opened.cx.update(|cx| view.read(cx).full_screen()));
    assert_eq!(key_looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn every_choice_is_reset_once_confirmed_and_undo_makes_them_again() {
    let mut opened = opened(1.0, &first_window, false);
    let view = opened.view.clone();
    assert!(!texts(&mut opened).iter().any(|t| t == "Reset choices…"));
    look_at(&mut opened, "things/pawn/dog*");
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.focus_on("fixture.mod038", cx);
            view.use_focused(cx)
        })
    });
    let side = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn/Dog_north.png");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        let view = waited.read(cx);
        view.undo_ready() && view.list().is_some_and(|l| l.chosen)
    });
    assert!(!side.exists());
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.start_resetting(cx)));
    opened.cx.run_until_parked();
    let said = texts(&mut opened);
    assert!(said.iter().any(|t| t == "Reset choices…"), "{said:?}");
    assert!(
        said.iter().any(|t| t == "Reset all texture choices"),
        "{said:?}"
    );
    assert!(!side.exists());
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.reset(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).list().is_some_and(|l| !l.chosen)
    });
    assert!(side.exists());
    assert_eq!(state_of(&mut opened, "things/pawn/dog*"), State::New);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.undo_last(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).list().is_some_and(|l| l.chosen)
    });
    assert!(!side.exists());
    look_at(&mut opened, "things/pawn/dog*");
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.reset_looked_at(cx)));
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).list().is_some_and(|l| !l.chosen)
    });
    assert!(side.exists());
}
