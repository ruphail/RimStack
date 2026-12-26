//! What each texture file holds: its digest, its size in pixels and, once measured, its most
//! opaque pixel, kept against its length and time, so a file is read again only when one of them
//! changed: a re-download of the same bytes keeps its digest.
//! `texture-digests.json`: `{"<file>":[length,time,digest,width,height,peak]}`, the last three
//! `null` where not known.

use crate::base::digest;
use crate::base::error::Error;
use crate::base::locks::Held as _;
use crate::base::path_text;
use crate::base::zips;
use crate::rimworld::gametextures::{self, Packed};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub digest: u64,
    /// `None` for a file that is no picture.
    pub pixels: Option<(u32, u32)>,
}

/// Length and modification time in nanoseconds.
type Stamp = (u64, u64);

#[derive(Debug, Clone, Copy)]
struct Known {
    stamp: Stamp,
    seen: Seen,
    peak: Option<u8>,
}

#[derive(Debug, Default)]
pub struct Digests {
    by_key: Mutex<BTreeMap<String, Known>>,
    changed: AtomicBool,
}

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    let time = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Ok((meta.len(), time.as_nanos() as u64))
}

fn seen_in(bytes: &[u8]) -> Seen {
    let pixels = gametextures::pixels(bytes).or_else(|| {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    });
    Seen {
        digest: digest::of_bytes(bytes),
        pixels,
    }
}

fn known_from(value: &Value) -> Option<Known> {
    let [len, time, digest, width, height, peak] = value.as_array()?.as_slice() else {
        return None;
    };
    let side = |v: &Value| u32::try_from(v.as_u64()?).ok();
    Some(Known {
        stamp: (len.as_u64()?, time.as_u64()?),
        seen: Seen {
            digest: digest.as_u64()?,
            pixels: side(width).zip(side(height)),
        },
        peak: peak.as_u64().and_then(|p| u8::try_from(p).ok()),
    })
}

