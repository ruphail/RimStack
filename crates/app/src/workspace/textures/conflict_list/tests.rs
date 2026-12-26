use super::*;
use crate::workspace::tests::installed;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

pub(super) type Files<'a> = &'a [(&'a str, &'a [u8])];

/// Each mod by its folder under the game's `Mods`, active in the order given after the game.
pub(super) fn mods_sharing(tmp: &tempfile::TempDir, app: &App, mods: &[(&str, Files<'_>)]) {
    add(tmp, mods);
    app.rescan();
    let mut ids = vec!["ludeon.rimworld".to_string()];
    ids.extend(mods.iter().map(|(folder, _)| format!("ann.{folder}")));
    app.session().record(ids);
}

fn add(tmp: &tempfile::TempDir, mods: &[(&str, Files<'_>)]) {
    let root = tmp.path().join("game/Mods");
    for (folder, files) in mods {
        let about = root.join(folder).join("About");
        fs::create_dir_all(&about).unwrap();
        let xml = format!(
            "<ModMetaData><packageId>Ann.{folder}</packageId><name>Mod {folder}</name></ModMetaData>"
        );
        fs::write(about.join("About.xml"), xml).unwrap();
        for (file, bytes) in *files {
            let at = root.join(folder).join(file);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, bytes).unwrap();
        }
    }
}

pub(super) fn file(tmp: &tempfile::TempDir, folder: &str, name: &str) -> std::path::PathBuf {
    tmp.path().join("game/Mods").join(folder).join(name)
}

pub(super) const ROCK: &str = "Textures/Things/rock.png";

fn three_rocks(tmp: &tempfile::TempDir, app: &App) {
    mods_sharing(
        tmp,
        app,
        &[
            ("a", &[(ROCK, b"rock a")]),
            ("b", &[(ROCK, b"rock b")]),
            ("c", &[(ROCK, b"rock c")]),
        ],
    );
}

pub(super) fn gathered(app: &App) -> ConflictList {
    app.texture_conflicts(Mode::Mods).unwrap()
}

#[test]
fn three_mods_sharing_a_texture_are_one_entry_with_three_versions() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    let list = gathered(&app);
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].item.key, "things/rock");
    assert_eq!(list.entries[0].state, State::New);
    let shown = &list.textures[0];
    assert_eq!(shown.texture.versions.len(), 3);
    assert_eq!(shown.texture.in_use, 2);
    let names: Vec<&str> = shown
        .texture
        .versions
        .iter()
        .map(|v| list.owner(v.owner).name.as_str())
        .collect();
    assert_eq!(names, ["Mod a", "Mod b", "Mod c"]);
    assert_eq!(list.owner(shown.texture.versions[0].owner).key, "ann.a");
    assert_eq!(
        shown.viewable[0].as_deref(),
        Some(file(&tmp, "a", ROCK).as_path())
    );
    assert_eq!((list.reviewed, list.overrides), (0, 0));
    assert_eq!(list.mods.len(), 3);
    assert_eq!((list.mods[0].shared, list.mods[0].hidden), (1, 0));
}

#[test]
fn using_a_middle_version_sets_aside_only_later_ones_and_undo_restores_them() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    let undo = app.use_version(&gathered(&app), 0, "ann.b").unwrap();
    assert!(file(&tmp, "a", ROCK).is_file() && file(&tmp, "b", ROCK).is_file());
    assert!(!file(&tmp, "c", ROCK).exists());
    let after = gathered(&app);
    assert_eq!(after.textures[0].texture.in_use, 1);
    assert!(after.entries[0].state.is_reviewed());
    assert!(after.entries[0].overridden);
    assert_eq!((after.reviewed, after.overrides), (1, 1));

    app.undo_textures(&undo).unwrap();
    assert!(file(&tmp, "c", ROCK).is_file());
    let back = gathered(&app);
    assert_eq!(back.entries[0].state, State::New);
    assert_eq!(back.textures[0].texture.in_use, 2);
}

