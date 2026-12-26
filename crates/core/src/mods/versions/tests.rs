use super::*;
use crate::base::zips;
use std::fs;
use std::path::Path;

fn folder(files: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    for file in files {
        let path = tmp.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file.as_bytes()).unwrap();
    }
    let root = tmp.path().to_path_buf();
    (tmp, root)
}

fn pack(root: &Path, entries: &[(&str, &[u8])]) {
    fs::write(root.join("Assets.zip"), zips::zip_holding(entries)).unwrap();
}

fn mod_of(files: &[&str], place: usize) -> (tempfile::TempDir, BTreeMap<String, Version>) {
    let (tmp, root) = folder(files);
    let found = provided(&[root], Owner::Mod(place), true, &BTreeSet::new());
    (tmp, found)
}

fn names(textures: &[Texture]) -> Vec<&str> {
    textures.iter().map(|t| t.name.as_str()).collect()
}

#[test]
fn the_version_in_use_is_the_last_not_hidden() {
    let (_a, a) = mod_of(&["Textures/Things/Wall.png"], 0);
    let (_b, b) = mod_of(&["Textures/things/wall.png"], 1);
    let (_c, c) = mod_of(&["Textures/Things/Wall.png.rimstack-hidden"], 2);
    let found = gather(&BTreeMap::new(), &[a, b, c], Wanted::Mods);
    assert_eq!(names(&found), ["things/wall"]);
    assert_eq!(found[0].versions.len(), 3);
    assert!(found[0].versions[2].hidden);
    assert_eq!(found[0].in_use, 1);
}

#[test]
fn every_version_hidden_leaves_the_last_in_use() {
    let (_a, a) = mod_of(&["Textures/a.png.rimstack-hidden"], 0);
    let (_b, b) = mod_of(&["Textures/a.png.rimstack-hidden"], 1);
    let found = gather(&BTreeMap::new(), &[a, b], Wanted::Mods);
    assert_eq!(found[0].in_use, 1);
}

fn game_with(names: &[&str]) -> (tempfile::TempDir, BTreeMap<String, gametextures::Packed>) {
    let tmp = tempfile::tempdir().unwrap();
    let entries: Vec<String> = names
        .iter()
        .map(|n| format!("Resources/Textures/{n}.png.dds"))
        .collect();
    let entries: Vec<(&str, &[u8])> = entries.iter().map(|e| (e.as_str(), &b""[..])).collect();
    fs::write(tmp.path().join("Assets.zip"), zips::zip_holding(&entries)).unwrap();
    let packed = gametextures::packed(tmp.path());
    (tmp, (*packed).clone())
}

#[test]
fn vanilla_lists_only_textures_the_game_has() {
    let (_g, game) = game_with(&["a"]);
    let (_m, m) = mod_of(&["Textures/a.png", "Textures/b.png"], 0);
    let found = gather(&game, &[m], Wanted::Vanilla);
    assert_eq!(names(&found), ["a"]);
    assert_eq!(found[0].versions[0].owner, Owner::Game);
    assert_eq!(found[0].in_use, 1);
}

#[test]
fn mod_conflicts_need_two_mods() {
    let (_g, game) = game_with(&["a", "b"]);
    let (_m, m) = mod_of(&["Textures/a.png", "Textures/b.png"], 0);
    let (_n, n) = mod_of(&["Textures/b.png"], 1);
    let found = gather(&game, &[m, n], Wanted::Mods);
    assert_eq!(names(&found), ["b"]);
    let owners: Vec<Owner> = found[0].versions.iter().map(|v| v.owner).collect();
    assert_eq!(owners, [Owner::Game, Owner::Mod(0), Owner::Mod(1)]);
}

#[test]
fn a_loose_dds_makes_the_version() {
    let (_t, root) = folder(&["Textures/x.png", "Textures/x.dds"]);
    let found = provided(
        std::slice::from_ref(&root),
        Owner::Mod(0),
        true,
        &BTreeSet::new(),
    );
    assert_eq!(found["x"].source, Source::Dds);
    let mut files = found["x"].files.clone();
    files.sort();
    assert_eq!(
        files,
        [root.join("Textures/x.dds"), root.join("Textures/x.png")]
    );
    let dds = root.join("Textures/x.dds");
    assert_eq!(found["x"].picture(), Some(dds.as_path()));
}

