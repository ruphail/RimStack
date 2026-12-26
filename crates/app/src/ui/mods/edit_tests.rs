use super::Mods;
use super::list::Landing;
use crate::ui::made_up::made_up;
use crate::ui::shell::Shell;
use crate::ui::theme::Theme;
use crate::ui::{Options, install};
use crate::workspace::load_order::Side;
use gpui::{AppContext, Entity, HeadlessAppContext, size};
use rimstack_core::mods::library::ModId;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn opened() -> (tempfile::TempDir, HeadlessAppContext, Entity<Mods>) {
    opened_with(|_| {})
}

pub(super) fn opened_with(
    prepare: impl FnOnce(&std::path::Path),
) -> (tempfile::TempDir, HeadlessAppContext, Entity<Mods>) {
    opened_at(None, prepare)
}

/// As `opened_with`, the text at `text_scale`.
pub(super) fn opened_at(
    text_scale: Option<f32>,
    prepare: impl FnOnce(&std::path::Path),
) -> (tempfile::TempDir, HeadlessAppContext, Entity<Mods>) {
    let (tmp, app) = made_up();
    prepare(tmp.path());
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(crate::ui::assets::Assets));
    let options = Options {
        text_scale,
        ..Options::default()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    let shape = cx.update(|cx| {
        let _ = cx.global::<Theme>();
        size(crate::ui::WINDOW.0, crate::ui::WINDOW.1)
    });
    let shell = cx
        .open_window(shape, |window, cx| {
            cx.new(|cx| Shell::new(&options, window, cx))
        })
        .unwrap();
    let mods = cx
        .update(|cx| shell.read(cx).map(|shell| shell.sections.mods.clone()))
        .unwrap();
    let started = Instant::now();
    while cx.update(|cx| {
        let mods = mods.read(cx);
        mods.list.read(cx).count(Side::Active) == 0 || !mods.list.read(cx).files_read
    }) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the made-up mods were not read"
        );
        crate::ui::made_up::step(&cx);
    }
    (tmp, cx, mods)
}

fn names(mods: &Mods, side: Side, cx: &gpui::App) -> Vec<String> {
    mods.list
        .read(cx)
        .order
        .list(side)
        .mods()
        .iter()
        .map(|m| m.name.clone())
        .collect()
}

#[test]
fn a_mod_moved_across_comes_back_with_undo_and_goes_again_with_redo() {
    let (_tmp, mut cx, mods) = opened();
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let (active, inactive) = (
                names(mods, Side::Active, cx),
                names(mods, Side::Inactive, cx),
            );
            let last = active.len() - 1;
            let name = active[last].clone();
            mods.take(Side::Active, last, None, cx);
            assert!(!names(mods, Side::Active, cx).contains(&name));
            assert!(names(mods, Side::Inactive, cx).contains(&name));
            assert!(crate::ui::app(cx).session().is_dirty());
            mods.undo(cx);
            assert_eq!(names(mods, Side::Active, cx), active);
            assert_eq!(names(mods, Side::Inactive, cx), inactive);
            mods.redo(cx);
            assert!(names(mods, Side::Inactive, cx).contains(&name));
            mods.discard_changes(cx);
            assert_eq!(names(mods, Side::Active, cx), active);
        })
    });
}

