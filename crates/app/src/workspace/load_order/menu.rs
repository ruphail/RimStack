use super::details::{Details, FixSaid, NotInstalled};
use super::{LoadOrder, Side};
use crate::App;
use crate::workspace::upkeep::Line;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::list::Row;
use rimstack_core::rimworld::paths::Source;
use rimstack_core::{say, say_n};
use serde::Serialize;

/// The window keeps one handler for each kind (`doers`).
#[derive(Serialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    MoveSelected,
    MoveAcross { active: bool, index: usize },
    OpenFolder { path: String },
    OpenUrl { url: String },
    CopyText { value: String },
    ApplyFix { mod_id: Option<ModId>, fix: FixSaid },
    Subscribe { workshop_id: String },
    CopyToLocal { ids: Vec<ModId>, ask: Ask },
    Redownload { mod_id: ModId, ask: Ask },
    Unsubscribe { ids: Vec<ModId> },
    FindConflicting { kept: Vec<String> },
    UpdateFromGit { mod_id: ModId },
    Freeze { mod_id: ModId },
    FollowUpdates { mod_id: ModId },
    FileUnder { ids: Vec<ModId> },
    PutInSub { ids: Vec<ModId>, tag: String },
    NewSub { ids: Vec<ModId> },
    Trust { ids: Vec<ModId>, yes: bool },
    Bin { mods: Vec<Binning> },
    ToggleSub { active: bool, row: usize },
    RemoveSub { active: bool, row: usize },
}

/// A mod to move to the bin, with what the question names.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Binning {
    pub mod_id: ModId,
    pub name: String,
    pub path: String,
}

#[derive(Serialize)]
pub struct Ask {
    pub title: Sentence,
    pub lines: Vec<Line>,
    pub label: Sentence,
}

fn unset(flag: &bool) -> bool {
    !flag
}

fn empty(icon: &&str) -> bool {
    icon.is_empty()
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Sentence>,
    #[serde(skip_serializing_if = "unset")]
    pub line: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Sentence>,
    #[serde(skip_serializing_if = "empty")]
    pub icon: &'static str,
    #[serde(skip_serializing_if = "unset")]
    pub off: bool,
    #[serde(skip_serializing_if = "unset")]
    pub danger: bool,
    #[serde(flatten)]
    pub action: Option<Action>,
}

impl Entry {
    fn item(text: Sentence, icon: &'static str, action: Action) -> Self {
        Entry {
            text: Some(text),
            icon,
            action: Some(action),
            ..Entry::default()
        }
    }

    fn title(text: Sentence) -> Self {
        Entry {
            title: Some(text),
            ..Entry::default()
        }
    }

    fn off(self, off: bool) -> Self {
        Entry { off, ..self }
    }

    fn danger(self) -> Self {
        Entry {
            danger: true,
            ..self
        }
    }
}

fn separated(groups: Vec<Vec<Entry>>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !entries.is_empty() {
            entries.push(Entry {
                line: true,
                ..Entry::default()
            });
        }
        entries.extend(group);
    }
    entries
}

pub struct Clicked<'a> {
    pub active: bool,
    pub index: usize,
    pub id: Option<ModId>,
    pub selected: &'a [ModId],
    /// A search for the broken mod can be started: none runs already.
    pub searches: bool,
}

struct Subject {
    name: String,
    path: String,
    url: String,
    package_id: String,
    take_off: Option<Sentence>,
    fixes: Vec<FixSaid>,
    resubscribe: Vec<String>,
    workshop: bool,
    workshop_page: String,
    steam_page: String,
    repository: String,
    frozen: String,
    group_choices: Option<Vec<String>>,
    sub: String,
    version_ok: bool,
    offer_trust: bool,
    can_bin: bool,
}

impl Subject {
    fn gone(gone: NotInstalled) -> Self {
        Subject {
            name: gone.name,
            package_id: gone.package_id,
            take_off: Some(gone.take_off),
            fixes: gone.fixes,
            resubscribe: gone.resubscribe,
            ..Subject::unknown()
        }
    }

    fn held(about: Details) -> Self {
        let repository = match about.git {
            true => rimstack_core::sources::git::page(std::path::Path::new(&about.path))
                .unwrap_or_default(),
            false => String::new(),
        };
        Subject {
            name: about.name,
            path: about.path,
            url: about.url,
            package_id: about.package_id,
            workshop: about.workshop,
            workshop_page: about.workshop_page.unwrap_or_default(),
            steam_page: about.steam_page.unwrap_or_default(),
            repository,
            frozen: about.frozen,
            group_choices: Some(about.group_choices),
            sub: about.sub,
            version_ok: about.version_ok,
            offer_trust: about.offer_trust,
            can_bin: about.can_bin,
            ..Subject::unknown()
        }
    }

