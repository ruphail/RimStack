use super::*;
use crate::workspace::tests::installed;

fn mod_at(root: &std::path::Path, folder: &str, id: &str) {
    let about = root.join(folder).join("About");
    std::fs::create_dir_all(&about).unwrap();
    let xml = format!("<ModMetaData><packageId>{id}</packageId><name>{id}</name></ModMetaData>");
    std::fs::write(about.join("About.xml"), xml).unwrap();
}

fn id_of(order: &LoadOrder, key: &str) -> (Side, usize, ModId) {
    [Side::Active, Side::Inactive]
        .into_iter()
        .find_map(|side| {
            let at = order.list(side).mods().iter().position(|m| m.id == key)?;
            Some((side, at, order.list(side).mods()[at].installed?))
        })
        .unwrap()
}

fn shown(entries: &[Entry]) -> Vec<String> {
    let each = |e: &Entry| match (&e.title, &e.text, e.line) {
        (Some(title), _, _) => format!("# {title}"),
        (_, Some(text), _) => text.to_string(),
        _ => "-".to_string(),
    };
    entries.iter().map(each).collect()
}

fn menu(order: &mut LoadOrder, app: &App, key: &str, selected: &[&str]) -> Vec<Entry> {
    let (side, index, id) = id_of(order, key);
    let chosen: Vec<ModId> = selected.iter().map(|k| id_of(order, k).2).collect();
    let at = Clicked {
        active: side == Side::Active,
        index,
        id: Some(id),
        selected: &chosen,
        searches: true,
    };
    order.row_menu(app, &at)
}

#[test]
fn a_local_mod_offers_its_folder_a_tag_and_the_bin() {
    let (_tmp, app) = installed();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(&mut order, &app, "ann.roads", &["ann.roads"]);
    assert_eq!(
        shown(&entries),
        [
            "Activate",
            "-",
            "Open folder",
            "Copy name",
            "Copy package ID",
            "-",
            "Category…",
            "# Group by tag",
            "New tag…",
            "-",
            "Move to the bin…",
        ]
    );
    assert!(entries.last().unwrap().danger);
    assert!(matches!(
        entries[0].action,
        Some(Action::MoveAcross {
            active: false,
            index: 0
        })
    ));
}

#[test]
fn a_workshop_mod_offers_steam_and_can_be_unsubscribed_only_while_inactive() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "workshop/900002", "Ann.Shop");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(&mut order, &app, "ann.shop", &["ann.shop"]);
    let texts = shown(&entries);
    assert!(texts.contains(&"# Steam Workshop".to_string()));
    assert!(texts.contains(&"Open in Steam".to_string()));
    assert!(texts.contains(&"Unsubscribe…".to_string()));
    assert!(!texts.contains(&"Download again with SteamCMD…".to_string()));
    let copy = entries
        .iter()
        .find(|e| matches!(e.action, Some(Action::CopyToLocal { .. })))
        .unwrap();
    assert!(!copy.off);
    let unsubscribe = entries
        .iter()
        .find(|e| matches!(e.action, Some(Action::Unsubscribe { .. })))
        .unwrap();
    assert!(unsubscribe.danger);
}

#[test]
fn unsubscribing_a_mixed_selection_queues_every_workshop_mod_and_hides_it_across_reads() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "workshop/900002", "Ann.Shop");
    mod_at(tmp.path(), "workshop/900003", "Ann.More");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let first = id_of(&order, "ann.shop").2;
    let second = id_of(&order, "ann.more").2;
    let local = id_of(&order, "ann.roads").2;
    let entries = menu(
        &mut order,
        &app,
        "ann.roads",
        &["ann.roads", "ann.shop", "ann.more"],
    );
    let ids = entries
        .iter()
        .find_map(|entry| match &entry.action {
            Some(Action::Unsubscribe { ids }) => Some(ids),
            _ => None,
        })
        .unwrap();
    assert_eq!(ids, &[first, second]);

    assert_eq!(
        app.queue_unsubscribe(app.unsubscribe_targets(&[first, second, first, local]))
            .len(),
        2
    );
    assert!(
        app.queue_unsubscribe(app.unsubscribe_targets(ids))
            .is_empty()
    );
    assert!(tmp.path().join("workshop/900002").is_dir());
    app.rescan();
    let reread = LoadOrder::read(&app, true, None);
    let shown: Vec<_> = reread
        .rows(&app, Side::Inactive)
        .into_iter()
        .filter_map(|row| row.mod_id)
        .collect();
    assert!(!shown.contains(&id_of(&reread, "ann.shop").2));
    assert!(!shown.contains(&id_of(&reread, "ann.more").2));
    assert!(shown.contains(&id_of(&reread, "ann.roads").2));
}