#[test]
fn keep_current_renames_nothing_and_marks_reviewed() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    let list = gathered(&app);
    let (undo, _) = app.keep_current(&list, &[0]).unwrap();
    assert!(file(&tmp, "c", ROCK).is_file());
    assert!(gathered(&app).entries[0].state.is_reviewed());
    app.undo_textures(&undo).unwrap();
    assert_eq!(gathered(&app).entries[0].state, State::New);
}

#[test]
fn a_review_says_whose_version_was_kept_and_is_forgotten_until_undone() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    let (_, marked) = app.keep_current(&gathered(&app), &[0]).unwrap();
    let kept = gathered(&app);
    assert_eq!(kept.entries[0].state, State::Reviewed(marked[0].clone()));
    assert_eq!(marked[0].chose, "ann.c");
    let undo = app.forget_reviews(&kept, &[0]).unwrap();
    assert!(file(&tmp, "c", ROCK).is_file());
    assert_eq!(gathered(&app).entries[0].state, State::New);
    app.undo_textures(&undo).unwrap();
    assert_eq!(
        gathered(&app).entries[0].state,
        State::Reviewed(marked[0].clone())
    );
}

#[test]
fn a_review_with_a_set_aside_version_stays_reviewed() {
    let (tmp, app) = installed();
    mods_sharing(
        &tmp,
        &app,
        &[("a", &[(ROCK, b"rock a")]), ("b", &[(ROCK, b"rock b")])],
    );
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    assert!(gathered(&app).entries[0].state.is_reviewed());
    assert!(gathered(&app).entries[0].state.is_reviewed());
}

fn rewritten(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    let later = SystemTime::now() + Duration::from_secs(3600);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(later)
        .unwrap();
}

#[test]
fn a_review_survives_identical_files_rewritten() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    app.keep_current(&gathered(&app), &[0]).unwrap();
    rewritten(&file(&tmp, "b", ROCK), b"rock b");
    assert!(gathered(&app).entries[0].state.is_reviewed());
}

#[test]
fn a_changed_file_flags_its_review() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    app.keep_current(&gathered(&app), &[0]).unwrap();
    rewritten(&file(&tmp, "b", ROCK), b"rock b, redrawn");
    assert!(matches!(gathered(&app).entries[0].state, State::Changed(_)));
}

#[test]
fn a_new_mod_loading_later_flags_the_review() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    app.keep_current(&gathered(&app), &[0]).unwrap();
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"rock a")]),
            ("b", &[(ROCK, b"rock b")]),
            ("c", &[(ROCK, b"rock c")]),
            ("d", &[(ROCK, b"rock d")]),
        ],
    );
    assert!(matches!(gathered(&app).entries[0].state, State::Changed(_)));
}

#[test]
fn preferring_a_mod_lists_every_change_before_renaming() {
    let (tmp, app) = installed();
    let wall = "Textures/Things/wall.png";
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"rock a"), (wall, b"wall a")]),
            ("b", &[(ROCK, b"rock b"), (wall, b"wall b")]),
        ],
    );
    let list = gathered(&app);
    let planned = app.preference(&list, "ann.a", Some("ann.b"));
    assert_eq!(planned.len(), 2);
    assert_eq!(planned[0].change.hide, [file(&tmp, "b", ROCK)]);
    assert!(
        file(&tmp, "b", ROCK).is_file(),
        "nothing is renamed before it is asked"
    );
    let undo = app.prefer(&list, &planned).unwrap();
    assert!(!file(&tmp, "b", ROCK).exists() && !file(&tmp, "b", wall).exists());
    app.settle_writes();
    assert_eq!(
        app.history()[0].said.to_string(),
        "2 textures now use the versions from Mod a"
    );
    assert_eq!(gathered(&app).overrides, 2);
    app.undo_textures(&undo).unwrap();
    assert!(file(&tmp, "b", ROCK).is_file() && file(&tmp, "b", wall).is_file());
}