#[test]
fn a_packs_change_is_one_step_in_the_load_order_and_waits_while_the_folders_are_read() {
    let (tmp, mut cx, mods) = opened();
    let folder = |n: u32| {
        let mods = tmp.path().join("fx/game/Mods");
        mods.join(format!("fixture-{n:03}"))
    };
    let (out, joins) = ("Fixture Mod 005".to_string(), "Fixture Mod 041".to_string());
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let (active, inactive) = (
                names(mods, Side::Active, cx),
                names(mods, Side::Inactive, cx),
            );
            assert!(active.contains(&out) && inactive.contains(&joins));
            // 200 is not installed: it is waited for, and the rest is done.
            mods.take_pack(vec![folder(5)], vec![folder(41), folder(200)], false, cx);
            let now = names(mods, Side::Active, cx);
            assert!(!now.contains(&out) && now.contains(&joins));
            assert_eq!(now.len(), active.len());
            assert!(crate::ui::app(cx).session().is_dirty());
            mods.undo(cx);
            assert_eq!(names(mods, Side::Active, cx), active, "one step");
            assert_eq!(names(mods, Side::Inactive, cx), inactive);
            // Asked while the mod folders are read: nothing moves until they are.
            mods.edit_list(cx, |list, _| list.rescanning = true);
            mods.take_pack(vec![folder(5)], vec![folder(41)], false, cx);
            assert_eq!(names(mods, Side::Active, cx), active);
            mods.edit_list(cx, |list, _| list.rescanning = false);
            mods.take_pack_waiting(cx);
            let now = names(mods, Side::Active, cx);
            assert!(!now.contains(&out) && now.contains(&joins));
            // What waited was taken once: nothing is left to take again.
            mods.undo(cx);
            mods.take_pack_waiting(cx);
            assert_eq!(names(mods, Side::Active, cx), active);
            // Asked while a sort is on show, it waits for the sort to be kept or dropped:
            // taken at once, it would keep the sort unasked.
            mods.preview_sort(cx);
            assert!(mods.list.read(cx).order.previewing());
            mods.take_pack(vec![folder(5)], vec![folder(41)], false, cx);
            assert!(mods.list.read(cx).order.previewing());
            mods.end_sort(false, cx);
            let now = names(mods, Side::Active, cx);
            assert!(!now.contains(&out) && now.contains(&joins));
            let others = |list: &[String]| -> Vec<String> {
                let kept = list.iter().filter(|name| **name != out && **name != joins);
                kept.cloned().collect()
            };
            assert_eq!(others(&now), others(&active), "the sort was dropped");
        });
    });
    // The list as it was before each of the three changes is kept for the history, off this
    // thread; a snapshot's file is named by its kind without the `@`.
    let history = cx.update(|cx| crate::ui::app(cx).snapshots_dir());
    let started = Instant::now();
    let kept = loop {
        let kept = std::fs::read_dir(&history).map_or(0, |dir| {
            let names =
                dir.filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()));
            names.filter(|name| name.contains("pack ")).count()
        });
        if kept == 3 || started.elapsed() > Duration::from_secs(10) {
            break kept;
        }
        crate::ui::made_up::step(&cx);
    };
    assert_eq!(kept, 3);
}

/// Followed by itself, a pack's change is saved at once where the list held nothing unsaved of
/// the player's own; where it did, the change is made and waits for the player's Save with it.
#[test]
fn a_packs_change_followed_is_saved_only_where_the_list_held_nothing_unsaved() {
    let (tmp, mut cx, mods) = opened();
    let folder = |n: u32| tmp.path().join(format!("fx/game/Mods/fixture-{n:03}"));
    let file = tmp.path().join("fx/config/Config/ModsConfig.xml");
    let saved = |id: &str| {
        let text = std::fs::read_to_string(&file).unwrap();
        text.contains(&format!("<li>{id}</li>"))
    };
    let dirty =
        |cx: &mut HeadlessAppContext| cx.update(|cx| crate::ui::app(cx).session().is_dirty());
    assert!(saved("fixture.mod005") && !saved("fixture.mod041"));
    assert!(!dirty(&mut cx));
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            mods.take_pack(vec![folder(5)], vec![folder(41)], true, cx)
        })
    });
    let started = Instant::now();
    while dirty(&mut cx) || !saved("fixture.mod041") {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the pack's change was not saved"
        );
        crate::ui::made_up::step(&cx);
    }
    assert!(!saved("fixture.mod005"));

    // The player takes it back with Undo and does not save: the pack's next change is made,
    // and nothing is written.
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            mods.undo(cx);
            assert!(crate::ui::app(cx).session().is_dirty());
            mods.take_pack(Vec::new(), vec![folder(42)], true, cx);
            let active = names(mods, Side::Active, cx);
            assert!(active.contains(&"Fixture Mod 042".to_string()));
        })
    });
    for _ in 0..100 {
        crate::ui::made_up::step(&cx);
    }
    assert!(dirty(&mut cx));
    assert!(saved("fixture.mod041") && !saved("fixture.mod005") && !saved("fixture.mod042"));
}

