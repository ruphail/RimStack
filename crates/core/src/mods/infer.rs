//! Files are searched as text, not parsed: one broken file must not stop the rest.

use crate::base::sentence::Sentence;
use crate::rimworld::loadfolders;
use crate::say;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A name and the file it was found in, which the names of one file share.
pub type InFile = (String, Arc<Path>);

fn sharing_files<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<InFile>, D::Error> {
    let mut found = Vec::<InFile>::deserialize(from)?;
    for at in 1..found.len() {
        if found[at].1 == found[at - 1].1 {
            found[at].1 = found[at - 1].1.clone();
        }
    }
    found.shrink_to_fit();
    Ok(found)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scanned {
    pub defines: HashSet<String>,
    pub bases: HashSet<String>,
    #[serde(deserialize_with = "sharing_files")]
    pub parents: Vec<InFile>,
    #[serde(deserialize_with = "sharing_files")]
    pub patched: Vec<InFile>,
    #[serde(deserialize_with = "sharing_files")]
    pub asks_for: Vec<InFile>,
    pub assemblies: HashSet<String>,
    #[serde(deserialize_with = "sharing_files")]
    pub uses: Vec<InFile>,
    pub types: HashSet<String>,
    #[serde(deserialize_with = "sharing_files")]
    pub patches: Vec<InFile>,
}

use crate::base::path_text::has_extension;
use crate::base::walk::subfolder;

fn xml_files(dir: &Path, into: &mut Vec<PathBuf>) {
    let is_xml = |file: &PathBuf| has_extension(file, "xml");
    into.extend(crate::base::walk::files(dir).into_iter().filter(is_xml));
}

fn between<'a>(text: &'a str, open: &'a str, close: &'a str) -> impl Iterator<Item = &'a str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let start = rest.find(open)? + open.len();
        let length = rest[start..].find(close)?;
        let found = &rest[start..start + length];
        rest = &rest[start + length + close.len()..];
        Some(found)
    })
}

fn quoted_after<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let at = rest.find(key)? + key.len();
            rest = &rest[at..];
            let after = rest.trim_start();
            let Some(after) = after.strip_prefix('=') else {
                continue;
            };
            let after = after.trim_start();
            let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            let Some(end) = after[1..].find(quote) else {
                continue;
            };
            return Some(&after[1..1 + end]);
        }
    })
}

const LONGEST_NAME: usize = 120;

fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() < LONGEST_NAME
        && s.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c))
}

pub fn scan_xml(load_folders: &[PathBuf]) -> Scanned {
    let mut found = Scanned::default();
    for folder in load_folders {
        let mut files = Vec::new();
        if let Some(defs) = subfolder(folder, "Defs") {
            xml_files(&defs, &mut files);
        }
        for file in files.drain(..) {
            let file: Arc<Path> = file.into();
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            found.defines.extend(
                between(&text, "<defName>", "</defName>")
                    .map(str::trim)
                    .filter(|s| is_name(s))
                    .map(String::from),
            );
            // `ParentName=` also ends in `Name=`; only a bare ` Name=` is a base.
            found.bases.extend(
                quoted_after(&text, " Name")
                    .filter(|s| is_name(s))
                    .map(String::from),
            );
            let parents = quoted_after(&text, "ParentName").filter(|s| is_name(s));
            found
                .parents
                .extend(parents.map(|p| (p.to_string(), file.clone())));
        }
        if let Some(patches) = subfolder(folder, "Patches") {
            xml_files(&patches, &mut files);
        }
        for file in files.drain(..) {
            let file: Arc<Path> = file.into();
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            // Selections are written inside <xpath>, with entities for quotes.
            for xpath in between(&text, "<xpath>", "</xpath>") {
                let xpath = xpath.replace("&quot;", "\"").replace("&apos;", "'");
                let names = quoted_after(&xpath, "defName").chain(quoted_after(&xpath, "text()"));
                let names: Vec<String> = names.filter(|s| is_name(s)).map(String::from).collect();
                found
                    .patched
                    .extend(names.into_iter().map(|n| (n, file.clone())));
            }
            for mods in between(&text, "<mods>", "</mods>") {
                let asked = between(mods, "<li>", "</li>")
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                found
                    .asks_for
                    .extend(asked.map(|m| (m.to_string(), file.clone())));
            }
        }
    }
    found
}

