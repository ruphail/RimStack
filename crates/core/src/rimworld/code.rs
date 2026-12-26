use crate::base::path_text::has_extension;
use crate::base::walk;
use crate::rimworld::defs::{self, Asked};
use crate::rimworld::dotnet::{Assembly, Does, Method, Patch, Type};
use crate::rimworld::game::{Game, When, drawing};
use crate::rimworld::loadfolders;
use crate::rimworld::settings_page;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

/// Extending these says nothing about what a mod is for.
const MOD_ITSELF: [&str; 2] = ["Verse.Mod", "Verse.ModSettings"];

/// What the game's types that draw its world, not its interface, are named after.
const PICTURING: [&str; 10] = [
    "PawnRender",
    "Pawn_DrawTracker",
    "PawnTweener",
    "Graphic",
    "Fleck",
    "Mote",
    "Effecter",
    "SectionLayer",
    "MapDrawer",
    "JitterHandler",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aim {
    pub target: String,
    pub method: String,
    /// Empty for a patch applied by hand: the code that applies it is not followed.
    pub does: Does,
    /// `None` if the method is not the game's, or nothing the engine calls leads to it.
    pub when: Option<When>,
}

impl Aim {
    fn is_picture(&self) -> bool {
        is_picture(&self.target, &self.method)
    }
}

/// It sets how the world looks: a pawn's pose, a thing's picture, an effect.
fn is_picture(of_type: &str, method: &str) -> bool {
    let of_type = of_type.rsplit('.').next().unwrap_or_default();
    let method = method.strip_prefix("get_").unwrap_or(method);
    PICTURING.iter().any(|named| of_type.starts_with(named)) || method.starts_with("Draw")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub types: usize,
    /// Not counting the settings page.
    pub drawing: usize,
    /// Those that put code of the mod's where the game runs it.
    pub adding: usize,
    /// Those of `adding` that set how the world looks.
    pub picturing: usize,
    pub patches: usize,
    pub on_playing: usize,
    /// Those of `on_playing` that change how the world looks.
    pub on_picture: usize,
    pub on_interface: usize,
    /// Those of `on_interface` on a type that draws.
    pub on_drawing: usize,
    pub on_loading: usize,
    pub replacing: usize,
    /// The defs that are something for the game, not only what its code works with. Not counted
    /// further once there are more than it has to show.
    pub content: usize,
    /// The defs of the game's own types that nothing in its code asks for.
    pub unasked: usize,
}

impl Facts {
    /// An action asked for by a click runs from the interface too: without a thing drawn, it
    /// changes how the game plays.
    pub fn is_interface(&self) -> bool {
        let patched = match self.drawing {
            0 => self.on_drawing,
            _ => self.on_interface,
        };
        self.drawing + patched > self.adding + self.on_playing + self.content
    }

    pub fn is_mostly_defs(&self) -> bool {
        self.unasked > self.types + self.patches
    }

    pub fn at_work(&self) -> usize {
        self.adding + self.on_playing + self.on_interface + self.drawing
    }

    /// Animations and effects: most of what it changes draws the world.
    pub fn is_picture(&self) -> bool {
        let picture = self.picturing + self.on_picture;
        picture * 2 > self.adding + self.on_playing + self.on_interface
    }

    /// Each type with the game's type it comes down to.
    fn add_types<'a>(
        &mut self,
        types: &'a [Type],
        for_settings: impl FnOnce(HashSet<String>) -> HashSet<String>,
        game: &Game,
    ) -> Vec<(&'a str, Option<String>)> {
        let draws = drawing(types, game.drawing_types());
        let by_name: HashMap<&str, &Type> = types.iter().map(|t| (t.name.as_str(), t)).collect();
        let root = |t: &Type| -> Option<String> {
            let mut parent = t.extends.clone()?;
            for _ in 0..32 {
                match by_name.get(parent.as_str()) {
                    Some(own) => parent = own.extends.clone()?,
                    None => break,
                }
            }
            Some(parent)
        };
        let roots: Vec<_> = types.iter().map(|t| (t.name.as_str(), root(t))).collect();
        let is_itself = |from: &Option<String>| {
            let from = from.as_deref();
            from.is_some_and(|from| MOD_ITSELF.contains(&from))
        };
        let helps_draw =
            |t: &Type, from: &str| !game.has(from) && t.methods.iter().any(|m| m.takes_rect);
        let mut helpers: HashSet<&str> = types
            .iter()
            .zip(&roots)
            .filter(|(t, (_, from))| helps_draw(t, from.as_deref().unwrap_or_default()))
            .map(|(t, _)| t.name.as_str())
            .collect();
        if !helpers.is_empty() {
            let page = roots.iter().filter(|(_, from)| is_itself(from));
            let page = for_settings(page.map(|(name, _)| name.to_string()).collect());
            helpers.retain(|name| !page.contains(*name));
        }
        for (t, (_, from)) in types.iter().zip(&roots) {
            self.types += 1;
            let from = from.as_deref().unwrap_or_default();
            if MOD_ITSELF.contains(&from) {
                continue;
            }
            if draws.contains(&t.name) || helpers.contains(t.name.as_str()) {
                self.drawing += 1;
                continue;
            }
            let runs = |m: &&Method| game.method(from, &m.name).is_some_and(|r| r.when.is_some());
            let mut run = t
                .methods
                .iter()
                .filter(|m| !m.name.starts_with('.'))
                .filter(runs)
                .peekable();
            self.adding += usize::from(run.peek().is_some());
            self.picturing += usize::from(run.any(|m| is_picture(from, &m.name)));
        }
        roots
    }

    fn add_aim(&mut self, aim: &Aim, game: &Game) {
        self.patches += 1;
        match aim.when {
            Some(When::Playing) => {
                self.on_playing += 1;
                self.on_picture += usize::from(aim.is_picture());
            }
            Some(When::Interface) => {
                self.on_interface += 1;
                let draws = game.drawing_types().contains(&aim.target);
                self.on_drawing += usize::from(draws);
            }
            Some(When::Loading) => self.on_loading += 1,
            None => {}
        }
        self.replacing += usize::from(aim.does.prefix || aim.does.transpiler);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    pub facts: Facts,
    /// Sorted by target, then method; each method once.
    pub aims: Vec<Aim>,
}

impl Code {
    /// Looked-up members aim with no patch kinds. Gives each type with the game's type it comes
    /// down to.
    pub fn add<'a>(
        &mut self,
        types: &'a [Type],
        for_settings: impl FnOnce(HashSet<String>) -> HashSet<String>,
        patches: &[Patch],
        looked_up: &[(String, String)],
        hand_applied: &[Patch],
        game: &Game,
    ) -> Vec<(&'a str, Option<String>)> {
        let roots = self.facts.add_types(types, for_settings, game);
        for p in patches {
            let when = game.method(&p.target, &p.method).and_then(|runs| runs.when);
            self.aim(&p.target, &p.method, p.does, when);
        }
        for (target, method) in looked_up {
            if let Some(runs) = game.method(target, method) {
                self.aim(target, method, Does::default(), runs.when);
            }
        }
        for p in hand_applied {
            if let Some(runs) = game.method(&p.target, &p.method) {
                self.aim(&p.target, &p.method, p.does, runs.when);
            }
        }
        roots
    }

    fn aim(&mut self, target: &str, method: &str, does: Does, when: Option<When>) {
        let same = |a: &&mut Aim| a.target == target && a.method == method;
        match self.aims.iter_mut().find(same) {
            Some(known) => known.does = known.does.with(does),
            None => self.aims.push(Aim {
                target: target.to_string(),
                method: method.to_string(),
                does,
                when,
            }),
        }
    }

    fn finish(mut self, game: &Game) -> Self {
        self.aims
            .sort_by(|a, b| (&a.target, &a.method).cmp(&(&b.target, &b.method)));
        for aim in &self.aims {
            self.facts.add_aim(aim, game);
        }
        self
    }
}

