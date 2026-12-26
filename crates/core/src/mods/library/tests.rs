use super::*;
use std::collections::HashSet;
use std::fs;

fn add_mod(root: &Path, folder: &str, about: &str, dirs: &[&str]) {
    let dir = root.join(folder);
    fs::create_dir_all(dir.join("About")).unwrap();
    fs::write(dir.join("About/About.xml"), about).unwrap();
    for d in dirs {
        fs::create_dir_all(dir.join(d)).unwrap();
    }
}

fn add_dll(root: &Path, dll: &str) {
    let dll = root.join(dll);
    fs::create_dir_all(dll.parent().unwrap()).unwrap();
    fs::write(dll, "").unwrap();
}

fn about(id: &str, name: &str, deps: &[&str]) -> String {
    let deps: String = deps
        .iter()
        .map(|d| format!("<li><packageId>{d}</packageId></li>"))
        .collect();
    format!(
        "<ModMetaData><packageId>{id}</packageId><name>{name}</name>\
         <author>Ann</author><modDependencies>{deps}</modDependencies></ModMetaData>"
    )
}

fn sample() -> (tempfile::TempDir, Vec<ModRoot>) {
    let tmp = tempfile::tempdir().unwrap();
    let (data, local, workshop) = (
        tmp.path().join("Data"),
        tmp.path().join("Mods"),
        tmp.path().join("workshop"),
    );
    add_mod(
        &data,
        "Core",
        &about("Ludeon.RimWorld", "Core", &[]),
        &["Defs"],
    );
    add_mod(
        &local,
        "dup",
        &about("Test.Dup", "Dup (local)", &[]),
        &["Defs"],
    );
    add_mod(&local, "broken", "<ModMetaData><name>", &[]);
    fs::create_dir_all(local.join("empty/Defs")).unwrap();
    fs::write(local.join("Place mods here.txt"), "").unwrap();
    add_mod(
        &workshop,
        "100",
        &about("Test.Dup", "Dup (workshop)", &[]),
        &["Defs"],
    );
    add_mod(&workshop, "200", &about("Test.Lib", "Lib", &[]), &[]);
    add_dll(&workshop, "200/1.6/Assemblies/Lib.dll");
    add_mod(
        &workshop,
        "300",
        &about("Test.Art", "Art", &["test.lib"]),
        &["Textures"],
    );
    add_mod(
        &workshop,
        "400",
        &about("Test.Tool", "Tool", &["Test.Lib"]),
        &[],
    );
    add_dll(&workshop, "400/Common/Assemblies/Tool.dll");
    let roots = vec![
        ModRoot {
            path: data,
            source: Source::Official,
        },
        ModRoot {
            path: local,
            source: Source::Local,
        },
        ModRoot {
            path: workshop,
            source: Source::Workshop,
        },
    ];
    (tmp, roots)
}

fn ids(list: &[String]) -> Vec<String> {
    list.to_vec()
}

#[test]
fn every_folder_becomes_a_mod_and_files_are_skipped() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let folders: Vec<&str> = mods.iter().map(|m| m.folder.as_str()).collect();
    assert_eq!(
        folders,
        ["Core", "broken", "dup", "empty", "100", "200", "300", "400"]
    );
}

#[test]
fn a_folder_set_aside_while_a_mod_is_replaced_is_not_a_mod() {
    let (_tmp, roots) = sample();
    let local = &roots[1].path;
    add_mod(
        local,
        "dup.rimstack-old",
        &about("Test.Dup", "Dup", &[]),
        &[],
    );
    add_mod(
        local,
        "dup.rimstack-new",
        &about("Test.Dup", "Dup", &[]),
        &[],
    );
    let mods = scan(&roots);
    assert!(mods.iter().all(|m| !m.folder.contains(".rimstack-")));
}

#[test]
fn unreadable_mods_keep_their_reason() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let reason = |f: &str| {
        let unread = mods.iter().find(|m| m.folder == f).unwrap();
        unread.about.clone().map_err(|problem| problem.to_string())
    };
    assert!(reason("broken").unwrap_err().starts_with("malformed XML"));
    assert_eq!(reason("empty").unwrap_err(), "no About.xml");
    assert_eq!(
        mods.iter().find(|m| m.folder == "empty").unwrap().key(),
        None
    );
}