#[test]
fn the_restored_filter_lists_only_textures_steam_put_back() {
    let (tmp, app) = installed();
    let wall = "Textures/Things/wall.png";
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"rock a"), (wall, b"wall a")]),
            ("b", &[(ROCK, b"rock b"), (wall, b"wall b")]),
        ],
    );
    let list = gathered(&app);
    let rock = list
        .entries
        .iter()
        .position(|e| e.item.key == "things/rock")
        .unwrap();
    app.use_version(&list, rock, "ann.a").unwrap();
    fs::write(file(&tmp, "b", ROCK), b"rock b, again").unwrap();
    let list = gathered(&app);
    let keys = |filters: &Filters| -> Vec<String> {
        let listed = list.listed(Narrow::Everything, filters, &|_, _| None);
        listed
            .iter()
            .map(|&e| list.entries[e].item.key.clone())
            .collect()
    };
    let restored = Filters {
        restored: true,
        ..Filters::default()
    };
    assert_eq!(keys(&Filters::default()).len(), 2);
    assert_eq!(keys(&restored), ["things/rock"]);
    assert_eq!(list.brought_back_here, 1);
    assert_eq!(
        app.texture_conflicts(Mode::Vanilla)
            .unwrap()
            .brought_back_here,
        0
    );
}

#[test]
fn files_steam_put_back_are_counted_and_set_aside_again() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    fs::write(file(&tmp, "c", ROCK), b"rock c, again").unwrap();
    let list = gathered(&app);
    assert_eq!(list.brought_back, [file(&tmp, "c", ROCK)]);
    assert_eq!(list.brought_back_mods, 1);
    assert_eq!(app.set_aside_again(&list.brought_back).unwrap(), 1);
    assert!(!file(&tmp, "c", ROCK).exists());
    assert!(gathered(&app).brought_back.is_empty());
}

#[test]
fn identical_files_say_which_they_repeat() {
    let (tmp, app) = installed();
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"same")]),
            ("b", &[(ROCK, b"other")]),
            ("c", &[(ROCK, b"same")]),
        ],
    );
    assert_eq!(gathered(&app).textures[0].same_as, [None, None, Some(0)]);
}

#[test]
fn sides_of_a_set_are_one_entry() {
    let (tmp, app) = installed();
    let (north, south) = ("Textures/Dog_north.png", "Textures/Dog_south.png");
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(north, b"n a"), (south, b"s a")]),
            ("b", &[(north, b"n b"), (south, b"s b")]),
        ],
    );
    let list = gathered(&app);
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].item.key, "dog*");
    app.use_version(&list, 0, "ann.a").unwrap();
    assert!(!file(&tmp, "b", north).exists() && !file(&tmp, "b", south).exists());
}

#[test]
fn one_side_of_a_set_is_chosen_alone() {
    let (tmp, app) = installed();
    let (north, south) = ("Textures/Dog_north.png", "Textures/Dog_south.png");
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(north, b"n a"), (south, b"s a")]),
            ("b", &[(north, b"n b"), (south, b"s b")]),
        ],
    );
    let list = gathered(&app);
    let members = &list.entries[0].item.members;
    let south_at = *members
        .iter()
        .find(|&&t| list.textures[t].texture.name.ends_with("south"))
        .unwrap();
    let undo = app.use_one(&list, 0, south_at, "ann.a").unwrap();
    assert!(file(&tmp, "b", north).exists() && !file(&tmp, "b", south).exists());
    let after = gathered(&app);
    let in_use = |t: usize| {
        let texture = &after.textures[t].texture;
        after
            .owner(texture.versions[texture.in_use].owner)
            .key
            .clone()
    };
    let owners: Vec<String> = after.entries[0]
        .item
        .members
        .iter()
        .map(|&t| in_use(t))
        .collect();
    assert!(owners.contains(&"ann.a".to_string()) && owners.contains(&"ann.b".to_string()));
    let mixed = after.in_use_owners(0);
    assert_eq!(mixed.len(), 2);
    assert!(mixed.iter().all(|&o| after.used_by(0, o) == Used::Part));
    app.undo_textures(&undo).unwrap();
    assert!(file(&tmp, "b", south).exists());
}

