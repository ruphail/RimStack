use super::Mods;
use super::edit_tests::opened_with;
use super::notes::Picking;
use crate::ui::text_field::TextField;
use crate::workspace::load_order::Side;
use gpui::{Entity, Focusable, HeadlessAppContext};
use rimstack_core::mods::library::ModId;

fn active_id(mods: &Mods, nth: usize) -> ModId {
    mods.active
        .rows
        .iter()
        .filter(|r| !r.is_header)
        .nth(nth)
        .unwrap()
        .mod_id
        .unwrap()
}

fn chosen(cx: &mut HeadlessAppContext, mods: &Entity<Mods>, nth: usize) -> ModId {
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            let id = active_id(mods, nth);
            mods.choose(Side::Active, id, cx);
            id
        })
    })
}

pub(super) fn shared_textures(root: &std::path::Path) {
    for (n, shade) in [("035", 60u8), ("038", 200u8)] {
        let folder = root.join(format!("fx/game/Mods/fixture-{n}/Textures/Things"));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["Shared", "Wall"] {
            image::RgbaImage::from_pixel(4, 4, image::Rgba([shade, 90, 40, 255]))
                .save(folder.join(format!("{name}.png")))
                .unwrap();
        }
    }
}

#[test]
fn picking_a_mod_while_asked_adds_a_rule_of_your_own() {
    let (_tmp, mut cx, mods) = opened_with(|_| {});
    let id = chosen(&mut cx, &mods, 5);
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            mods.start_picking(Some(Picking::After), cx);
            let other = active_id(mods, 9);
            mods.choose(Side::Active, other, cx);
            assert!(
                mods.chosen_reads.picking.is_none(),
                "a pick ends the picking"
            );
            assert_eq!(
                mods.selected_id(cx),
                Some(id),
                "the mod chosen stays chosen"
            );
            let rules = &mods.details.as_ref().unwrap().your_rules;
            assert_eq!(rules.len(), 1);
            assert_eq!((rules[0].first, rules[0].then), (other, id));
        })
    });
}

#[test]
fn tags_and_a_note_typed_are_kept_for_the_mod_they_were_typed_for() {
    let (_tmp, mut cx, mods) = opened_with(|_| {});
    chosen(&mut cx, &mods, 4);
    cx.update(|cx| {
        mods.update(cx, |mods, cx| {
            mods.draft_note("worn, kept".into(), "First line\nsecond".into(), cx);
            mods.keep_drafts(cx);
            let details = mods.details.as_ref().unwrap();
            assert_eq!(details.tags, "worn, kept");
            assert_eq!(details.note, "First line\nsecond");
            assert!(mods.chosen_reads.notes_saved);
            mods.chosen_reads.notes_saved = false;
            mods.keep_drafts(cx);
            assert!(
                !mods.chosen_reads.notes_saved,
                "nothing waiting is not said saved"
            );
        })
    });
}

fn typed_then_entered(field: fn(&super::chosen::DetailsView) -> &Entity<TextField>) {
    let (_tmp, mut cx, mods) = opened_with(|_| {});
    chosen(&mut cx, &mods, 4);
    let window = cx.update(|cx| cx.windows()[0]);
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        let details = mods.read(cx).details_view.clone();
        details.update(cx, |details, cx| details.edit_notes(true, window, cx));
        window.draw(cx).clear(cx);
        let focus = field(details.read(cx)).read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    })
    .unwrap();
    for key in ["w", "o", "r", "n", "enter"] {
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
        assert_eq!(mods.details.as_ref().unwrap().tags, "worn");
        assert!(mods.chosen_reads.notes_saved);
    });
}

#[test]
fn enter_keeps_the_tags_just_typed() {
    typed_then_entered(|details| &details.tags);
}

#[test]
fn enter_keeps_the_group_just_typed() {
    typed_then_entered(|details| &details.group);
}

pub(super) fn textures_of_the_game(root: &std::path::Path) {
    use crate::workspace::textures::game::{pack, packed_square};
    shared_textures(root);
    let (wall, other) = (packed_square(4, [9, 9, 9, 255]), packed_square(8, [1; 4]));
    pack(
        &root.join("fx/game/Assets.zip"),
        &[
            ("Resources/Textures/Things/Wall.psd.dds", &wall),
            ("Resources/Textures/Things/Shared.png.dds", &other),
            ("Resources/Textures/Things/Only.png.dds", &other),
        ],
    );
}

pub(super) fn choose_first_replacing(mods: &mut Mods, cx: &mut gpui::Context<Mods>) -> bool {
    let app = crate::ui::app(cx);
    let ids: Vec<_> = mods.active.rows.iter().filter_map(|r| r.mod_id).collect();
    let replaces = |id: &ModId| app.game_textures_replaced(*id) > 0;
    let found = crate::jobs::waiting_here(|| ids.into_iter().find(replaces));
    if let Some(id) = found {
        mods.choose(Side::Active, id, cx);
    }
    found.is_some()
}