#[test]
fn only_a_workshop_folder_without_about_xml_is_a_leftover() {
    let tmp = tempfile::tempdir().unwrap();
    let (local, workshop) = (tmp.path().join("Mods"), tmp.path().join("workshop"));
    fs::create_dir_all(workshop.join("900/Textures/Things")).unwrap();
    fs::write(workshop.join("900/Textures/Things/a.dds"), "").unwrap();
    add_mod(&workshop, "901", "<ModMetaData><name>", &[]);
    add_mod(
        &workshop,
        "902",
        &about("Test.Kept", "Kept", &[]),
        &["Defs"],
    );
    fs::create_dir_all(local.join("unfinished/Defs")).unwrap();
    let roots = [
        ModRoot {
            path: local,
            source: Source::Local,
        },
        ModRoot {
            path: workshop,
            source: Source::Workshop,
        },
    ];
    let library = build(scan(&roots), &[], "1.6");
    let leftovers: Vec<&str> = library
        .inactive
        .iter()
        .filter(|m| m.leftover)
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(leftovers, ["900"]);
    let mut subscribed: Vec<&str> = library.workshop_mods().into_keys().collect();
    subscribed.sort();
    assert_eq!(subscribed, ["901", "902"]);
}

#[test]
fn content_folders_are_found_one_level_down() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let kinds = |f: &str| mods.iter().find(|m| m.folder == f).unwrap().kinds;
    assert!(kinds("200").assemblies && !kinds("200").defs);
    assert!(kinds("300").textures);
    assert!(kinds("400").assemblies);
}

#[test]
fn content_folders_are_found_at_any_depth_but_not_in_its_source() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "1.7/Base/Assemblies/Declutter UI.dll",
        "1.7/Base/Defs/d.xml",
        "Textures/UI/icon.png",
        "Source/Patches/p.xml",
    ] {
        let path = dir.path().join("mod").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    add_mod(dir.path(), "mod", &about("t.t", "T", &[]), &[]);
    let roots = [ModRoot {
        path: dir.path().to_path_buf(),
        source: Source::Local,
    }];
    let found = &scan(&roots)[0];
    let k = found.kinds;
    assert!(k.assemblies && k.defs && k.textures && !k.patches);
    assert_eq!(found.assemblies, ["declutter ui"]);
}

#[test]
fn a_folder_for_assemblies_with_none_in_it_is_no_code() {
    let dir = tempfile::tempdir().unwrap();
    add_mod(
        dir.path(),
        "left",
        &about("t.left", "Left", &[]),
        &["1.3/Assemblies", "Textures"],
    );
    let roots = [ModRoot {
        path: dir.path().to_path_buf(),
        source: Source::Local,
    }];
    let kinds = scan(&roots)[0].kinds;
    assert!(kinds.textures && !kinds.assemblies);
}

#[test]
fn what_a_mod_is_made_of_is_read_only_where_it_has_no_code() {
    use crate::rimworld::dotnet::build::Builder;
    let code = |references: &str| {
        let mut b = Builder::new();
        b.reference(references);
        b.type_def("My", "Code", 0);
        b.finish()
    };
    let dir = tempfile::tempdir().unwrap();
    for (folder, dirs) in [
        ("art", &["Defs", "Textures"][..]),
        ("bundled", &["Textures"]),
        ("coded", &["Defs"]),
        ("patch", &["Patches"]),
    ] {
        add_mod(dir.path(), folder, &about(folder, folder, &[]), dirs);
    }
    fs::write(dir.path().join("art/Textures/a.png"), "").unwrap();
    for (dll, references) in [
        ("bundled/Assemblies/Lib.dll", "mscorlib"),
        ("coded/Assemblies/Mine.dll", "Assembly-CSharp"),
    ] {
        add_dll(dir.path(), dll);
        fs::write(dir.path().join(dll), code(references)).unwrap();
    }
    let mut mods = scan(&[ModRoot {
        path: dir.path().to_path_buf(),
        source: Source::Local,
    }]);
    let game = Game::read(&code("mscorlib")).unwrap();
    read_code(&mut mods, Some(&game), "1.7");
    let made: Vec<_> = mods
        .iter()
        .map(|m| (m.folder.as_str(), m.kinds.made.map(|made| made.pictures)))
        .collect();
    assert_eq!(
        made,
        [
            ("art", Some(1)),
            ("bundled", Some(0)),
            ("coded", None),
            ("patch", None)
        ]
    );
}