#[test]
fn the_history_puts_back_exactly_one_choice() {
    let (tmp, app) = installed();
    let wall = "Textures/Things/wall.png";
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"rock a"), (wall, b"wall a")]),
            ("b", &[(ROCK, b"rock b"), (wall, b"wall b")]),
        ],
    );
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    app.use_version(&gathered(&app), 1, "ann.a").unwrap();
    app.settle_writes();
    let history = app.history();
    assert_eq!(
        history[0].said.to_string(),
        "Used Mod a for texture things/wall"
    );
    app.undo_kept_textures(&history[1].undo).unwrap();
    assert!(file(&tmp, "b", ROCK).is_file());
    assert!(!file(&tmp, "b", wall).exists());
}

#[cfg(unix)]
#[test]
fn a_texture_that_cannot_be_brought_back_stays_in_the_record() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    let undo = app.use_version(&gathered(&app), 0, "ann.b").unwrap();
    let folder = file(&tmp, "c", ROCK).parent().unwrap().to_path_buf();
    let sealed = |mode| fs::set_permissions(&folder, PermissionsExt::from_mode(mode));
    sealed(0o555).unwrap();
    let sealed_off = fs::write(folder.join("probe"), "").is_err();
    let result = app.undo_textures(&undo);
    sealed(0o755).unwrap();
    if !sealed_off {
        return;
    }
    assert!(result.is_err());
    let record = rimstack_core::mods::hidden::Hidden::read(&app.hidden_file());
    assert_eq!(record.in_mod(&tmp.path().join("game/Mods/c")).len(), 1);
    assert!(folder.join("rock.png.rimstack-hidden").is_file());
}

fn listing(app: &App) -> ConflictList {
    gathered(app)
}

#[test]
fn filters_narrow_the_list_and_count_what_each_would_keep() {
    let (tmp, app) = installed();
    let big = image_of(8);
    let small = image_of(4);
    mods_sharing(
        &tmp,
        &app,
        &[
            (
                "a",
                &[
                    (ROCK, &big),
                    ("Textures/Things/wall.png", &small),
                    ("Textures/Dog_north.png", &small),
                ],
            ),
            (
                "b",
                &[
                    (ROCK, &small),
                    ("Textures/Things/wall.png", &small),
                    ("Textures/Dog_north.png", &small),
                ],
            ),
            ("c", &[("Textures/Things/wall.png", &big)]),
        ],
    );
    let list = listing(&app);
    let keys = |listed: &[usize]| -> Vec<String> {
        listed
            .iter()
            .map(|&e| list.entries[e].item.key.clone())
            .collect()
    };
    let none = |_: usize, _: usize| None;
    let all = list.listed(Narrow::Everything, &Filters::default(), &none);
    assert_eq!(keys(&all), ["dog*", "things/rock", "things/wall"]);
    let sizes = Filters {
        sizes: true,
        ..Filters::default()
    };
    assert_eq!(
        keys(&list.listed(Narrow::Everything, &sizes, &none)),
        ["things/rock", "things/wall"]
    );
    let many = Filters {
        many: true,
        ..Filters::default()
    };
    assert_eq!(
        keys(&list.listed(Narrow::Everything, &many, &none)),
        ["things/wall"]
    );
    let text = Filters {
        text: " WALL".into(),
        ..Filters::default()
    };
    assert_eq!(
        keys(&list.listed(Narrow::Everything, &text, &none)),
        ["things/wall"]
    );
    let counts = list.counts(Narrow::Everything, &Filters::default(), &none);
    assert_eq!(
        (counts.sizes, counts.many, counts.changed, counts.faint),
        (2, 1, 0, None)
    );

    let dog = list.entries.iter().position(|e| e.item.key == "dog*");
    app.keep_current(&list, &[dog.unwrap()]).unwrap();
    let list = gathered(&app);
    let hide = Filters {
        by_review: ByReview::ToReview,
        ..Filters::default()
    };
    let shown: Vec<String> = list
        .listed(Narrow::Everything, &hide, &none)
        .iter()
        .map(|&e| list.entries[e].item.key.clone())
        .collect();
    assert_eq!(shown, ["things/rock", "things/wall"]);
    let only = Filters {
        by_review: ByReview::Reviewed,
        ..Filters::default()
    };
    let reviewed = list.listed(Narrow::Everything, &only, &none);
    assert_eq!(reviewed.len(), 1);
    assert_eq!(list.entries[reviewed[0]].item.key, "dog*");
    let faint_rock = |t: usize, _: usize| Some(list.textures[t].texture.name == "things/rock");
    let faint = Filters {
        faint: true,
        ..Filters::default()
    };
    let found = list.listed(Narrow::Everything, &faint, &faint_rock);
    assert_eq!(found.len(), 1);
    assert_eq!(
        list.counts(Narrow::Everything, &Filters::default(), &faint_rock)
            .faint,
        Some(1)
    );
}