#[test]
fn a_pack_entry_without_a_loose_dds_makes_the_version() {
    let (_t, root) = folder(&["Textures/x.png"]);
    pack(
        &root,
        &[("Textures/x.png.dds", b""), ("Textures/y.png.dds", b"")],
    );
    let found = provided(
        std::slice::from_ref(&root),
        Owner::Mod(0),
        true,
        &BTreeSet::new(),
    );
    assert!(matches!(found["x"].source, Source::Pack(_)));
    assert!(matches!(found["y"].source, Source::Pack(_)));
    assert!(found["y"].files.is_empty());
    let before_1_7 = provided(
        std::slice::from_ref(&root),
        Owner::Mod(0),
        false,
        &BTreeSet::new(),
    );
    assert_eq!(before_1_7["x"].source, Source::Png);
    assert!(!before_1_7.contains_key("y"));
}

#[test]
fn a_hidden_png_with_its_pack_entry_is_not_hidden() {
    let (_t, root) = folder(&[
        "Textures/x.png.rimstack-hidden",
        "Textures/z.png.rimstack-hidden",
    ]);
    pack(&root, &[("Textures/x.png.dds", b"")]);
    let found = provided(
        std::slice::from_ref(&root),
        Owner::Mod(0),
        true,
        &BTreeSet::new(),
    );
    assert!(!found["x"].hidden);
    assert!(found["z"].hidden);
    assert_eq!(
        found["z"].files,
        [root.join("Textures/z.png.rimstack-hidden")]
    );
    let renamed = root.join("Textures/z.png.rimstack-hidden");
    assert_eq!(found["z"].picture(), Some(renamed.as_path()));
    assert_eq!(found["x"].picture(), None);
}

fn texture_named(name: &str) -> Texture {
    Texture {
        name: name.to_string(),
        versions: Vec::new(),
        in_use: 0,
    }
}

fn keys(items: &[Item]) -> Vec<(&str, usize)> {
    items
        .iter()
        .map(|i| (i.key.as_str(), i.members.len()))
        .collect()
}

#[test]
fn sides_and_masks_of_one_thing_are_one_set() {
    let names = [
        "x/cat",
        "x/cat_m",
        "x/dog_east",
        "x/dog_north",
        "x/dog_south",
        "x/dog_southm",
    ];
    let textures: Vec<Texture> = names.iter().map(|n| texture_named(n)).collect();
    let found = sets(&textures);
    assert_eq!(keys(&found), [("x/cat", 2), ("x/dog*", 4)]);
    assert_eq!(found[1].members, [2, 3, 4, 5]);
}

#[test]
fn a_mask_alone_keeps_the_name_of_its_texture() {
    let textures = [texture_named("x/cat_m")];
    assert_eq!(keys(&sets(&textures)), [("x/cat", 1)]);
}

#[test]
fn a_lone_texture_named_like_a_set_stays_apart() {
    let textures = [texture_named("x/dog"), texture_named("x/dog_north")];
    assert_eq!(keys(&sets(&textures)), [("x/dog", 1), ("x/dog*", 1)]);
}

fn version(owner: Owner, files: &[&str], source: Source, hidden: bool) -> Version {
    Version {
        owner,
        files: files.iter().map(PathBuf::from).collect(),
        packed: match &source {
            Source::Pack(packed) => Some(packed.clone()),
            _ => None,
        },
        source,
        hidden,
    }
}

fn of(versions: Vec<Version>) -> Texture {
    let in_use = versions.iter().rposition(|v| !v.hidden).unwrap_or(0);
    Texture {
        name: "a".into(),
        versions,
        in_use,
    }
}

#[test]
fn using_a_middle_version_hides_only_later_ones() {
    let texture = of((0..4)
        .map(|m| {
            version(
                Owner::Mod(m),
                &[&format!("/m{m}/a.png")],
                Source::Png,
                false,
            )
        })
        .collect());
    let change = to_use(&texture, 1).unwrap();
    assert_eq!(
        change.hide,
        [PathBuf::from("/m2/a.png"), PathBuf::from("/m3/a.png")]
    );
    assert!(change.show.is_empty());
}

