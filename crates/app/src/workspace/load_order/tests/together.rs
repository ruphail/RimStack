//! Several mods moved, activated or filed at once.

use super::*;

fn with_more_mods(tmp: &tempfile::TempDir) {
    for (folder, id) in [("hats", "Ann.Hats"), ("bridges", "Ann.Bridges")] {
        let about = tmp.path().join("game/Mods").join(folder).join("About");
        std::fs::create_dir_all(&about).unwrap();
        let xml =
            format!("<ModMetaData><packageId>{id}</packageId><name>{id}</name></ModMetaData>");
        std::fs::write(about.join("About.xml"), xml).unwrap();
    }
}

fn ids_of(order: &LoadOrder, side: Side, keys: &[&str]) -> Vec<ModId> {
    let list = order.list(side);
    let id_of = |key: &&str| list.mods().iter().find(|m| m.id == *key)?.installed;
    keys.iter().filter_map(id_of).collect()
}

#[test]
fn mods_dropped_in_together_land_side_by_side_where_dropped_in_one_step() {
    let (tmp, app) = installed();
    with_more_mods(&tmp);
    let mut order = LoadOrder::read(&app, true, None);
    let in_order: Vec<String> = keys(&order, Side::Inactive)
        .into_iter()
        .filter(|key| key != "ann.bridges")
        .collect();
    let held = ids_of(&order, Side::Inactive, &["ann.roads", "ann.hats"]);
    order.take_all(&app, Side::Inactive, &held, Some(0));
    let landed = keys(&order, Side::Active);
    assert_eq!(
        (&landed[..2], &landed[2][..]),
        (&in_order[..], "ludeon.rimworld")
    );
    assert!(order.undo(&app));
    assert_eq!(keys(&order, Side::Active), ["ludeon.rimworld"]);
}

#[test]
fn mods_moved_together_inside_a_list_are_one_step() {
    let (tmp, app) = installed();
    with_more_mods(&tmp);
    let mut order = LoadOrder::read(&app, true, None);
    let all = order
        .list(Side::Inactive)
        .mods()
        .iter()
        .filter_map(|m| m.installed)
        .collect::<Vec<_>>();
    order.take_all(&app, Side::Inactive, &all, Some(1));
    let before = keys(&order, Side::Active);
    let last_two = ids_of(&order, Side::Active, &[&before[2], &before[3]]);
    assert!(order.move_mods(&app, Side::Active, &last_two, 1));
    let after = keys(&order, Side::Active);
    assert_eq!(after, [&*before[0], &before[2], &before[3], &before[1]]);
    assert!(order.undo(&app));
    assert_eq!(keys(&order, Side::Active), before);
}

#[test]
fn several_mods_filed_at_once_go_to_the_category_chosen_unless_a_rule_holds_one() {
    let (tmp, app) = installed();
    with_more_mods(&tmp);
    let mut order = LoadOrder::read(&app, true, None);
    let three = ["ann.roads", "ann.hats", "ann.bridges"];
    let ids = ids_of(&order, Side::Inactive, &three);
    order.take_all(&app, Side::Inactive, &ids, None);
    assert_eq!(order.chosen_category(&ids), Some(""));

    let textures = Category::Textures.label();
    assert_eq!(order.file_under(&app, &ids[..2], textures), None);
    assert_eq!(order.chosen_category(&ids[..2]), Some(textures));
    assert_eq!(order.chosen_category(&ids), None);
    let mut landed = keys(&order, Side::Active);
    assert_eq!(landed[..2], ["ludeon.rimworld", "ann.bridges"]);
    landed[2..].sort();
    assert_eq!(landed[2..], ["ann.hats", "ann.roads"]);
    assert!(rimstack_core::mods::ordering::tidy(
        order.list(Side::Active).mods()
    ));

    app.change_rule(ids[0], ids[2], true);
    order.file_under(&app, &ids[..2], "");
    assert_eq!(
        order.file_under(&app, &ids[..2], textures),
        None,
        "one filed by hand stays, and the other comes to it"
    );
    order.file_under(&app, &ids[..2], "");
    order.file_under(&app, &ids[2..], Category::Content.label());
    let said = order
        .file_under(&app, &ids[..2], textures)
        .unwrap()
        .to_string();
    assert!(said.starts_with("Placed in Content because"), "{said}");
}

#[test]
fn the_inverse_of_a_selection_is_the_rest_of_its_list() {
    let (tmp, app) = installed();
    with_more_mods(&tmp);
    let order = LoadOrder::read(&app, true, None);
    let inactive: Vec<ModId> = order
        .list(Side::Inactive)
        .mods()
        .iter()
        .filter_map(|m| m.installed)
        .collect();
    let roads = roads(&order, Side::Inactive);
    let rest = order.inverted(Side::Inactive, Side::Inactive, &[roads]);
    let mut chosen = rest.ids;
    chosen.sort_unstable();
    let mut others: Vec<ModId> = inactive.iter().copied().filter(|id| *id != roads).collect();
    others.sort_unstable();
    assert_eq!((chosen, rest.active), (others, false));
    let core = ids_of(&order, Side::Active, &["ludeon.rimworld"]);
    let whole = order.inverted(Side::Inactive, Side::Active, &core);
    assert_eq!(whole.ids.len(), inactive.len());
    assert!(
        order
            .inverted(Side::Active, Side::Active, &core)
            .ids
            .is_empty()
    );
}

#[test]
fn a_drag_takes_the_selection_along_only_when_it_starts_on_part_of_it() {
    let (_tmp, app) = installed();
    let order = LoadOrder::read(&app, true, None);
    let roads = roads(&order, Side::Inactive);
    let core = ids_of(&order, Side::Active, &["ludeon.rimworld"])[0];
    let both = Holding::of(Some(roads), "Ann.Roads", &[core, roads]);
    assert_eq!(both.ids, [core, roads]);
    assert_eq!(both.name.to_string(), "2 mods");
    let alone = Holding::of(Some(roads), "Ann.Roads", &[core]);
    assert_eq!(
        (alone.ids, alone.name.to_string()),
        (vec![roads], "Ann.Roads".to_string())
    );
    assert!(Holding::of(None, "Gone", &[core, roads]).ids.is_empty());
}

#[cfg(unix)]
#[test]
fn mods_activated_together_each_load_after_what_they_follow() {
    let (_tmp, app) = crate::ui::made_up::made_up();
    let mut order = LoadOrder::read(&app, true, None);
    let id_of = |order: &LoadOrder, side: Side, package: &str| {
        let mods = order.list(side).mods();
        mods.iter()
            .find(|m| m.id == package)
            .and_then(|m| m.installed)
    };
    let inactive: Vec<ModId> = order
        .list(Side::Inactive)
        .mods()
        .iter()
        .filter_map(|m| m.installed)
        .collect();
    assert!(id_of(&order, Side::Inactive, "fixture.mod042").is_some());
    order.take_all(&app, Side::Inactive, &inactive, None);
    let place = |package: &str| {
        let id = id_of(&order, Side::Active, package).unwrap();
        order.list(Side::Active).position_of(id).unwrap()
    };
    for n in (42..=98).step_by(7) {
        let (then, first) = (
            format!("fixture.mod{n:03}"),
            format!("fixture.mod{:03}", n - 1),
        );
        assert!(place(&then) > place(&first), "{then} loads after {first}");
    }
    assert!(order.list(Side::Inactive).mods().is_empty());
}