#[test]
fn a_mod_s_code_is_read_again_only_once_its_files_or_the_game_changed() {
    use crate::rimworld::dotnet::build::Builder;
    let dir = tempfile::tempdir().unwrap();
    let (game_dir, mods) = (dir.path().join("game"), dir.path().join("mods"));
    let mut b = Builder::new();
    b.type_def("Verse", "Pawn", 0);
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("Assembly-CSharp.dll"), b.finish()).unwrap();
    let game = Game::find(&game_dir).unwrap();
    add_mod(
        &mods,
        "art",
        &about("art", "art", &[]),
        &["Defs", "Patches"],
    );
    let patches = mods.join("art/Patches/a.xml");
    let one = r#"<Patch><Operation Class="PatchOperationRemove"><xpath>Defs/ThingDef[defName="Wall"]</xpath></Operation></Patch>"#;
    let two = one.replace(
        "</Patch>",
        r#"<Operation Class="PatchOperationRemove"><xpath>Defs/ThingDef[defName="Door"]</xpath></Operation></Patch>"#,
    );
    let one = format!("{one:<width$}", width = two.len());
    fs::write(&patches, &one).unwrap();
    let written = fs::metadata(&patches).unwrap().modified().unwrap();
    let file = dir.path().join("mod-code.json");
    let paths = Paths {
        game: Some(game_dir.clone()),
        game_version: Some("1.7".into()),
        ..Paths::default()
    };
    let patched = |game: &Game| {
        let kept = CodeKept::read(&file);
        let mut found = scan(&[ModRoot {
            path: mods.clone(),
            source: Source::Local,
        }]);
        read_files(&mut found, Some(game), &paths, &kept);
        if kept.is_changed() {
            kept.write(&file).unwrap();
        }
        found[0].kinds.made.map(|made| made.patches)
    };
    let rewrite = |text: &str, at: std::time::SystemTime| {
        fs::write(&patches, text).unwrap();
        let file = fs::File::options().write(true).open(&patches).unwrap();
        file.set_modified(at).unwrap();
    };
    assert_eq!(patched(&game), Some(1));
    rewrite(&two, written);
    assert_eq!(patched(&game), Some(1));
    let mut b = Builder::new();
    b.type_def("Verse", "Pawn", 0);
    b.type_def("Verse", "Thing", 0);
    fs::write(game_dir.join("Assembly-CSharp.dll"), b.finish()).unwrap();
    let updated = Game::find(&game_dir).unwrap();
    assert_eq!(patched(&updated), Some(2));
    rewrite(&one, written);
    assert_eq!(patched(&updated), Some(2));
    rewrite(&one, written + std::time::Duration::from_secs(5));
    assert_eq!(patched(&updated), Some(1));
}

/// A copy of the game outside Steam, and Steam's Workshop folder with one mod in it, "100",
/// which the Mods folder of that copy links to.
fn linked_to_steam(dir: &Path) -> Paths {
    let mut b = crate::rimworld::dotnet::build::Builder::new();
    b.type_def("Verse", "Pawn", 0);
    let game = dir.join("game");
    let mods = game.join("Mods");
    let workshop = dir.join("steamapps").join("workshop");
    let content = workshop.join("content").join("294100");
    add_mod(&content, "100", &about("theirs", "theirs", &[]), &[]);
    fs::create_dir_all(&mods).unwrap();
    fs::write(game.join("Assembly-CSharp.dll"), b.finish()).unwrap();
    crate::base::links::make(&content.join("100"), &mods.join("100")).unwrap();
    Paths {
        game: Some(game),
        steam_workshop: Some(content),
        game_version: Some("1.7".into()),
        ..Paths::default()
    }
}

/// Every mod with what its files tell, and whether any was read rather than kept.
fn read_or_kept(paths: &Paths, file: &Path) -> (Vec<Installed>, bool) {
    let kept = CodeKept::read(file);
    let mut found = scan(&paths.roots());
    let game = Game::find(paths.game.as_ref().unwrap());
    read_files(&mut found, game.as_ref(), paths, &kept);
    let read = kept.is_changed();
    if read {
        kept.write(file).unwrap();
    }
    (found, read)
}

