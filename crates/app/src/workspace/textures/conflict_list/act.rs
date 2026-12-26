use super::ConflictList;
use crate::App;
use rimstack_core::base::error::Error;
use rimstack_core::kept::reviews::{Review, Reviews};
use rimstack_core::mods::covers::{Covers, Plan};
use rimstack_core::mods::hidden::{self, Hidden};
use rimstack_core::mods::versions::{self, Change, Refused};
use rimstack_core::{said, say, say_n};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What one action changed, to put back exactly that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Undo {
    /// Textures by their PNG's name.
    pub(super) hide: Vec<PathBuf>,
    show: Vec<PathBuf>,
    /// In the order they were made: undone last first.
    pub(super) covers: Vec<Step>,
    pub(super) reviews: Vec<(String, Option<Review>)>,
}

/// What puts one cover back as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    Cover(Plan),
    Uncover(PathBuf),
}

impl Step {
    fn to_value(&self) -> Value {
        match self {
            Step::Cover(plan) => json!({"cover": plan.to_value()}),
            Step::Uncover(target) => json!({"uncover": target.to_string_lossy()}),
        }
    }

    fn from_value(value: &Value) -> Option<Self> {
        if let Some(plan) = value.get("cover") {
            return Plan::from_value(plan).map(Step::Cover);
        }
        Some(Step::Uncover(PathBuf::from(
            value.get("uncover")?.as_str()?,
        )))
    }
}

/// A choice for one entry, before anything is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub entry: usize,
    pub change: Change,
    pub owner: String,
    /// By member texture, the version chosen.
    chosen: Vec<(usize, usize)>,
}

/// `Hidden` takes a texture by its PNG's name and sets its DDS aside with it.
fn pngs(files: &[PathBuf]) -> Vec<PathBuf> {
    let unique: BTreeSet<PathBuf> = files.iter().map(|f| hidden::as_png(f)).collect();
    unique.into_iter().collect()
}

impl Undo {
    fn to_kept(&self) -> String {
        let text = |files: &[PathBuf]| -> Vec<String> {
            files
                .iter()
                .map(|f| f.to_string_lossy().into_owned())
                .collect()
        };
        let covers: Vec<Value> = self.covers.iter().map(Step::to_value).collect();
        json!({"hide": text(&self.hide), "show": text(&self.show), "covers": covers}).to_string()
    }

    /// The files alone: a review from the history is left as it is now.
    pub fn from_kept(kept: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(kept).ok()?;
        let files = |key: &str| -> Option<Vec<PathBuf>> {
            let listed = value.get(key)?.as_array()?;
            listed
                .iter()
                .map(|f| Some(PathBuf::from(f.as_str()?)))
                .collect()
        };
        let covers = value.get("covers").and_then(Value::as_array);
        let covers = covers.into_iter().flatten().map(Step::from_value);
        Some(Undo {
            hide: files("hide")?,
            show: files("show")?,
            covers: covers.collect::<Option<_>>()?,
            reviews: Vec::new(),
        })
    }

    fn changes_files(&self) -> bool {
        !self.hide.is_empty() || !self.show.is_empty() || !self.covers.is_empty()
    }
}

impl App {
    /// Every texture of the entry, or the one `only` names by its place in `list.textures`.
    fn plan_use(
        &self,
        list: &ConflictList,
        entry: usize,
        owner: &str,
        only: Option<usize>,
    ) -> Result<Planned, Error> {
        let item = &list.entries[entry].item;
        let mut planned = Planned {
            entry,
            change: Change::default(),
            owner: owner.to_string(),
            chosen: Vec::new(),
        };
        for &t in item
            .members
            .iter()
            .filter(|&&t| only.is_none_or(|o| o == t))
        {
            let texture = &list.textures[t].texture;
            let versions = &texture.versions;
            let Some(at) = versions
                .iter()
                .position(|v| list.owner(v.owner).key == owner)
            else {
                continue;
            };
            match versions::to_use(texture, at) {
                Ok(change) => {
                    planned.change.hide.extend(change.hide);
                    planned.change.show.extend(change.show);
                    planned.change.cover.extend(change.cover);
                    planned.change.uncover.extend(change.uncover);
                    planned.chosen.push((t, at));
                }
                Err(Refused::Packed(packed)) => {
                    let name = &list.owner(packed).name;
                    return Err(Error::refused(said!(
                        "{} has this texture in its archive. Only a version in a PNG file can replace it.",
                        name
                    )));
                }
            }
        }
        Ok(planned)
    }

    pub fn use_version(
        &self,
        list: &ConflictList,
        entry: usize,
        owner: &str,
    ) -> Result<Undo, Error> {
        self.use_in(list, entry, owner, None)
    }

