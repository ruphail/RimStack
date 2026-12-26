//! Whether a mod with code adds something to the game, or only what its code works with.

use crate::base::path_text::has_extension;
use crate::base::walk;
use crate::rimworld::dotnet::{Assembly, Layout};
use crate::rimworld::game::Game;
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const DEF: &str = "Verse.Def";
/// What the game calls to fill a def's info card.
const FILLS_A_CARD: &str = "SpecialDisplayStats";
/// The game's types that write a save are all named so.
const SAVES: &str = "Verse.Scribe";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Def {
    /// The player can open a card about one.
    pub has_card: bool,
    /// A saved game says which of them it has.
    pub is_saved: bool,
    /// Nothing but the interface reads what it holds.
    pub on_interface: bool,
}

/// Those of the types given to generic methods that a saved game holds.
pub(crate) fn saved(given: &HashSet<(String, String)>) -> impl Iterator<Item = String> + '_ {
    let to_save = given.iter().filter(|(to, _)| to.starts_with(SAVES));
    to_save.map(|(_, given)| given.clone())
}

/// The game's types of def, by the name a def's element may have: with the namespace or without.
/// `on_interface` are the types only the interface reads.
pub(crate) fn of_game(
    assembly: &Assembly,
    layout: &Layout,
    on_interface: &HashSet<usize>,
) -> HashMap<String, Def> {
    let given = assembly.given_types(layout);
    let saved: HashSet<String> = saved(&given).collect();
    let mut found = HashMap::new();
    for at in 0..layout.types.len() {
        let chain: Vec<usize> = std::iter::once(at)
            .chain(crate::rimworld::call_graph::ancestors(layout, at))
            .collect();
        let Some(end) = chain.iter().position(|t| layout.types[*t].name == DEF) else {
            continue;
        };
        let own = || chain[..end].iter().map(|t| &layout.types[*t]);
        let fills = |m: usize| layout.methods[m].name == FILLS_A_CARD;
        let def = Def {
            has_card: own().any(|t| t.methods.clone().any(fills)),
            is_saved: own().any(|t| saved.contains(&t.name)),
            on_interface: on_interface.contains(&at),
        };
        let name = &layout.types[at].name;
        if let Some((_, short)) = name.rsplit_once('.') {
            found.insert(short.to_string(), def);
        }
        found.insert(name.clone(), def);
    }
    found
}

#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// Each type, and the game's type it comes down to.
    pub types: HashMap<String, Option<String>>,
    /// The names and texts in its code, the names of the defs it asks for among them.
    pub names: HashSet<String>,
    pub saved: HashSet<String>,
}

impl Asked {
    /// Defs and code that point at each other are parts of one thing, such as a key and what it
    /// does. A def is more than that when the player can look it up, or, where saves hold it, when
    /// it is described to the player or, of the game's own types, nothing in the code asks for it.
    fn is_content(&self, def: &Node, game: &Game) -> bool {
        let tag = def.tag_name().name();
        let of_mod = self.types.get(tag);
        let Some(known) = game.def(tag).or_else(|| game.def(of_mod?.as_deref()?)) else {
            return false;
        };
        let is_saved = match of_mod {
            Some(_) => self.saved.contains(tag),
            None => known.is_saved,
        };
        if known.has_card || !is_saved {
            return known.has_card;
        }
        let own = |name: Option<&str>| name.is_some_and(|n| self.types.contains_key(n.trim()));
        let names_code = || {
            let mut inside = def.descendants().filter(Node::is_element);
            inside.any(|e| own(e.attribute("Class")) || own(e.text()))
        };
        let is_described = || {
            let mut inside = def.descendants().filter(|n| n.has_tag_name("description"));
            inside.any(|n| n.text().is_some_and(|said| !said.trim().is_empty()))
        };
        !names_code() && (is_described() || of_mod.is_none() && !self.asks_for(def))
    }

    fn asks_for(&self, def: &Node) -> bool {
        let name = def.children().find(|c| c.has_tag_name("defName"));
        name.and_then(|n| n.text())
            .is_some_and(|name| self.names.contains(name.trim()))
    }

    fn is_unasked(&self, def: &Node, game: &Game) -> bool {
        let tag = def.tag_name().name();
        !self.types.contains_key(tag) && game.def(tag).is_some() && !self.asks_for(def)
    }

    /// `folders` are those the game may load of the mod, whatever other mods are active.
    /// No more files are read once there are `enough`.
    /// Gives those that are content, and those of the game's types the code does not ask for.
    pub fn content(&self, folders: &[PathBuf], enough: usize, game: &Game) -> (usize, usize) {
        let defs = folders.iter().filter_map(|f| walk::subfolder(f, "Defs"));
        let files = defs.flat_map(|defs| walk::files(&defs));
        let (mut found, mut unasked) = (0, 0);
        for file in files.filter(|file| has_extension(file, "xml")) {
            let (more, more_unasked) = self.content_of(&file, game);
            found += more;
            unasked += more_unasked;
            if found >= enough {
                break;
            }
        }
        (found, unasked)
    }