#[test]
fn a_git_mod_offers_its_repository_and_an_update() {
    let (tmp, app) = installed();
    let root = tmp.path().join("game/Mods/roads");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        root.join(".git/config"),
        "[remote \"origin\"]\n\turl = https://github.com/ann/roads.git\n",
    )
    .unwrap();
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(&mut order, &app, "ann.roads", &["ann.roads"]);
    let texts = shown(&entries);
    let at = texts.iter().position(|t| t == "# Git").unwrap();
    assert_eq!(
        texts[at + 1..at + 4],
        ["Repository", "Update", "Freeze at this commit"]
    );
    let id = order
        .list(Side::Active)
        .mods()
        .iter()
        .chain(order.list(Side::Inactive).mods());
    let id = id
        .filter_map(|m| m.installed)
        .find(|&id| app.mod_path(id).is_some_and(|p| p.ends_with("roads")));
    app.change_notes(&[id.unwrap()], crate::changes::Changes::NOTES, |note| {
        note.frozen = "0123456789".into()
    });
    let frozen = shown(&menu(&mut order, &app, "ann.roads", &["ann.roads"]));
    assert_eq!(frozen[at + 1..at + 3], ["Repository", "Unfreeze"]);
    assert!(matches!(
        &entries[at + 1].action,
        Some(Action::OpenUrl { url }) if url == "https://github.com/ann/roads"
    ));
}

#[test]
fn an_active_mod_offers_the_search_for_what_conflicts_with_it() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "game/Mods/hats", "Ann.Hats");
    app.rescan();
    let list = ["ludeon.rimworld", "ann.roads", "ann.hats"].map(String::from);
    app.session().record(list.to_vec());
    let mut order = LoadOrder::read(&app, true, None);
    let kept = |entries: &[Entry]| {
        entries.iter().find_map(|e| match &e.action {
            Some(Action::FindConflicting { kept }) => {
                Some((e.text.as_ref().unwrap().to_string(), kept.clone()))
            }
            _ => None,
        })
    };
    let one = menu(&mut order, &app, "ann.roads", &["ann.roads"]);
    assert_eq!(
        kept(&one),
        Some((
            "Find what conflicts with this mod".to_string(),
            vec!["ann.roads".to_string()]
        ))
    );
    let every = ["ludeon.rimworld", "ann.roads", "ann.hats"];
    let several = menu(&mut order, &app, "ann.roads", &every);
    assert_eq!(
        kept(&several),
        Some((
            "Find what conflicts with 2 mods".to_string(),
            vec!["ann.roads".to_string(), "ann.hats".to_string()]
        ))
    );
    let game = menu(&mut order, &app, "ludeon.rimworld", &["ludeon.rimworld"]);
    assert_eq!(kept(&game), None);
}

#[test]
fn a_mod_among_several_chosen_moves_them_all() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "game/Mods/hats", "Ann.Hats");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(&mut order, &app, "ann.roads", &["ann.roads", "ann.hats"]);
    assert_eq!(
        entries[0].text.as_ref().unwrap().to_string(),
        "Activate 2 mods"
    );
    assert!(matches!(entries[0].action, Some(Action::MoveSelected)));
}

fn find<'a>(entries: &'a [Entry], text: &str) -> &'a Entry {
    let named = |e: &&Entry| e.text.as_ref().is_some_and(|t| t.to_string() == text);
    entries.iter().find(named).unwrap()
}

