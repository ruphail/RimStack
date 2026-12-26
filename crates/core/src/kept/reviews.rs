//! Which conflicting textures were looked at, and what they were then: a review holds while the
//! versions, their files and the one in use are the same.

use crate::base::digest;
use crate::base::error::Error;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub fingerprint: u64,
    /// The package id of the mod whose version was in use, empty for the game's.
    pub chose: String,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    New,
    Reviewed(Review),
    /// What it was when reviewed.
    Changed(Review),
}

impl State {
    pub fn is_reviewed(&self) -> bool {
        matches!(self, State::Reviewed(_))
    }
}

/// By the item's key: a texture's name, or a set's base with `*`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reviews {
    by_key: BTreeMap<String, Review>,
}

impl Reviews {
    /// A damaged file is nothing reviewed.
    pub fn read(file: &Path) -> Self {
        let Some(Value::Object(entries)) = crate::base::atomic_file::read_json(file) else {
            return Self::default();
        };
        let review = |v: &Value| -> Option<Review> {
            let [fingerprint, chose, at] = v.as_array()?.as_slice() else {
                return None;
            };
            Some(Review {
                fingerprint: fingerprint.as_u64()?,
                chose: chose.as_str()?.to_string(),
                at: at.as_u64()?,
            })
        };
        let by_key = entries
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), review(v)?)))
            .collect();
        Self { by_key }
    }

    pub fn write(&self, file: &Path) -> Result<(), Error> {
        let entries: serde_json::Map<String, Value> = self
            .by_key
            .iter()
            .map(|(k, r)| (k.clone(), json!([r.fingerprint, r.chose, r.at])))
            .collect();
        crate::base::atomic_file::write(file, Value::Object(entries).to_string())
    }

    pub fn state(&self, key: &str, fingerprint: u64) -> State {
        match self.by_key.get(key) {
            None => State::New,
            Some(review) if review.fingerprint == fingerprint => State::Reviewed(review.clone()),
            Some(review) => State::Changed(review.clone()),
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.by_key.keys().map(String::as_str)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    /// The review it replaces, to put back on Undo.
    pub fn mark(&mut self, key: &str, review: Review) -> Option<Review> {
        self.by_key.insert(key.to_string(), review)
    }

    /// The review it drops, to put back on Undo.
    pub fn forget(&mut self, key: &str) -> Option<Review> {
        self.by_key.remove(key)
    }

    pub fn restore(&mut self, key: &str, was: Option<Review>) {
        match was {
            Some(review) => self.by_key.insert(key.to_string(), review),
            None => self.by_key.remove(key),
        };
    }
}

/// A version as judged: its owner's key, its digest, whether it is set aside.
pub type Judged = (String, u64, bool);

/// A texture of an item: its name, its versions in load order, the place of the one in use.
pub type Member<'a> = (&'a str, &'a [Judged], usize);

/// The members in name order.
pub fn fingerprint(members: &[Member<'_>]) -> u64 {
    let mut bytes = Vec::new();
    for (name, versions, in_use) in members {
        bytes.extend(name.as_bytes());
        bytes.push(0);
        for (owner, held, hidden) in *versions {
            bytes.extend(owner.as_bytes());
            bytes.push(0);
            bytes.extend(held.to_le_bytes());
            bytes.push(u8::from(*hidden));
        }
        bytes.extend((*in_use as u64).to_le_bytes());
    }
    digest::of_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(fingerprint: u64) -> Review {
        Review {
            fingerprint,
            chose: "a.mod".into(),
            at: 1,
        }
    }

    #[test]
    fn a_review_matches_only_its_fingerprint() {
        let mut reviews = Reviews::default();
        assert_eq!(reviews.mark("x/dog*", review(7)), None);
        assert_eq!(reviews.state("x/dog*", 7), State::Reviewed(review(7)));
        assert_eq!(reviews.state("x/dog*", 8), State::Changed(review(7)));
        assert_eq!(reviews.state("x/cat", 7), State::New);
        assert_eq!(reviews.mark("x/dog*", review(9)), Some(review(7)));
        reviews.restore("x/dog*", None);
        assert_eq!(reviews.state("x/dog*", 9), State::New);
    }

    #[test]
    fn a_forgotten_review_is_new_and_put_back_as_it_was() {
        let mut reviews = Reviews::default();
        reviews.mark("x/dog*", review(7));
        let was = reviews.forget("x/dog*");
        assert_eq!(was, Some(review(7)));
        assert_eq!(reviews.state("x/dog*", 7), State::New);
        assert_eq!(reviews.forget("x/dog*"), None);
        reviews.restore("x/dog*", was);
        assert_eq!(reviews.state("x/dog*", 7), State::Reviewed(review(7)));
    }

    #[test]
    fn the_fingerprint_follows_order_digests_and_hidden() {
        let one = ("a.mod".to_string(), 1, false);
        let two = ("b.mod".to_string(), 2, false);
        let print =
            |versions: &[(String, u64, bool)], in_use| fingerprint(&[("x/a", versions, in_use)]);
        let first = print(&[one.clone(), two.clone()], 1);
        assert_eq!(first, print(&[one.clone(), two.clone()], 1));
        assert_ne!(first, print(&[two.clone(), one.clone()], 1));
        assert_ne!(first, print(&[one.clone(), ("b.mod".into(), 3, false)], 1));
        assert_ne!(first, print(&[one.clone(), ("b.mod".into(), 2, true)], 0));
        assert_ne!(first, print(&[one, two], 0));
    }

    #[test]
    fn reviews_survive_a_write_and_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("reviews.json");
        let mut reviews = Reviews::default();
        reviews.mark("x/dog*", review(7));
        reviews.write(&file).unwrap();
        assert_eq!(Reviews::read(&file), reviews);
        assert_eq!(Reviews::read(&tmp.path().join("none")), Reviews::default());
    }
}