/// A pack's mod whose package id the list has through another mod stays out, and nothing is
/// saved for it: the look that follows a save would ask for it again. Where that other one
/// leaves in the same step, it joins.
#[test]
fn a_packs_mod_that_another_of_its_package_id_keeps_out_changes_and_saves_nothing() {
    let folder = |root: &std::path::Path, name: &str| root.join("fx/game/Mods").join(name);
    let (tmp, mut cx, mods) = opened_with(|root| {
        let about = folder(root, "fixture-905").join("About");
        std::fs::create_dir_all(&about).unwrap();
        let text =
            "<ModMetaData><packageId>Fixture.Mod005</packageId><name>Twin</name></ModMetaData>";
        std::fs::write(about.join("About.xml"), text).unwrap();
    });
    let first = folder(tmp.path(), "fixture-005");
    let twin = folder(tmp.path(), "fixture-905");
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let before = names(mods, Side::Active, cx);
            assert!(names(mods, Side::Inactive, cx).contains(&"Twin".to_string()));
            mods.take_pack(Vec::new(), vec![twin.clone()], true, cx);
            assert_eq!(names(mods, Side::Active, cx), before);
            assert!(!mods.list.read(cx).saving, "no save, so no look after it");
            assert!(!crate::ui::app(cx).session().is_dirty());
            mods.take_pack(vec![first], vec![twin], false, cx);
            let after = names(mods, Side::Active, cx);
            assert!(after.contains(&"Twin".to_string()));
            assert!(!after.contains(&"Fixture Mod 005".to_string()));
            assert_eq!(after.len(), before.len());
        });
    });
}

#[test]
fn what_is_dragged_falls_at_the_line_drawn_up_or_down_and_beside_a_heading() {
    let (_tmp, mut cx, mods) = opened();
    cx.update(|cx| {
        let theme = cx.global::<Theme>().clone();
        mods.update(cx, |mods, cx| {
            let before = names(mods, Side::Active, cx);
            let pane = mods.list(Side::Active).read(cx);
            let rows = &pane.shown().rows;
            let landing = |row: usize, part: f32| {
                let tall = pane.drawn_at(row + 1) - pane.drawn_at(row);
                pane.landing_at(pane.drawn_at(row) + tall * part, &theme)
            };
            let plain = (0..rows.len() - 1)
                .find(|&at| !rows[at].is_header && !rows[at + 1].is_header)
                .unwrap();
            let index = rows[plain].mod_index.unwrap();
            let at = |row, place| Some(Landing { row, place });
            assert_eq!(landing(plain, 0.2), at(plain, index));
            assert_eq!(landing(plain, 0.8), at(plain + 1, index + 1));
            let heading = (1..rows.len()).find(|&at| rows[at].is_header).unwrap();
            let first = rows[heading + 1].mod_index.unwrap();
            assert_eq!(landing(heading, 0.2), at(heading, first));
            let last = rows.len() - 1;
            assert_eq!(landing(last, 0.99), at(rows.len(), before.len()));

            mods.drop_on((Side::Active, 0, Vec::new()), (Side::Active, 3), cx);
            let after = names(mods, Side::Active, cx);
            assert_eq!((&after[2], &after[3]), (&before[0], &before[3]));
            mods.undo(cx);
            mods.drop_on((Side::Active, 0, Vec::new()), (Side::Active, 1), cx);
            assert_eq!(names(mods, Side::Active, cx), before);
        })
    });
}

#[test]
fn a_drop_moves_one_mod_or_the_mods_chosen_together() {
    let (_tmp, mut cx, mods) = opened();
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let before = names(mods, Side::Active, cx);
            let count = before.len();
            mods.drop_on(
                (Side::Active, count - 1, Vec::new()),
                (Side::Active, count - 3),
                cx,
            );
            let after = names(mods, Side::Active, cx);
            assert_eq!(after[count - 3], before[count - 1]);
            mods.undo(cx);
            let ids: Vec<ModId> = mods
                .list
                .read(cx)
                .order
                .list(Side::Inactive)
                .mods()
                .iter()
                .filter_map(|m| m.installed)
                .take(2)
                .collect();
            assert_eq!(ids.len(), 2, "two inactive mods to take along");
            mods.drop_on((Side::Inactive, 0, ids), (Side::Active, count), cx);
            assert_eq!(names(mods, Side::Active, cx).len(), count + 2);
        })
    });
}

#[test]
fn shift_ctrl_and_invert_choose_several_mods_in_one_list() {
    let (_tmp, mut cx, mods) = opened();
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let ids: Vec<ModId> = mods
                .list
                .read(cx)
                .order
                .list(Side::Active)
                .mods()
                .iter()
                .filter_map(|m| m.installed)
                .collect();
            mods.select(Some(ids[1]), true, cx);
            mods.select_through(ids[4], true, cx);
            assert_eq!(mods.list.read(cx).selection.len(), 4);
            mods.select_also(ids[2], true, cx);
            assert_eq!(mods.list.read(cx).selection.len(), 3);
            assert_eq!(mods.selected_id(cx), Some(ids[1]));
            mods.invert_selection(true, cx);
            assert_eq!(mods.list.read(cx).selection.len(), ids.len() - 3);
        })
    });
}