#[test]
fn several_chosen_mods_are_moved_to_the_bin_together() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "game/Mods/hats", "Ann.Hats");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(&mut order, &app, "ann.roads", &["ann.roads", "ann.hats"]);
    let bin = find(&entries, "Move 2 mods to the bin…");
    assert!(bin.danger);
    let Some(Action::Bin { mods }) = &bin.action else {
        panic!("not a bin action");
    };
    let (_, _, roads) = id_of(&order, "ann.roads");
    let (_, _, hats) = id_of(&order, "ann.hats");
    let ids: Vec<ModId> = mods.iter().map(|m| m.mod_id).collect();
    assert_eq!(ids, [roads, hats]);
    assert_eq!(mods[1].name, "Ann.Hats");
}

#[test]
fn the_game_s_own_mods_are_left_out_of_the_bin_action() {
    let (_tmp, app) = installed();
    let mut order = LoadOrder::read(&app, true, None);
    let entries = menu(
        &mut order,
        &app,
        "ludeon.rimworld",
        &["ludeon.rimworld", "ann.roads"],
    );
    let Some(Action::Bin { mods }) = &find(&entries, "Move 1 mod to the bin…").action else {
        panic!("not a bin action");
    };
    let (_, _, roads) = id_of(&order, "ann.roads");
    assert_eq!(mods.iter().map(|m| m.mod_id).collect::<Vec<_>>(), [roads]);
}

#[test]
fn several_chosen_mods_are_grouped_under_a_tag_together() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "game/Mods/hats", "Ann.Hats");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let (_, _, roads) = id_of(&order, "ann.roads");
    let (_, _, hats) = id_of(&order, "ann.hats");
    app.set_group(&[roads], "Stone");
    order.sync(&app);
    let entries = menu(&mut order, &app, "ann.roads", &["ann.roads", "ann.hats"]);
    let texts = shown(&entries);
    let at = texts.iter().position(|t| t == "# Group by tag").unwrap();
    assert_eq!(texts[at + 1], "Group under Stone");
    let Some(Action::PutInSub { ids, tag }) = &entries[at + 1].action else {
        panic!("not a group action");
    };
    assert_eq!(
        (ids.as_slice(), tag.as_str()),
        (&[roads, hats][..], "Stone")
    );
    let Some(Action::NewSub { ids }) = &find(&entries, "New tag…").action else {
        panic!("not a new tag action");
    };
    assert_eq!(ids, &[roads, hats]);
}

#[test]
fn the_tag_is_removed_only_from_the_chosen_mods_in_that_group() {
    let (tmp, app) = installed();
    mod_at(tmp.path(), "game/Mods/hats", "Ann.Hats");
    mod_at(tmp.path(), "game/Mods/boots", "Ann.Boots");
    app.rescan();
    let mut order = LoadOrder::read(&app, true, None);
    let (_, _, roads) = id_of(&order, "ann.roads");
    let (_, _, hats) = id_of(&order, "ann.hats");
    app.set_group(&[roads], "Stone");
    app.set_group(&[hats], "Felt");
    order.sync(&app);
    let chosen = ["ann.roads", "ann.hats", "ann.boots"];
    let entries = menu(&mut order, &app, "ann.roads", &chosen);
    let Some(Action::PutInSub { ids, tag }) = &find(&entries, "Remove the tag Stone").action else {
        panic!("not a group action");
    };
    assert_eq!((ids.as_slice(), tag.as_str()), (&[roads][..], ""));
}

#[test]
fn a_tag_heading_offers_to_fold_and_to_untag() {
    let (_tmp, app) = installed();
    let mut order = LoadOrder::read(&app, true, None);
    let (_, _, roads) = id_of(&order, "ann.roads");
    app.set_group(&[roads], "Stone");
    order.sync(&app);
    let row = order
        .list(Side::Inactive)
        .rows()
        .iter()
        .position(|row| matches!(row, Row::Sub { .. }))
        .unwrap();
    assert_eq!(
        shown(&order.sub_menu(false, row)),
        ["Collapse group", "Remove tag from selected mods"]
    );
    order.toggle_sub(&app, Side::Inactive, row);
    assert_eq!(shown(&order.sub_menu(false, row))[0], "Expand group");
    assert!(order.sub_menu(false, 99).is_empty());
}
