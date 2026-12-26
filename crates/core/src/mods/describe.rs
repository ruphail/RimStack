use crate::base::sentence::Sentence;
use crate::base::translate::named;
use crate::mods::checks::{self, Problem};
use crate::mods::details;
use crate::mods::library::{Installed, Library};
use crate::mods::list::Mod;
use crate::mods::rules::{Kind, Rule};
use crate::rimworld::code::{Aim, Facts};
use crate::rimworld::game::When;
use crate::rimworld::paths::Source;
use crate::rimworld::workshopdb::Names;
use crate::say;
use crate::say_n;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub error: bool,
    pub words: Sentence,
    pub short: Sentence,
    pub fix: Fix,
    /// What `Note::ignored` holds to ignore it; empty for a game version, which has `Fix::Trust`.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fix {
    None,
    Activate(String),
    Subscribe(String),
    Search(String),
    Deactivate(usize),
    /// The later place of a mod active twice.
    Repeated(usize),
    Trust,
    Sort,
}

pub fn warned_for_version(own: &[Trouble]) -> bool {
    own.iter().any(|t| t.fix == Fix::Trust)
}

impl Fix {
    pub fn brings_a_mod(&self) -> bool {
        matches!(self, Fix::Activate(_) | Fix::Subscribe(_) | Fix::Search(_))
    }

    pub fn action(&self) -> &'static str {
        match self {
            Fix::None => "",
            Fix::Activate(_) => "activate",
            Fix::Subscribe(_) => "subscribe",
            Fix::Search(_) => "search",
            Fix::Deactivate(_) | Fix::Repeated(_) => "deactivate",
            Fix::Trust => "trust",
            Fix::Sort => "sort",
        }
    }

    pub fn target(&self) -> String {
        match self {
            Fix::None | Fix::Trust | Fix::Sort => String::new(),
            Fix::Activate(id) | Fix::Subscribe(id) | Fix::Search(id) => id.clone(),
            Fix::Deactivate(at) | Fix::Repeated(at) => at.to_string(),
        }
    }

    pub fn page(&self) -> Option<String> {
        let Fix::Search(id) = self else {
            return None;
        };
        let text: String = id
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        Some(format!(
            "https://steamcommunity.com/workshop/browse/?appid={}&searchtext={text}",
            crate::rimworld::paths::APP_ID
        ))
    }

    pub fn label(&self) -> &'static str {
        match self {
            Fix::None => "",
            Fix::Activate(_) => named("Activate it"),
            Fix::Subscribe(_) => named("Workshop page"),
            Fix::Search(_) => named("Search the Workshop"),
            Fix::Deactivate(_) => named("Deactivate the other"),
            Fix::Repeated(_) => named("Remove the second"),
            Fix::Trust => named("Ignore"),
            Fix::Sort => named("Sort"),
        }
    }

    pub fn group(&self) -> &'static str {
        match self {
            Fix::None => named("Other"),
            Fix::Activate(_) => named("Inactive dependencies"),
            Fix::Subscribe(_) | Fix::Search(_) => named("Missing dependencies"),
            Fix::Deactivate(_) => named("Incompatible"),
            Fix::Repeated(_) => named("Active twice"),
            Fix::Trust => named("Made for another game version"),
            Fix::Sort => named("In the wrong order"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub needed: Vec<String>,
    pub version_only: usize,
    pub other_warnings: usize,
}

pub fn tally(troubles: &[Vec<Trouble>]) -> Tally {
    let mut tally = Tally::default();
    for own in troubles {
        for trouble in own {
            match &trouble.fix {
                Fix::Activate(id) if !tally.needed.contains(id) => tally.needed.push(id.clone()),
                Fix::Trust => tally.version_only += 1,
                _ => {}
            }
        }
        let other = |t: &Trouble| !t.error && t.fix != Fix::Trust;
        tally.other_warnings += usize::from(own.iter().any(other));
    }
    tally
}

#[derive(Debug, Clone, Copy)]
pub enum Versions<'a> {
    CheckedBut(&'a HashSet<String>),
    Ignored,
}

impl Versions<'_> {
    fn trusts(self, package_id: &str) -> bool {
        match self {
            Versions::CheckedBut(trusted) => {
                trusted.contains(&crate::rimworld::id::fold(package_id))
            }
            Versions::Ignored => true,
        }
    }
}