#[test]
fn sort_is_shown_before_it_is_kept_and_save_writes_the_list() {
    let (tmp, mut cx, mods) = opened();
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let before = names(mods, Side::Active, cx);
            mods.preview_sort(cx);
            assert!(mods.list.read(cx).order.previewing());
            mods.end_sort(false, cx);
            assert!(!mods.list.read(cx).order.previewing());
            assert_eq!(names(mods, Side::Active, cx), before);
            let last = before.len() - 1;
            mods.take(Side::Active, last, None, cx);
            mods.save(None, cx);
        })
    });
    let started = Instant::now();
    while cx.update(|cx| mods.read(cx).list.read(cx).saving) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the save did not end"
        );
        crate::ui::made_up::step(&cx);
    }
    cx.update(|cx| {
        let mods = mods.read(cx);
        assert!(
            mods.status.save_problem.is_empty(),
            "{}",
            mods.status.save_problem
        );
        assert!(!crate::ui::app(cx).session().is_dirty());
    });
    let written =
        std::fs::read_to_string(tmp.path().join("fx/config/Config/ModsConfig.xml")).unwrap();
    let count = cx.update(|cx| mods.read(cx).list.read(cx).count(Side::Active));
    assert_eq!(
        written.matches("<li>").count() - known_expansions(&written),
        count
    );
}

fn known_expansions(written: &str) -> usize {
    written
        .split("<knownExpansions>")
        .nth(1)
        .and_then(|rest| rest.split("</knownExpansions>").next())
        .map_or(0, |known| known.matches("<li>").count())
}

#[test]
fn sort_counts_the_moves_it_would_make_once_the_files_are_read() {
    let (_tmp, mut cx, mods) = opened();
    let started = Instant::now();
    while cx.update(|cx| mods.read(cx).list.read(cx).sort_pending == 0) {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "Sort never counted its moves"
        );
        crate::ui::made_up::step(&cx);
    }
}

#[test]
fn a_category_folded_stays_folded_when_a_mod_leaves_the_folders() {
    let (_tmp, mut cx, mods) = opened();
    let (folded, gone) = cx.update(|cx| {
        let inactive = mods
            .read(cx)
            .list
            .read(cx)
            .order
            .list(Side::Inactive)
            .mods();
        let gone = inactive.last().and_then(|m| m.installed).unwrap();
        let loaded = crate::ui::app(cx).library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        (
            inactive[0].category,
            library.get(gone).unwrap().path.clone(),
        )
    });
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            mods.toggle_category(Side::Inactive, folded, cx)
        })
    });
    let before = cx.update(|cx| mods.read(cx).list.read(cx).count(Side::Inactive));
    std::fs::remove_dir_all(gone).unwrap();
    cx.update(|cx| crate::ui::app(cx).rescan_soon());
    let started = Instant::now();
    while cx.update(|cx| mods.read(cx).list.read(cx).count(Side::Inactive) == before) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the mods were not read again"
        );
        crate::ui::made_up::step(&cx);
    }
    let heading = cx.update(|cx| {
        let rows = mods.read(cx).inactive.rows.clone();
        rows.iter()
            .find(|r| r.is_header && r.category == folded)
            .cloned()
    });
    assert!(
        heading.is_some_and(|h| h.collapsed),
        "{folded:?} was unfolded"
    );
}

#[test]
fn a_game_folder_chosen_reads_the_mods_from_it() {
    let (tmp, mut cx, mods) = opened();
    let gone = cx.update(|cx| {
        let inactive = mods
            .read(cx)
            .list
            .read(cx)
            .order
            .list(Side::Inactive)
            .mods();
        let gone = inactive.last().and_then(|m| m.installed).unwrap();
        let loaded = crate::ui::app(cx).library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        library.get(gone).unwrap().path.clone()
    });
    let before = cx.update(|cx| mods.read(cx).list.read(cx).count(Side::Inactive));
    std::fs::remove_dir_all(gone).unwrap();
    let game = tmp.path().join("fx/game");
    cx.update(|cx| {
        let app = crate::ui::app(cx);
        app.publish(crate::changes::Changes::LIBRARY);
        app.keep_setting("game", game.to_str().unwrap())
    })
    .unwrap();
    cx.run_until_parked();
    let list = cx.update(|cx| mods.read(cx).list.clone());
    cx.update(|cx| {
        let list = list.read(cx);
        assert!(!list.rescanning);
        assert_eq!(list.count(Side::Inactive), before - 1);
    });
}