pub fn scan(load_folders: &[PathBuf], game: &HashSet<String>) -> Scanned {
    let mut found = scan_xml(load_folders);
    for dll in load_folders.iter().flat_map(|f| loadfolders::assemblies(f)) {
        let stem = dll
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        if game.contains(&stem) {
            continue;
        }
        found.assemblies.insert(stem);
        let Ok(bytes) = std::fs::read(&dll) else {
            continue;
        };
        let Some(assembly) = crate::rimworld::dotnet::Assembly::read(&bytes) else {
            continue;
        };
        let dll: Arc<Path> = dll.into();
        for name in assembly.references() {
            found.uses.push((name.to_lowercase(), dll.clone()));
        }
        found.types.extend(assembly.type_names());
        let aimed: HashSet<String> = assembly
            .patches()
            .into_iter()
            .chain(assembly.hand_applied())
            .map(|p| p.target)
            .filter(|t| !t.is_empty())
            .collect();
        found
            .patches
            .extend(aimed.into_iter().map(|t| (t, dll.clone())));
    }
    let own_assemblies = found.assemblies.clone();
    found
        .uses
        .retain(|(name, _)| !own_assemblies.contains(name));
    let own = found.bases.clone();
    found.parents.retain(|(parent, _)| !own.contains(parent));
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inferred {
    pub first: usize,
    pub then: usize,
    pub why: Sentence,
    /// From compiled code or a parent def, the game may need this order; from patches, only a tidy order.
    pub code: bool,
}

pub fn infer(
    scanned: &[&Scanned],
    names: &[String],
    skip: &[bool],
    roots: &[PathBuf],
) -> Vec<Inferred> {
    let mut defined_by: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut base_of: HashMap<&str, Vec<usize>> = HashMap::new();
    for (m, s) in scanned.iter().enumerate() {
        for name in &s.defines {
            defined_by.entry(name).or_default().push(m);
        }
        for name in &s.bases {
            base_of.entry(name).or_default().push(m);
        }
    }
    let mut assembly_of: HashMap<&str, Vec<usize>> = HashMap::new();
    for (m, s) in scanned.iter().enumerate() {
        for name in &s.assemblies {
            assembly_of.entry(name).or_default().push(m);
        }
    }
    let mut type_of: HashMap<&str, Vec<usize>> = HashMap::new();
    for (m, s) in scanned.iter().enumerate() {
        for name in &s.types {
            type_of.entry(name).or_default().push(m);
        }
    }
    let by_name: HashMap<String, usize> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.to_lowercase(), i))
        .collect();
    let only = |owners: Option<&Vec<usize>>, me: usize| -> Option<usize> {
        match owners?.as_slice() {
            [one] if *one != me && !skip[*one] => Some(*one),
            _ => None,
        }
    };
    let shown = |file: &Path, m: usize| {
        file.strip_prefix(&roots[m])
            .unwrap_or(file)
            .to_string_lossy()
            .into_owned()
    };

    let mut rules: Vec<Inferred> = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut add = |first: usize, then: usize, why: Sentence, code: bool| {
        if seen.insert((first, then)) {
            rules.push(Inferred {
                first,
                then,
                why,
                code,
            });
        }
    };
    for (me, s) in scanned.iter().enumerate() {
        // The game checks an assembly's types as it loads it: what they inherit from must already be
        // loaded. What only their methods use may come later.
        for (name, dll) in &s.uses {
            if let Some(other) = only(assembly_of.get(name.as_str()), me) {
                add(other, me, say!("{} uses its code", shown(dll, me)), true);
            }
        }
        for (target, dll) in &s.patches {
            if let Some(other) = only(type_of.get(target.as_str()), me) {
                add(other, me, say!("{} patches its code", shown(dll, me)), true);
            }
        }
        // The game only takes a parent from the def's own mod or an earlier one.
        for (parent, file) in &s.parents {
            if let Some(other) = only(base_of.get(parent.as_str()), me) {
                add(
                    other,
                    me,
                    say!("{} uses its {} as a parent", shown(file, me), parent),
                    true,
                );
            }
        }
        for (asked, file) in &s.asks_for {
            if let Some(&other) = by_name
                .get(&asked.to_lowercase())
                .filter(|o| **o != me && !skip[**o])
            {
                add(
                    other,
                    me,
                    say!("{} has patches for it", shown(file, me)),
                    false,
                );
            }
        }
        for (def, file) in &s.patched {
            if let Some(other) = only(defined_by.get(def.as_str()), me) {
                add(
                    other,
                    me,
                    say!("{} patches its {}", shown(file, me), def),
                    false,
                );
            }
        }
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn a_mod(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let root = tmp.path().to_path_buf();
        (tmp, root)
    }

    const DEFS: &str = r#"<Defs>
        <ThingDef Name="ChairBase" Abstract="True"><thingClass>Building</thingClass></ThingDef>
        <ThingDef ParentName="ChairBase"><defName>Oak_Chair</defName></ThingDef>
        <ThingDef ParentName = 'BuildingBase'><defName> Oak_Table </defName></ThingDef>
    </Defs>"#;

    const PATCH: &str = r#"<Patch>
        <Operation Class="PatchOperationFindMod">
            <mods><li>Big Furniture</li><li> Other Mod </li></mods>
            <match Class="PatchOperationAdd">
                <xpath>Defs/ThingDef[defName="Big_Bed"]/comps</xpath>
            </match>
        </Operation>
        <Operation Class="PatchOperationReplace">
            <xpath>/Defs/ThingDef[defName = 'Steel' or defName=&quot;Plasteel&quot;]/statBases</xpath>
        </Operation>
        <Operation Class="PatchOperationAdd"><xpath>Defs/RecipeDef[defName[text()="Make_Thing"]]</xpath></Operation>
    </Patch>"#;

    #[test]
    fn defs_and_patches_are_read_as_text() {
        let (_t, root) = a_mod(&[
            ("Defs/Things/chairs.xml", DEFS),
            ("1.6/Patches/p.xml", PATCH),
            ("About/About.xml", "<x Name=\"NotADef\"/>"),
        ]);
        let found = scan(&[root.clone(), root.join("1.6")], &HashSet::new());
        assert_eq!(
            found.defines,
            ["Oak_Chair", "Oak_Table"].map(String::from).into()
        );
        assert_eq!(found.bases, ["ChairBase".to_string()].into());
        let parents: Vec<&str> = found.parents.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(parents, ["BuildingBase"]);
        let mut patched: Vec<&str> = found.patched.iter().map(|(p, _)| p.as_str()).collect();
        patched.sort_unstable();
        assert_eq!(patched, ["Big_Bed", "Make_Thing", "Plasteel", "Steel"]);
        let asked: Vec<&str> = found.asks_for.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(asked, ["Big Furniture", "Other Mod"]);
    }

    #[test]
    fn assemblies_are_read_at_any_depth_of_their_folder() {
        let (_t, root) = a_mod(&[
            ("Assemblies/net10.0/Mine.dll", ""),
            ("Assemblies/Other.dll", ""),
            ("obj/Not.dll", ""),
        ]);
        let found = scan(&[root], &HashSet::new());
        assert_eq!(found.assemblies, ["mine", "other"].map(String::from).into());
    }

    fn scanned(
        defines: &[&str],
        bases: &[&str],
        parents: &[&str],
        patched: &[&str],
        asks: &[&str],
    ) -> Scanned {
        let set = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
        let filed = |list: &[&str]| {
            list.iter()
                .map(|s| (s.to_string(), Path::new("/m/Patches/p.xml").into()))
                .collect()
        };
        Scanned {
            defines: set(defines),
            bases: set(bases),
            parents: filed(parents),
            patched: filed(patched),
            asks_for: filed(asks),
            ..Scanned::default()
        }
    }

    #[test]
    fn a_mod_loads_after_the_one_whose_defs_it_points_at() {
        let mods = [
            scanned(&["Big_Bed"], &["BedBase"], &[], &[], &[]),
            scanned(&[], &[], &["BedBase"], &["Big_Bed", "Big_Bed"], &[]),
            scanned(&[], &[], &[], &[], &["big furniture"]),
        ];
        let names = ["Big Furniture", "Patch", "Compat"].map(String::from);
        let roots = vec![PathBuf::from("/m"); 3];
        let found = infer(
            &mods.iter().collect::<Vec<_>>(),
            &names,
            &[false; 3],
            &roots,
        );
        let pairs: Vec<(usize, usize)> = found.iter().map(|r| (r.first, r.then)).collect();
        assert_eq!(pairs, [(0, 1), (0, 2)]);
        assert_eq!(
            found[0].why.to_string(),
            "Patches/p.xml uses its BedBase as a parent"
        );
        assert_eq!(found[1].why.to_string(), "Patches/p.xml has patches for it");
        assert!(found[0].code && !found[1].code);
    }

    #[test]
    fn a_mod_loads_after_the_one_whose_code_it_uses() {
        let with = |own: &[&str], uses: &[&str]| Scanned {
            assemblies: own.iter().map(|s| s.to_string()).collect(),
            uses: uses
                .iter()
                .map(|s| (s.to_string(), Path::new("/m/Assemblies/Mine.dll").into()))
                .collect(),
            ..Scanned::default()
        };
        let mods = [
            with(&["biglib"], &[]),
            with(&["mine"], &["biglib", "system", "shared"]),
            with(&["shared"], &[]),
            with(&["shared", "other"], &["biglib"]),
        ];
        let names = ["Big Lib", "Mine", "A", "B"].map(String::from);
        let roots = vec![PathBuf::from("/m"); 4];
        let found = infer(
            &mods.iter().collect::<Vec<_>>(),
            &names,
            &[false; 4],
            &roots,
        );
        let pairs: Vec<(usize, usize)> = found.iter().map(|r| (r.first, r.then)).collect();
        assert_eq!(pairs, [(0, 1), (0, 3)]);
        assert_eq!(
            found[0].why.to_string(),
            "Assemblies/Mine.dll uses its code"
        );
        assert!(found.iter().all(|r| r.code));
    }

    fn patching(own: &[&str], targets: &[&str]) -> Scanned {
        Scanned {
            types: own.iter().map(|s| s.to_string()).collect(),
            patches: targets
                .iter()
                .map(|s| (s.to_string(), Path::new("/m/Assemblies/Mine.dll").into()))
                .collect(),
            ..Scanned::default()
        }
    }

    #[test]
    fn a_patch_on_the_type_of_another_mod_orders_after_it_once() {
        let mods = [
            patching(&["Big.Lib.Thing", "Big.Lib.Other"], &["Big.Lib.Other"]),
            patching(&[], &["Big.Lib.Thing", "Verse.Pawn", "Nobody.Knows"]),
            patching(&["Own.Type"], &["Own.Type"]),
        ];
        let mut mods = mods.to_vec();
        mods[0].assemblies.insert("biglib".into());
        mods[1]
            .uses
            .push(("biglib".into(), Path::new("/m/Assemblies/Mine.dll").into()));
        let names = ["Big Lib", "Mine", "Selfish"].map(String::from);
        let roots = vec![PathBuf::from("/m"); 3];
        let borrowed: Vec<&Scanned> = mods.iter().collect();
        let found = infer(&borrowed, &names, &[false; 3], &roots);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].why.to_string(),
            "Assemblies/Mine.dll uses its code"
        );

        mods[1].uses.clear();
        let borrowed: Vec<&Scanned> = mods.iter().collect();
        let found = infer(&borrowed, &names, &[false; 3], &roots);
        let pairs: Vec<(usize, usize)> = found.iter().map(|r| (r.first, r.then)).collect();
        assert_eq!(pairs, [(0, 1)]);
        assert!(found[0].code);
        assert_eq!(
            found[0].why.to_string(),
            "Assemblies/Mine.dll patches its code"
        );
    }

    #[test]
    fn a_patch_on_the_games_own_type_orders_nothing() {
        let mods = [
            patching(&["Verse.Pawn"], &[]),
            patching(&[], &["Verse.Pawn"]),
        ];
        let names = ["Core", "Mine"].map(String::from);
        let roots = vec![PathBuf::from("/m"); 2];
        let borrowed: Vec<&Scanned> = mods.iter().collect();
        assert!(infer(&borrowed, &names, &[true, false], &roots).is_empty());
    }

    #[test]
    fn a_mod_shipping_the_games_own_assemblies_is_not_what_everything_uses() {
        use crate::rimworld::dotnet::build::Builder;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mine = root.join("praise/Assemblies");
        fs::create_dir_all(&mine).unwrap();
        let mut own = Builder::new();
        own.reference("Assembly-CSharp");
        fs::write(mine.join("Praise.dll"), own.finish()).unwrap();
        let mut copied = Builder::new();
        copied.reference("UnityEngine.CoreModule");
        fs::write(mine.join("Assembly-CSharp.dll"), copied.finish()).unwrap();
        let mut unity = Builder::new();
        unity.reference("netstandard");
        fs::write(mine.join("UnityEngine.CoreModule.dll"), unity.finish()).unwrap();
        let mut bundled = Builder::new();
        bundled.reference("netstandard");
        fs::write(mine.join("Newtonsoft.Json.dll"), bundled.finish()).unwrap();
        let other = root.join("other/Assemblies");
        fs::create_dir_all(&other).unwrap();
        let mut theirs = Builder::new();
        theirs.reference("Assembly-CSharp");
        theirs.reference("Newtonsoft.Json");
        fs::write(other.join("Other.dll"), theirs.finish()).unwrap();

        let ships: HashSet<String> = ["assembly-csharp", "unityengine.coremodule"]
            .map(String::from)
            .into();
        let praise = scan(&[root.join("praise")], &ships);
        assert_eq!(
            praise.assemblies,
            ["praise".to_string(), "newtonsoft.json".to_string()].into()
        );
        let blind = scan(&[root.join("praise")], &HashSet::new());
        assert!(blind.assemblies.contains("assembly-csharp"));

        let other = scan(&[root.join("other")], &ships);
        let roots = [root.join("praise"), root.join("other")];
        let found = infer(
            &[&praise, &other],
            &["Praise".to_string(), "Other".to_string()],
            &[false, false],
            &roots,
        );
        let pairs: Vec<(usize, usize)> = found.iter().map(|r| (r.first, r.then)).collect();
        assert_eq!(
            pairs,
            [(0, 1)],
            "only the library it ships orders another mod"
        );
        assert_eq!(
            found[0].why.to_string().replace('\\', "/"),
            "Assemblies/Other.dll uses its code"
        );
    }

    #[test]
    fn nothing_is_inferred_when_more_than_one_mod_could_be_meant_or_it_is_the_game() {
        let mods = [
            scanned(&["Steel", "Shared"], &[], &[], &[], &[]),
            scanned(&["Shared"], &[], &[], &[], &[]),
            scanned(
                &["Mine"],
                &[],
                &[],
                &["Steel", "Shared", "Mine", "Nobody"],
                &[],
            ),
        ];
        let names = ["Core", "Other", "Patch"].map(String::from);
        let roots = vec![PathBuf::from("/m"); 3];
        let borrowed: Vec<&Scanned> = mods.iter().collect();
        assert!(infer(&borrowed, &names, &[true, false, false], &roots).is_empty());
    }

    #[test]
    fn names_of_one_file_share_its_path_once_read_back() {
        let file = |at: &str| Arc::<Path>::from(Path::new(at));
        let found = Scanned {
            patched: vec![
                ("Steel".into(), file("/m/a.xml")),
                ("Wood".into(), file("/m/a.xml")),
                ("Gold".into(), file("/m/b.xml")),
            ],
            ..Scanned::default()
        };
        let kept = serde_json::to_string(&found).unwrap();
        let read: Scanned = serde_json::from_str(&kept).unwrap();
        assert_eq!(read, found);
        assert!(Arc::ptr_eq(&read.patched[0].1, &read.patched[1].1));
    }
}