// The game's own parts are of the game's version whatever they list: a test build
// ships expansions that still name the last one.
fn official(library: &Library, m: &Mod) -> bool {
    let installed = m.installed.and_then(|i| library.get(i));
    installed.is_some_and(|i| i.source == Source::Official)
}

/// The newest version listed by each mod `troubles` warns of as made for another game version.
pub fn outdated(library: &Library, mods: &[Mod], versions: Versions) -> Vec<Option<String>> {
    let abouts = library.abouts(mods);
    let found = checks::check(&abouts, &library.game_version, |key| library.name_of(key));
    let each = found.into_iter().zip(&abouts).zip(mods);
    each.map(|((problems, about), m)| {
        let supports = problems.into_iter().find_map(|p| match p {
            Problem::GameVersion { supports } => Some(supports),
            _ => None,
        })?;
        let excused = official(library, m) || about.is_some_and(|a| versions.trusts(&a.package_id));
        let newest = details::newest(&supports).map(String::from);
        newest.filter(|_| !excused)
    })
    .collect()
}

pub fn version_ignored(library: &Library, mods: &[Mod], versions: Versions) -> Vec<bool> {
    let abouts = library.abouts(mods);
    let found = checks::check(&abouts, &library.game_version, |key| library.name_of(key));
    let trusted = |package_id: &str| versions.trusts(package_id);
    let mismatch = |problems: &Vec<Problem>| {
        let version = |p: &Problem| matches!(p, Problem::GameVersion { .. });
        problems.iter().any(version)
    };
    let each = found.iter().zip(&abouts);
    each.map(|(problems, about)| {
        mismatch(problems) && about.is_some_and(|a| trusted(&a.package_id))
    })
    .collect()
}

pub fn missing(workshop: &Names, id: &str) -> (String, Fix) {
    match workshop.get(&crate::rimworld::id::fold(id)) {
        Some(item) => (item.name.clone(), Fix::Subscribe(item.workshop_id.clone())),
        None => (id.to_string(), Fix::Search(id.to_string())),
    }
}

/// A mod's Workshop id to the id of the one said to replace it.
pub type Replaced<'a> = HashMap<&'a str, &'a str>;

/// The active mod in the place of the one `dependency` names: said to replace it, or a fork,
/// known by shipping the very same assemblies.
fn stand_in<'a>(
    library: &Library,
    mods: &'a [Mod],
    workshop: &Names,
    replaced: &Replaced,
    dependency: &str,
) -> Option<&'a Mod> {
    let key = crate::rimworld::id::split_steam(dependency).0;
    let copies = || {
        let own = library.installed.iter();
        own.filter(|m| m.key().is_some_and(|k| k == key))
    };
    let new: Vec<&str> = copies()
        .filter(|m| m.source == Source::Workshop)
        .map(|m| m.folder.as_str())
        .chain(workshop.get(&key).map(|item| item.workshop_id.as_str()))
        .filter_map(|old| replaced.get(old).copied())
        .collect();
    let forked = |m: &Installed| {
        let mut same = copies().filter(|c| !c.assemblies.is_empty());
        same.any(|c| c.assemblies == m.assemblies)
    };
    mods.iter().find(|m| {
        let active = m.installed.and_then(|i| library.get(i));
        active.is_some_and(|a| {
            let replaces = a.source == Source::Workshop && new.contains(&a.folder.as_str());
            replaces || forked(a)
        })
    })
}