#[test]
fn what_steam_installed_is_read_again_only_once_its_version_changed() {
    let dir = tempfile::tempdir().unwrap();
    let paths = linked_to_steam(dir.path());
    let mods = paths.local_mods().unwrap();
    add_mod(&mods, "own", &about("own", "own", &[]), &[]);
    let installed = |updated: u64| {
        let record = format!(
            r#""AppWorkshop" {{ "WorkshopItemsInstalled" {{
                "100" {{ "timeupdated" "{updated}" "manifest" "{updated}" }}
            }} }}"#
        );
        let file = "steamapps/workshop/appworkshop_294100.acf";
        fs::write(dir.path().join(file), record).unwrap();
    };
    let add_sound = |name: &str, later: u64| {
        for folder in ["100", "own"] {
            let sounds = mods.join(folder).join("Sounds");
            fs::create_dir_all(&sounds).unwrap();
            fs::write(sounds.join(name), "").unwrap();
            crate::base::stamp::touch_dir(&sounds, later);
        }
    };
    let file = dir.path().join("mod-code.json");
    let sounds = || {
        let (found, read) = read_or_kept(&paths, &file);
        let of = |folder: &str| found.iter().find(|m| m.folder == folder).unwrap();
        (of("100").kinds.sounds, of("own").kinds.sounds, read)
    };
    installed(1);
    add_sound("a.ogg", 100);
    assert_eq!(sounds(), (1, 1, true));
    assert_eq!(sounds(), (1, 1, false));
    add_sound("b.ogg", 200);
    assert_eq!(sounds(), (1, 2, true));
    installed(2);
    assert_eq!(sounds(), (2, 2, true));
    add_dll(&mods, "100/Assemblies/New.dll");
    add_sound("c.ogg", 300);
    assert_eq!(sounds(), (3, 3, true));
    assert_eq!(sounds(), (3, 3, false));
}

#[test]
fn what_is_kept_of_a_mod_is_all_that_was_read_until_the_game_s_textures_change() {
    let dir = tempfile::tempdir().unwrap();
    let paths = linked_to_steam(dir.path());
    let mods = paths.local_mods().unwrap();
    let pack = |names: &[&str]| {
        let held: Vec<(&str, &[u8])> = names.iter().map(|name| (*name, &b""[..])).collect();
        let pack = paths.game.as_ref().unwrap().join("Assets.zip");
        fs::write(pack, crate::base::zips::zip_holding(&held)).unwrap();
    };
    pack(&["Resources/Textures/A.png.dds"]);
    for (folder, file) in [
        ("defs", "Defs/a.xml"),
        ("pictures", "Textures/A.png"),
        ("songs", "Sounds/a.ogg"),
    ] {
        add_mod(&mods, folder, &about(folder, folder, &[]), &[]);
        let file = mods.join(folder).join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "<Defs/>").unwrap();
    }
    let file = dir.path().join("mod-code.json");
    let (first, read) = read_or_kept(&paths, &file);
    assert!(read);
    let told: Vec<_> = first
        .iter()
        .map(|m| {
            let kinds = m.kinds;
            let made = kinds.made.is_some();
            (m.folder.as_str(), made, kinds.retextured, kinds.sounds)
        })
        .collect();
    assert_eq!(
        told,
        [
            ("100", false, 0, 0),
            ("defs", true, 0, 0),
            ("pictures", false, 1, 0),
            ("songs", false, 0, 1),
        ]
    );
    assert_eq!(read_or_kept(&paths, &file), (first, false));
    pack(&["Resources/Textures/Another.png.dds"]);
    let (now, read) = read_or_kept(&paths, &file);
    assert!(read);
    let pictures = now.iter().find(|m| m.folder == "pictures").unwrap();
    assert_eq!(pictures.kinds.retextured, 0);
}

