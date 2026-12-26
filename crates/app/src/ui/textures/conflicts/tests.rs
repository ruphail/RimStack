use super::{ConflictsView, Narrow};
use crate::ui::shell::Shell;
use crate::ui::textures::{Pane, Textures};
use crate::ui::theme::Theme;
use crate::ui::{Options, install};
use crate::workspace::textures::conflict_list::{Filters, Mode};
use gpui::{AppContext, Entity, HeadlessAppContext, Pixels, Size, WindowHandle, size};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) type Shape<'a> = &'a dyn Fn(&Theme) -> Size<Pixels>;

pub(crate) struct Opened {
    pub _tmp: tempfile::TempDir,
    pub cx: HeadlessAppContext,
    pub _shell: WindowHandle<Shell>,
    pub textures: Entity<Textures>,
    pub view: Entity<ConflictsView>,
}

pub(crate) fn first_window(_: &Theme) -> Size<Pixels> {
    size(crate::ui::WINDOW.0, crate::ui::WINDOW.1)
}

/// The made-up install with the conflicts of `made_up::with_conflicts`, on the Textures tab;
/// up to 1.6 when `old`.
pub(crate) fn opened(text_scale: f32, window: Shape<'_>, old: bool) -> Opened {
    opened_with(text_scale, window, old, &|_| {})
}

/// With `more` written into the install before it is read.
pub(crate) fn opened_with(
    text_scale: f32,
    window: Shape<'_>,
    old: bool,
    more: &dyn Fn(&std::path::Path),
) -> Opened {
    let (tmp, app) = crate::ui::made_up::made_up();
    crate::ui::made_up::with_conflicts(tmp.path());
    more(tmp.path());
    if old {
        std::fs::write(tmp.path().join("fx/game/Version.txt"), "1.6.4871 rev600").unwrap();
    }
    crate::jobs::waiting_here(|| app.rescan());
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(crate::ui::assets::Assets));
    let options = Options {
        section: crate::ui::section::Section::Textures,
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
    let textures = cx
        .update(|cx| {
            shell
                .read(cx)
                .map(|shell| shell.sections.made::<Textures>().unwrap())
        })
        .unwrap();
    let view = cx.update(|cx| textures.read(cx).conflicts.clone());
    let mut opened = Opened {
        _tmp: tmp,
        cx,
        _shell: shell,
        textures,
        view,
    };
    let textures = opened.textures.clone();
    settle(&mut opened.cx, move |cx| textures.read(cx).counted());
    if !old {
        read(&mut opened);
    }
    opened
}

pub(crate) fn read(opened: &mut Opened) {
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| view.read(cx).list().is_some());
}

pub(crate) fn settle(cx: &mut HeadlessAppContext, done: impl Fn(&gpui::App) -> bool) {
    let started = Instant::now();
    while !cx.update(|cx| done(cx)) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "it never settled"
        );
        crate::ui::made_up::step(cx);
    }
    cx.run_until_parked();
}

#[test]
fn the_textures_tab_opens_on_conflicts_from_1_7() {
    let mut opened = opened(1.0, &first_window, false);
    let pane = opened.cx.update(|cx| opened.textures.read(cx).pane());
    assert_eq!(pane, Pane::Conflicts);
    let entries = opened
        .cx
        .update(|cx| opened.view.read(cx).list().map(|l| l.entries.len()));
    assert_eq!(entries, Some(2));
}

#[test]
fn the_textures_tab_opens_on_files_up_to_1_6() {
    let mut opened = opened(1.0, &first_window, true);
    let pane = opened.cx.update(|cx| opened.textures.read(cx).pane());
    assert_eq!(pane, Pane::Files);
}

#[test]
fn compare_with_from_a_mod_opens_conflicts_narrowed_to_the_pair() {
    let mut opened = opened(1.0, &first_window, true);
    let ids = crate::jobs::waiting_here(|| {
        let app = opened.cx.update(|cx| crate::ui::app(cx));
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let id = |folder: &str| library.ids().find(|(_, m)| m.folder == folder).unwrap().0;
        (id("fixture-035"), id("fixture-038"))
    });
    let to = crate::ui::navigate::Go::TextureConflicts(Mode::Mods, Narrow::Pair(ids.0, ids.1));
    opened.cx.update(|cx| crate::ui::navigate::go(to, cx));
    read(&mut opened);
    let (pane, narrow, shown) = opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        (
            opened.textures.read(cx).pane(),
            view.narrow,
            view.listed().len(),
        )
    });
    assert_eq!(pane, Pane::Conflicts);
    assert_eq!(narrow, Narrow::Pair(ids.0, ids.1));
    assert_eq!(shown, 2, "the rocket and the dog");
}

fn listed(opened: &mut Opened) -> Vec<String> {
    opened.cx.update(|cx| {
        let view = opened.view.read(cx);
        let list = view.list().unwrap().clone();
        view.listed()
            .iter()
            .map(|&e| list.entries[e].item.key.clone())
            .collect()
    })
}

fn filtered(opened: &mut Opened, change: impl Fn(&mut Filters)) {
    let view = opened.view.clone();
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            let mut filters = view.filters.clone();
            change(&mut filters);
            view.set_filters(filters, cx);
        })
    });
}

pub(super) fn id_of(opened: &mut Opened, folder: &str) -> rimstack_core::mods::library::ModId {
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    crate::jobs::waiting_here(|| {
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        library.ids().find(|(_, m)| m.folder == folder).unwrap().0
    })
}