fn image_of(side: u32) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(side, side, image::Rgba([side as u8, 0, 0, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

#[test]
fn a_mod_or_a_pair_narrows_the_list() {
    let (tmp, app) = installed();
    let wall = "Textures/Things/wall.png";
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"a"), (wall, b"a")]),
            ("b", &[(ROCK, b"b")]),
            ("c", &[(wall, b"c")]),
        ],
    );
    let list = gathered(&app);
    let id = |key: &str| {
        list.owners
            .iter()
            .find(|o| o.key == key)
            .unwrap()
            .id
            .unwrap()
    };
    let none = |_: usize, _: usize| None;
    let of = |narrow| list.listed(narrow, &Filters::default(), &none).len();
    assert_eq!(of(Narrow::Mod(id("ann.b"))), 1);
    assert_eq!(of(Narrow::Pair(id("ann.a"), id("ann.c"))), 1);
    assert_eq!(of(Narrow::Pair(id("ann.b"), id("ann.c"))), 0);
}

#[test]
fn every_version_gets_a_picture_to_draw_and_faint_ones_a_raised_one() {
    let (tmp, app) = installed();
    let faint = {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(4, 4, image::Rgba([9, 9, 9, 20]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    };
    let solid = image_of(4);
    let dds = rimstack_core::mods::textures::encode(&solid).unwrap();
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, &solid)]),
            ("b", &[("Textures/Things/rock.dds", &dds)]),
            ("c", &[(ROCK, &faint)]),
        ],
    );
    let list = gathered(&app);
    let drawn = app.drawn(&list.members_of(0));
    let files = &drawn.files[0];
    assert_eq!(files[0].as_deref(), Some(file(&tmp, "a", ROCK).as_path()));
    let unpacked = files[1].as_ref().unwrap();
    assert!(unpacked.starts_with(app.data_dir().join("cache")));
    assert_eq!(image::open(unpacked).unwrap().width(), 4);
    assert_eq!(drawn.peaks[0], [Some(100), Some(100), Some(8)]);
    assert!(drawn.raised[0][2].is_some() && drawn.raised[0][0].is_none());
    assert_eq!(
        drawn.pictures[0][2].as_ref().unwrap().get_pixel(0, 0)[3],
        20
    );
}

#[test]
fn a_set_aside_version_is_drawn_from_a_file_named_as_a_picture() {
    let (tmp, app) = installed();
    let (one, two) = (image_of(4), image_of(8));
    mods_sharing(
        &tmp,
        &app,
        &[("a", &[(ROCK, &one)]), ("b", &[(ROCK, &two)])],
    );
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    let list = gathered(&app);
    let drawn = app.drawn(&list.members_of(0));
    let aside = drawn.files[0][1].as_ref().unwrap();
    assert!(!file(&tmp, "b", ROCK).exists());
    assert_eq!(aside.extension().unwrap(), "png");
    assert_eq!(image::open(aside).unwrap().width(), 8);
}

