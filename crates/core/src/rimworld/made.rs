//! What a mod without code is made of.

use crate::base::path_text::has_extension;
use crate::base::walk;
use crate::rimworld::defs::{Asked, is_abstract};
use crate::rimworld::game::Game;
use roxmltree::{Document, Node};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Made {
    pub pictures: usize,
    pub defs: usize,
    /// Those of `defs` that only the game's interface reads.
    pub on_interface: usize,
    /// Not counting those that only put the mod's own defs in place.
    pub patches: usize,
}

/// `None` for a mod that adds something to the game.
pub fn read(folders: &[PathBuf], game: &Game) -> Option<Made> {
    if Asked::default().content(folders, 1, game).0 > 0 {
        return None;
    }
    let mut made = Made {
        pictures: files(folders, "Textures").count(),
        ..Made::default()
    };
    let mut own = HashSet::new();
    each_file(folders, "Defs", |root| {
        for def in root.children().filter(Node::is_element) {
            own.extend(text_of(&def, "defName").map(str::to_string));
            if !is_abstract(&def) {
                made.defs += 1;
                let known = game.def(def.tag_name().name());
                made.on_interface += usize::from(known.is_some_and(|def| def.on_interface));
            }
        }
    });
    each_file(folders, "Patches", |root| {
        let patches = root.descendants().filter(|n| changes_others(n, &own));
        made.patches += patches.count();
    });
    Some(made)
}

fn files<'a>(folders: &'a [PathBuf], name: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    let dirs = folders.iter().filter_map(|f| walk::subfolder(f, name));
    dirs.flat_map(|dir| walk::files(&dir))
}

fn each_file(folders: &[PathBuf], name: &str, mut on: impl FnMut(Node)) {
    for file in files(folders, name).filter(|file| has_extension(file, "xml")) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if let Ok(read) = Document::parse(text.trim_start_matches('\u{feff}')) {
            on(read.root_element());
        }
    }
}

fn text_of<'a>(of: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    let child = of.children().find(|c| c.has_tag_name(name))?;
    child.text().map(str::trim)
}

fn changes_others(patch: &Node, own: &HashSet<String>) -> bool {
    let Some(xpath) = text_of(patch, "xpath") else {
        return false;
    };
    let mut given = patch
        .children()
        .filter(|c| !["match", "nomatch", "operations"].contains(&c.tag_name().name()))
        .flat_map(|c| c.descendants())
        .filter_map(|n| n.text());
    !xpath.split(['"', '\'']).any(|name| own.contains(name))
        && !given.any(|text| own.contains(text.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::dotnet::build::{Builder, op};

    fn game() -> Game {
        let mut b = Builder::new();
        let unity = b.type_ref("UnityEngine", "MonoBehaviour");
        let def = b.type_def("Verse", "Def", 0);
        b.type_def_under("Verse", "ThingDef", def);
        b.method_with("SpecialDisplayStats", 0, &[0x2a]);
        b.type_def_under("Verse", "GroupDef", def);
        let shown = b.field("useGridMenu");
        b.type_def("Verse", "Root", unity);
        b.method_with("OnGUI", 0, &op(0x7b, 0x04, shown));
        Game::read(&b.finish()).unwrap()
    }

    fn made(files: &[(&str, &str)]) -> Option<Made> {
        let tmp = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let file = tmp.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        read(&[tmp.path().to_path_buf()], &game())
    }

    #[test]
    fn its_pictures_its_defs_and_its_patches_are_counted() {
        let defs = "<Defs><GroupDef><defName>Walls</defName></GroupDef><Other.SkinDef/><GroupDef Abstract=\"True\"/></Defs>";
        let patches = "<Patch><Operation><success>Always</success><operations>\
            <li><xpath>Defs/ThingDef[defName=\"Steel\"]/mass</xpath><value><mass>2</mass></value></li>\
            <li><xpath>Defs/ThingDef[defName=\"Wood\"]/mass</xpath></li>\
            </operations></Operation></Patch>";
        let found = made(&[
            ("Defs/a.xml", defs),
            ("Patches/p.xml", patches),
            ("Textures/A/a.png", ""),
            ("Textures/b.png", ""),
            ("Textures/c.png", ""),
        ]);
        let counted = Made {
            pictures: 3,
            defs: 2,
            on_interface: 1,
            patches: 2,
        };
        assert_eq!(found, Some(counted));
        assert_eq!(made(&[]), Some(Made::default()));
        assert_eq!(made(&[("Defs/a.xml", "<Defs>")]), Some(Made::default()));
    }

    #[test]
    fn a_mod_that_adds_something_to_the_game_is_not_judged_by_it() {
        assert_eq!(made(&[("Defs/a.xml", "<Defs><ThingDef/></Defs>")]), None);
    }

    #[test]
    fn a_patch_that_puts_a_def_of_the_mod_in_place_is_part_of_the_def() {
        let defs = "<Defs><GroupDef><defName> Walls </defName></GroupDef></Defs>";
        let patches = |patch: &str| {
            let patch = format!("<Patch><Operation>{patch}</Operation></Patch>");
            made(&[("Defs/a.xml", defs), ("Patches/p.xml", &patch)]).map(|m| m.patches)
        };
        let wall = "<xpath>Defs/ThingDef[defName=\"Wall\"]</xpath>";
        assert_eq!(
            patches(&format!("{wall}<value><group>Walls</group></value>")),
            Some(0)
        );
        assert_eq!(
            patches("<xpath>Defs/GroupDef[defName=\"Walls\"]</xpath>"),
            Some(0)
        );
        assert_eq!(
            patches(&format!("{wall}<value><group>Doors</group></value>")),
            Some(1)
        );
        assert_eq!(
            patches(&format!(
                "{wall}<match>{wall}<value><group>Walls</group></value></match>"
            )),
            Some(1),
            "what is done on a match is a patch of its own"
        );
    }
}