#[test]
fn hiding_a_version_hides_its_dds_and_png() {
    let texture = of(vec![
        version(Owner::Mod(0), &["/m0/a.png"], Source::Png, false),
        version(
            Owner::Mod(1),
            &["/m1/a.dds", "/m1/a.png"],
            Source::Dds,
            false,
        ),
    ]);
    let change = to_use(&texture, 0).unwrap();
    assert_eq!(
        change.hide,
        [PathBuf::from("/m1/a.dds"), PathBuf::from("/m1/a.png")]
    );
}

#[test]
fn using_a_hidden_version_shows_it_again() {
    let texture = of(vec![
        version(
            Owner::Mod(0),
            &["/m0/a.png.rimstack-hidden"],
            Source::Png,
            true,
        ),
        version(Owner::Mod(1), &["/m1/a.png"], Source::Png, false),
    ]);
    let change = to_use(&texture, 0).unwrap();
    assert_eq!(change.show, [PathBuf::from("/m0/a.png")]);
    assert_eq!(change.hide, [PathBuf::from("/m1/a.png")]);
}

#[test]
fn a_packed_version_after_the_chosen_one_is_covered_with_its_png() {
    let (_t, root) = folder(&[]);
    pack(&root, &[("Textures/A.png.dds", b"")]);
    let packed = gametextures::packed_in(&root.join("Assets.zip"))["a"].clone();
    let texture = of(vec![
        version(Owner::Mod(0), &["/m0/a.png"], Source::Png, false),
        version(Owner::Mod(1), &[], Source::Pack(packed.clone()), false),
    ]);
    let change = to_use(&texture, 0).unwrap();
    assert!(change.hide.is_empty());
    let [plan] = &change.cover[..] else {
        panic!("{change:?}")
    };
    assert_eq!(plan.from, PathBuf::from("/m0/a.png"));
    assert_eq!(plan.target, root.join("Textures/A.png"));
    assert_eq!(plan.stamps, root.join("Assets.zip.stamps"));
    let game_first = of(vec![
        version(Owner::Game, &[], Source::Pack(packed.clone()), false),
        version(Owner::Mod(0), &["/m0/a.png"], Source::Png, false),
    ]);
    assert_eq!(to_use(&game_first, 1), Ok(Change::default()));
    let dds_chosen = of(vec![
        version(Owner::Mod(0), &["/m0/a.dds"], Source::Dds, false),
        version(Owner::Mod(1), &[], Source::Pack(packed), false),
    ]);
    assert_eq!(to_use(&dds_chosen, 0), Err(Refused::Packed(Owner::Mod(1))));
}

#[test]
fn a_covered_version_chosen_is_uncovered_and_one_after_covered_again() {
    let (_t, root) = folder(&[]);
    pack(&root, &[("Textures/a.png.dds", b"")]);
    let packed = gametextures::packed_in(&root.join("Assets.zip"))["a"].clone();
    let covered = version(Owner::Mod(1), &[], Source::Pack(packed), true);
    let texture = of(vec![
        version(Owner::Mod(0), &["/m0/a.png"], Source::Png, false),
        covered.clone(),
    ]);
    assert_eq!(
        to_use(&texture, 1).unwrap().uncover,
        [root.join("Textures/a.png")]
    );
    let texture = of(vec![
        version(Owner::Mod(0), &["/m0/a.png"], Source::Png, false),
        version(Owner::Mod(2), &["/m2/a.png"], Source::Png, false),
        covered,
    ]);
    let change = to_use(&texture, 0).unwrap();
    assert_eq!(change.hide, [PathBuf::from("/m2/a.png")]);
    assert_eq!(change.cover.len(), 1, "covered again with the PNG chosen");
}

#[test]
fn using_the_last_version_changes_nothing_but_shows_hidden_earlier_ones() {
    let texture = of(vec![
        version(
            Owner::Mod(0),
            &["/m0/a.png.rimstack-hidden"],
            Source::Png,
            true,
        ),
        version(Owner::Mod(1), &["/m1/a.png"], Source::Png, false),
    ]);
    let change = to_use(&texture, 1).unwrap();
    assert!(change.hide.is_empty());
    assert_eq!(change.show, [PathBuf::from("/m0/a.png")]);
}