#[test]
fn a_mod_whose_textures_are_mostly_the_game_s_counts_them() {
    let dir = tempfile::tempdir().unwrap();
    let (game, mods) = (dir.path().join("game"), dir.path().join("mods"));
    fs::create_dir_all(&game).unwrap();
    let packed = ["A", "B", "C"].map(|name| format!("Resources/Textures/Things/{name}.png.dds"));
    let held: Vec<(&str, &[u8])> = packed.iter().map(|p| (p.as_str(), &b""[..])).collect();
    let pack = crate::base::zips::zip_holding(&held);
    fs::write(game.join("Assets.zip"), pack).unwrap();
    for (folder, textures) in [
        ("most", &["A.png", "B.png", "New.png"][..]),
        ("few", &["A.png", "New.png", "Newer.png"]),
    ] {
        add_mod(&mods, folder, &about(folder, folder, &[]), &[]);
        let things = mods.join(folder).join("Textures/Things");
        fs::create_dir_all(&things).unwrap();
        for texture in textures {
            fs::write(things.join(texture), "").unwrap();
        }
    }
    let mut found = scan(&[ModRoot {
        path: mods,
        source: Source::Local,
    }]);
    read_textures(&mut found, &game, "1.7");
    let counted: Vec<_> = found
        .iter()
        .map(|m| (m.folder.as_str(), m.kinds.retextured))
        .collect();
    assert_eq!(counted, [("few", 0), ("most", 2)]);
}

#[test]
fn active_ids_resolve_in_order_whatever_their_case() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let active = ids(&[
        "test.lib".into(),
        "LUDEON.RIMWORLD".into(),
        "gone.mod".into(),
    ]);
    let names: Vec<String> = resolve_active(&active, &mods)
        .iter()
        .map(|r| match r {
            Resolved::Found(m) => m.display_name().to_string(),
            Resolved::Missing(id) => format!("missing {id}"),
        })
        .collect();
    assert_eq!(names, ["Lib", "Core", "missing gone.mod"]);

    let unnamed = |source| Installed {
        path: "/x/Royalty".into(),
        source,
        folder: "Royalty".into(),
        about: about::parse(b"<a><packageId>Ludeon.RimWorld.Royalty</packageId></a>"),
        kinds: Kinds::default(),
        assemblies: Vec::new(),
        code: Code::default(),
        preview: None,
        git: false,
        leftover: false,
        created: None,
    };
    assert_eq!(unnamed(Source::Official).display_name(), "Royalty");
    assert_eq!(
        unnamed(Source::Local).display_name(),
        "Ludeon.RimWorld.Royalty"
    );
}

#[test]
fn duplicate_id_prefers_local_and_steam_suffix_picks_workshop() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let active = ids(&["test.dup".into(), "test.dup_steam".into()]);
    let sources: Vec<Source> = resolve_active(&active, &mods)
        .iter()
        .map(|r| match r {
            Resolved::Found(m) => m.source,
            Resolved::Missing(_) => panic!("missing"),
        })
        .collect();
    assert_eq!(sources, [Source::Local, Source::Workshop]);
}

#[test]
fn a_folder_not_named_by_an_id_among_workshop_mods_is_local() {
    let tmp = tempfile::tempdir().unwrap();
    for folder in ["100", "my-mod"] {
        add_mod(tmp.path(), folder, &about(folder, folder, &[]), &[]);
    }
    let mods = scan(&[ModRoot {
        path: tmp.path().to_path_buf(),
        source: Source::Workshop,
    }]);
    let found: Vec<_> = mods.iter().map(|m| (m.folder.as_str(), m.source)).collect();
    assert_eq!(
        found,
        [("my-mod", Source::Local), ("100", Source::Workshop)]
    );
}

#[test]
fn library_splits_active_and_inactive() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let active = ids(&[
        "ludeon.rimworld".into(),
        "test.dup".into(),
        "gone.mod".into(),
    ]);
    let library = build(mods, &active, "1.6");

    let names = |list: &[Mod]| list.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&library.active), ["Core", "Dup (local)", "gone.mod"]);
    assert_eq!(library.missing, 1);
    assert_eq!(library.unreadable, 2);
    assert_eq!(
        names(&library.inactive),
        ["Lib", "broken", "Dup (workshop)", "empty", "Tool", "Art"]
    );
}

#[test]
fn categories_come_from_source_contents_and_dependents() {
    let (_tmp, roots) = sample();
    let mods = scan(&roots);
    let library = build(mods, &[], "1.6");
    let category = |name: &str| {
        library
            .inactive
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .category
    };
    assert_eq!(category("Core"), Category::Game);
    assert_eq!(category("Lib"), Category::Libraries);
    assert_eq!(category("Art"), Category::Textures);
    assert_eq!(category("Tool"), Category::Content);
    assert_eq!(category("Dup (local)"), Category::Content);
}