/// Each mod active twice with the place it is at again; a mod there three times is twice in this.
fn repeated(library: &Library, mods: &[Mod]) -> Vec<(usize, usize)> {
    let mut last: HashMap<String, usize> = HashMap::new();
    let key = |m: &Mod| {
        let installed = m.installed.and_then(|i| library.get(i));
        installed
            .and_then(Installed::key)
            .unwrap_or_else(|| crate::rimworld::id::split_steam(&m.id).0)
    };
    let places = mods.iter().enumerate();
    places
        .filter_map(|(at, m)| Some((last.insert(key(m), at)?, at)))
        .collect()
}

/// The other mod of each active one's package id in the same place: the game writes both the same
/// way in its list, and loads whichever it meets first.
fn namesakes<'a>(library: &'a Library, mods: &[Mod]) -> Vec<(usize, &'a Installed)> {
    let mut alike: HashMap<(String, Source), Vec<&Installed>> = HashMap::new();
    for m in &library.installed {
        if let Some(key) = m.key() {
            alike.entry((key, m.source)).or_default().push(m);
        }
    }
    let other = |m: &Mod| {
        let own = library.get(m.installed?)?;
        let same = alike.get(&(own.key()?, own.source))?;
        same.iter().find(|other| other.path != own.path).copied()
    };
    let places = mods.iter().enumerate();
    places.filter_map(|(at, m)| Some((at, other(m)?))).collect()
}

pub fn troubles(
    library: &Library,
    mods: &[Mod],
    versions: Versions,
    workshop: &Names,
    replaced: &Replaced,
) -> Vec<Vec<Trouble>> {
    let abouts = library.abouts(mods);
    let mut found = checks::check(&abouts, &library.game_version, |key| library.name_of(key));
    for ((problems, about), m) in found.iter_mut().zip(&abouts).zip(mods) {
        if official(library, m) || about.is_some_and(|a| versions.trusts(&a.package_id)) {
            problems.retain(|p| !matches!(p, Problem::GameVersion { .. }));
        }
    }
    let missing = |id: &str| missing(workshop, id);
    let in_words = |problem: Problem| -> Trouble {
        let key = match &problem {
            Problem::Requires { id, .. } => {
                format!(
                    "needs:{}",
                    crate::rimworld::id::fold(&crate::rimworld::id::split_steam(id).0)
                )
            }
            Problem::Incompatible { with } => {
                format!("not-with:{}", crate::rimworld::id::fold(&mods[*with].id))
            }
            Problem::GameVersion { .. } => String::new(),
        };
        let instead = match &problem {
            Problem::Requires { id, .. } => stand_in(library, mods, workshop, replaced, id),
            _ => None,
        };
        let (words, short, fix) = match &problem {
            Problem::Requires { id, name } if instead.is_some() => {
                let name = name.clone().unwrap_or_else(|| missing(id).0);
                let other = instead.map(|m| m.name.as_str()).unwrap_or_default();
                (
                    say!("Requires {}. {} is active instead.", name, other),
                    say!("Uses {}", other),
                    Fix::None,
                )
            }
            Problem::Requires {
                id,
                name: Some(name),
            } => (
                say!("Requires {} (inactive)", name),
                say!("Needs {}", name),
                Fix::Activate(crate::rimworld::id::fold(
                    &crate::rimworld::id::split_steam(id).0,
                )),
            ),
            Problem::Requires { id, name: None } => {
                let (name, fix) = missing(id);
                (
                    say!("Requires {} (not installed)", name),
                    say!("Missing {}", name),
                    fix,
                )
            }
            Problem::Incompatible { with } => (
                say!("Incompatible with {}.", mods[*with].name),
                say!("Not with {}", mods[*with].name),
                Fix::Deactivate(*with),
            ),
            Problem::GameVersion { supports } => (
                say!(
                    "Made for RimWorld {}. Installed version is {}. The mod may still work.",
                    supports.join(", "),
                    library.game_version
                ),
                say!("Made for {}", details::newest(supports).unwrap_or_default()),
                Fix::Trust,
            ),
        };
        Trouble {
            error: problem.is_error() && instead.is_none(),
            words,
            short,
            fix,
            key,
        }
    };
    let mut all: Vec<Vec<Trouble>> = found
        .into_iter()
        .map(|problems| problems.into_iter().map(in_words).collect())
        .collect();
    for broken in crate::mods::rules::among(&abouts, &library.game_version)
        .into_iter()
        .filter(Rule::broken)
    {
        let Some(by) = broken.declared_by() else {
            continue;
        };
        let after = by == broken.then;
        let other = if after { broken.first } else { broken.then };
        let key = format!("order:{}", crate::rimworld::id::fold(&mods[other].id));
        if all[by].iter().any(|t| t.key == key) {
            continue;
        }
        let name = &mods[other].name;
        let (words, short) = match after {
            true => (
                say!("Must load after {}.", name),
                say!("Load after {}", name),
            ),
            false => (
                say!("Must load before {}.", name),
                say!("Load before {}", name),
            ),
        };
        all[by].push(Trouble {
            error: false,
            words,
            short,
            fix: Fix::Sort,
            key,
        });
    }
    for (at, other) in namesakes(library, mods) {
        let name = other.display_name();
        all[at].push(Trouble {
            error: false,
            words: say!(
                "Same package ID as {}. RimWorld loads only one of them: uninstall the one you don't want.",
                name
            ),
            short: say!("Same ID as {}", name),
            fix: Fix::None,
            key: "same-id".to_string(),
        });
    }
    for (first, second) in repeated(library, mods) {
        if mods[first].installed == mods[second].installed {
            all[second].clear();
        }
        let twice = Trouble {
            error: true,
            words: match mods[first].name == mods[second].name {
                true => say!("Active twice"),
                false => say!("Has the same package ID as {}.", mods[second].name),
            },
            short: say!("Active twice"),
            fix: Fix::Repeated(second),
            key: "twice".to_string(),
        };
        all[first].insert(0, twice);
    }
    for (m, own) in mods.iter().zip(&mut all) {
        if m.installed.is_none() {
            own.push(Trouble {
                error: true,
                words: say!("On the list, but not installed."),
                short: say!("Not installed"),
                fix: missing(&m.id).1,
                key: "missing".to_string(),
            });
        }
    }
    all
}

