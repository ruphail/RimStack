use super::Mods;
use crate::ui::layout_checks::{TEXT_SIZES, faults};
use crate::ui::made_up::made_up;
use crate::ui::shell::Shell;
use crate::ui::theme::Theme;
use crate::ui::widgets::watch::{self, Seen};
use crate::ui::{Options, install};
use crate::workspace::load_order::Side;
use gpui::{AppContext, Context, HeadlessAppContext, Pixels, Size, size};
use rimstack_core::mods::list::Category;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Act = fn(&mut Mods, &mut Context<Mods>);

type Shape<'a> = &'a dyn Fn(&Theme) -> Size<Pixels>;

fn drawn(
    text_scale: f32,
    window: &dyn Fn(&Theme) -> Size<Pixels>,
    options: &Options,
    prepare: fn(&std::path::Path),
    act: Act,
) -> Vec<Seen> {
    let (tmp, app) = made_up();
    prepare(tmp.path());
    let text = crate::ui::made_up::text_system();
    let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(crate::ui::assets::Assets));
    let options = Options {
        still: true,
        text_scale: Some(text_scale),
        ..options.clone()
    };
    cx.update(|cx| install(Arc::new(app), &options, cx));
    let shape = cx.update(|cx| window(cx.global::<Theme>()));
    let shell = cx
        .open_window(shape, |window, cx| {
            cx.new(|cx| Shell::new(&options, window, cx))
        })
        .unwrap();
    let mods = cx.update(|cx| shell.read(cx).unwrap().sections.mods.clone());
    let started = Instant::now();
    while cx.update(|cx| {
        let mods = mods.read(cx);
        mods.list.read(cx).count(Side::Active) == 0
            || !mods.list.read(cx).files_read
            || mods.list.read(cx).overview.is_none()
    }) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the mods were not read"
        );
        crate::ui::made_up::step(&cx);
    }
    cx.update(|cx| mods.update(cx, act));
    // The test clock stands still: what slides or fades is let finish, as the checks are of the
    // window at rest.
    cx.advance_clock(Duration::from_secs(1));
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(shell.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
    }
    watch::start();
    cx.update(|cx| {
        shell.update(cx, |_, _, cx| cx.notify()).unwrap();
        mods.update(cx, |mods, cx| {
            cx.notify();
            mods.details_view.update(cx, |_, cx| cx.notify());
            for side in [Side::Active, Side::Inactive] {
                mods.list(side).update(cx, |_, cx| cx.notify());
            }
        });
        crate::ui::menu::redraw(cx);
    });
    cx.update_window(shell.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let seen = watch::take();
    drop(tmp);
    seen
}

/// At every text size, in the first window and the smallest, nothing past its edge or over
/// another; the texts `over` holds are drawn over the page, so are checked among themselves.
fn fits(
    name: &str,
    least: usize,
    options: Options,
    prepare: fn(&std::path::Path),
    act: Act,
    over: &[&str],
) {
    fits_beside(name, least, options, prepare, act, over, 0.);
}