#[test]
fn a_mod_of_only_language_files_is_a_translation_but_a_font_mod_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("Mods");
    add_mod(&local, "base", &about("Test.Base", "Base", &[]), &["Defs"]);
    add_mod(
        &local,
        "translated",
        &about("Test.Base.ru", "Base Rus", &["Test.Base"]),
        &[
            "1.6/Languages/Russian/Keyed",
            "1.6/Languages/Russian/DefInjected",
        ],
    );
    add_mod(
        &local,
        "colours",
        &about("Test.Colours", "Colours", &["Ludeon.RimWorld"]),
        &["Languages/Russian/Keyed"],
    );
    add_mod(
        &local,
        "font",
        &about("Test.Font", "Font", &[]),
        &["1.6/Assemblies", "Common/Languages/Russian/Keyed", "Source"],
    );
    add_dll(&local, "font/1.6/Assemblies/Font.dll");
    let data = tmp.path().join("Data");
    add_mod(
        &data,
        "Core",
        &about("Ludeon.RimWorld", "Core", &[]),
        &["Defs"],
    );
    let roots = [
        ModRoot {
            path: data,
            source: Source::Official,
        },
        ModRoot {
            path: local,
            source: Source::Local,
        },
    ];
    let library = build(scan(&roots), &[], "1.6");
    let category = |name: &str| {
        library
            .inactive
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .category
    };
    assert_eq!(category("Base Rus"), Category::Translations);
    assert_eq!(category("Colours"), Category::Content);
    assert_eq!(category("Font"), Category::Content);
}

#[test]
fn a_mod_that_asks_to_load_before_the_game_is_a_loader_and_so_is_one_ahead_of_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, local) = (tmp.path().join("Data"), tmp.path().join("Mods"));
    let with = |id: &str, name: &str, before: &str| {
        format!(
            "<ModMetaData><packageId>{id}</packageId><name>{name}</name>\
             <loadBefore><li>{before}</li></loadBefore></ModMetaData>"
        )
    };
    add_mod(
        &data,
        "Core",
        &about("Ludeon.RimWorld", "Core", &[]),
        &["Defs"],
    );
    add_mod(
        &local,
        "h",
        &with("brrainz.harmony", "Harmony", "ludeon.rimworld"),
        &["Assemblies"],
    );
    add_mod(
        &local,
        "p",
        &with("zetrith.prepatcher", "Prepatcher", "Brrainz.Harmony"),
        &["Assemblies"],
    );
    add_mod(
        &local,
        "o",
        &with("some.other", "Other", "some.mod"),
        &["Assemblies"],
    );
    let roots = [
        ModRoot {
            path: data,
            source: Source::Official,
        },
        ModRoot {
            path: local,
            source: Source::Local,
        },
    ];
    let library = build(scan(&roots), &[], "1.6");
    let category = |name: &str| {
        let found = library.inactive.iter().find(|m| m.name == name);
        found.unwrap().category
    };
    assert_eq!(category("Core"), Category::Game);
    assert_eq!(category("Harmony"), Category::Loaders);
    assert_eq!(category("Prepatcher"), Category::Loaders);
    assert_eq!(category("Other"), Category::Content);
}

#[test]
fn arranging_by_the_ids_of_any_split_gives_the_same_split_back() {
    let (_tmp, roots) = sample();
    let library = build(scan(&roots), &["test.art".to_string()], "1.6");
    let mut ids: Vec<String> = library.active.iter().map(|m| m.id.clone()).collect();
    ids.extend(
        library
            .inactive
            .iter()
            .map(|m| m.id.clone())
            .filter(|id| !id.is_empty()),
    );
    ids.push("not.installed".to_string());
    let all = library.arrange(&ids);
    let back: Vec<&str> = all.active.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(back, ids);
    assert_eq!(all.missing, 1);
    for (m, id) in all.active.iter().zip(&ids) {
        if let Some(i) = m.installed {
            assert_eq!(
                library.written_id(i.index(), &library.keys_outside_workshop()),
                *id
            );
        }
    }
    let folders: HashSet<ModId> = all.active.iter().filter_map(|m| m.installed).collect();
    assert_eq!(folders.len(), ids.len() - 1);
    assert_eq!(library.active_ids(&ids), folders);
}