    fn content_of(&self, file: &Path, game: &Game) -> (usize, usize) {
        let Some(text) = crate::base::xml_text::read(file) else {
            return (0, 0);
        };
        let Ok(read) = Document::parse(&text) else {
            return (0, 0);
        };
        let defs = read.root_element().children().filter(Node::is_element);
        defs.filter(|def| !is_abstract(def))
            .fold((0, 0), |(found, unasked), def| {
                (
                    found + usize::from(self.is_content(&def, game)),
                    unasked + usize::from(self.is_unasked(&def, game)),
                )
            })
    }
}

pub(crate) fn is_abstract(def: &Node) -> bool {
    let said = def.attribute("Abstract");
    said.is_some_and(|said| said.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::dotnet::build::Builder;

    fn game() -> Game {
        let mut b = Builder::new();
        let def = b.type_def("Verse", "Def", 0);
        let thing = b.type_def_under("Verse", "ThingDef", def);
        b.method_with("SpecialDisplayStats", 0, &[0x2a]);
        b.type_def_under("Verse", "PlantDef", thing);
        let trait_def = b.type_def_under("RimWorld", "TraitDef", def);
        b.type_def_under("RimWorld", "KeyBindingDef", def);
        b.type_def("Verse", "Scribe_Defs", 0);
        let look = b.method_with("Look", 0, &[0x2a]);
        let given = b.blob(&[0x0a, 1, 0x12, (trait_def << 2) as u8]);
        b.method_spec(look, given);
        Game::read(&b.finish()).unwrap()
    }

    #[test]
    fn the_game_s_code_says_what_is_looked_up_and_what_is_saved() {
        let game = game();
        let of = |name: &str| game.def(name).map(|def| (def.has_card, def.is_saved));
        assert_eq!(of("ThingDef"), Some((true, false)));
        assert_eq!(of("Verse.PlantDef"), Some((true, false)));
        assert_eq!(of("TraitDef"), Some((false, true)));
        assert_eq!(of("KeyBindingDef"), Some((false, false)));
        assert_eq!(of("Scribe_Defs"), None);
    }

    #[test]
    fn a_def_the_code_and_it_point_at_each_other_for_is_no_content() {
        let asked = Asked {
            types: [
                ("My.Worker".to_string(), None),
                ("My.OreDef".to_string(), Some("Verse.ThingDef".to_string())),
                ("My.GoalDef".to_string(), Some("Verse.Def".to_string())),
                ("My.TabDef".to_string(), Some("Verse.Def".to_string())),
            ]
            .into(),
            names: ["Asked".to_string()].into(),
            saved: ["My.GoalDef".to_string()].into(),
        };
        let game = game();
        let count = |defs: &str| {
            let tmp = tempfile::tempdir().unwrap();
            let folder = tmp.path().join("defs/inside");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a.xml"), format!("<Defs>{defs}</Defs>")).unwrap();
            asked.content(&[tmp.path().to_path_buf()], 9, &game)
        };
        let adds = |defs: &str| count(defs).0 > 0;
        assert_eq!(
            count(
                "<KeyBindingDef><defName>Asked</defName></KeyBindingDef><KeyBindingDef><li Class=\"My.Worker\"/></KeyBindingDef><KeyBindingDef Abstract=\"True\"/><My.TabDef/><Other.SkinDef/>"
            ),
            (0, 1)
        );
        assert!(adds("<ThingDef><defName>Asked</defName></ThingDef>"));
        assert!(adds("<KeyBindingDef/><ThingDef/>"));
        assert!(adds("<My.OreDef/>"), "a type of its own made from one");
        assert!(!adds("<ThingDef Abstract=\"True\"/>"));
        assert!(!adds(
            "<KeyBindingDef><defName>Key</defName></KeyBindingDef>"
        ));
        assert!(!adds("<Other.SkinDef/>"));

        assert!(adds("<TraitDef><defName>Brave</defName></TraitDef>"));
        assert!(!adds("<TraitDef><defName>Asked</defName></TraitDef>"));
        assert!(adds(
            "<TraitDef><defName>Asked</defName><degreeDatas><li><description>Never runs.</description></li></degreeDatas></TraitDef>"
        ));
        assert!(!adds("<TraitDef><worker>My.Worker</worker></TraitDef>"));
        assert!(!adds("<TraitDef><li Class=\"My.Worker\"/></TraitDef>"));
        assert!(!adds("<TraitDef><unclosed>"));

        assert!(adds(
            "<My.GoalDef><description>Be rich.</description></My.GoalDef>"
        ));
        assert!(!adds("<My.GoalDef><defName>Rich</defName></My.GoalDef>"));
        assert!(!adds(
            "<My.TabDef><description>Goals.</description></My.TabDef>"
        ));
    }
}