    /// One texture of the entry's set, by its place in `list.textures`: the others stay as they
    /// are.
    pub fn use_one(
        &self,
        list: &ConflictList,
        entry: usize,
        texture: usize,
        owner: &str,
    ) -> Result<Undo, Error> {
        self.use_in(list, entry, owner, Some(texture))
    }

    fn use_in(
        &self,
        list: &ConflictList,
        entry: usize,
        owner: &str,
        only: Option<usize>,
    ) -> Result<Undo, Error> {
        let planned = self.plan_use(list, entry, owner, only)?;
        let undo = self.apply(list, std::slice::from_ref(&planned))?;
        let texture = match only {
            Some(t) => &list.textures[t].texture.name,
            None => &list.entries[entry].item.key,
        };
        let name = list
            .owners
            .iter()
            .find(|o| o.key == owner)
            .map_or(&list.game.name, |o| &o.name);
        self.note(
            say!("Used {} for texture {}", name, texture),
            self.revert_of(&undo),
        );
        Ok(undo)
    }

    /// Every entry where `loser`'s version is in use, or any other mod's or the game's when
    /// `None`, and `winner` has one.
    pub fn preference(
        &self,
        list: &ConflictList,
        winner: &str,
        loser: Option<&str>,
    ) -> Vec<Planned> {
        (0..list.entries.len())
            .filter(|&entry| {
                list.entries[entry].item.members.iter().any(|&t| {
                    let texture = &list.textures[t].texture;
                    let key = |at: usize| list.owner(texture.versions[at].owner).key.as_str();
                    let used = key(texture.in_use);
                    loser.map_or(used != winner, |loser| used == loser)
                        && (0..texture.versions.len()).any(|at| key(at) == winner)
                })
            })
            .filter_map(|entry| self.plan_use(list, entry, winner, None).ok())
            .collect()
    }

    pub fn prefer(&self, list: &ConflictList, planned: &[Planned]) -> Result<Undo, Error> {
        let undo = self.apply(list, planned)?;
        if let Some(first) = planned.first() {
            let name = list
                .owners
                .iter()
                .find(|o| o.key == first.owner)
                .map_or("", |o| o.name.as_str());
            let said = say_n!(
                planned.len(),
                "{} texture now uses the version from {}",
                "{} textures now use the versions from {}",
                name
            );
            self.note(said, self.revert_of(&undo));
        }
        Ok(undo)
    }

    pub(super) fn revert_of(&self, undo: &Undo) -> String {
        match undo.changes_files() {
            false => String::new(),
            true => format!("textures {}", undo.to_kept()),
        }
    }

    /// All that `change` does or none of it, recorded; nobody is told yet.
    pub(super) fn change_files(
        &self,
        change: impl FnOnce(&mut Hidden, &mut Covers, &mut Undo) -> Result<(), Error>,
    ) -> Result<Undo, Error> {
        let (file, covers_file) = (self.hidden_file(), self.covers_file());
        let mut hidden = Hidden::read(&file);
        let mut covers = Covers::read(&covers_file);
        let mut undo = Undo::default();
        if let Err(problem) = change(&mut hidden, &mut covers, &mut undo) {
            let _ = self.put_back(&mut hidden, &mut covers, &undo);
            let written = hidden.write(&file).and(covers.write(&covers_file));
            self.textures_changed();
            return Err(written.err().unwrap_or(problem));
        }
        hidden.write(&file)?;
        covers.write(&covers_file)?;
        Ok(undo)
    }

    fn apply(&self, list: &ConflictList, planned: &[Planned]) -> Result<Undo, Error> {
        let changes = planned.iter().map(|p| &p.change);
        let show: Vec<PathBuf> = changes.clone().flat_map(|c| c.show.clone()).collect();
        let hide: Vec<PathBuf> = changes.clone().flat_map(|c| c.hide.clone()).collect();
        let uncover: Vec<PathBuf> = changes.clone().flat_map(|c| c.uncover.clone()).collect();
        let cover: Vec<Plan> = changes.flat_map(|c| c.cover.clone()).collect();
        let mut undo = self.change_files(|hidden, covers, undo| {
            for png in pngs(&show) {
                hidden.unhide(&png)?;
                undo.hide.push(png);
            }
            for target in uncover {
                if let Some(plan) = covers.uncover(&target)? {
                    undo.covers.push(Step::Cover(plan));
                }
            }
            for png in pngs(&hide) {
                if hidden.hide(&png)? > 0 {
                    undo.show.push(png);
                }
            }
            for plan in cover {
                let target = plan.target.clone();
                undo.covers.push(match covers.cover(plan)? {
                    Some(before) => Step::Cover(before),
                    None => Step::Uncover(target),
                });
            }
            Ok(())
        })?;
        let reviews_file = self.reviews_file();
        let mut reviews = Reviews::read(&reviews_file);
        for planned in planned {
            let item = &list.entries[planned.entry].item;
            let chosen = |t: usize| {
                planned
                    .chosen
                    .iter()
                    .find(|(m, _)| *m == t)
                    .map(|(_, v)| *v)
            };
            let review = Review {
                fingerprint: list.fingerprint(item, &chosen),
                chose: planned.owner.clone(),
                at: crate::workspace::now_secs(),
            };
            let was = reviews.mark(&item.key, review);
            undo.reviews.push((item.key.clone(), was));
        }
        reviews.write(&reviews_file)?;
        self.textures_changed();
        Ok(undo)
    }