#[test]
fn assemblies_are_found_at_the_root_and_one_folder_down() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "Assemblies/Main.dll",
        "1.6/Assemblies/Main.dll",
        "1.6/Assemblies/Other.DLL",
        "1.6/Assemblies/net10.0/Deep.dll",
        "Assemblies/notes.txt",
    ] {
        let path = dir.path().join("mod").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    fs::create_dir_all(dir.path().join("mod/About")).unwrap();
    fs::write(
        dir.path().join("mod/About/About.xml"),
        about("t.t", "T", &[]),
    )
    .unwrap();
    let roots = [ModRoot {
        path: dir.path().to_path_buf(),
        source: Source::Local,
    }];
    assert_eq!(scan(&roots)[0].assemblies, ["deep", "main", "other"]);
}

#[test]
fn mods_are_found_by_words_of_their_name_the_closest_first() {
    let (_tmp, roots) = sample();
    let library = build(scan(&roots), &[], "1.6");
    let names = |text: &str, most: usize| -> Vec<&str> {
        let found = library.find(text, most);
        found
            .into_iter()
            .map(|i| library.get(i).unwrap().display_name())
            .collect()
    };
    assert_eq!(names("du", 9), ["Dup (local)", "Dup (workshop)"]);
    assert_eq!(names("DUP work", 9), ["Dup (workshop)"]);
    assert_eq!(
        names("o", 9),
        ["Core", "Tool", "broken", "Dup (local)", "Dup (workshop)"]
    );
    assert_eq!(names("o", 2), ["Core", "Tool"]);
    assert_eq!(names("test.art", 9), ["Art"]);
    assert!(names("", 9).is_empty());
    assert!(names("zzz", 9).is_empty());
}

#[test]
fn rows_point_back_at_their_mod_and_requirements_are_named() {
    let (_tmp, roots) = sample();
    let library = build(scan(&roots), &["test.art".to_string()], "1.6");
    let art = library.get(library.active[0].installed.unwrap()).unwrap();
    assert_eq!(art.display_name(), "Art");
    assert_eq!(art.contains().to_string(), "textures");
    assert_eq!(art.source_label(), "Workshop");
    assert_eq!(library.requirements(art), [("Lib".to_string(), true)]);
    for m in &library.inactive {
        assert_eq!(
            library.get(m.installed.unwrap()).unwrap().display_name(),
            m.name
        );
    }
}

#[test]
fn loading_without_a_game_says_what_to_set() {
    let nothing_found = load(&Paths::default(), &CodeKept::default()).unwrap_err();
    assert_eq!(nothing_found.kind(), crate::base::error::Kind::Refused);
    assert!(nothing_found.to_string().contains("RIMSTACK_GAME"));
}

#[test]
fn an_id_from_an_earlier_reading_finds_nothing_in_the_next() {
    let (_tmp, roots) = sample();
    let before = build(scan(&roots), &["test.art".to_string()], "1.6");
    let art = before.active[0].installed.unwrap();
    assert_eq!(before.get(art).unwrap().display_name(), "Art");
    assert!(before.category_of(art).is_some());

    let after = build(scan(&roots), &["test.art".to_string()], "1.6");
    assert_eq!((after.get(art), after.category_of(art)), (None, None));
    let again = after.active[0].installed.unwrap();
    assert_ne!(art, again);
    assert_eq!(after.get(again).unwrap().display_name(), "Art");
}

#[test]
fn only_a_git_folder_with_a_head_or_a_pointer_to_one_is_a_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let made = |name: &str| {
        let root = tmp.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        root
    };
    let objects_only = made("objects-only");
    std::fs::create_dir_all(objects_only.join(".git/objects")).unwrap();
    let clone = made("clone");
    std::fs::create_dir_all(clone.join(".git")).unwrap();
    std::fs::write(clone.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let pointed = made("pointed");
    std::fs::create_dir_all(pointed.join("repository")).unwrap();
    std::fs::write(pointed.join("repository/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(pointed.join(".git"), "gitdir: repository\n").unwrap();
    let elsewhere = made("elsewhere");
    std::fs::write(elsewhere.join(".git"), "gitdir: ../../.git/modules/Mod\n").unwrap();
    let none = made("none");
    for (root, checkout) in [
        (&objects_only, false),
        (&clone, true),
        (&pointed, true),
        (&elsewhere, false),
        (&none, false),
    ] {
        assert_eq!(super::is_checkout(root), checkout, "{}", root.display());
    }
}