#[test]
fn to_review_drops_reviewed_rows() {
    let mut opened = opened(1.0, &first_window, false);
    assert_eq!(
        listed(&mut opened),
        ["things/item/rocket", "things/pawn/dog*"]
    );
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    let list = opened
        .cx
        .update(|cx| opened.view.read(cx).list().unwrap().clone());
    crate::jobs::waiting_here(|| app.keep_current(&list, &[0])).unwrap();
    opened.cx.update(|_| app.textures_changed());
    filtered(&mut opened, |f| {
        f.by_review = crate::workspace::textures::conflict_list::ByReview::ToReview
    });
    read(&mut opened);
    assert_eq!(listed(&mut opened).len(), 1);
}

#[test]
fn different_sizes_keeps_only_entries_whose_sizes_differ() {
    let mut opened = opened(1.0, &first_window, false);
    filtered(&mut opened, |f| f.sizes = true);
    assert_eq!(listed(&mut opened), ["things/item/rocket"]);
}

#[test]
fn picking_a_mod_pair_narrows_the_list() {
    let mut opened = opened(1.0, &first_window, false);
    let (a, b) = (
        id_of(&mut opened, "fixture-035"),
        id_of(&mut opened, "fixture-036"),
    );
    let view = opened.view.clone();
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.narrow_to(Narrow::Pair(a, b), cx)));
    assert_eq!(listed(&mut opened), ["things/item/rocket"]);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.narrow_to(Narrow::Everything, cx)));
    assert_eq!(listed(&mut opened).len(), 2);
}

#[test]
fn the_steam_notice_sets_aside_again_and_goes() {
    let mut opened = opened(1.0, &first_window, false);
    let app = opened.cx.update(|cx| crate::ui::app(cx));
    let list = opened
        .cx
        .update(|cx| opened.view.read(cx).list().unwrap().clone());
    let dog = list
        .entries
        .iter()
        .position(|e| e.item.key == "things/pawn/dog*")
        .unwrap();
    let owner = list
        .owners
        .iter()
        .find(|o| o.key == "fixture.mod038")
        .unwrap()
        .key
        .clone();
    crate::jobs::waiting_here(|| app.use_version(&list, dog, &owner)).unwrap();
    let side = opened
        ._tmp
        .path()
        .join("fx/game/Mods/fixture-035/Textures/Things/Pawn/Dog_north.png");
    assert!(!side.exists());
    std::fs::write(&side, b"put back").unwrap();
    opened.cx.update(|_| app.textures_changed());
    let view = opened.view.clone();
    settle(&mut opened.cx, move |cx| {
        view.read(cx)
            .list()
            .is_some_and(|l| !l.brought_back.is_empty())
    });
    let view = opened.view.clone();
    let shown = opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.show_brought_back(cx);
            let list = view.list().unwrap().clone();
            let keys: Vec<String> = view
                .listed()
                .iter()
                .map(|&e| list.entries[e].item.key.clone())
                .collect();
            (
                keys,
                list.entries[view.listed()[view.chosen]].item.key.clone(),
            )
        })
    });
    assert_eq!(shown.0, ["things/pawn/dog*"]);
    assert_eq!(shown.1, "things/pawn/dog*");
    opened.cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.show_brought_back(cx);
            view.show(Mode::Vanilla, Narrow::Everything, cx);
        })
    });
    let looked = view.clone();
    settle(&mut opened.cx, move |cx| {
        looked
            .read(cx)
            .list()
            .is_some_and(|l| l.mode == Mode::Vanilla)
    });
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.show_brought_back(cx)));
    let looked = view.clone();
    settle(&mut opened.cx, move |cx| {
        let view = looked.read(cx);
        view.list().is_some_and(|l| l.mode == Mode::Mods) && !view.listed().is_empty()
    });
    let listed = opened.cx.update(|cx| {
        let view = view.read(cx);
        let list = view.list().unwrap();
        view.listed()
            .iter()
            .map(|&e| list.entries[e].item.key.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(listed, ["things/pawn/dog*"]);
    opened
        .cx
        .update(|cx| view.update(cx, |view, cx| view.set_aside_again(cx)));
    settle(&mut opened.cx, move |cx| {
        view.read(cx)
            .list()
            .is_some_and(|l| l.brought_back.is_empty())
    });
    assert!(!side.exists());
    let view = opened.view.clone();
    assert!(!opened.cx.update(|cx| view.read(cx).filters.restored));
}

fn drawn(text_scale: f32, window: Shape<'_>) -> Vec<crate::ui::widgets::watch::Seen> {
    let mut opened = opened(text_scale, window, false);
    crate::ui::widgets::watch::start();
    let view = opened.view.clone();
    opened.cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
    opened
        .cx
        .update_window(opened._shell.into(), |_, window, cx| {
            window.draw(cx).clear(cx)
        })
        .unwrap();
    crate::ui::widgets::watch::take()
}

#[test]
fn the_conflicts_fit_at_every_text_size() {
    crate::ui::layout_checks::check_scene("Conflicts, first window", 12, &first_window, drawn);
    crate::ui::layout_checks::check_scene(
        "Conflicts, smallest window",
        12,
        &|theme| size(theme.sized(1000.), theme.sized(560.)),
        drawn,
    );
}