    fn unknown() -> Self {
        Subject {
            name: String::new(),
            path: String::new(),
            url: String::new(),
            package_id: String::new(),
            take_off: None,
            fixes: Vec::new(),
            resubscribe: Vec::new(),
            workshop: false,
            workshop_page: String::new(),
            steam_page: String::new(),
            repository: String::new(),
            frozen: String::new(),
            group_choices: None,
            sub: String::new(),
            version_ok: false,
            offer_trust: false,
            can_bin: false,
        }
    }
}

impl LoadOrder {
    /// The chosen mods whose version warning the player can set aside; none for fewer than two.
    pub fn version_warned(&self, chosen: &[ModId]) -> Vec<ModId> {
        let list = self.list(Side::Active);
        let warned = |id: &&ModId| {
            let own = list
                .position_of(**id)
                .and_then(|at| self.troubles().get(at));
            own.is_some_and(|own| rimstack_core::mods::describe::warned_for_version(own))
        };
        chosen.iter().filter(warned).copied().collect()
    }

    pub fn row_menu(&mut self, app: &App, at: &Clicked) -> Vec<Entry> {
        let side = Side::of(at.active);
        let subject = match self.not_installed(app, side, at.index) {
            Some(gone) => Subject::gone(gone),
            None => at
                .id
                .map(|id| self.details(app, id))
                .map_or_else(Subject::unknown, Subject::held),
        };
        let many = at.selected.len() > 1;
        let warned = if many {
            self.version_warned(at.selected)
        } else {
            Vec::new()
        };
        let mut groups = vec![self.moving(at, &subject, many)];
        groups.push(self.searching(app, at, many));
        groups.push(Self::opening(app, &subject));
        groups.push(Self::fetching(at, &subject));
        let mut workshop = if subject.workshop {
            Self::workshop(app, at, &subject)
        } else {
            Vec::new()
        };
        if !at.active && !self.previewing() {
            let ids: Vec<_> = if many {
                at.selected.to_vec()
            } else {
                at.id.into_iter().collect()
            };
            let ids: Vec<_> = ids
                .into_iter()
                .filter(|id| app.workshop_id(*id).is_some())
                .collect();
            if !ids.is_empty() {
                let label = if ids.len() == 1 {
                    say!("Unsubscribe…")
                } else {
                    say_n!(
                        ids.len(),
                        "Unsubscribe from {} mod…",
                        "Unsubscribe from {} mods…"
                    )
                };
                workshop.push(Entry::item(label, "minus", Action::Unsubscribe { ids }).danger());
            }
        }
        groups.push(workshop);
        if !subject.repository.is_empty() {
            groups.push(Self::git(at, &subject));
        }
        let tagged = if many {
            self.tagged(at.selected, &subject.sub)
        } else {
            Vec::new()
        };
        groups.push(Self::filing(at, &subject, many, &tagged));
        let bin = if many {
            self.binnable(app, at.selected)
        } else {
            match (subject.can_bin, at.id) {
                (true, Some(mod_id)) => vec![Binning {
                    mod_id,
                    name: subject.name.clone(),
                    path: subject.path.clone(),
                }],
                _ => Vec::new(),
            }
        };
        groups.push(Self::last(at, &subject, many, &warned, bin));
        separated(groups)
    }

    fn moving(&self, at: &Clicked, subject: &Subject, many: bool) -> Vec<Entry> {
        let count = at.selected.len();
        let text = subject
            .take_off
            .clone()
            .unwrap_or_else(|| match (many, at.active) {
                (true, true) => say_n!(count, "Deactivate {} mod", "Deactivate {} mods"),
                (true, false) => say_n!(count, "Activate {} mod", "Activate {} mods"),
                (false, true) => say!("Deactivate"),
                (false, false) => say!("Activate"),
            });
        let action = if many {
            Action::MoveSelected
        } else {
            Action::MoveAcross {
                active: at.active,
                index: at.index,
            }
        };
        let icon = if at.active { "minus" } else { "plus" };
        vec![Entry::item(text, icon, action).off(self.previewing())]
    }

    fn searching(&self, app: &App, at: &Clicked, many: bool) -> Vec<Entry> {
        if !at.active || !at.searches || self.previewing() {
            return Vec::new();
        }
        let ids = if many {
            at.selected.to_vec()
        } else {
            at.id.into_iter().collect()
        };
        let kept = self.suspectable(app, &ids);
        let text = match kept.len() {
            0 => return Vec::new(),
            1 => say!("Find what conflicts with this mod"),
            count => say_n!(
                count,
                "Find what conflicts with {} mod",
                "Find what conflicts with {} mods"
            ),
        };
        vec![Entry::item(
            text,
            "search",
            Action::FindConflicting { kept },
        )]
    }

