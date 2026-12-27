use super::{LoadOrder, Preview, rules};
use crate::App;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::mods::describe;
use rimstack_core::mods::library::ModId;
use rimstack_core::mods::list::{Category, Mod, Row};
use rimstack_core::mods::rules::Kind;
use rimstack_core::mods::sort::Sorted;
use rimstack_core::mods::sort_reasons::{self, Why};
use rimstack_core::{say, say_n};
use serde::Serialize;

pub struct SortCount {
    mods: Vec<Mod>,
    detected: rules::Detected,
    reading: std::sync::Arc<crate::workspace::Loaded>,
}

/// Hand it to `LoadOrder::counted`: the rules found from the files stay for Sort itself.
pub struct Counted {
    moves: usize,
    detected: rules::Detected,
}

impl SortCount {
    pub fn count(mut self, app: &App) -> Counted {
        let loaded = self.reading.clone();
        let moves = match &*loaded {
            Ok((library, _)) => {
                let (_, sorted) =
                    rules::sorted_by_category(app, &mut self.detected, library, self.mods);
                sorted.moved().iter().filter(|moved| **moved).count()
            }
            Err(_) => 0,
        };
        Counted {
            moves,
            detected: self.detected,
        }
    }
}

/// How often a sort is sorted again at most. Of several orders as good as each other the sort
/// picks one by the order it is given, so sorting its result can move a few mods more.
const ROUNDS: usize = 8;

#[derive(Serialize, PartialEq)]
pub struct SortGroup {
    pub name: &'static str,
    pub moves: Vec<SortMove>,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SortMove {
    pub name: String,
    pub from: usize,
    pub to: usize,
    pub mod_id: Option<ModId>,
    pub why: Sentence,
}

impl LoadOrder {
    pub fn preview_sort(&mut self, app: &App) {
        if self.preview.is_some() || !self.is_installed() {
            return;
        }
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return;
        };
        let started = std::time::Instant::now();
        let before = self.active.mods().to_vec();
        let (mods, sorted) =
            rules::sorted_by_category(app, &mut self.detected, library, before.clone());
        let moved = sorted.moved();
        rimstack_core::note!("sort_us={}", started.elapsed().as_micros());
        let moves = moved.iter().filter(|m| **m).count();
        self.sort_note = note(&mods, &sorted, moves);
        if moves == 0 {
            return;
        }
        let names: Vec<&str> = mods.iter().map(|m| m.name.as_str()).collect();
        let categories: Vec<Category> = mods.iter().map(|m| m.category).collect();
        let why = sorted
            .order
            .iter()
            .zip(&moved)
            .map(|(&old, moved)| {
                moved.then(|| sort_reasons::moved(old, &sorted.kept, &names, &categories))
            })
            .collect();
        let moved_from = sorted
            .order
            .iter()
            .zip(moved)
            .map(|(&old, moved)| if moved { old + 1 } else { 0 })
            .collect();
        let after: Vec<Mod> = sorted.order.iter().map(|&i| mods[i].clone()).collect();
        self.preview = Some(Preview {
            before,
            grouped_before: self.active.is_grouped(),
            moved_from,
            why,
        });
        self.active.set_grouped(self.headings);
        self.active.set_mods(after);
        self.settle(app);
    }

    pub fn keep_sort(&mut self, app: &App) {
        if self.preview.is_some() {
            self.end_preview();
            self.settle(app);
        }
    }

    /// Sort's preview kept as the load order, in the history with the list before it: what to
    /// tell, `None` with no preview.
    pub fn keep_sort_noted(&mut self, app: &App) -> Option<Sentence> {
        self.preview.as_ref()?;
        let moves = self.sort_move_count();
        let before = app.snapshot("@sorting", app.session().current());
        self.keep_sort(app);
        let sorted = say_n!(moves, "Sorted: {} mod moved", "Sorted: {} mods moved");
        app.note_change(sorted.clone(), before.as_deref());
        Some(sorted)
    }

    /// Sorts without showing it first, until sorting again would move nothing. One step to undo
    /// and one line in the history: what to tell, `None` where the list was in order.
    pub fn sort_through(&mut self, app: &App) -> Option<Sentence> {
        if self.preview.is_some() || !self.is_installed() {
            return None;
        }
        let loaded = self.reading(app);
        let Ok((library, _)) = &*loaded else {
            return None;
        };
        let started = std::time::Instant::now();
        let mut mods = self.active.mods().to_vec();
        let mut order: Vec<usize> = (0..mods.len()).collect();
        let mut rounds = 0;
        loop {
            let (filed, sorted) =
                rules::sorted_by_category(app, &mut self.detected, library, mods);
            rounds += 1;
            mods = sorted.order.iter().map(|&i| filed[i].clone()).collect();
            order = sorted.order.iter().map(|&i| order[i]).collect();
            let settled = !sorted.moved().contains(&true);
            // Back where it began, that was as good as any.
            if settled || order.is_sorted() || rounds == ROUNDS {
                break;
            }
        }
        let through = Sorted {
            order,
            ..Sorted::default()
        };
        let moves = through.moved().iter().filter(|moved| **moved).count();
        let took = started.elapsed().as_micros();
        rimstack_core::note!("sorted before play: {moves} moved, {rounds} rounds, {took} us");
        if moves == 0 {
            return None;
        }
        let before = app.snapshot("@sorting", app.session().current());
        self.sort_note.clear();
        self.active.set_grouped(self.headings);
        self.active.set_mods(mods);
        self.settle(app);
        let sorted = say_n!(moves, "Sorted: {} mod moved", "Sorted: {} mods moved");
        app.note_change(sorted.clone(), before.as_deref());
        Some(sorted)
    }