#[test]
fn the_filter_edits_by_word_and_undoes_its_own_text_not_the_load_order() {
    let (_tmp, mut cx, mods) = opened();
    let window = cx.update(|cx| cx.windows()[0]);
    let active = cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let last = mods.list.read(cx).count(Side::Active) - 1;
            mods.take(Side::Active, last, None, cx);
            mods.list.read(cx).count(Side::Active)
        })
    });
    let filter = cx.update(|cx| mods.read(cx).filter.clone());
    cx.update_window(window, |_, window, cx| {
        let focus = gpui::Focusable::focus_handle(filter.read(cx), cx);
        window.focus(&focus, cx);
    })
    .unwrap();
    cx.update(|cx| filter.update(cx, |field, cx| field.set_text("weapons pack", cx)));
    cx.run_until_parked();
    let press = |cx: &mut HeadlessAppContext, keys: &'static str| {
        for key in keys.split(' ') {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        cx.update(|cx| filter.read(cx).text().to_string())
    };
    assert_eq!(press(&mut cx, "ctrl-backspace"), "weapons ");
    assert_eq!(press(&mut cx, "ctrl-z"), "weapons pack");
    let after = cx.update(|cx| mods.read(cx).list.read(cx).count(Side::Active));
    assert_eq!(after, active, "Ctrl+Z in the filter leaves the load order");
    assert_eq!(press(&mut cx, "ctrl-shift-z"), "weapons ");
    assert_eq!(
        press(&mut cx, "ctrl-z ctrl-left shift-end backspace"),
        "weapons "
    );
    assert_eq!(press(&mut cx, "home ctrl-delete"), " ");
}

#[test]
fn an_error_in_the_menu_shows_its_mod_though_not_installed_folded_and_filtered_out() {
    let (_tmp, mut cx, mods) = opened_with(|root| {
        let config = root.join("fx/config/Config/ModsConfig.xml");
        let kept = std::fs::read_to_string(&config).unwrap();
        let gone = "    <li>fixture.gone</li>\n  </activeMods>";
        std::fs::write(&config, kept.replace("  </activeMods>", gone)).unwrap();
    });
    let gone_row = |mods: &Mods| {
        let rows = &mods.active.rows;
        rows.iter().position(|r| !r.is_header && r.mod_id.is_none())
    };
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            assert!(gone_row(mods).is_some(), "listed, not installed");
            let list = mods.list.read(cx).order.list(Side::Active);
            let gone = list.mods().iter().find(|m| m.installed.is_none());
            let category = gone.unwrap().category;
            mods.toggle_category(Side::Active, category, cx);
            mods.filter_by("001", cx);
        })
    });
    for _ in 0..50 {
        crate::ui::made_up::step(&cx);
    }
    cx.update(|cx| {
        let mods = mods.read(cx);
        assert_eq!(mods.list.read(cx).order.list(Side::Active).matching(), 1);
        assert!(gone_row(mods).is_none());
    });
    let window = cx.update(|cx| cx.windows()[0]);
    cx.update_window(window, |_, window, cx| {
        mods.update(cx, |mods, cx| {
            mods.more_menu(gpui::Bounds::default(), window, cx)
        });
    })
    .unwrap();
    for key in ["down", "down", "enter"] {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
    }
    cx.run_until_parked();
    cx.update(|cx| {
        let mods = mods.read(cx);
        assert_eq!(mods.filter_text(cx), "", "the filter that hid it is gone");
        assert!(gone_row(mods).is_some(), "its row is shown");
    });
}

