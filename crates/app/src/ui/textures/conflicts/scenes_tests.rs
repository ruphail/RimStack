use super::Narrow;
use super::tests::{Opened, Shape, first_window, id_of, opened, settle};
use crate::ui::widgets::watch;
use crate::workspace::textures::conflict_list::{ByReview, Filters};

fn drawn_after(text_scale: f32, window: Shape<'_>, set: fn(&mut Opened)) -> Vec<watch::Seen> {
    let mut opened = opened(text_scale, window, false);
    set(&mut opened);
    let draw = |opened: &mut Opened| {
        let view = opened.view.clone();
        opened.cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
        opened
            .cx
            .update_window(opened._shell.into(), |_, window, cx| {
                window.draw(cx).clear(cx)
            })
            .unwrap();
        opened.cx.run_until_parked();
    };
    draw(&mut opened);
    watch::start();
    draw(&mut opened);
    watch::take()
}

fn both_windows(name: &str, least: usize, set: fn(&mut Opened)) {
    let scene = |text_scale, window: Shape<'_>| drawn_after(text_scale, window, set);
    crate::ui::layout_checks::check_scene(
        &format!("{name}, first window"),
        least,
        &first_window,
        scene,
    );
    crate::ui::layout_checks::check_scene(
        &format!("{name}, smallest window"),
        least,
        &|theme| gpui::size(theme.sized(1000.), theme.sized(560.)),
        scene,
    );
}

#[test]
fn the_conflicts_filtered_and_narrowed_fit() {
    both_windows("Conflicts filtered", 12, |opened| {
        let id = id_of(opened, "fixture-035");
        let view = opened.view.clone();
        opened.cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.narrow_to(Narrow::Mod(id), cx);
                let filters = Filters {
                    sizes: true,
                    by_review: ByReview::ToReview,
                    ..Filters::default()
                };
                view.set_filters(filters, cx);
            })
        });
    });
}

#[test]
fn the_end_of_the_list_fits() {
    both_windows("Conflicts reviewed", 8, |opened| {
        for _ in 0..2 {
            let view = opened.view.clone();
            settle(&mut opened.cx, move |cx| {
                view.read(cx).survey.drawn.is_some()
            });
            let view = opened.view.clone();
            opened
                .cx
                .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
            opened.cx.run_until_parked();
        }
        let view = opened.view.clone();
        settle(&mut opened.cx, move |cx| view.read(cx).done());
    });
}

#[test]
fn a_reviewed_texture_fits() {
    both_windows("Conflicts, one reviewed", 12, |opened| {
        let view = opened.view.clone();
        settle(&mut opened.cx, move |cx| {
            view.read(cx).survey.drawn.is_some()
        });
        let view = opened.view.clone();
        opened
            .cx
            .update(|cx| view.update(cx, |view, cx| view.keep_current(cx)));
        let moved = view.clone();
        settle(&mut opened.cx, move |cx| moved.read(cx).chosen == 1);
        opened.cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.look_at(0, cx);
                view.focus_on("fixture.mod038", cx);
            })
        });
        settle(&mut opened.cx, move |cx| {
            let view = view.read(cx);
            let looked = view.survey.of.as_ref();
            looked.is_some_and(|(e, l)| l.entries[*e].state.is_reviewed())
        });
    });
}

#[test]
fn a_mixed_set_fits() {
    both_windows("Conflicts, a mixed set", 12, |opened| {
        let app = opened.cx.update(|cx| crate::ui::app(cx));
        let list = opened
            .cx
            .update(|cx| opened.view.read(cx).list().unwrap().clone());
        let dog = list
            .entries
            .iter()
            .position(|e| e.item.key == "things/pawn/dog*")
            .unwrap();
        let north = *list.entries[dog]
            .item
            .members
            .iter()
            .find(|&&t| list.textures[t].texture.name.ends_with("_north"))
            .unwrap();
        crate::jobs::waiting_here(|| app.use_one(&list, dog, north, "fixture.mod038")).unwrap();
        opened.cx.update(|_| app.textures_changed());
        let view = opened.view.clone();
        settle(&mut opened.cx, move |cx| {
            let list = view.read(cx).list().unwrap().clone();
            list.in_use_owners(dog).len() == 2
        });
        let view = opened.view.clone();
        opened
            .cx
            .update(|cx| view.update(cx, |view, cx| view.look_at(1, cx)));
    });
}

#[test]
fn the_steam_notice_fits() {
    both_windows("Conflicts with Steam's files", 12, |opened| {
        let app = opened.cx.update(|cx| crate::ui::app(cx));
        let list = opened
            .cx
            .update(|cx| opened.view.read(cx).list().unwrap().clone());
        let dog = list
            .entries
            .iter()
            .position(|e| e.item.key == "things/pawn/dog*")
            .unwrap();
        crate::jobs::waiting_here(|| app.use_version(&list, dog, "fixture.mod038")).unwrap();
        let side = opened
            ._tmp
            .path()
            .join("fx/game/Mods/fixture-035/Textures/Things/Pawn/Dog_north.png");
        std::fs::write(&side, b"put back").unwrap();
        opened.cx.update(|_| app.textures_changed());
        let view = opened.view.clone();
        settle(&mut opened.cx, move |cx| {
            view.read(cx)
                .list()
                .is_some_and(|l| !l.brought_back.is_empty())
        });
    });
}

fn with_a_choice(opened: &mut Opened) {
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    let list = opened
        .cx
        .update(|cx| opened.view.read(cx).list().unwrap().clone());
    let dog = list
        .entries
        .iter()
        .position(|e| e.item.key == "things/pawn/dog*")
        .unwrap();
    crate::jobs::waiting_here(|| app.use_version(&list, dog, "fixture.mod038")).unwrap();
    opened.cx.update(|_| app.textures_changed());
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        view.read(cx).list().is_some_and(|l| l.overrides == 1)
    });
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.look_at(1, cx)));
}

#[test]
fn a_choice_to_reset_fits() {
    both_windows("Conflicts, one chosen", 12, with_a_choice);
}

#[test]
fn what_a_reset_would_change_fits() {
    both_windows("Conflicts, a mod reset", 10, |opened| {
        with_a_choice(opened);
        let id = id_of(opened, "fixture-035");
        let view = opened.view.clone();
        opened.cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.narrow_to(Narrow::Mod(id), cx);
                view.start_resetting(cx);
            })
        });
        opened.cx.run_until_parked();
    });
}

#[test]
fn what_using_a_mod_everywhere_would_change_fits() {
    both_windows("Conflicts, a mod everywhere", 10, |opened| {
        let id = id_of(opened, "fixture-035");
        let view = opened.view.clone();
        opened.cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.narrow_to(Narrow::Mod(id), cx);
                view.start_preferring_everywhere(id, cx);
            })
        });
    });
}