#[test]
fn using_a_version_again_after_steam_put_a_file_back_sets_it_aside_and_undo_returns_it() {
    let (tmp, app) = installed();
    three_rocks(&tmp, &app);
    app.use_version(&gathered(&app), 0, "ann.b").unwrap();
    fs::write(file(&tmp, "c", ROCK), b"put back").unwrap();
    let undo = app.use_version(&gathered(&app), 0, "ann.b").unwrap();
    assert!(!file(&tmp, "c", ROCK).exists());
    assert!(gathered(&app).brought_back.is_empty());
    app.undo_textures(&undo).unwrap();
    assert_eq!(fs::read(file(&tmp, "c", ROCK)).unwrap(), b"put back");
    let record = rimstack_core::mods::hidden::Hidden::read(&app.hidden_file());
    assert!(record.in_mod(&tmp.path().join("game/Mods/c")).is_empty());
}

#[test]
fn a_dds_steam_put_back_is_set_aside_again() {
    let (tmp, app) = installed();
    let dds = "Textures/Things/rock.dds";
    mods_sharing(&tmp, &app, &[("a", &[(ROCK, b"a")]), ("b", &[(dds, b"b")])]);
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    fs::write(file(&tmp, "b", dds), b"put back").unwrap();
    let back = gathered(&app).brought_back;
    assert_eq!(back.len(), 1);
    assert_eq!(app.set_aside_again(&back).unwrap(), 1);
    assert!(!file(&tmp, "b", dds).exists());
    assert!(gathered(&app).brought_back.is_empty());
}

#[test]
fn several_textures_are_kept_at_once_and_undone_at_once() {
    let (tmp, app) = installed();
    let wall = "Textures/Things/wall.png";
    mods_sharing(
        &tmp,
        &app,
        &[
            ("a", &[(ROCK, b"a"), (wall, b"a")]),
            ("b", &[(ROCK, b"b"), (wall, b"b")]),
        ],
    );
    let list = gathered(&app);
    assert_eq!(list.entries.len(), 2);
    let (undo, _) = app.keep_current(&list, &[0, 1]).unwrap();
    let kept = gathered(&app);
    assert!(kept.entries.iter().all(|e| e.state.is_reviewed()));
    app.undo_textures(&undo).unwrap();
    assert!(gathered(&app).entries.iter().all(|e| e.state == State::New));
}

/// Mod `b`, after `a`, packs the rock beside its own loose PNG, on 1.7.
pub(super) fn a_rock_under_an_archive(tmp: &tempfile::TempDir, app: &App) {
    fs::write(tmp.path().join("game/Version.txt"), "1.7.5028 rev1100").unwrap();
    add(tmp, &[("b", &[(ROCK, b"rock b")])]);
    let packed = crate::workspace::textures::game::packed_square(4, [9, 9, 9, 255]);
    crate::workspace::textures::game::pack(
        &file(tmp, "b", "Assets.zip"),
        &[("Textures/Things/rock.png.dds", &packed)],
    );
    mods_sharing(tmp, app, &[("a", &[(ROCK, b"rock a")]), ("b", &[])]);
}

#[test]
fn a_texture_in_a_later_mod_s_archive_is_covered_with_the_choice_and_put_back_from_the_history() {
    let (tmp, app) = installed();
    a_rock_under_an_archive(&tmp, &app);
    let list = gathered(&app);
    assert_eq!(
        list.owner(list.textures[0].texture.versions[1].owner).key,
        "ann.b"
    );
    app.use_version(&list, 0, "ann.a").unwrap();
    assert_eq!(fs::read(file(&tmp, "b", ROCK)).unwrap(), b"rock a");
    let set_aside = file(&tmp, "b", "Textures/Things/rock.png.rimstack-covered");
    assert_eq!(fs::read(&set_aside).unwrap(), b"rock b");
    let stamps = fs::read_to_string(file(&tmp, "b", "Assets.zip.stamps")).unwrap();
    assert!(
        stamps.contains("Textures/Things/rock.png.dds 0:0"),
        "{stamps}"
    );
    let after = gathered(&app);
    let rock = &after.textures[0].texture;
    assert_eq!(rock.in_use, 0, "the covered version counts as set aside");
    assert!(rock.versions[1].hidden);
    assert!(matches!(after.entries[0].state, State::Reviewed(_)));

    app.settle_writes();
    app.undo_kept_textures(&app.history()[0].undo).unwrap();
    assert_eq!(fs::read(file(&tmp, "b", ROCK)).unwrap(), b"rock b");
    assert!(!set_aside.exists());
    assert!(!file(&tmp, "b", "Assets.zip.stamps").exists());
    assert_eq!(gathered(&app).textures[0].texture.in_use, 1);
}