/// For a game version it has nothing for, those of its newest folder.
fn loaded_assemblies(mod_root: &Path, loaded: &[PathBuf]) -> Vec<PathBuf> {
    let found: Vec<PathBuf> = loaded
        .iter()
        .flat_map(|f| loadfolders::assemblies(f))
        .collect();
    if !found.is_empty() {
        return found;
    }
    let inside = std::fs::read_dir(mod_root).into_iter().flatten().flatten();
    let mut older: Vec<PathBuf> = inside.map(|e| e.path()).collect();
    older.sort_by_cached_key(|folder| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        (loadfolders::version_number(&name), name.into_owned())
    });
    let mut newest_first = older.iter().rev().map(|f| loadfolders::assemblies(f));
    newest_first
        .find(|dlls| !dlls.is_empty())
        .unwrap_or_default()
}

/// Those a mod loads itself: in folders its own code names, not in `Assemblies`.
fn named_assemblies(loaded: &[PathBuf], names: &HashSet<String>) -> Vec<PathBuf> {
    let parts: HashSet<&str> = names.iter().flat_map(|n| n.split(['/', '\\'])).collect();
    let unnamed = |folder: &OsStr| !folder.to_str().is_some_and(|f| parts.contains(f));
    let mut found = Vec::new();
    for folder in loaded {
        walk::visit(
            folder,
            |name| name.eq_ignore_ascii_case("Assemblies") || unnamed(name),
            |seen| {
                if let walk::Seen::Item(file, _) = seen
                    && file.parent() != Some(folder)
                    && has_extension(file, "dll")
                {
                    found.push(file.to_path_buf());
                }
                ControlFlow::Continue(())
            },
        );
    }
    found
}

