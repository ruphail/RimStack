use crate::base::locks::Held;
use crate::rimworld::call_graph::{Graph, NEVER, ancestors};
use crate::rimworld::defs::{self, Def};
use crate::rimworld::dotnet::{Assembly, Base, Layout, Type};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const UNITY_OBJECT: &str = "UnityEngine.MonoBehaviour";
const EVERY_FRAME: [&str; 3] = ["Update", "LateUpdate", "FixedUpdate"];
const TO_DRAW: [&str; 1] = ["OnGUI"];
const AT_START: [&str; 3] = ["Awake", "Start", "OnEnable"];

/// The game writes in a save what has this method: part of the world, whatever it draws.
const WRITES_ITSELF: &str = "ExposeData";

/// Those of the types that come down to one of `known`, and `known` itself.
pub(crate) fn drawing(types: &[Type], known: &HashSet<String>) -> HashSet<String> {
    let mut found = known.clone();
    loop {
        let more: Vec<String> = types
            .iter()
            .filter(|t| !found.contains(&t.name))
            .filter(|t| {
                let parent = t.extends.as_ref();
                parent.is_some_and(|p| found.contains(p))
            })
            .map(|t| t.name.clone())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum When {
    Playing,
    Interface,
    Loading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runs {
    /// `None` when nothing Unity calls leads to it.
    pub when: Option<When>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Known {
    extends: Option<String>,
    /// Its methods by name; overloads count as one.
    methods: HashMap<String, Runs>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Game {
    draws: HashSet<String>,
    types: HashMap<String, Known>,
    defs: HashMap<String, Def>,
    ships: HashSet<String>,
    /// Of the file it was read from and what ships beside it; `None` when not read from one.
    stamp: Option<u64>,
}

fn beside(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_stem()?.to_string_lossy().to_lowercase();
            let is_dll = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("dll"));
            is_dll.then_some(name)
        })
        .collect()
}

fn entry_points(layout: &Layout, names: &[&str]) -> Vec<usize> {
    let unity = |owner: usize| {
        let mut chain =
            std::iter::once(owner).chain(crate::rimworld::call_graph::ancestors(layout, owner));
        chain.any(|t| matches!(&layout.types[t].extends, Base::Other(n) if n == UNITY_OBJECT))
    };
    let called = |(_, m): &(usize, &crate::rimworld::dotnet::MethodDef)| {
        names.contains(&m.name) && unity(m.owner)
    };
    let all = layout.methods.iter().enumerate();
    all.filter(called).map(|(at, _)| at).collect()
}

/// Unity's immediate-mode GUI hands a drawing method the rectangle to draw in. The types that have
/// one and that the screen leads to more than the running game does.
fn on_screen(
    layout: &Layout,
    types: &[Type],
    playing: &[u16],
    drawing_it: &[u16],
) -> HashSet<String> {
    let takes_rect: HashSet<&str> = types
        .iter()
        .filter(|t| t.methods.iter().any(|m| m.takes_rect))
        .map(|t| t.name.as_str())
        .collect();
    let is_saved = |at: usize| {
        std::iter::once(at).chain(ancestors(layout, at)).any(|t| {
            let mut methods = layout.types[t].methods.clone();
            methods.any(|m| layout.methods[m].name == WRITES_ITSELF)
        })
    };
    let found = (0..layout.types.len()).filter(|&at| {
        let t = &layout.types[at];
        let nearer = |one: &[u16], other: &[u16]| {
            let methods = t.methods.clone();
            methods.filter(|m| one[*m] < other[*m]).count()
        };
        takes_rect.contains(t.name.as_str())
            && nearer(drawing_it, playing) > nearer(playing, drawing_it)
            && !is_saved(at)
    });
    found.map(|at| layout.types[at].name.clone()).collect()
}

impl Game {
    pub fn read(assembly_csharp: &[u8]) -> Option<Self> {
        let assembly = Assembly::read(assembly_csharp)?;
        let layout = assembly.layout();
        let graph = Graph::of(&assembly, &layout);
        let steps = |names: &[&str]| graph.steps_from(&entry_points(&layout, names));
        let (playing, drawing_it, loading) =
            (steps(&EVERY_FRAME), steps(&TO_DRAW), steps(&AT_START));
        let all = assembly.types();
        let on_screen = on_screen(&layout, &all, &playing, &drawing_it);
        let draws = drawing(&all, &on_screen);
        let when = |method: usize| {
            // Checked first: the game opens windows from its every-frame code too.
            if draws.contains(&layout.types[layout.methods[method].owner].name) {
                return Some(When::Interface);
            }
            if playing[method] != NEVER {
                return Some(When::Playing);
            }
            // Reached from both: the nearer one.
            match (drawing_it[method], loading[method]) {
                (NEVER, NEVER) => None,
                (draw, load) if draw <= load => Some(When::Interface),
                _ => Some(When::Loading),
            }
        };
        let mut types: HashMap<String, Known> = HashMap::with_capacity(layout.types.len());
        for t in &layout.types {
            let known = types.entry(t.name.clone()).or_default();
            if let Base::Own(parent) = t.extends {
                known.extends = Some(layout.types[parent].name.clone());
            }
            for at in t.methods.clone() {
                let runs = Runs { when: when(at) };
                let name = layout.methods[at].name;
                match known.methods.get_mut(name) {
                    Some(same_name) => same_name.merge(runs),
                    None => drop(known.methods.insert(name.to_string(), runs)),
                }
            }
        }
        let read_by = |shown: bool| -> HashSet<usize> {
            let on_screen = |method: usize| {
                let owner = layout.methods[method].owner;
                draws.contains(&layout.types[owner].name) || drawing_it[method] < playing[method]
            };
            let reads = graph.reads.iter();
            reads
                .filter(|(method, _)| on_screen(*method) == shown)
                .filter_map(|(_, field)| assembly.owner_of_field(*field))
                .collect()
        };
        let on_interface = &read_by(true) - &read_by(false);
        Some(Self {
            defs: defs::of_game(&assembly, &layout, &on_interface),
            draws,
            types,
            ships: HashSet::new(),
            stamp: None,
        })
    }

    /// `Assembly-CSharp.dll` is in the game's folder from 1.7, or in
    /// `RimWorld.app/Contents/MacOS` on macOS. Up to 1.6 it is in a `Managed`
    /// folder of the game's data: `*_Data/Managed`, or
    /// `Contents/Resources/Data/Managed` of the Mac bundle, which is itself the
    /// game's folder when it holds the data (`paths::content_root`).
    pub fn find(game_dir: &Path) -> Option<Self> {
        const MAC: [&str; 2] = ["Contents/MacOS", "Contents/Resources/Data/Managed"];
        let mut below: Vec<PathBuf> = std::fs::read_dir(game_dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .flat_map(|p| std::iter::once(p.join("Managed")).chain(MAC.map(|m| p.join(m))))
            .collect();
        below.sort();
        let places: Vec<PathBuf> = std::iter::once(game_dir.to_path_buf())
            .chain(MAC.map(|m| game_dir.join(m)))
            .chain(below)
            .collect();
        let dll = places
            .iter()
            .map(|p| p.join("Assembly-CSharp.dll"))
            .find(|f| f.is_file())?;
        let mut game = Self::read_once(&dll)?;
        game.ships = beside(dll.parent()?);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        dll.hash(&mut hasher);
        let meta = std::fs::metadata(&dll).ok()?;
        (meta.len(), meta.modified().ok()).hash(&mut hasher);
        let mut ships: Vec<&String> = game.ships.iter().collect();
        ships.sort();
        ships.hash(&mut hasher);
        game.stamp = Some(hasher.finish());
        Some(game)
    }

    /// Read again only once the file's size or time changes: a rescan reads the mods again,
    /// and the game's code is the same.
    fn read_once(dll: &Path) -> Option<Self> {
        type Stamp = (u64, Option<std::time::SystemTime>);
        static READ: Mutex<Option<(PathBuf, Stamp, Game)>> = Mutex::new(None);
        let stamp = std::fs::metadata(dll)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        let mut read = READ.held();
        if let Some((at, was, game)) = &*read
            && at == dll
            && Some(*was) == stamp
        {
            return Some(game.clone());
        }
        let game = Self::read(&std::fs::read(dll).ok()?)?;
        if let Some(stamp) = stamp {
            *read = Some((dll.to_path_buf(), stamp, game.clone()));
        }
        Some(game)
    }

    /// Equal for two readings of the same game's files.
    pub fn stamp(&self) -> Option<u64> {
        self.stamp
    }

    /// By lower-case name.
    pub fn ships(&self) -> &HashSet<String> {
        &self.ships
    }

    pub(crate) fn drawing_types(&self) -> &HashSet<String> {
        &self.draws
    }

    pub fn def(&self, type_name: &str) -> Option<Def> {
        self.defs.get(type_name).copied()
    }

    pub fn has(&self, type_name: &str) -> bool {
        self.types.contains_key(type_name)
    }

    /// `None` if the game has none.
    pub fn method(&self, type_name: &str, method: &str) -> Option<Runs> {
        let mut at = self.types.get(type_name)?;
        for _ in 0..64 {
            if let Some(runs) = at.methods.get(method) {
                return Some(*runs);
            }
            at = self.types.get(at.extends.as_deref()?)?;
        }
        None
    }
}

impl Runs {
    /// Two methods of one name count as one: it plays if either does.
    fn merge(&mut self, other: Runs) {
        self.when = match (self.when, other.when) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

#[cfg(test)]
impl Game {
    pub(crate) fn of(types: &[Type], runs: &[(&str, &str, When)]) -> Self {
        let when = |t: &Type, method: &str| {
            let said = |r: &&(&str, &str, When)| r.0 == t.name && r.1 == method;
            runs.iter().find(said).map(|r| r.2)
        };
        let known = |t: &Type| Known {
            extends: t.extends.clone(),
            methods: t
                .methods
                .iter()
                .map(|m| {
                    let runs = Runs {
                        when: when(t, &m.name),
                    };
                    (m.name.clone(), runs)
                })
                .collect(),
        };
        Self {
            draws: {
                let on_screen = types
                    .iter()
                    .filter(|t| t.methods.iter().any(|m| m.takes_rect));
                drawing(types, &on_screen.map(|t| t.name.clone()).collect())
            },
            types: types.iter().map(|t| (t.name.clone(), known(t))).collect(),
            defs: HashMap::new(),
            ships: HashSet::new(),
            stamp: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::dotnet::build::{Builder, NEW, VIRTUAL, op};

    const CALL: u16 = 0x28;
    const METHOD: usize = 0x06;

    fn game() -> Game {
        let mut b = Builder::new();
        let unity = b.type_ref("UnityEngine", "MonoBehaviour");
        let root = b.type_def("Verse", "Root", unity);
        let calls = |a: u32, b: u32| [op(CALL, METHOD, a), op(CALL, METHOD, b)].concat();
        b.method_with("Update", 0, &calls(4, 8));
        b.method_with("OnGUI", 0, &calls(6, 8));
        b.method_with("Start", 0, &calls(7, 8));
        b.type_def_under("Verse", "Root_Play", root);
        let thing = b.type_def("Verse", "Thing", 0);
        b.method_with("Tick", VIRTUAL | NEW, &[0x2a]);
        b.method_with("Update", 0, &[0x2a]);
        b.type_def("Verse", "Game", 0);
        b.method_with("FillWindow", 0, &[0x2a]);
        b.method_with("LoadDefs", 0, &[0x2a]);
        b.method_with("Log", 0, &[0x2a]);
        b.method_with("FillWindow", 0, &[0x2a]);
        b.method_with("DebugAction", 0, &[0x2a]);
        b.type_def_under("Verse", "Pawn", thing);
        Game::read(&b.finish()).unwrap()
    }

    fn when(game: &Game, type_name: &str, method: &str) -> Option<When> {
        game.method(type_name, method).unwrap().when
    }

    #[test]
    fn a_method_runs_when_what_unity_calls_leads_to_it() {
        let game = game();
        assert_eq!(when(&game, "Verse.Thing", "Tick"), Some(When::Playing));
        assert_eq!(
            when(&game, "Verse.Game", "FillWindow"),
            Some(When::Interface)
        );
        assert_eq!(when(&game, "Verse.Game", "LoadDefs"), Some(When::Loading));
        assert_eq!(when(&game, "Verse.Game", "DebugAction"), None);
        assert_eq!(when(&game, "Verse.Game", "Log"), Some(When::Playing));
        assert_eq!(
            when(&game, "Verse.Thing", "Update"),
            None,
            "unity calls by name only the objects it keeps"
        );
    }

    #[test]
    fn a_type_is_on_screen_when_it_draws_mostly_from_there_and_no_save_holds_it() {
        let mut b = Builder::new();
        let unity = b.type_ref("UnityEngine", "MonoBehaviour");
        let rect = b.type_ref("UnityEngine", "Rect");
        b.type_def("Verse", "Root", unity);
        let call = |to: &[u32]| -> Vec<u8> {
            let calls = to.iter().flat_map(|to| op(CALL, METHOD, *to));
            calls.collect()
        };
        b.method_with("Update", 0, &call(&[5, 7, 8]));
        b.method_with("OnGUI", 0, &call(&[3, 4, 6, 9, 10]));
        let draws = [0x20, 1, 0x01, 0x11, (rect << 2 | 1) as u8];
        b.type_def("Verse", "Window", 0);
        b.method("DoWindowContents", &draws);
        b.method_with("LateWindowOnGUI", 0, &[0x2a]);
        b.method_with("PreOpen", 0, &[0x2a]);
        b.type_def("RimWorld", "QuestPart", 0);
        b.method("DoDebugWindowContents", &draws);
        b.method_with("Notify", 0, &[0x2a]);
        b.method_with("Tick", 0, &[0x2a]);
        b.type_def("RimWorld", "Need", 0);
        b.method("DrawOnGUI", &draws);
        b.method_with("ExposeData", 0, &[0x2a]);
        let game = Game::read(&b.finish()).unwrap();
        assert_eq!(game.draws, ["Verse.Window".to_string()].into());
        assert_eq!(
            when(&game, "Verse.Window", "PreOpen"),
            Some(When::Interface)
        );
        assert_eq!(when(&game, "Verse.Root", "Update"), Some(When::Playing));
    }

    #[test]
    fn a_def_is_of_the_interface_when_nothing_else_reads_what_it_holds() {
        const READ: u16 = 0x7b;
        const FIELD: usize = 0x04;
        let mut b = Builder::new();
        let unity = b.type_ref("UnityEngine", "MonoBehaviour");
        let def = b.type_def("Verse", "Def", 0);
        b.field("label");
        b.type_def_under("Verse", "TipSetDef", def);
        b.field("tips");
        b.type_def_under("Verse", "SoundDef", def);
        b.field("volume");
        b.type_def_under("Verse", "UnreadDef", def);
        b.type_def("Verse", "Root", unity);
        let reads = |fields: &[u32]| -> Vec<u8> {
            let reads = fields.iter().flat_map(|f| op(READ, FIELD, *f));
            reads.collect()
        };
        b.method_with("Update", 0, &reads(&[1, 3]));
        b.method_with("OnGUI", 0, &reads(&[1, 2, 3]));
        let game = Game::read(&b.finish()).unwrap();
        let of = |name: &str| game.def(name).unwrap().on_interface;
        assert!(of("TipSetDef") && of("Verse.TipSetDef"));
        assert!(!of("SoundDef") && !of("UnreadDef"));
    }

    #[test]
    fn a_method_is_found_on_the_type_or_above_it() {
        let game = game();
        assert_eq!(when(&game, "Verse.Pawn", "Tick"), Some(When::Playing));
        assert_eq!(
            when(&game, "Verse.Root_Play", "OnGUI"),
            Some(When::Interface)
        );
        assert!(game.method("Verse.Pawn", "Fly").is_none());
        assert!(game.method("Not.There", "Tick").is_none());
        assert!(game.has("Verse.Pawn") && !game.has("Not.There"));
    }

    #[test]
    fn the_game_s_code_is_found_in_each_layout() {
        let mut b = Builder::new();
        b.type_def("Verse", "Pawn", 0);
        let assembly = b.finish();
        for (game_dir, below) in [
            ("RimWorld", ""),
            ("RimWorld", "RimWorldWin64_Data/Managed"),
            ("RimWorld", "RimWorldLinux_Data/Managed"),
            ("RimWorld", "RimWorld.app/Contents/MacOS"),
            (
                "RimWorld",
                "RimWorldMac.app/Contents/Resources/Data/Managed",
            ),
            (
                "RimWorld/RimWorldMac.app",
                "Contents/Resources/Data/Managed",
            ),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let game_dir = tmp.path().join(game_dir);
            let at = game_dir.join(below);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("Assembly-CSharp.dll"), &assembly).unwrap();
            let game = Game::find(&game_dir);
            assert!(game.is_some_and(|g| g.has("Verse.Pawn")), "{below}");
        }
    }

    #[test]
    fn the_game_s_code_changed_in_place_is_read_again() {
        let tmp = tempfile::tempdir().unwrap();
        let dll = tmp.path().join("Assembly-CSharp.dll");
        let made = |name: &str| {
            let mut b = Builder::new();
            b.type_def("Verse", name, 0);
            b.finish()
        };
        std::fs::write(&dll, made("Pawn")).unwrap();
        assert!(Game::find(tmp.path()).unwrap().has("Verse.Pawn"));
        std::fs::write(&dll, made("PawnRenamed")).unwrap();
        let again = Game::find(tmp.path()).unwrap();
        assert!(again.has("Verse.PawnRenamed") && !again.has("Verse.Pawn"));
    }

    #[test]
    #[ignore = "needs RimWorld installed"]
    fn the_installed_game_s_methods_are_dated_from_its_entry_points() {
        use crate::rimworld::paths::{Overrides, detect};
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let paths = detect(&home, &Overrides::from_env());
        let dir = paths.game.expect("the game is installed");
        println!("game {:?} at {}", paths.game_version, dir.display());
        let started = std::time::Instant::now();
        let game = Game::find(&dir).expect("Assembly-CSharp.dll read");
        println!("read in {:?}", started.elapsed());
        let probes = [
            ("Verse.TickManager", "DoSingleTick"),
            ("Verse.Pawn", "Tick"),
            ("Verse.Thing", "Tick"),
            ("Verse.Root", "Update"),
            ("Verse.Root", "OnGUI"),
            ("Verse.UIRoot", "UIRootOnGUI"),
            ("Verse.WindowStack", "WindowStackOnGUI"),
            ("RimWorld.MainTabWindow_Work", "DoWindowContents"),
            ("Verse.Game", "LoadGame"),
        ];
        let mut dated = 0;
        for (ty, method) in probes {
            let runs = game.method(ty, method);
            println!("{ty}.{method}: {runs:?}");
            dated += usize::from(runs.is_some_and(|r| r.when.is_some()));
        }
        assert!(
            dated >= probes.len() / 2,
            "{dated} of {} known game methods have a time",
            probes.len()
        );
    }
}