#[test]
fn the_category_of_a_row_s_menu_is_chosen_from_a_menu_of_its_own() {
    use crate::workspace::load_order::{Action, Clicked};
    let (_tmp, mut cx, mods) = opened();
    let window = cx.update(|cx| cx.windows()[0]);
    let (id, index, to_category) = cx.update(|cx| {
        let app = crate::ui::app(cx);
        mods.update(cx, |mods, cx| {
            mods.list.update(cx, |list, _| {
                let active = list.order.list(Side::Active).mods();
                let index = active
                    .iter()
                    .rposition(|m| m.installed.is_some() && m.local)
                    .unwrap();
                let id = active[index].installed.unwrap();
                let clicked = Clicked {
                    active: true,
                    index,
                    id: Some(id),
                    selected: &[id],
                    searches: true,
                };
                let entries = list.order.row_menu(&app, &clicked);
                let items = entries.iter().filter(|e| e.action.is_some() && !e.off);
                let before =
                    items.take_while(|e| !matches!(e.action, Some(Action::FileUnder { .. })));
                (id, index, before.count() + 1)
            })
        })
    });
    cx.update_window(window, |_, window, cx| {
        mods.update(cx, |mods, cx| {
            let at = gpui::Point::default();
            mods.row_menu(Side::Active, Some(index), Some(id), at, window, cx)
        });
    })
    .unwrap();
    let mut keys = vec!["down"; to_category];
    keys.extend(["enter", "down", "down", "enter"]);
    for key in keys {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
    }
    cx.run_until_parked();
    cx.update(|cx| {
        let mods = mods.read(cx);
        let labels = &mods.list.read(cx).overview.as_ref().unwrap().categories;
        let chosen = mods.list.read(cx).order.chosen_category(&[id]);
        assert_eq!(chosen, Some(labels[0]));
    });
}

#[test]
fn a_collection_s_mods_are_activated_now_or_once_installed_in_one_undo_each() {
    let (tmp, mut cx, mods) = opened();
    let workshop = |mods: &Mods, cx: &gpui::App, side| -> Vec<String> {
        let app = crate::ui::app(cx);
        let loaded = app.library();
        let (library, _) = loaded.as_ref().as_ref().unwrap();
        let state = mods.list.read(cx);
        let listed = state.order.list(side).mods().iter();
        listed
            .filter_map(|m| library.get(m.installed?))
            .filter(|m| m.source == rimstack_core::rimworld::paths::Source::Workshop)
            .map(|m| m.folder.clone())
            .collect()
    };
    let (root, before) = cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let inactive = workshop(mods, cx, Side::Inactive);
            let before = names(mods, Side::Active, cx);
            let ids = vec![inactive[0].clone(), "3999999999".into()];
            mods.activate_workshop(ids, cx);
            assert!(workshop(mods, cx, Side::Active).contains(&inactive[0]));
            assert_eq!(names(mods, Side::Active, cx).len(), before.len() + 1);
            mods.undo(cx);
            assert_eq!(names(mods, Side::Active, cx), before);
            let app = crate::ui::app(cx);
            let loaded = app.library();
            let (library, _) = loaded.as_ref().as_ref().unwrap();
            let a_workshop_mod = library.installed.iter().find(|m| m.folder == inactive[0]);
            let root = a_workshop_mod.unwrap().path.parent().unwrap().to_path_buf();
            (root, before)
        })
    });
    assert!(root.starts_with(tmp.path()));
    let about = root.join("3999999999/About");
    std::fs::create_dir_all(&about).unwrap();
    std::fs::write(
        about.join("About.xml"),
        "<ModMetaData><packageId>made.arrival</packageId><name>Arrival</name></ModMetaData>",
    )
    .unwrap();
    cx.update(|cx| crate::ui::app(cx).rescan_soon());
    for _ in 0..200 {
        crate::ui::made_up::step(&cx);
        let here = cx.update(|cx| names(mods.read(cx), Side::Active, cx).len() > before.len());
        if here {
            break;
        }
    }
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            assert!(names(mods, Side::Active, cx).contains(&"Arrival".to_string()));
            mods.undo(cx);
            assert_eq!(names(mods, Side::Active, cx), before);
        })
    });
}

#[test]
fn quitting_with_the_window_open_keeps_its_place_and_what_was_just_typed() {
    let (_tmp, mut cx, mods) = opened_with(|_| {});
    let app = cx.update(|cx| crate::ui::app(cx));
    assert!(app.settings().get("window").is_none());
    crate::jobs::run_on_threads();
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let id = mods.active.rows.iter().find_map(|r| r.mod_id).unwrap();
            mods.choose(Side::Active, id, cx);
            app.set_note(id, "typed", "");
        });
        cx.shutdown();
    });
    let kept = rimstack_core::kept::settings::Settings::read(&app.settings_file());
    assert!(kept.get("window").is_some());
    let notes = std::fs::read_to_string(app.notes_file()).unwrap();
    assert!(notes.contains("typed"));
}