fn png_of(picture: &image::RgbaImage) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

#[test]
fn a_loose_dds_is_shown_the_right_way_up() {
    let picture = image::RgbaImage::from_fn(8, 8, |_, y| match y < 4 {
        true => image::Rgba([255, 0, 0, 255]),
        false => image::Rgba([0, 0, 255, 255]),
    });
    let (_tmp, root) = folder(&[]);
    let dds = root.join("Textures/x.dds");
    fs::create_dir_all(dds.parent().unwrap()).unwrap();
    fs::write(
        &dds,
        crate::mods::textures::encode(&png_of(&picture)).unwrap(),
    )
    .unwrap();
    let version = Version {
        owner: Owner::Mod(0),
        files: vec![dds],
        source: Source::Dds,
        hidden: false,
        packed: None,
    };
    let shown = picture_of(&version).unwrap();
    assert_eq!(shown.dimensions(), (8, 8));
    assert!(shown.get_pixel(0, 0)[0] > 200, "top is red");
    assert!(shown.get_pixel(0, 7)[2] > 200, "bottom is blue");
}

#[test]
fn a_set_aside_png_is_shown_from_its_new_name() {
    let picture = image::RgbaImage::from_pixel(2, 3, image::Rgba([1, 2, 3, 255]));
    let (_tmp, root) = folder(&[]);
    let file = root.join("x.png.rimstack-hidden");
    fs::write(&file, png_of(&picture)).unwrap();
    let version = Version {
        owner: Owner::Mod(0),
        files: vec![file],
        source: Source::Png,
        hidden: true,
        packed: None,
    };
    assert_eq!(picture_of(&version).unwrap(), picture);
}

#[test]
fn a_loose_dds_over_its_mod_s_pack_entry_is_set_aside_under_the_cover() {
    let (_t, root) = folder(&["Textures/a.dds"]);
    pack(&root, &[("Textures/a.png.dds", b"")]);
    let later = provided(
        std::slice::from_ref(&root),
        Owner::Mod(1),
        true,
        &BTreeSet::new(),
    );
    let (_e, earlier) = mod_of(&["Textures/a.png"], 0);
    let texture = gather(&BTreeMap::new(), &[earlier, later], Wanted::Mods).remove(0);
    assert!(matches!(texture.versions[1].source, Source::Dds));
    let change = to_use(&texture, 0).unwrap();
    assert_eq!(change.cover[0].set_aside, [root.join("Textures/a.dds")]);
}

#[test]
fn a_covered_copy_is_no_version_of_its_own() {
    let (_t, root) = folder(&["Textures/a.png"]);
    pack(&root, &[("Textures/a.png.dds", b"")]);
    let copy = BTreeSet::from([root.join("Textures/a.png")]);
    let found = provided(std::slice::from_ref(&root), Owner::Mod(1), true, &copy);
    let version = &found["a"];
    assert!(version.hidden && version.packed.is_some());
    assert!(version.files.is_empty());
    assert!(matches!(version.source, Source::Pack(_)));
}

#[test]
fn every_load_folder_s_copy_is_set_aside() {
    let (_t, root) = folder(&["Common/Textures/a.png", "1.7/Textures/a.png"]);
    let later = provided(
        &[root.join("Common"), root.join("1.7")],
        Owner::Mod(1),
        true,
        &BTreeSet::new(),
    );
    let (_e, earlier) = mod_of(&["Textures/a.png"], 0);
    let texture = gather(&BTreeMap::new(), &[earlier, later], Wanted::Mods).remove(0);
    let mut hidden = to_use(&texture, 0).unwrap().hide;
    hidden.sort();
    assert_eq!(
        hidden,
        [
            root.join("1.7/Textures/a.png"),
            root.join("Common/Textures/a.png")
        ]
    );
    assert_eq!(
        texture.versions[1].picture(),
        Some(root.join("1.7/Textures/a.png").as_path()),
        "the later folder's is the one drawn"
    );
}
