use super::tests::{Opened, first_window, opened, settle};

fn press(opened: &mut Opened, key: &'static str) {
    let stroke = gpui::Keystroke::parse(key).unwrap();
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            window.dispatch_keystroke(stroke, cx)
        })
        .unwrap();
    opened.cx.run_until_parked();
}

fn focused(opened: &mut Opened) {
    let view = opened.view.clone();
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            view.update(cx, |view, cx| view.take_keys(window, cx))
        })
        .unwrap();
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).survey.drawn.is_some()
    });
}

fn looked_at(opened: &mut Opened) -> String {
    opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        list.entries[view.listed()[view.chosen]].item.key.clone()
    })
}

fn focus_owner(opened: &mut Opened) -> String {
    opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        list.owner(view.survey.focus).key.clone()
    })
}

#[test]
fn up_and_down_move_through_the_filtered_list() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    assert_eq!(looked_at(&mut opened), "things/item/rocket");
    press(&mut opened, "down");
    assert_eq!(looked_at(&mut opened), "things/pawn/dog*");
    press(&mut opened, "down");
    assert_eq!(looked_at(&mut opened), "things/pawn/dog*");
    press(&mut opened, "up");
    assert_eq!(looked_at(&mut opened), "things/item/rocket");
}

#[test]
fn left_and_right_move_the_focus_and_keep_it_across_files() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    assert_eq!(focus_owner(&mut opened), "fixture.mod035");
    press(&mut opened, "left");
    press(&mut opened, "left");
    assert_eq!(focus_owner(&mut opened), "fixture.mod038");
    press(&mut opened, "down");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).survey.drawn.is_some()
    });
    assert_eq!(looked_at(&mut opened), "things/pawn/dog*");
    assert_eq!(focus_owner(&mut opened), "fixture.mod038");
}

#[test]
fn digits_typed_in_the_filter_choose_nothing() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    let view = opened.view.clone();
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            view.update(cx, |view, cx| view.type_in_filter(window, cx))
        })
        .unwrap();
    press(&mut opened, "2");
    press(&mut opened, "space");
    assert!(!opened.cx.update(|cx| opened.view.read(cx).undo_ready()));
    let reviewed = opened
        .cx
        .update(|cx| opened.view.read(cx).list().unwrap().reviewed);
    assert_eq!(reviewed, 0);
    let text = opened
        .cx
        .update(|cx| opened.view.read(cx).filters.text.clone());
    assert_eq!(text, "2 ");
}

#[test]
fn enter_opens_full_screen_and_escape_returns_to_the_same_texture() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    press(&mut opened, "down");
    press(&mut opened, "enter");
    assert!(opened.cx.update(|cx| opened.view.read(cx).full_screen()));
    press(&mut opened, "escape");
    assert!(!opened.cx.update(|cx| opened.view.read(cx).full_screen()));
    assert_eq!(looked_at(&mut opened), "things/pawn/dog*");
}

#[test]
fn full_screen_shows_every_side_of_a_set() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    press(&mut opened, "down");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).survey.drawn.is_some()
    });
    press(&mut opened, "enter");
    let shown = opened.cx.update(|cx| opened.view.read(cx).full_shown());
    assert_eq!(shown.len(), 4);
    let focus = opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        let entry = view.listed()[view.chosen];
        let members = list.entries[entry].item.members.clone();
        shown
            .iter()
            .all(|&(m, v)| list.textures[members[m]].texture.versions[v].owner == view.survey.focus)
    });
    assert!(focus);
}

fn drawn_full(
    text_scale: f32,
    window: super::tests::Shape<'_>,
) -> Vec<crate::ui::widgets::watch::Seen> {
    drawn_full_as(text_scale, window, false)
}

fn drawn_side_by_side(
    text_scale: f32,
    window: super::tests::Shape<'_>,
) -> Vec<crate::ui::widgets::watch::Seen> {
    drawn_full_as(text_scale, window, true)
}

fn drawn_full_as(
    text_scale: f32,
    window: super::tests::Shape<'_>,
    side_by_side: bool,
) -> Vec<crate::ui::widgets::watch::Seen> {
    let mut opened = opened(text_scale, window, false);
    focused(&mut opened);
    press(&mut opened, "down");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).survey.drawn.is_some()
    });
    press(&mut opened, "enter");
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.set_side_by_side(side_by_side, cx)));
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
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    let seen = crate::ui::widgets::watch::take();
    let full_only = opened
        .cx
        .update(|cx| opened.view.read(cx).full_room_bounds());
    seen.into_iter()
        .filter(|s| full_only.intersects(&s.bounds))
        .collect()
}