/// Takes out the problems ignored, by folded package id; an incompatibility ignored on
/// either side is gone from both.
pub fn without_ignored(
    all: &mut [Vec<Trouble>],
    mods: &[Mod],
    ignored: &HashMap<String, HashSet<String>>,
) {
    let folded: Vec<String> = mods
        .iter()
        .map(|m| crate::rimworld::id::fold(&m.id))
        .collect();
    let ignores = |at: usize, key: &str| {
        ignored
            .get(&folded[at])
            .is_some_and(|keys| keys.contains(key))
    };
    for (me, own) in all.iter_mut().enumerate() {
        own.retain(|t| {
            let other_side = match t.fix {
                Fix::Deactivate(with) => ignores(with, &format!("not-with:{}", folded[me])),
                _ => false,
            };
            t.key.is_empty() || !(ignores(me, &t.key) || other_side)
        });
    }
}

pub fn code(facts: &Facts) -> Vec<Sentence> {
    if facts.types == 0 {
        return Vec::new();
    }
    let some = |count: usize, said: Sentence| (count > 0).then_some(said);
    let with = |counted: Sentence, each: [Option<Sentence>; 3]| {
        let each: Vec<Sentence> = each.into_iter().flatten().collect();
        match each.is_empty() {
            true => counted,
            false => say!("{}: {}", counted.inside(), Sentence::listed(each).inside()),
        }
    };
    let types = [
        some(facts.drawing, say!("{} drawing", facts.drawing)),
        some(facts.adding, say!("{} adding to the game", facts.adding)),
        None,
    ];
    let mut parts = vec![with(say_n!(facts.types, "{} type", "{} types"), types)];
    if facts.patches > 0 {
        let aimed = [
            some(facts.on_playing, say!("{} while playing", facts.on_playing)),
            some(
                facts.on_interface,
                say!("{} on the interface", facts.on_interface),
            ),
            some(facts.on_loading, say!("{} on loading", facts.on_loading)),
        ];
        let patched = say_n!(facts.patches, "{} patched method", "{} patched methods");
        parts.push(with(patched, aimed));
    }
    parts
}

