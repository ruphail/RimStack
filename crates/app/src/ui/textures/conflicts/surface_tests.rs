use super::tests::{Opened, Shape, first_window, opened, opened_with, settle};
use gpui::size;

/// Seven mods, each with its own `Things/Item/Seven.png`.
fn seven(root: &std::path::Path) {
    for n in 30..37 {
        let at = root.join(format!(
            "fx/game/Mods/fixture-0{n}/Textures/Things/Item/Seven.png"
        ));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(16 + n, 16, image::Rgba([n as u8 * 5, 90, 40, 255]))
            .save(at)
            .unwrap();
    }
}

pub(super) fn look_at(opened: &mut Opened, key: &str) {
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

fn drawn_seven(text_scale: f32, window: Shape<'_>) -> Vec<crate::ui::widgets::watch::Seen> {
    let mut opened = opened_with(text_scale, window, false, &seven);
    look_at(&mut opened, "things/item/seven");
    draw(&mut opened);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    crate::ui::widgets::watch::take()
}

pub(super) fn draw(opened: &mut Opened) {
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

#[test]
fn seven_versions_wrap_and_fit() {
    crate::ui::layout_checks::check_scene(
        "Seven versions, first window",
        20,
        &first_window,
        drawn_seven,
    );
    crate::ui::layout_checks::check_scene(
        "Seven versions, smallest window",
        20,
        &|theme| size(theme.sized(1000.), theme.sized(560.)),
        drawn_seven,
    );
    let mut opened = opened_with(1.0, &first_window, false, &seven);
    look_at(&mut opened, "things/item/seven");
    draw(&mut opened);
    let grid = opened.cx.update(|cx| opened.view.read(cx).grid());
    let (rows, columns) = grid.unwrap();
    assert!(rows > 1 && rows * columns >= 7, "{rows} by {columns}");
}

#[test]
fn the_version_in_use_is_marked_and_the_focus_moves_with_right() {
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/item/rocket");
    let (focus, in_use) = opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap();
        let entry = view.listed()[view.chosen];
        let first = list.entries[entry].item.members[0];
        let texture = &list.textures[first].texture;
        (view.survey.focus, texture.versions[texture.in_use].owner)
    });
    assert_eq!(focus, in_use);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    let seen = crate::ui::widgets::watch::take();
    let in_use_said = seen.iter().filter(|s| s.text.as_ref() == "In use").count();
    assert_eq!(in_use_said, 1);
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.step_version(1, cx)));
    let moved = opened.cx.update(|cx| opened.view.read(cx).survey.focus);
    assert_ne!(moved, focus);
}

fn drawn_dog(text_scale: f32, window: Shape<'_>) -> Vec<crate::ui::widgets::watch::Seen> {
    let mut opened = opened(text_scale, window, false);
    look_at(&mut opened, "things/pawn/dog*");
    draw(&mut opened);
    crate::ui::widgets::watch::start();
    draw(&mut opened);
    crate::ui::widgets::watch::take()
}

#[test]
fn a_set_shows_its_sides_as_rows() {
    crate::ui::layout_checks::check_scene("A set, first window", 20, &first_window, drawn_dog);
    crate::ui::layout_checks::check_scene(
        "A set, smallest window",
        20,
        &|theme| size(theme.sized(1000.), theme.sized(560.)),
        drawn_dog,
    );
    let mut opened = opened(1.0, &first_window, false);
    look_at(&mut opened, "things/pawn/dog*");
    draw(&mut opened);
    let grid = opened.cx.update(|cx| opened.view.read(cx).grid());
    assert_eq!(grid, Some((4, 2)));
}