/// Only assemblies that reference `Assembly-CSharp` count: bundled libraries
/// say nothing about the mod.
fn read_assembly(dll: &Path, game: &Game, code: &mut Code, asked: &mut Asked) {
    let Ok(bytes) = std::fs::read(dll) else {
        return;
    };
    let Some(assembly) = Assembly::read(&bytes) else {
        return;
    };
    if !assembly.references().iter().any(|r| r == "Assembly-CSharp") {
        return;
    }
    let types = assembly.types();
    let roots = code.add(
        &types,
        |page| settings_page::only_for(page, &assembly, &assembly.layout()),
        &assembly.patches(),
        &assembly.looked_up(),
        &assembly.hand_applied(),
        game,
    );
    let roots = roots
        .into_iter()
        .map(|(name, root)| (name.to_string(), root));
    asked.types.extend(roots);
    asked.names.extend(assembly.names());
    asked.saved.extend(defs::saved(&assembly.given_outside()));
}

pub fn read(mod_root: &Path, game_version: &str, game: &Game) -> Code {
    let mut code = Code::default();
    let mut asked = Asked::default();
    let loaded = loadfolders::folders(mod_root, game_version, &|_| false);
    for dll in loaded_assemblies(mod_root, &loaded) {
        read_assembly(&dll, game, &mut code, &mut asked);
    }
    for dll in named_assemblies(&loaded, &asked.names) {
        let name = dll.file_stem().unwrap_or_default().to_string_lossy();
        if !game.ships().contains(&name.to_lowercase()) {
            read_assembly(&dll, game, &mut code, &mut asked);
        }
    }
    let mut code = code.finish(game);
    if code.facts.types > 0 {
        let may_load = loadfolders::every_folder(mod_root, game_version);
        let shown = code.facts.drawing + code.facts.on_interface;
        (code.facts.content, code.facts.unasked) = asked.content(&may_load, shown + 1, game);
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::dotnet::Method;
    use crate::rimworld::dotnet::build::Builder;

    #[test]
    fn with_nothing_for_this_version_the_newest_version_folder_s_assemblies_are_read() {
        let tmp = tempfile::tempdir().unwrap();
        for (folder, dll) in [("1.9", "old"), ("1.10", "new"), ("Common", "shared")] {
            let dir = tmp.path().join(folder).join("Assemblies");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{dll}.dll")), "").unwrap();
        }
        let found = loaded_assemblies(tmp.path(), &[]);
        let names: Vec<_> = found.iter().map(|f| f.file_name().unwrap()).collect();
        assert_eq!(names, ["new.dll"]);
    }

    fn a_type(name: &str, extends: Option<&str>, methods: &[(&str, bool)]) -> Type {
        Type {
            name: name.into(),
            extends: extends.map(String::from),
            methods: methods
                .iter()
                .map(|(name, takes_rect)| Method {
                    name: (*name).into(),
                    takes_rect: *takes_rect,
                })
                .collect(),
        }
    }

    fn game() -> Game {
        let types = [
            a_type(
                "Verse.Window",
                None,
                &[("DoWindowContents", true), ("Close", false)],
            ),
            a_type(
                "Verse.Dialog_Slider",
                Some("Verse.Window"),
                &[("Accept", false)],
            ),
            a_type("Verse.Thing", None, &[("Tick", false), ("Destroy", false)]),
            a_type("Verse.Pawn", Some("Verse.Thing"), &[("Kill", false)]),
            a_type("Verse.Mod", None, &[("DoSettingsWindowContents", true)]),
            a_type("Verse.MapComponent", None, &[("MapComponentTick", false)]),
            a_type("Verse.ModSettings", None, &[("ExposeData", false)]),
            a_type("Verse.PlayDataLoader", None, &[("LoadAll", false)]),
        ];
        let runs = [
            ("Verse.Window", "DoWindowContents", When::Interface),
            ("Verse.Thing", "Tick", When::Playing),
            ("Verse.Thing", "Destroy", When::Playing),
            ("Verse.Pawn", "Kill", When::Playing),
            ("Verse.PlayDataLoader", "LoadAll", When::Loading),
        ];
        Game::of(&types, &runs)
    }

    fn patch(target: &str, method: &str, does: Does) -> Patch {
        Patch {
            target: target.into(),
            method: method.into(),
            does,
        }
    }

    const PREFIX: Does = Does {
        prefix: true,
        postfix: false,
        transpiler: false,
        finalizer: false,
    };
    const POSTFIX: Does = Does {
        prefix: false,
        postfix: true,
        transpiler: false,
        finalizer: false,
    };

    #[test]
    fn a_mod_s_types_are_told_apart_by_what_they_extend() {
        let types = [
            a_type("My.Dialog", Some("Verse.Window"), &[]),
            a_type("My.SubDialog", Some("My.Dialog"), &[]),
            a_type("My.Painter", None, &[("Draw", true)]),
            a_type("My.Rows", None, &[("Next", true)]),
            a_type("My.Robot", Some("Verse.Pawn"), &[("Kill", false)]),
            a_type("My.Note", Some("Verse.Thing"), &[("Read", false)]),
            a_type("My.Cache", Some("Verse.MapComponent"), &[]),
            a_type(
                "My.Settings",
                Some("Verse.Mod"),
                &[("DoSettingsWindowContents", true)],
            ),
            a_type(
                "My.Options",
                Some("Verse.ModSettings"),
                &[("DoWindowContents", true)],
            ),
            a_type("My.Util", Some("System.Object"), &[("Sum", false)]),
        ];
        let mut code = Code::default();
        let for_settings = |mut page: HashSet<String>| {
            assert_eq!(page, ["My.Settings", "My.Options"].map(String::from).into());
            page.insert("My.Rows".into());
            page
        };
        code.add(&types, for_settings, &[], &[], &[], &game());
        let facts = code.finish(&game()).facts;
        assert_eq!((facts.types, facts.drawing, facts.adding), (10, 3, 1));
    }

    #[test]
    fn each_patched_method_is_kept_once_with_when_the_game_runs_it() {
        let patches = [
            patch("Verse.Window", "DoWindowContents", POSTFIX),
            patch("Verse.Thing", "Tick", PREFIX),
            patch("Verse.Thing", "Tick", POSTFIX),
            patch("Verse.Pawn", "Tick", POSTFIX),
            patch("Verse.PlayDataLoader", "LoadAll", POSTFIX),
            patch("Other.Mod", "Run", PREFIX),
        ];
        let looked_up = [
            ("Verse.Thing".to_string(), "Tick".to_string()),
            ("Verse.Pawn".to_string(), "Kill".to_string()),
            ("Verse.Thing".to_string(), "someField".to_string()),
            ("Other.Type".to_string(), "Tick".to_string()),
        ];
        let mut code = Code::default();
        let by_hand = [patch("Verse.Pawn", "Kill", PREFIX)];
        code.add(&[], |page| page, &patches, &looked_up, &by_hand, &game());
        let code = code.finish(&game());
        let aims: Vec<(String, Option<When>)> = code
            .aims
            .iter()
            .map(|a| (format!("{}.{}", a.target, a.method), a.when))
            .collect();
        let aim = |name: &str, when| (name.to_string(), when);
        assert_eq!(
            aims,
            [
                aim("Other.Mod.Run", None),
                aim("Verse.Pawn.Kill", Some(When::Playing)),
                aim("Verse.Pawn.Tick", Some(When::Playing)),
                aim("Verse.PlayDataLoader.LoadAll", Some(When::Loading)),
                aim("Verse.Thing.Tick", Some(When::Playing)),
                aim("Verse.Window.DoWindowContents", Some(When::Interface)),
            ]
        );
        let tick = &code.aims[4];
        assert!(tick.does.prefix && tick.does.postfix);
        assert!(
            code.aims[1].does.prefix,
            "the patch applied by hand says what it does"
        );
        let f = code.facts;
        assert_eq!(
            (
                f.patches,
                f.on_playing,
                f.on_interface,
                f.on_loading,
                f.replacing
            ),
            (6, 3, 1, 1, 3)
        );
    }

    fn assembly(type_name: &str, texts: &[&str]) -> Vec<u8> {
        let mut b = Builder::new();
        b.reference("Assembly-CSharp");
        b.type_def("My", type_name, 0);
        for text in texts {
            b.user_string(text);
        }
        b.finish()
    }

    fn types_read(files: &[(&str, &[u8])]) -> usize {
        let tmp = tempfile::tempdir().unwrap();
        for (file, bytes) in files {
            let file = tmp.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        read(tmp.path(), "1.7", &game()).facts.types
    }

    #[test]
    fn code_is_read_at_any_depth_of_the_assemblies_folder() {
        let one = assembly("One", &[]);
        assert_eq!(types_read(&[("1.7/Assemblies/net10.0/One.dll", &one)]), 1);
        assert_eq!(
            types_read(&[
                ("1.6/Assemblies/One.dll", &one),
                ("1.7/Assemblies/One.dll", &one)
            ]),
            1
        );
    }

    #[test]
    fn code_a_mod_loads_itself_is_read_from_the_folders_its_code_names() {
        let (one, names_it) = (
            assembly("One", &[]),
            assembly("Loader", &["Lunar", "1.6/Plugins/Stable"]),
        );
        let loader = ("1.7/Assemblies/Loader.dll", names_it.as_slice());
        assert_eq!(types_read(&[loader]), 1);
        assert_eq!(types_read(&[loader, ("1.7/Lunar/One.dll", &one)]), 2);
        assert_eq!(
            types_read(&[loader, ("1.7/Plugins/Stable/One.dll", &one)]),
            2
        );
        assert_eq!(types_read(&[loader, ("1.7/Lunar/Old/One.dll", &one)]), 1);
        assert_eq!(types_read(&[loader, ("1.7/obj/One.dll", &one)]), 1);
        assert_eq!(types_read(&[loader, ("1.7/One.dll", &one)]), 1);
    }

    #[test]
    fn code_is_interface_when_it_shows_more_than_it_does_for_the_game() {
        let draws = Facts {
            drawing: 2,
            on_interface: 2,
            on_playing: 3,
            ..Facts::default()
        };
        assert!(draws.is_interface());
        let plays_more = Facts { adding: 1, ..draws };
        assert!(!plays_more.is_interface());
        let has_more = Facts {
            content: 1,
            ..draws
        };
        assert!(!has_more.is_interface());
        let asked_by_a_click = Facts {
            drawing: 0,
            on_playing: 0,
            ..draws
        };
        assert!(!asked_by_a_click.is_interface());
        let on_a_window = Facts {
            on_drawing: 1,
            ..asked_by_a_click
        };
        assert!(on_a_window.is_interface());
        let mostly_clicks = Facts {
            on_playing: 1,
            on_interface: 5,
            ..on_a_window
        };
        assert!(!mostly_clicks.is_interface());
        assert!(!Facts::default().is_interface() && Facts::default().at_work() == 0);
    }

    #[test]
    fn a_mod_patching_mostly_what_draws_the_world_is_a_picture() {
        let runs = [
            ("Verse.PawnRenderer", "BodyAngle", When::Playing),
            ("Verse.PawnRenderUtility", "DrawEquipment", When::Playing),
            ("Verse.Pawn_DrawTracker", "get_DrawPos", When::Playing),
            ("Verse.Thing", "Tick", When::Playing),
            ("Verse.Thing", "Destroy", When::Playing),
        ];
        let types = [
            a_type("Verse.PawnRenderer", None, &[("BodyAngle", false)]),
            a_type("Verse.PawnRenderUtility", None, &[("DrawEquipment", false)]),
            a_type("Verse.Pawn_DrawTracker", None, &[("get_DrawPos", false)]),
            a_type("Verse.Thing", None, &[("Tick", false), ("Destroy", false)]),
        ];
        let game = Game::of(&types, &runs);
        let facts = |aimed: &[usize]| {
            let patches: Vec<Patch> = aimed
                .iter()
                .map(|at| patch(runs[*at].0, runs[*at].1, POSTFIX))
                .collect();
            let mut code = Code::default();
            code.add(&[], |page| page, &patches, &[], &[], &game);
            code.finish(&game).facts
        };
        let animation = facts(&[0, 1, 2, 3]);
        assert_eq!((animation.on_playing, animation.on_picture), (4, 3));
        assert!(animation.is_picture());
        assert!(!facts(&[0, 1, 3, 4]).is_picture(), "as much of it is play");
    }
}