pub fn also_patching(mine: &[Aim], others: &[(&str, &[Aim])]) -> Vec<Vec<String>> {
    let same =
        |a: &Aim, b: &Aim| !a.target.is_empty() && a.target == b.target && a.method == b.method;
    let patching = |aim: &Aim| {
        let has_it = |(_, theirs): &&(&str, &[Aim])| theirs.iter().any(|t| same(t, aim));
        others
            .iter()
            .filter(has_it)
            .map(|(name, _)| name.to_string())
            .collect()
    };
    mine.iter().map(patching).collect()
}

pub fn aims(aims: &[Aim], also: &[Vec<String>], most: usize) -> Vec<(Sentence, Sentence)> {
    let note = |aim: &Aim, others: &[String]| {
        let when = match aim.when {
            Some(When::Playing) => Some(say!("while playing")),
            Some(When::Interface) => Some(say!("interface")),
            Some(When::Loading) => Some(say!("loading")),
            None => None,
        };
        // Harmony's own names for what a patch does: not put in words.
        let does = [
            (aim.does.prefix, "prefix"),
            (aim.does.postfix, "postfix"),
            (aim.does.transpiler, "transpiler"),
            (aim.does.finalizer, "finalizer"),
        ];
        let does = does.iter().filter(|d| d.0).map(|d| Sentence::from(d.1));
        let said = Sentence::listed(when.into_iter().chain(does).collect());
        match others.is_empty() {
            true => said,
            false => {
                let others = Sentence::listed(others.iter().map(|o| o.as_str().into()).collect());
                say!("{}; also {}", said.inside(), others.inside())
            }
        }
    };
    let none = Vec::new();
    let others = |at: usize| also.get(at).unwrap_or(&none);
    let mut order: Vec<usize> = (0..aims.len()).collect();
    order.sort_by_key(|&at| others(at).is_empty());
    let mut lines: Vec<(Sentence, Sentence)> = order
        .iter()
        .take(most)
        .map(|&at| {
            let aim = &aims[at];
            let name = match aim.target.is_empty() {
                true => say!("Target named in code"),
                false => Sentence::Plain(format!("{}.{}", aim.target, aim.method)),
            };
            (name, note(aim, others(at)))
        })
        .collect();
    if aims.len() > most {
        lines.push((
            say!("{} more", aims.len() - most),
            Sentence::listed(Vec::new()),
        ));
    }
    lines
}

pub fn rule(rule: &Rule, mods: &[Mod]) -> Sentence {
    let Some(by) = rule.declared_by() else {
        let (first, then) = (&mods[rule.first].name, &mods[rule.then].name);
        return match rule.kind {
            Kind::Yours => say!("your rule puts {} before {}", first, then),
            _ => say!("the community rules put {} before {}", first, then),
        };
    };
    let other = if by == rule.first {
        rule.then
    } else {
        rule.first
    };
    let (by, other) = (&mods[by].name, &mods[other].name);
    match rule.kind {
        Kind::Requires => say!("{} requires {}", by, other),
        Kind::LoadAfter | Kind::ForceLoadAfter => say!("{} asks to load after {}", by, other),
        _ => say!("{} asks to load before {}", by, other),
    }
}

#[cfg(test)]
mod tests;