/// As `fits`, with what lies left of `covered` (at 100% text) under something drawn over it,
/// which only its own texts are checked in.
fn fits_beside(
    name: &str,
    least: usize,
    options: Options,
    prepare: fn(&std::path::Path),
    act: Act,
    over: &[&str],
    covered: f32,
) {
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let smallest = |theme: &Theme| size(theme.sized(1000.), theme.sized(560.));
    let windows: [(&str, Shape); 2] = [("first window", &first), ("smallest window", &smallest)];
    let mut found = Vec::new();
    for (window, shape) in windows {
        for scale in TEXT_SIZES {
            let seen = drawn(scale, shape, &options, prepare, act);
            assert!(
                seen.len() > least,
                "{name}, {window}: only {} texts drawn at {scale}",
                seen.len()
            );
            let (above, below): (Vec<Seen>, Vec<Seen>) = seen
                .into_iter()
                .partition(|one| over.iter().any(|text| one.text.as_ref() == *text));
            let edge = gpui::px(covered * scale);
            let below: Vec<Seen> = below
                .into_iter()
                .filter(|one| one.bounds.left() >= edge)
                .collect();
            for part in [above, below] {
                found.extend(
                    faults(&part)
                        .into_iter()
                        .map(|fault| format!("{name}, {window} at {scale}: {fault}")),
                );
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} faults:\n{}",
        found.len(),
        found.join("\n")
    );
}

fn nothing(_: &std::path::Path) {}

/// A look is read again from the settings, which do not hold the text size the scene is drawn at.
fn keep_look(key: &str, value: &str, cx: &mut Context<Mods>) {
    let scale = cx.global::<Theme>().appearance.text_scale.to_string();
    crate::ui::keep_appearance("textScale", &scale, cx);
    crate::ui::keep_appearance(key, value, cx);
}

fn none(_: &mut Mods, _: &mut Context<Mods>) {}

#[test]
fn each_details_tab_of_a_mod_fits() {
    for tab in 0..3 {
        let options = Options {
            pick: Some(3),
            tab,
            ..Options::default()
        };
        fits(
            &format!("details tab {tab}"),
            40,
            options,
            nothing,
            none,
            &[],
        );
    }
}

#[test]
fn sorts_preview_fits() {
    fits(
        "Sort's preview",
        40,
        Options::default(),
        nothing,
        |mods, cx| mods.preview_sort(cx),
        &["Content"],
    );
}

#[test]
fn the_rail_and_its_drawer_fit() {
    let drawer = [
        "Inactive",
        "Pin",
        "Category",
        "Filter both lists",
        "Ctrl + F",
    ];
    let open: Act = |mods, cx| {
        mods.set_hidden(true, cx);
        mods.set_drawer(true, cx);
    };
    fits_beside(
        "the drawer",
        40,
        Options::default(),
        nothing,
        open,
        &drawer,
        44. + 290.,
    );
}

#[test]
fn each_hint_fits() {
    let hints = [
        "1 / 3",
        "2 / 3",
        "3 / 3",
        "Skip",
        "Next",
        "Done",
        "Use the arrows to switch problems. Open mod details for a fix.",
        "Sort shows which mods would move. Choose Apply to move them or Discard to keep the current order.",
        "Undo or discard changes any time before you save.",
    ];
    let steps: [Act; 3] = [
        |mods, cx| mods.show_hint(1, cx),
        |mods, cx| mods.show_hint(2, cx),
        |mods, cx| mods.show_hint(3, cx),
    ];
    for (at, step) in steps.into_iter().enumerate() {
        fits(
            &format!("hint {}", at + 1),
            40,
            Options::default(),
            nothing,
            step,
            &hints,
        );
    }
}

#[test]
fn the_filter_fits_with_its_chips() {
    let chips: Act = |mods, cx| mods.filter_by("is:warning tag:x fixture", cx);
    fits(
        "the filter's chips",
        40,
        Options::default(),
        nothing,
        chips,
        &[],
    );
}

#[test]
fn a_mod_kept_out_of_its_category_says_which_and_why() {
    let find: Act = |mods, cx| mods.filter_by("Fixture Mod 020", cx);
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let seen = drawn(1., &first, &Options::default(), nothing, find);
    let label = "Textures, before Fixture Mod 021";
    assert!(seen.iter().any(|one| one.text == label));
    fits(
        "a mod out of its category",
        40,
        Options::default(),
        nothing,
        find,
        &[],
    );
}

/// In a window tall enough for the facts to be drawn without scrolling.
#[test]
fn the_facts_of_a_mod_that_replaces_the_game_s_textures_fit() {
    let choose: Act = |mods, cx| {
        super::details_tests::choose_first_replacing(mods, cx);
    };
    let tall = |theme: &Theme| size(theme.sized(1000.), theme.sized(1400.));
    for scale in TEXT_SIZES {
        let textures = super::details_tests::textures_of_the_game;
        let seen = drawn(scale, &tall, &Options::default(), textures, choose);
        let drawn = |text: &str| seen.iter().any(|one| one.text == text);
        assert!(drawn("Replaces") && drawn("Compare"), "at {scale}");
        assert_eq!(faults(&seen), Vec::<String>::new(), "at {scale}");
    }
}

#[test]
fn every_column_fits_in_both_lists() {
    let all: Act = |mods, cx| {
        for column in ["updated", "downloaded", "activated", "size"] {
            mods.toggle_column(Side::Active, column, cx);
        }
        for column in ["author", "version", "updated", "downloaded", "size"] {
            mods.toggle_column(Side::Inactive, column, cx);
        }
    };
    fits("every column", 40, Options::default(), nothing, all, &[]);
}

#[test]
fn compact_rows_fit() {
    let compact: Act = |_, cx| keep_look("comfortable", "false", cx);
    fits(
        "compact rows",
        40,
        Options::default(),
        nothing,
        compact,
        &[],
    );
}

#[test]
fn the_inactive_mods_fit_with_their_pictures() {
    let pictures: Act = |_, cx| keep_look("inactivePictures", "true", cx);
    fits(
        "inactive pictures",
        40,
        Options::default(),
        nothing,
        pictures,
        &[],
    );
}

/// Three Content mods under two tags, one tag split by a mod between its two.
pub(super) fn tag_apart(mods: &mut Mods, cx: &mut Context<Mods>) {
    let content: Vec<_> = {
        let list = mods.list.read(cx).order.list(Side::Active).mods();
        let in_content = list.iter().filter(|m| m.category == Category::Content);
        in_content.filter_map(|m| m.installed).take(3).collect()
    };
    mods.group(vec![content[0], content[2]], "Combat", cx);
    mods.group(vec![content[1]], "Quality of life", cx);
}

#[test]
fn the_load_order_shown_by_group_fits() {
    let by_group: Act = |mods, cx| {
        tag_apart(mods, cx);
        mods.order_active("group", cx);
    };
    fits(
        "shown by group",
        40,
        Options::default(),
        nothing,
        by_group,
        &[],
    );
}

fn with_fresh_mods<const WIDE: u32>(mods: &mut Mods, cx: &mut Context<Mods>) {
    mods.toggle_column(Side::Inactive, "updated", cx);
    mods.layout.inactive_width = cx.global::<Theme>().sized(WIDE as f32);
    mods.reads.fresh = 3;
}

#[test]
fn the_inactive_mods_header_is_one_line_at_any_width() {
    let widths: [(u32, Act); 5] = [
        (200, with_fresh_mods::<200>),
        (260, with_fresh_mods::<260>),
        (300, with_fresh_mods::<300>),
        (340, with_fresh_mods::<340>),
        (500, with_fresh_mods::<500>),
    ];
    let shape = |theme: &Theme| size(theme.sized(1300.), theme.sized(600.));
    for scale in TEXT_SIZES {
        let below_title = widths.map(|(wide, act)| {
            let seen = drawn(scale, &shape, &Options::default(), nothing, act);
            let faults = faults(&seen);
            assert!(faults.is_empty(), "{wide} at {scale}: {faults:?}");
            let top = |text: &str| {
                let of = seen.iter().filter(|one| one.text.as_ref() == text);
                of.min_by(|a, b| a.bounds.left().partial_cmp(&b.bounds.left()).unwrap())
                    .unwrap_or_else(|| panic!("no {text} at {wide}, {scale}"))
                    .bounds
                    .top()
            };
            top("Name") - top("Inactive")
        });
        assert!(
            below_title.iter().all(|apart| *apart == below_title[4]),
            "the headings under the title at {scale}: {below_title:?}"
        );
    }
}

fn pictured_at<const WIDE: u32>(mods: &mut Mods, cx: &mut Context<Mods>) {
    keep_look("inactivePictures", "true", cx);
    mods.toggle_column(Side::Inactive, "updated", cx);
    mods.layout.inactive_width = cx.global::<Theme>().sized(WIDE as f32);
}

#[test]
fn the_inactive_mods_fit_with_their_pictures_at_any_width() {
    let widths: [(u32, Act); 4] = [
        (200, pictured_at::<200>),
        (260, pictured_at::<260>),
        (340, pictured_at::<340>),
        (500, pictured_at::<500>),
    ];
    let shape = |theme: &Theme| size(theme.sized(1300.), theme.sized(600.));
    for scale in TEXT_SIZES {
        for (wide, act) in widths {
            let seen = drawn(scale, &shape, &Options::default(), nothing, act);
            let faults = faults(&seen);
            assert!(faults.is_empty(), "{wide} at {scale}: {faults:?}");
        }
    }
}

fn long_names(root: &std::path::Path) {
    for n in (2..=100).step_by(2) {
        let about = root.join(format!("fx/game/Mods/fixture-{n:03}/About/About.xml"));
        let xml = std::fs::read_to_string(&about).unwrap();
        let named = "<name>Fixture Mod with a name too long for one line";
        std::fs::write(&about, xml.replace("<name>Fixture Mod", named)).unwrap();
    }
    for n in [1, 3, 5, 51] {
        let about = root.join(format!("fx/game/Mods/fixture-{n:03}/About/About.xml"));
        let xml = std::fs::read_to_string(&about).unwrap();
        let named = "<name>Fixture Mod Onewordfartoolongforanylineitisdrawnon";
        std::fs::write(&about, xml.replace("<name>Fixture Mod", named)).unwrap();
    }
}

#[test]
fn a_name_too_long_beside_its_picture_takes_a_second_line() {
    let shape = |theme: &Theme| size(theme.sized(1300.), theme.sized(600.));
    let seen = drawn(
        1.,
        &shape,
        &Options::default(),
        long_names,
        pictured_at::<300>,
    );
    let tallest = |long: bool| {
        let names = seen
            .iter()
            .filter(|one| one.text.starts_with("Fixture Mod"));
        let names = names.filter(|one| one.text.contains("too long") == long);
        names
            .map(|one| one.bounds.size.height)
            .fold(gpui::px(0.), Pixels::max)
    };
    let (tallest, line) = (tallest(true), tallest(false));
    assert!(tallest > line * 1.5, "{tallest:?} for a line of {line:?}");
}

#[test]
fn several_workshop_mods_chosen_fit_with_unsubscribe() {
    let choose: Act = |mods, cx| mods.select_all(Side::Inactive, cx);
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let seen = drawn(1., &first, &Options::default(), nothing, choose);
    assert!(seen.iter().any(|one| one.text == "Unsubscribe…"));
    fits(
        "several inactive mods",
        40,
        Options::default(),
        nothing,
        choose,
        &[],
    );
}

#[test]
fn a_mod_with_a_replacement_fits_with_subscribe() {
    let choose: Act = |mods, cx| {
        let list = mods.list.read(cx).order.list(Side::Active).mods().iter();
        let beta = list.filter(|m| m.name == "Workshop Fixture Beta");
        let id = beta.filter_map(|m| m.installed).next();
        mods.select(id, true, cx);
    };
    let first = |_: &Theme| size(crate::ui::WINDOW.0, crate::ui::WINDOW.1);
    let seen = drawn(1., &first, &Options::default(), nothing, choose);
    assert!(seen.iter().any(|one| one.text == "Subscribe"));
    fits(
        "a replaced mod",
        40,
        Options::default(),
        nothing,
        choose,
        &[],
    );
}

#[test]
fn the_view_button_is_over_no_heading() {
    let smallest = |theme: &Theme| size(theme.sized(1000.), theme.sized(560.));
    let seen = drawn(1.6, &smallest, &Options::default(), nothing, none);
    let at = |text: &str| {
        let one = seen.iter().find(|one| one.text == text);
        one.unwrap_or_else(|| panic!("no {text} drawn")).bounds
    };
    let (view, heading) = (at("View"), at("Name"));
    assert!(view.bottom() <= heading.top(), "{view:?} {heading:?}");
}

#[test]
fn a_mods_warning_is_shown_whole_under_its_name() {
    let pictured: Act = |mods, cx| mods.filter_by("is:warning", cx);
    let compact: Act = |mods, cx| {
        keep_look("comfortable", "false", cx);
        mods.filter_by("is:warning", cx);
    };
    let smallest = |theme: &Theme| size(theme.sized(1000.), theme.sized(560.));
    for act in [pictured, compact] {
        for scale in [1., 1.6] {
            let seen = drawn(scale, &smallest, &Options::default(), nothing, act);
            // A line of the caption's 11 px is at least 1.2 of them tall. A row half under the
            // list's edge shows less.
            let whole = |one: &&Seen| {
                let lines = (f32::from(one.bounds.size.height) / (11. * 1.2 * scale)).floor();
                one.whole <= one.bounds.size.width * lines
            };
            let mut warnings = seen
                .iter()
                .filter(|one| one.text.starts_with("Load after Fixture"));
            assert!(
                warnings.any(|one| whole(&one)),
                "no warning whole at {scale}"
            );
            let faults = faults(&seen);
            assert!(faults.is_empty(), "at {scale}: {faults:?}");
        }
    }
}
