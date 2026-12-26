use super::*;
use crate::base::zips;
use crate::rimworld::gametextures;
use std::fs;

struct Mods {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    chosen: PathBuf,
}

/// A mod packing `Textures/A.png` with its own loose PNG and DDS beside, and a PNG of another
/// mod's to cover it with.
fn mods() -> Mods {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("packing");
    fs::create_dir_all(root.join("Textures")).unwrap();
    fs::write(root.join("Textures/A.png"), "own").unwrap();
    fs::write(root.join("Textures/A.dds"), "own dds").unwrap();
    let pack = zips::zip_holding(&[("Textures/A.png.dds", b"baked")]);
    fs::write(root.join("Assets.zip"), pack).unwrap();
    let chosen = tmp.path().join("chosen/Textures/A.png");
    fs::create_dir_all(chosen.parent().unwrap()).unwrap();
    fs::write(&chosen, "chosen").unwrap();
    Mods {
        _tmp: tmp,
        root,
        chosen,
    }
}

impl Mods {
    fn plan(&self) -> Plan {
        let packed = gametextures::packed_in(&self.root.join("Assets.zip"))["a"].clone();
        let own = vec![self.file("Textures/A.png"), self.file("Textures/A.dds")];
        plan(&packed, self.chosen.clone(), own).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }
}

#[test]
fn a_cover_puts_the_copy_over_the_entry_and_is_taken_away_as_it_was() {
    let mods = mods();
    let mut covers = Covers::default();
    assert_eq!(covers.cover(mods.plan()).unwrap(), None);
    assert_eq!(mods.read("Textures/A.png"), "chosen");
    assert_eq!(mods.read("Textures/A.png.rimstack-covered"), "own");
    assert_eq!(mods.read("Textures/A.dds.rimstack-covered"), "own dds");
    assert!(!mods.file("Textures/A.dds").exists());
    let stamps = mods.read("Assets.zip.stamps");
    assert!(stamps.contains("Textures/A.png.dds 0:0\n"), "{stamps}");
    assert!(stamps.contains("Textures/A.png-premul.dds.split 0:0\n"));
    assert_eq!(
        covers.intact(),
        BTreeSet::from([mods.file("Textures/A.png")])
    );

    let taken = covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert_eq!(taken, Some(mods.plan()));
    assert_eq!(mods.read("Textures/A.png"), "own");
    assert_eq!(mods.read("Textures/A.dds"), "own dds");
    assert!(!mods.file("Assets.zip.stamps").exists());
    assert!(!mods.file("Textures/A.png.rimstack-covered").exists());
    assert_eq!(covers, Covers::default());
}

#[test]
fn the_mod_s_own_stamps_lines_are_put_back() {
    let mods = mods();
    let lines = "Textures/A.png.dds 12:34\nTextures/B.png.dds 5:6\n";
    fs::write(mods.file("Assets.zip.stamps"), lines).unwrap();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    let stamps = mods.read("Assets.zip.stamps");
    assert!(stamps.starts_with("Textures/A.png.dds 0:0\nTextures/B.png.dds 5:6\n"));
    covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert_eq!(mods.read("Assets.zip.stamps"), lines);
}

#[test]
fn a_copy_steam_replaced_no_longer_covers_and_covering_again_sets_its_file_aside() {
    let mods = mods();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    fs::write(mods.file("Textures/A.png"), "steam").unwrap();
    assert!(covers.intact().is_empty());

    assert_eq!(covers.cover(mods.plan()).unwrap(), Some(mods.plan()));
    assert_eq!(mods.read("Textures/A.png"), "chosen");
    assert_eq!(mods.read("Textures/A.png.rimstack-covered"), "steam");
    assert_eq!(covers.intact().len(), 1);
    covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert_eq!(mods.read("Textures/A.png"), "steam");
    assert!(!mods.file("Assets.zip.stamps").exists());
}

#[test]
fn a_stamps_file_steam_replaced_no_longer_covers() {
    let mods = mods();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    fs::write(mods.file("Assets.zip.stamps"), "Textures/A.png.dds 3:4\n").unwrap();
    assert!(covers.intact().is_empty());
    covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert_eq!(mods.read("Assets.zip.stamps"), "Textures/A.png.dds 3:4\n");
    assert_eq!(mods.read("Textures/A.png"), "own");
}

#[test]
fn a_copy_changed_since_is_never_deleted() {
    let mods = mods();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    fs::write(mods.file("Textures/A.png"), "mine now").unwrap();
    covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert_eq!(mods.read("Textures/A.png"), "mine now");
    assert_eq!(mods.read("Textures/A.png.rimstack-covered"), "own");
    assert_eq!(mods.read("Textures/A.dds"), "own dds");
}

#[test]
fn a_set_aside_copy_already_there_is_never_overwritten() {
    let mods = mods();
    fs::write(mods.file("Textures/A.png.rimstack-covered"), "older").unwrap();
    let mut covers = Covers::default();
    let refused = covers.cover(mods.plan()).unwrap_err();
    assert_eq!(refused.kind(), crate::base::error::Kind::Refused);
    assert_eq!(mods.read("Textures/A.png.rimstack-covered"), "older");
    assert_eq!(mods.read("Textures/A.png"), "own");
    assert_eq!(mods.read("Textures/A.dds"), "own dds");
    assert!(!mods.file("Assets.zip.stamps").exists());
    assert_eq!(covers, Covers::default());
}

#[test]
fn the_record_reads_back_as_written() {
    let mods = mods();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    let file = mods.root.join("data/covers.json");
    covers.write(&file).unwrap();
    assert_eq!(Covers::read(&file), covers);
    fs::write(&file, "x").unwrap();
    assert_eq!(Covers::read(&file), Covers::default());
}

#[test]
fn a_game_pack_is_never_covered() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("Assets.zip");
    let entry = "Resources/Textures/A.png.dds";
    fs::write(&pack, zips::zip_holding(&[(entry, b"baked")])).unwrap();
    let packed = gametextures::packed_in(&pack);
    let packed = packed.values().next().unwrap();
    assert_eq!(target_of(packed), None);
}

#[test]
fn a_stamps_file_rimstack_made_goes_with_the_last_cover_in_it_whichever_order() {
    let mods = mods();
    fs::write(mods.file("Textures/B.png"), "own b").unwrap();
    let pack = zips::zip_holding(&[("Textures/A.png.dds", b"a"), ("Textures/B.png.dds", b"b")]);
    fs::write(mods.file("Assets.zip"), pack).unwrap();
    let packs = gametextures::packed_in(&mods.file("Assets.zip"));
    let b = plan(
        &packs["b"],
        mods.chosen.clone(),
        vec![mods.file("Textures/B.png")],
    )
    .unwrap();
    let mut covers = Covers::default();
    covers.cover(mods.plan()).unwrap();
    covers.cover(b).unwrap();
    covers.uncover(&mods.file("Textures/A.png")).unwrap();
    assert!(
        mods.read("Assets.zip.stamps")
            .contains("Textures/B.png.dds 0:0")
    );
    covers.uncover(&mods.file("Textures/B.png")).unwrap();
    assert!(!mods.file("Assets.zip.stamps").exists());
    assert_eq!(mods.read("Textures/B.png"), "own b");
}