    /// A cover put back may copy a PNG the action set aside: those come back first.
    fn put_back(&self, hidden: &mut Hidden, covers: &mut Covers, undo: &Undo) -> Result<(), Error> {
        for png in &undo.show {
            hidden.unhide(png)?;
        }
        for step in undo.covers.iter().rev() {
            match step {
                Step::Cover(plan) => covers.cover(plan.clone()).map(|_| ())?,
                Step::Uncover(target) => covers.uncover(target).map(|_| ())?,
            }
        }
        for png in &undo.hide {
            hidden.hide(png)?;
        }
        Ok(())
    }

    /// Marks each entry reviewed with the version in use, renaming nothing: what the view shows
    /// of them changes in place, with the reviews given back by entry.
    pub fn keep_current(
        &self,
        list: &ConflictList,
        entries: &[usize],
    ) -> Result<(Undo, Vec<Review>), Error> {
        let in_use = |t: usize| {
            let texture = &list.textures[t].texture;
            list.owner(texture.versions[texture.in_use].owner)
                .key
                .clone()
        };
        let file = self.reviews_file();
        let mut reviews = Reviews::read(&file);
        let mut undo = Undo::default();
        let mut marked = Vec::new();
        for &entry in entries {
            let item = &list.entries[entry].item;
            let review = Review {
                fingerprint: list.fingerprint(item, &|_| None),
                chose: item.members.first().map(|&t| in_use(t)).unwrap_or_default(),
                at: crate::workspace::now_secs(),
            };
            let was = reviews.mark(&item.key, review.clone());
            undo.reviews.push((item.key.clone(), was));
            marked.push(review);
        }
        reviews.write(&file)?;
        Ok((undo, marked))
    }

    /// Marks each entry not reviewed, renaming nothing.
    pub fn forget_reviews(&self, list: &ConflictList, entries: &[usize]) -> Result<Undo, Error> {
        let file = self.reviews_file();
        let mut reviews = Reviews::read(&file);
        let mut undo = Undo::default();
        for &entry in entries {
            let key = &list.entries[entry].item.key;
            if let Some(was) = reviews.forget(key) {
                undo.reviews.push((key.clone(), Some(was)));
            }
        }
        reviews.write(&file)?;
        Ok(undo)
    }

    pub fn undo_textures(&self, undo: &Undo) -> Result<(), Error> {
        if undo.changes_files() {
            let (file, covers_file) = (self.hidden_file(), self.covers_file());
            let mut hidden = Hidden::read(&file);
            let mut covers = Covers::read(&covers_file);
            let done = self.put_back(&mut hidden, &mut covers, undo);
            let written = hidden.write(&file).and(covers.write(&covers_file));
            self.textures_changed();
            done.and(written)?;
        }
        if !undo.reviews.is_empty() {
            let file = self.reviews_file();
            let mut reviews = Reviews::read(&file);
            for (key, was) in undo.reviews.iter().rev() {
                reviews.restore(key, was.clone());
            }
            reviews.write(&file)?;
        }
        Ok(())
    }

    pub fn undo_kept_textures(&self, kept: &str) -> Result<(), Error> {
        let undo = Undo::from_kept(kept)
            .ok_or_else(|| Error::format(format!("not a texture choice kept: {kept}")))?;
        self.undo_textures(&undo)
    }

    /// Files Steam put back, by their own names: how many were set aside again.
    pub fn set_aside_again(&self, files: &[PathBuf]) -> Result<usize, Error> {
        let file = self.hidden_file();
        let mut hidden = Hidden::read(&file);
        let mut done = 0;
        let mut result = Ok(());
        for png in pngs(files) {
            result = hidden.hide_again(&png);
            if result.is_err() {
                break;
            }
            done += 1;
        }
        let written = hidden.write(&file);
        self.textures_changed();
        result.and(written).map(|()| done)
    }
}