#[test]
fn a_cover_steam_replaced_shows_the_archive_in_use_and_covering_again_mends_it() {
    let (tmp, app) = installed();
    a_rock_under_an_archive(&tmp, &app);
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    fs::write(file(&tmp, "b", ROCK), b"rock b again").unwrap();
    let broken = gathered(&app);
    assert_eq!(broken.textures[0].texture.in_use, 1);
    assert!(matches!(broken.entries[0].state, State::Changed(_)));

    app.use_version(&broken, 0, "ann.a").unwrap();
    assert_eq!(fs::read(file(&tmp, "b", ROCK)).unwrap(), b"rock a");
    assert_eq!(gathered(&app).textures[0].texture.in_use, 0);
    app.use_version(&gathered(&app), 0, "ann.b").unwrap();
    assert_eq!(fs::read(file(&tmp, "b", ROCK)).unwrap(), b"rock b again");
    assert!(!file(&tmp, "b", "Assets.zip.stamps").exists());
}

#[test]
fn undoing_a_choice_that_set_aside_the_png_a_cover_was_copied_from_puts_both_back() {
    let (tmp, app) = installed();
    fs::write(tmp.path().join("game/Version.txt"), "1.7.5028 rev1100").unwrap();
    add(&tmp, &[("c", &[(ROCK, b"rock c")])]);
    let packed = crate::workspace::textures::game::packed_square(4, [9, 9, 9, 255]);
    crate::workspace::textures::game::pack(
        &file(&tmp, "c", "Assets.zip"),
        &[("Textures/Things/rock.png.dds", &packed)],
    );
    mods_sharing(
        &tmp,
        &app,
        &[
            ("x", &[(ROCK, b"rock x")]),
            ("a", &[(ROCK, b"rock a")]),
            ("c", &[]),
        ],
    );
    app.use_version(&gathered(&app), 0, "ann.a").unwrap();
    assert_eq!(fs::read(file(&tmp, "c", ROCK)).unwrap(), b"rock a");
    let undo = app.use_version(&gathered(&app), 0, "ann.x").unwrap();
    assert!(!file(&tmp, "a", ROCK).exists());
    assert_eq!(fs::read(file(&tmp, "c", ROCK)).unwrap(), b"rock x");

    app.undo_textures(&undo).unwrap();
    assert_eq!(fs::read(file(&tmp, "a", ROCK)).unwrap(), b"rock a");
    assert_eq!(fs::read(file(&tmp, "c", ROCK)).unwrap(), b"rock a");
    assert_eq!(gathered(&app).textures[0].texture.in_use, 1);
}

#[test]
#[ignore = "reads this machine's own install; RIMSTACK_TIME_HOME names a scratch folder"]
fn times_reading_the_conflicts_on_this_machines_install() {
    let Ok(scratch) = std::env::var("RIMSTACK_TIME_HOME") else {
        return;
    };
    let scratch = std::path::PathBuf::from(scratch);
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let app = App::new(
        home,
        &scratch.join("settings"),
        &scratch.join("data"),
        Default::default(),
    );
    let timed = |what: &str, work: &dyn Fn()| {
        let started = std::time::Instant::now();
        work();
        println!("{what}: {:?}", started.elapsed());
    };
    timed("the mods", &|| drop(app.library()));
    for mode in [Mode::Mods, Mode::Vanilla] {
        for _ in 0..3 {
            timed(&format!("{mode:?}"), &|| drop(app.texture_conflicts(mode)));
        }
        let list = app.texture_conflicts(mode).unwrap();
        timed("listed", &|| {
            drop(list.listed(Narrow::Everything, &Filters::default(), &|_, _| Some(false)));
            list.counts(Narrow::Everything, &Filters::default(), &|_, _| Some(false));
        });
        timed("opacity", &|| drop(app.faint_in(&list)));
    }
}
