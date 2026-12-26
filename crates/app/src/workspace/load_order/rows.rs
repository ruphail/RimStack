//! The view reads these as published, never the state behind them.

use super::{LoadOrder, Side, side_index};
use crate::App;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::base::{elapsed, sizes};
use rimstack_core::mods::describe::{Fix, Trouble};
use rimstack_core::mods::library::{Installed, Library, ModId};
use rimstack_core::mods::list::{Category, Mod, Row, SortKey};
use rimstack_core::rimworld::paths::Source;
use rimstack_core::say;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowKey {
    Header(Category, usize),
    Sub(Category, String, usize),
    /// By its folder, the same over a rescan, which gives every mod a new `ModId`.
    Installed(std::path::PathBuf, usize),
    Missing(String, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    #[default]
    None,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    #[default]
    Workshop,
    Local,
    Git,
    Game,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Away {
    pub own: Category,
    pub short: Sentence,
    pub why: Sentence,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    pub key: RowKey,
    pub is_header: bool,
    pub is_sub: bool,
    /// Index in the underlying list, including rows hidden while Steam removes them.
    pub list_row: usize,
    pub again: bool,
    pub name: Sentence,
    pub author: String,
    pub version: String,
    /// 0 for a heading.
    pub number: usize,
    pub count: usize,
    pub collapsed: bool,
    pub category: Category,
    /// Where a rule keeps it out of its own category, under headings only.
    pub away: Option<Away>,
    pub mod_index: Option<usize>,
    /// None for a heading or a mod that is not installed.
    pub mod_id: Option<ModId>,
    /// Where Sort moves the mod from, numbered from 1; None when it stays.
    pub moved_from: Option<usize>,
    pub trouble: Level,
    pub trouble_text: Sentence,
    pub tags: String,
    pub local: bool,
    pub picture: String,
    pub load_time: String,
    /// Against the slowest mod, from 0 to 1.
    pub load_part: f64,
    pub version_ignored: bool,
    pub outdated: bool,
    /// Empty when not outdated.
    pub made_for: String,
    pub fresh: bool,
    pub source: Origin,
    pub why_moved: Sentence,
    pub group_size: usize,
    pub twin: bool,
    /// The value the list is ordered by; empty by name or by the list's own order.
    pub ordered_by: Sentence,
    /// Empty in the inactive list and without a time from Steam.
    pub updated_ago: Sentence,
    /// Empty in the inactive list and where the system does not record when a folder was made.
    pub downloaded_ago: Sentence,
    /// Empty in the inactive list and for a mod not saved in the load order yet.
    pub activated_ago: Sentence,
    /// The three times above as `elapsed::ago_short` words them.
    pub updated_short: Sentence,
    pub downloaded_short: Sentence,
    pub activated_short: Sentence,
    /// As `elapsed::ago_shortest` words them.
    pub updated_shortest: Sentence,
    pub downloaded_shortest: Sentence,
    pub activated_shortest: Sentence,
    /// Empty in the inactive list and without a size from Steam.
    pub size_text: Sentence,
    pub accessible_name: Sentence,
    /// Whether the mod took long enough to load for its time to stand out.
    pub slow_load: bool,
    pub version_line: Sentence,
}

impl RowView {
    fn heading_name(&self) -> Sentence {
        Sentence::listed(vec![self.name.clone(), Sentence::Number(self.count as i64)])
    }

    fn heading(key: RowKey, name: Sentence, category: Category) -> Self {
        Self {
            key,
            is_header: true,
            is_sub: false,
            list_row: 0,
            again: false,
            name,
            author: String::new(),
            version: String::new(),
            number: 0,
            count: 0,
            collapsed: false,
            category,
            away: None,
            mod_index: None,
            mod_id: None,
            moved_from: None,
            trouble: Level::None,
            trouble_text: Sentence::default(),
            tags: String::new(),
            local: false,
            picture: String::new(),
            load_time: String::new(),
            load_part: 0.0,
            version_ignored: false,
            outdated: false,
            made_for: String::new(),
            fresh: false,
            source: Origin::Workshop,
            why_moved: Sentence::default(),
            group_size: 0,
            twin: false,
            ordered_by: Sentence::default(),
            updated_ago: Sentence::default(),
            downloaded_ago: Sentence::default(),
            activated_ago: Sentence::default(),
            updated_short: Sentence::default(),
            downloaded_short: Sentence::default(),
            activated_short: Sentence::default(),
            updated_shortest: Sentence::default(),
            downloaded_shortest: Sentence::default(),
            activated_shortest: Sentence::default(),
            size_text: Sentence::default(),
            accessible_name: Sentence::default(),
            slow_load: false,
            version_line: Sentence::default(),
        }
    }
}

struct Around<'a> {
    library: Option<&'a Library>,
    fresh: std::collections::HashSet<ModId>,
    now: u64,
}

/// A game version trusted aside counts as no trouble.
pub(super) fn trouble_level(own: &[Trouble]) -> Level {
    let shown = own.iter().filter(|t| t.fix != Fix::Trust);
    shown
        .map(|t| {
            if t.error {
                Level::Error
            } else {
                Level::Warning
            }
        })
        .max()
        .unwrap_or_default()
}

const SLOW_LOAD: std::time::Duration = std::time::Duration::from_millis(100);

pub(super) fn load_time_text(m: &Mod) -> String {
    use rimstack_core::rimworld::startup::{MICROS_IN_MS, said_micros};
    let took = m.load_micros.filter(|micros| *micros >= MICROS_IN_MS);
    took.map(said_micros).unwrap_or_default()
}

fn ago(at: Option<u64>, now: u64) -> Sentence {
    let ago = |at| elapsed::ago(now.saturating_sub(at));
    at.map(ago).unwrap_or_default()
}

fn ago_shortest(at: Option<u64>, now: u64) -> Sentence {
    let ago = |at| elapsed::ago_shortest(now.saturating_sub(at));
    at.map(ago).unwrap_or_default()
}

fn ago_short(at: Option<u64>, now: u64) -> Sentence {
    let ago = |at| elapsed::ago_short(now.saturating_sub(at));
    at.map(ago).unwrap_or_default()
}

fn source_word(source: Origin) -> Sentence {
    match source {
        Origin::Git => say!("Git"),
        Origin::Local => say!("local"),
        Origin::Workshop | Origin::Game => say!("Workshop"),
    }
}

fn size_text(m: &Mod) -> Sentence {
    m.size.map(sizes::of_bytes).unwrap_or_default()
}

impl LoadOrder {
    fn ordered_by(&self, m: &Mod, side: Side, now: u64) -> Sentence {
        let Some((key, _)) = self.order_of(side) else {
            return Sentence::default();
        };
        let plain = |text: &str| Sentence::Plain(text.to_string());
        match key {
            SortKey::Updated => ago(m.updated, now),
            SortKey::Downloaded => ago(m.downloaded, now),
            SortKey::Activated => ago(m.activated, now),
            SortKey::Size => size_text(m),
            SortKey::PackageId => plain(&m.id),
            SortKey::Author => plain(&m.author),
            SortKey::Version => plain(&m.version),
            SortKey::Group | SortKey::Name | SortKey::Load => Sentence::default(),
        }
    }
}

fn key_of(installed: Option<&Installed>, m: &Mod, nth: &mut impl FnMut(RowKey) -> usize) -> RowKey {
    match installed {
        Some(i) => RowKey::Installed(i.path.clone(), nth(RowKey::Installed(i.path.clone(), 0))),
        None => RowKey::Missing(m.id.clone(), nth(RowKey::Missing(m.id.clone(), 0))),
    }
}

fn source_of(installed: Option<&Installed>) -> (Origin, String) {
    let source = installed.map_or(Origin::Workshop, |i| match i.source {
        Source::Official => Origin::Game,
        Source::Local if i.git => Origin::Git,
        Source::Local => Origin::Local,
        Source::Workshop => Origin::Workshop,
    });
    let picture = installed.and_then(|i| i.preview.as_ref());
    let picture = picture.map_or(String::new(), |p| p.to_string_lossy().into_owned());
    (source, picture)
}

impl LoadOrder {
    pub fn rows(&self, app: &App, side: Side) -> Vec<RowView> {
        let loaded = self.reading(app);
        let around = Around {
            library: loaded.as_ref().as_ref().ok().map(|(l, _)| l),
            fresh: self.fresh(app, side).into_iter().collect(),
            now: crate::workspace::now_secs(),
        };
        let list = self.list(side);
        let mods = list.mods();
        let mut seen: HashMap<RowKey, usize> = HashMap::new();
        let mut nth = |key: RowKey| -> usize {
            let count = seen.entry(key).or_default();
            *count += 1;
            *count - 1
        };
        let mut categories_shown: Vec<Category> = Vec::new();
        let pending = app.unsubscribing_paths();
        list.rows()
            .iter()
            .map(|row| match *row {
                Row::Header {
                    category,
                    count,
                    collapsed,
                } => {
                    let key = RowKey::Header(category, nth(RowKey::Header(category, 0)));
                    let mut view =
                        RowView::heading(key, Sentence::named(category.label()), category);
                    view.again = categories_shown.contains(&category);
                    categories_shown.push(category);
                    view.count = count;
                    view.collapsed = collapsed;
                    view.accessible_name = view.heading_name();
                    view
                }
                Row::Sub {
                    first,
                    count,
                    collapsed,
                } => {
                    let of = &mods[first];
                    let same = |m: &Mod| m.category == of.category && m.sub == of.sub;
                    let key = RowKey::Sub(
                        of.category,
                        of.sub.clone(),
                        nth(RowKey::Sub(of.category, of.sub.clone(), 0)),
                    );
                    let mut view =
                        RowView::heading(key, Sentence::Plain(of.sub.clone()), of.category);
                    view.is_sub = true;
                    view.again = mods[..first].iter().any(same);
                    view.count = count;
                    view.collapsed = collapsed;
                    view.group_size = list.in_sub_of(first).len();
                    view.accessible_name = view.heading_name();
                    view
                }
                Row::Mod { index } => self.mod_row(side, index, &mods[index], &around, &mut nth),
            })
            .enumerate()
            .map(|(at, mut row)| {
                row.list_row = at;
                row
            })
            .filter(|row| !matches!(&row.key, RowKey::Installed(path, _) if pending.contains(path)))
            .collect()
    }

    fn mod_row(
        &self,
        side: Side,
        index: usize,
        m: &Mod,
        around: &Around,
        nth: &mut impl FnMut(RowKey) -> usize,
    ) -> RowView {
        let now = around.now;
        let own: &[Trouble] = match side {
            Side::Active => self
                .troubles
                .get(index)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            Side::Inactive => &[],
        };
        let installed = around.library.zip(m.installed).and_then(|(l, i)| l.get(i));
        let (source, picture) = source_of(installed);
        let took = m.load_micros.filter(|micros| *micros >= 1000);
        let load_part = match (m.load_micros, self.slowest) {
            (Some(own), Some(most)) if most > 0 && side == Side::Active => {
                f64::from(own) / f64::from(most)
            }
            _ => 0.0,
        };
        // A game version is shown as `made_for`.
        let shown = || own.iter().filter(|t| t.fix != Fix::Trust);
        let first = shown().find(|t| t.error).or(shown().next());
        let made_for = self.outdated[side_index(side)]
            .get(index)
            .and_then(Option::as_ref);
        let preview = side == Side::Active;
        let name = match m.installed {
            Some(_) => Sentence::Plain(m.name.clone()),
            None => say!("{} (missing)", m.name),
        };
        let fresh = m.installed.is_some_and(|i| around.fresh.contains(&i));
        let accessible_name = Sentence::listed(
            std::iter::once(name.clone())
                .chain(first.map(|t| t.short.clone()))
                .chain(fresh.then(|| say!("new")))
                .collect(),
        );
        let version_line = Sentence::listed(
            Some(m.version.as_str())
                .filter(|v| !v.is_empty())
                .map(|v| Sentence::Plain(v.to_string()))
                .into_iter()
                .chain([source_word(source)])
                .collect(),
        );
        RowView {
            key: key_of(installed, m, nth),
            is_header: false,
            is_sub: false,
            list_row: 0,
            again: false,
            name,
            author: m.author.clone(),
            version: m.version.clone(),
            number: index + 1,
            count: 0,
            collapsed: false,
            category: m.category,
            away: (preview && self.active.is_grouped() && !m.held_by.is_empty()).then(|| Away {
                own: m.filed,
                short: m.held_in_short(),
                why: m.held_said(),
            }),
            mod_index: Some(index),
            mod_id: m.installed,
            moved_from: if preview {
                Some(self.moved_from(index)).filter(|from| *from > 0)
            } else {
                None
            },
            trouble: trouble_level(own),
            trouble_text: first.map_or_else(Sentence::default, |t| t.short.clone()),
            tags: m.tags.join(", "),
            local: m.local,
            picture,
            load_time: load_time_text(m),
            load_part,
            version_ignored: preview && self.version_ignored.get(index).copied().unwrap_or(false),
            outdated: made_for.is_some(),
            made_for: made_for.cloned().unwrap_or_default(),
            fresh,
            source,
            why_moved: if preview {
                self.why_moved(index).cloned().unwrap_or_default()
            } else {
                Sentence::default()
            },
            group_size: 0,
            twin: self.twins[side_index(side)]
                .get(index)
                .copied()
                .unwrap_or(false),
            ordered_by: self.ordered_by(m, side, now),
            updated_ago: ago(m.updated, now),
            downloaded_ago: ago(m.downloaded, now),
            activated_ago: ago(m.activated, now),
            updated_short: ago_short(m.updated, now),
            downloaded_short: ago_short(m.downloaded, now),
            activated_short: ago_short(m.activated, now),
            updated_shortest: ago_shortest(m.updated, now),
            downloaded_shortest: ago_shortest(m.downloaded, now),
            activated_shortest: ago_shortest(m.activated, now),
            size_text: size_text(m),
            accessible_name,
            slow_load: took.is_some_and(|micros| {
                std::time::Duration::from_micros(u64::from(micros)) >= SLOW_LOAD
            }),
            version_line,
        }
    }
}

/// How far each mod Sort's preview moved slides to its place, by its id: rows from where it was.
pub fn sort_slides(rows: &[RowView]) -> std::collections::HashMap<ModId, i32> {
    rows.iter()
        .filter(|r| !r.is_header)
        .filter_map(|r| Some((r.mod_id?, r.moved_from? as i32 - r.number as i32)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::{Words, put, show_in};
    use crate::workspace::tests::installed;

    #[test]
    fn a_category_s_heading_is_put_in_the_language_and_a_tag_s_is_not() {
        let (_tmp, app) = installed();
        let mut order = LoadOrder::read(&app, true, None);
        let roads = order.list(Side::Inactive).mods()[0].clone();
        app.set_group(&[roads.installed.unwrap()], "Sound");
        order.sync(&app);
        let category = roads.category.label();
        let french = serde_json::json!({ category: "Rangée", "Sound": "Sons" });
        show_in(Words::of(french.as_object().unwrap()));
        let rows = order.rows(&app, Side::Inactive);
        let headings = rows.iter().filter(|row| row.is_header);
        let said: Vec<_> = headings
            .map(|row| (put(&row.name), put(&row.accessible_name)))
            .collect();
        show_in(Words::default());
        let expected = [("Rangée", "Rangée, 1"), ("Sound", "Sound, 1")];
        assert_eq!(said, expected.map(|(a, b)| (a.to_string(), b.to_string())));
    }
}