    pub fn drop_sort(&mut self, app: &App) {
        if let Some(preview) = self.preview.take() {
            self.active.set_grouped(preview.grouped_before);
            self.active.set_mods(preview.before);
            self.sort_note.clear();
            self.settle(app);
        }
    }

    pub(super) fn end_preview(&mut self) {
        self.preview = None;
        self.sort_note.clear();
    }

    /// The rules are kept with the list they were found for, so ones found for an older list
    /// are found again.
    pub fn counted(&mut self, counted: Counted) -> usize {
        self.detected = counted.detected;
        counted.moves
    }

    /// Off the window's thread. `None` while a sort is on show or the list is made up.
    pub fn sort_count(&self) -> Option<SortCount> {
        let reading = self.reading.clone().filter(|_| self.preview.is_none())?;
        Some(SortCount {
            mods: self.active.mods().to_vec(),
            detected: self.detected.clone(),
            reading,
        })
    }

    fn previewed_moves(&self) -> Vec<(usize, &Mod, usize, &Why)> {
        let Some(preview) = &self.preview else {
            return Vec::new();
        };
        let moved = self
            .active
            .mods()
            .iter()
            .zip(&preview.moved_from)
            .enumerate();
        moved
            .filter_map(|(now, (m, &from))| {
                let why = preview.why.get(now)?.as_ref()?;
                (from > 0).then_some((now, m, from, why))
            })
            .collect()
    }

    pub fn sort_move_count(&self) -> usize {
        self.previewed_moves().len()
    }

    /// Largest kind first.
    pub fn sort_moves(&self) -> Vec<SortGroup> {
        let reasoned = self.previewed_moves().into_iter();
        let mut groups = rimstack_core::base::grouped::by_key(reasoned, |(_, _, _, why)| why.group);
        groups.sort_by_key(|(_, moves)| std::cmp::Reverse(moves.len()));
        groups
            .into_iter()
            .map(|(name, moves)| SortGroup {
                name,
                moves: moves
                    .into_iter()
                    .map(|(now, m, from, why)| SortMove {
                        name: m.name.clone(),
                        from,
                        to: now + 1,
                        mod_id: m.installed,
                        why: why.text.clone(),
                    })
                    .collect(),
            })
            .collect()
    }

    pub(super) fn why_moved(&self, index: usize) -> Option<&Sentence> {
        let why = self.preview.as_ref()?.why.get(index)?.as_ref();
        why.map(|w| &w.text)
    }

    pub(super) fn moved_from(&self, index: usize) -> usize {
        let preview = self.preview.as_ref();
        preview
            .and_then(|p| p.moved_from.get(index).copied())
            .unwrap_or(0)
    }

    pub fn first_moved(&self) -> Option<usize> {
        self.active
            .rows()
            .iter()
            .position(|row| matches!(row, Row::Mod { index } if self.moved_from(*index) > 0))
    }
}

fn note(mods: &[Mod], sorted: &Sorted, moves: usize) -> Vec<Sentence> {
    let mut note = vec![match moves {
        0 => say!("Already in order."),
        n => say_n!(
            n,
            "Sorting would move {} mod.",
            "Sorting would move {} mods."
        ),
    }];
    let apart = rimstack_core::mods::list::split_groups(sorted.order.iter().map(|&i| &mods[i]));
    if !apart.is_empty() {
        note.push(say_n!(
            apart.len(),
            "Load rules split {} group across the list ({}).",
            "Load rules split {} groups across the list ({}).",
            apart.join(", ")
        ));
    }
    let each: Vec<Sentence> = sorted
        .dropped
        .iter()
        .filter(|r| !matches!(r.kind, Kind::CommunityBottom | Kind::Inferred | Kind::Hint))
        .map(|r| describe::rule(r, mods))
        .collect();
    if !each.is_empty() {
        note.push(say_n!(
            each.len(),
            "Ignored {} conflicting rule ({}).",
            "Ignored {} conflicting rules ({}).",
            Sentence::joined("; ", each).inside()
        ));
    }
    note
}