    /// The ids the load order writes for the chosen active mods, less the game's own.
    fn suspectable(&self, app: &App, chosen: &[ModId]) -> Vec<String> {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return Vec::new();
        };
        let list = self.list(Side::Active);
        chosen
            .iter()
            .filter(|id| {
                library
                    .get(**id)
                    .is_some_and(|m| m.source != Source::Official)
            })
            .filter_map(|id| Some(list.mods()[list.position_of(*id)?].id.clone()))
            .collect()
    }

    fn opening(app: &App, subject: &Subject) -> Vec<Entry> {
        let mut group = Vec::new();
        if !subject.path.is_empty() {
            let action = Action::OpenFolder {
                path: subject.path.clone(),
            };
            group.push(Entry::item(say!("Open folder"), "folder-open", action));
        }
        if !subject.url.is_empty() {
            let action = Action::OpenUrl {
                url: app.page_address(&subject.url),
            };
            group.push(Entry::item(say!("Mod page"), "link", action));
        }
        let copy = |value: &str| Action::CopyText {
            value: value.to_string(),
        };
        group.push(Entry::item(say!("Copy name"), "copy", copy(&subject.name)));
        if !subject.package_id.is_empty() {
            let text = say!("Copy package ID");
            group.push(Entry::item(text, "copy", copy(&subject.package_id)));
        }
        group
    }

    fn fetching(at: &Clicked, subject: &Subject) -> Vec<Entry> {
        let mut group = Vec::new();
        for fix in &subject.fixes {
            let action = Action::ApplyFix {
                mod_id: at.id,
                fix: fix.clone(),
            };
            group.push(Entry::item(
                Sentence::named(fix.label),
                "external-link",
                action,
            ));
        }
        for workshop_id in &subject.resubscribe {
            let action = Action::Subscribe {
                workshop_id: workshop_id.clone(),
            };
            group.push(Entry::item(say!("Subscribe again"), "download", action));
        }
        group
    }

    fn workshop(app: &App, at: &Clicked, subject: &Subject) -> Vec<Entry> {
        let page = subject.workshop_page.clone();
        let open = |url: &str| Action::OpenUrl {
            url: url.to_string(),
        };
        let copy = app.copy_offer(at.selected);
        let copying = copy.ids.is_empty();
        let ask = Ask {
            title: copy.title,
            lines: copy.lines,
            label: say!("Copy"),
        };
        let mut group = vec![
            Entry::title(say!("Steam Workshop")),
            Entry::item(
                say!("Open in Steam"),
                "external-link",
                open(&subject.steam_page),
            ),
            Entry::item(say!("Open in browser"), "external-link", open(&page)),
            Entry::item(
                say!("Copy link"),
                "copy",
                Action::CopyText {
                    value: page.clone(),
                },
            ),
            Entry::item(
                say!("Copy to Mods folder…"),
                "copy",
                Action::CopyToLocal { ids: copy.ids, ask },
            )
            .off(copying),
        ];
        if let Some(id) = at.id
            && app.steamcmd().is_some()
        {
            let ask = Ask {
                title: say!("Download {} again", subject.name),
                lines: vec![
                    Line::Said(say!(
                        "SteamCMD will replace this folder with a fresh download."
                    )),
                    Line::Path {
                        path: subject.path.clone(),
                    },
                ],
                label: say!("Download"),
            };
            let action = Action::Redownload { mod_id: id, ask };
            group.push(Entry::item(
                say!("Download again with SteamCMD…"),
                "download",
                action,
            ));
        }
        group
    }

    fn git(at: &Clicked, subject: &Subject) -> Vec<Entry> {
        let Some(id) = at.id else {
            return Vec::new();
        };
        let repository = Action::OpenUrl {
            url: subject.repository.clone(),
        };
        let mut group = vec![
            Entry::title(say!("Git")),
            Entry::item(say!("Repository"), "link", repository),
        ];
        let (update, freeze, follow) = (
            Action::UpdateFromGit { mod_id: id },
            Action::Freeze { mod_id: id },
            Action::FollowUpdates { mod_id: id },
        );
        if !subject.frozen.is_empty() {
            group.push(Entry::item(say!("Unfreeze"), "play", follow));
            return group;
        }
        group.push(Entry::item(say!("Update"), "download", update));
        if !subject.workshop {
            group.push(Entry::item(say!("Freeze at this commit"), "pause", freeze));
        }
        group
    }

    /// The chosen mods whose first tag is `tag`.
    fn tagged(&self, chosen: &[ModId], tag: &str) -> Vec<ModId> {
        let listed = |id: &&ModId| {
            [Side::Active, Side::Inactive].into_iter().any(|side| {
                let mods = self.list(side).mods();
                mods.iter()
                    .any(|m| m.installed == Some(**id) && m.tags.first().is_some_and(|t| t == tag))
            })
        };
        chosen.iter().filter(listed).copied().collect()
    }

    /// The chosen mods that can be moved to the bin: not the game's own, not in the active list.
    fn binnable(&self, app: &App, chosen: &[ModId]) -> Vec<Binning> {
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return Vec::new();
        };
        chosen
            .iter()
            .filter(|id| self.active.position_of(**id).is_none())
            .filter_map(|id| Some((*id, library.get(*id)?)))
            .filter(|(_, m)| m.source != Source::Official)
            .map(|(mod_id, m)| Binning {
                mod_id,
                name: m.display_name().to_string(),
                path: m.path.to_string_lossy().into_owned(),
            })
            .collect()
    }

    /// For several mods, `tagged` are those under the clicked mod's own tag.
    fn filing(at: &Clicked, subject: &Subject, many: bool, tagged: &[ModId]) -> Vec<Entry> {
        let (Some(id), Some(choices)) = (at.id, &subject.group_choices) else {
            return Vec::new();
        };
        let ids = if many { at.selected.to_vec() } else { vec![id] };
        let own = Some(&subject.sub).filter(|sub| many && !sub.is_empty());
        let file_under = Action::FileUnder { ids: ids.clone() };
        let mut group = vec![
            Entry::item(say!("Category…"), "folder-open", file_under),
            Entry::title(say!("Group by tag")),
        ];
        for tag in own.into_iter().chain(choices) {
            let action = Action::PutInSub {
                ids: ids.clone(),
                tag: tag.clone(),
            };
            group.push(Entry::item(say!("Group under {}", tag), "", action));
        }
        group.push(Entry::item(
            say!("New tag…"),
            "plus",
            Action::NewSub { ids: ids.clone() },
        ));
        if !subject.sub.is_empty() {
            let action = Action::PutInSub {
                ids: if many { tagged.to_vec() } else { ids },
                tag: String::new(),
            };
            group.push(Entry::item(
                say!("Remove the tag {}", subject.sub),
                "",
                action,
            ));
        }
        group
    }

    fn last(
        at: &Clicked,
        subject: &Subject,
        many: bool,
        warned: &[ModId],
        bin: Vec<Binning>,
    ) -> Vec<Entry> {
        let mut group = Vec::new();
        let trust = |ids: Vec<ModId>, yes| Action::Trust { ids, yes };
        let one = at.id.into_iter().collect::<Vec<_>>();
        if many && !warned.is_empty() {
            group.push(Entry::item(
                say_n!(
                    warned.len(),
                    "Ignore version mismatch for {} mod",
                    "Ignore version mismatch for {} mods"
                ),
                "check",
                trust(warned.to_vec(), true),
            ));
        } else if many && subject.version_ok {
            group.push(Entry::item(
                say_n!(
                    at.selected.len(),
                    "Restore version warning for {} mod",
                    "Restore version warnings for {} mods"
                ),
                "",
                trust(at.selected.to_vec(), false),
            ));
        } else if subject.version_ok {
            let text = say!("Show version warning again");
            group.push(Entry::item(text, "", trust(one, false)));
        } else if subject.offer_trust {
            let text = say!("Ignore version mismatch");
            group.push(Entry::item(text, "check", trust(one, true)));
        }
        if !bin.is_empty() {
            let text = if many {
                say_n!(
                    bin.len(),
                    "Move {} mod to the bin…",
                    "Move {} mods to the bin…"
                )
            } else {
                say!("Move to the bin…")
            };
            group.push(Entry::item(text, "trash-2", Action::Bin { mods: bin }).danger());
        }
        group
    }

    pub fn sub_menu(&self, active: bool, row: usize) -> Vec<Entry> {
        let Some(Row::Sub { collapsed, .. }) = self.list(Side::of(active)).rows().get(row) else {
            return Vec::new();
        };
        let fold = if *collapsed {
            say!("Expand group")
        } else {
            say!("Collapse group")
        };
        vec![
            Entry::item(fold, "", Action::ToggleSub { active, row }),
            Entry::item(
                say!("Remove tag from selected mods"),
                "x",
                Action::RemoveSub { active, row },
            ),
        ]
    }
}

#[cfg(test)]
mod tests;