#[test]
fn full_screen_side_by_side_fits_at_every_text_size() {
    crate::ui::layout_checks::check_scene(
        "Full screen side by side, first window",
        8,
        &first_window,
        drawn_side_by_side,
    );
    crate::ui::layout_checks::check_scene(
        "Full screen side by side, smallest window",
        8,
        &|theme| gpui::size(theme.sized(1000.), theme.sized(560.)),
        drawn_side_by_side,
    );
}

#[test]
fn full_screen_fits_at_every_text_size() {
    crate::ui::layout_checks::check_scene(
        "Full screen, first window",
        6,
        &first_window,
        drawn_full,
    );
    crate::ui::layout_checks::check_scene(
        "Full screen, smallest window",
        6,
        &|theme| gpui::size(theme.sized(1000.), theme.sized(560.)),
        drawn_full,
    );
}

#[test]
fn g_shows_the_overview_and_a_tile_opens_its_texture() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    press(&mut opened, "g");
    assert!(opened.cx.update(|cx| opened.view.read(cx).overview()));
    let said = {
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
        crate::ui::widgets::watch::start();
        draw(&mut opened);
        crate::ui::widgets::watch::take()
    };
    assert!(
        said.iter().any(|s| s.text.as_ref() == "Dog"),
        "{:?}",
        said.iter().map(|s| s.text.clone()).collect::<Vec<_>>()
    );
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.open_tile(1, cx)));
    assert!(!opened.cx.update(|cx| opened.view.read(cx).overview()));
    assert_eq!(looked_at(&mut opened), "things/pawn/dog*");
    press(&mut opened, "g");
    press(&mut opened, "g");
    assert!(!opened.cx.update(|cx| opened.view.read(cx).overview()));
}

fn drawn_overview(
    text_scale: f32,
    window: super::tests::Shape<'_>,
) -> Vec<crate::ui::widgets::watch::Seen> {
    let mut opened = opened(text_scale, window, false);
    focused(&mut opened);
    press(&mut opened, "g");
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
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    crate::ui::widgets::watch::take()
}

#[test]
fn the_overview_fits_at_every_text_size() {
    crate::ui::layout_checks::check_scene(
        "Overview, first window",
        12,
        &first_window,
        drawn_overview,
    );
    crate::ui::layout_checks::check_scene(
        "Overview, smallest window",
        12,
        &|theme| gpui::size(theme.sized(1000.), theme.sized(560.)),
        drawn_overview,
    );
}

fn reviewed(opened: &mut Opened) -> usize {
    opened
        .cx
        .update(|cx| opened.view.read(cx).list().unwrap().reviewed)
}

#[test]
fn a_recount_leaves_the_filter_with_the_keys() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    let view = opened.view.clone();
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            view.update(cx, |view, cx| view.type_in_filter(window, cx))
        })
        .unwrap();
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    app.textures_changed();
    opened.cx.run_until_parked();
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        waited.read(cx).survey.drawn.is_some()
    });
    press(&mut opened, "2");
    press(&mut opened, "space");
    assert_eq!(reviewed(&mut opened), 0);
    let text = opened
        .cx
        .update(|cx| opened.view.read(cx).filters.text.clone());
    assert_eq!(text, "2 ");
}

#[test]
fn a_button_reached_by_tab_keeps_its_keys_and_down_still_moves() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    press(&mut opened, "tab");
    press(&mut opened, "tab");
    let first = looked_at(&mut opened);
    let focus = focus_owner(&mut opened);
    press(&mut opened, "right");
    assert_eq!(focus_owner(&mut opened), focus);
    press(&mut opened, "enter");
    assert!(!opened.cx.update(|cx| opened.view.read(cx).full_screen()));
    assert_eq!(reviewed(&mut opened), 0);
    press(&mut opened, "down");
    assert_ne!(looked_at(&mut opened), first);
}

#[test]
fn space_and_digits_do_nothing_in_the_overview() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    press(&mut opened, "g");
    press(&mut opened, "space");
    press(&mut opened, "2");
    opened.cx.run_until_parked();
    assert_eq!(reviewed(&mut opened), 0);
    assert!(!opened.cx.update(|cx| opened.view.read(cx).undo_ready()));
}

#[test]
fn shift_and_space_keep_every_texture_listed() {
    let mut opened = opened(1.0, &first_window, false);
    focused(&mut opened);
    let listed = opened.cx.update(|cx| opened.view.read(cx).listed().len());
    press(&mut opened, "shift-space");
    let waited = opened.view.clone();
    settle(&mut opened.cx, move |cx| waited.read(cx).undo_ready());
    assert_eq!(reviewed(&mut opened), listed);
}