impl Digests {
    /// A damaged file is nothing known.
    pub fn read(file: &Path) -> Self {
        let Some(Value::Object(entries)) = crate::base::atomic_file::read_json(file) else {
            return Self::default();
        };
        let by_key = entries
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), known_from(v)?)))
            .collect();
        Self {
            by_key: Mutex::new(by_key),
            changed: AtomicBool::new(false),
        }
    }

    /// Nothing is written where nothing new was read since the last write.
    pub fn write(&self, file: &Path) -> Result<(), Error> {
        if !self.changed.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let entries: serde_json::Map<String, Value> = self
            .by_key
            .held()
            .iter()
            .map(|(k, known)| {
                let (len, time) = known.stamp;
                let (width, height) = known.seen.pixels.unzip();
                let kept = json!([len, time, known.seen.digest, width, height, known.peak]);
                (k.clone(), kept)
            })
            .collect();
        crate::base::atomic_file::write(file, Value::Object(entries).to_string())
            .inspect_err(|_| self.changed.store(true, Ordering::Relaxed))
    }

    fn keep(&self, key: String, known: Known) {
        self.by_key.held().insert(key, known);
        self.changed.store(true, Ordering::Relaxed);
    }

    fn known(
        &self,
        key: String,
        stamp: Stamp,
        read: impl FnOnce() -> std::io::Result<Vec<u8>>,
    ) -> std::io::Result<Known> {
        let held = self.by_key.held().get(&key).copied();
        if let Some(known) = held.filter(|known| known.stamp == stamp) {
            return Ok(known);
        }
        let known = Known {
            stamp,
            seen: seen_in(&read()?),
            peak: None,
        };
        self.keep(key, known);
        Ok(known)
    }

    pub fn of(&self, path: &Path) -> std::io::Result<Seen> {
        let read = || std::fs::read(path);
        Ok(self
            .known(path_text::to_text(path), stamp(path)?, read)?
            .seen)
    }

    /// Kept against the pack's own length and time.
    pub fn of_packed(&self, packed: &Packed) -> std::io::Result<Seen> {
        let key = format!("{}#{}", path_text::to_text(&packed.pack), packed.entry.name);
        let read = || zips::read(&mut std::fs::File::open(&packed.pack)?, &packed.entry);
        Ok(self.known(key, stamp(&packed.pack)?, read)?.seen)
    }

    /// Of the file's most opaque pixel, `measure`d where not known.
    pub fn peak_of(&self, path: &Path, measure: impl FnOnce() -> Option<u8>) -> Option<u8> {
        let key = path_text::to_text(path);
        let read = || std::fs::read(path);
        let known = self.known(key.clone(), stamp(path).ok()?, read).ok()?;
        if known.peak.is_some() {
            return known.peak;
        }
        let peak = Some(measure()?);
        self.keep(key, Known { peak, ..known });
        peak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    fn touched(file: &Path, bytes: &[u8], later: u64) {
        fs::write(file, bytes).unwrap();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + later);
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    #[test]
    fn a_file_touched_but_unchanged_keeps_its_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        touched(&file, b"same", 0);
        let digests = Digests::default();
        let first = digests.of(&file).unwrap();
        touched(&file, b"same", 60);
        assert_eq!(digests.of(&file).unwrap(), first);
    }

    #[test]
    fn a_changed_file_gets_a_new_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        touched(&file, b"one", 0);
        let digests = Digests::default();
        let first = digests.of(&file).unwrap();
        touched(&file, b"two", 60);
        assert_ne!(digests.of(&file).unwrap(), first);
    }

    #[test]
    fn a_digest_is_not_read_again_while_size_and_time_hold() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        touched(&file, b"one", 0);
        let digests = Digests::default();
        let first = digests.of(&file).unwrap();
        touched(&file, b"two", 0);
        assert_eq!(digests.of(&file).unwrap(), first);
    }

    #[test]
    fn digests_survive_a_write_and_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        touched(&file, b"one", 0);
        let digests = Digests::default();
        let first = digests.of(&file).unwrap();
        let kept = tmp.path().join("digests.json");
        digests.write(&kept).unwrap();
        let again = Digests::read(&kept);
        touched(&file, b"two", 0);
        assert_eq!(again.of(&file).unwrap(), first);
        let none = Digests::read(&tmp.path().join("none"));
        assert!(none.by_key.held().is_empty());
    }

    #[test]
    fn a_picture_s_size_and_opacity_are_kept_until_it_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        let picture = |side: u32| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(side, 2)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        touched(&file, &picture(3), 0);
        let digests = Digests::default();
        assert_eq!(digests.of(&file).unwrap().pixels, Some((3, 2)));
        assert_eq!(digests.peak_of(&file, || Some(12)), Some(12));
        let kept = tmp.path().join("digests.json");
        digests.write(&kept).unwrap();
        let again = Digests::read(&kept);
        assert_eq!(again.of(&file).unwrap().pixels, Some((3, 2)));
        assert_eq!(again.peak_of(&file, || panic!("read again")), Some(12));
        std::fs::remove_file(&kept).unwrap();
        again.write(&kept).unwrap();
        assert!(!kept.exists());
        touched(&file, &picture(5), 60);
        assert_eq!(again.of(&file).unwrap().pixels, Some((5, 2)));
        assert_eq!(again.peak_of(&file, || Some(40)), Some(40));
        again.write(&kept).unwrap();
        assert!(kept.exists());
    }

    #[test]
    fn a_file_that_is_no_picture_has_a_digest_and_no_size() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.png");
        touched(&file, b"rock", 0);
        let digests = Digests::default();
        assert_eq!(digests.of(&file).unwrap().pixels, None);
        assert_eq!(digests.peak_of(&file, || None), None);
    }

    #[test]
    fn a_pack_s_entry_has_the_size_its_header_says() {
        let tmp = tempfile::tempdir().unwrap();
        let mut dds = vec![0u8; 148];
        dds[..4].copy_from_slice(b"DDS ");
        dds[12..16].copy_from_slice(&156u32.to_le_bytes());
        dds[16..20].copy_from_slice(&256u32.to_le_bytes());
        let pack = tmp.path().join("Assets.zip");
        fs::write(&pack, zips::zip_holding(&[("Textures/x.png.dds", &dds)])).unwrap();
        let found = gametextures::packed_in(&pack);
        let seen = Digests::default().of_packed(&found["x"]).unwrap();
        assert_eq!(seen.pixels, Some((256, 156)));
    }
}
