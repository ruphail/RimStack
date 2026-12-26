//! From 1.7 the game's own textures are in `Assets.zip`: its own under `Resources/Textures/` in
//! the game's folder, an expansion's under `Textures/` in `Data/<expansion>/`. Each is a DDS
//! named `<path>.<the source's extension>.dds`, with `.split` after it where its blocks are
//! taken apart to compress better. A DDS has the DX10 header; `dwDepth`'s place after the mip
//! count holds, four bytes for red to alpha, where each channel is read from (0 its own,
//! 1 zero, 2 one, 3 to 6 red to alpha).

use crate::base::error::Error;
use crate::base::locks::Held;
use crate::base::zips::{self, Entry};
use image::RgbaImage;
use image_dds::{ImageFormat, Surface};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const PACK: &str = "Assets.zip";
const HEADER: usize = 148;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    pub pack: PathBuf,
    pub entry: Entry,
}

/// The path under `Textures`, lower case and with no extension, as mods' textures are named.
fn texture_named(entry: &str) -> Option<String> {
    let entry = entry.to_lowercase();
    let entry = entry.strip_suffix(".split").unwrap_or(&entry);
    let source = entry.strip_suffix(".dds")?;
    let path = source.strip_prefix("resources/").unwrap_or(source);
    let (path, extension) = path.strip_prefix("textures/")?.rsplit_once('.')?;
    (!extension.contains('/')).then(|| path.to_string())
}

type Textures = Arc<BTreeMap<String, Packed>>;
type PackStamp = (PathBuf, u64, Option<SystemTime>);

fn packs_of(game: &Path) -> Vec<PackStamp> {
    let mut packs = vec![game.join(PACK)];
    let expansions = std::fs::read_dir(game.join("Data")).into_iter().flatten();
    let mut expansions: Vec<PathBuf> = expansions.flatten().map(|e| e.path().join(PACK)).collect();
    expansions.sort();
    packs.extend(expansions);
    packs
        .into_iter()
        .filter_map(|pack| {
            let meta = std::fs::metadata(&pack).ok().filter(|m| m.is_file())?;
            Some((pack, meta.len(), meta.modified().ok()))
        })
        .collect()
}

/// Equal for two readings of the same packs.
pub fn stamp(game: &Path) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    packs_of(game).hash(&mut hasher);
    hasher.finish()
}

/// Empty before 1.7, whose textures are in Unity's own files. The packs are listed again only
/// once one of them changed.
pub fn packed(game: &Path) -> Textures {
    static READ: Mutex<Option<(Vec<PackStamp>, Textures)>> = Mutex::new(None);
    let packs = packs_of(game);
    let mut read = READ.held();
    if let Some((was, found)) = &*read
        && *was == packs
    {
        return found.clone();
    }
    let found: BTreeMap<String, Packed> = packs
        .iter()
        .flat_map(|(pack, ..)| packed_in(pack))
        .collect();
    let found = Arc::new(found);
    *read = Some((packs, found.clone()));
    found
}

/// A mod's `Assets.zip`, named as `packed` names the game's; empty where there is none.
pub fn packed_in(pack: &Path) -> BTreeMap<String, Packed> {
    if !pack.is_file() {
        return BTreeMap::new();
    }
    match zips::entries_in(pack) {
        Ok(entries) => entries
            .into_iter()
            .filter_map(|entry| {
                let name = texture_named(&entry.name)?;
                let pack = pack.to_path_buf();
                Some((name, Packed { pack, entry }))
            })
            .collect(),
        Err(problem) => {
            crate::problem!("{}: {problem}", pack.display());
            BTreeMap::new()
        }
    }
}

/// Width and height of a DDS, from its header.
pub fn pixels(dds: &[u8]) -> Option<(u32, u32)> {
    dds.starts_with(b"DDS ")
        .then(|| Some((u32_at(dds, 16)?, u32_at(dds, 12)?)))?
}

pub fn picture(packed: &Packed) -> Result<RgbaImage, Error> {
    let read = || zips::read(&mut std::fs::File::open(&packed.pack)?, &packed.entry);
    let bytes = read().map_err(|e| Error::file(&packed.pack, e))?;
    decoded(&bytes, packed.entry.name.ends_with(".split"))
        .ok_or_else(|| Error::format(format!("{}: not a texture known", packed.entry.name)))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn decoded(dds: &[u8], split: bool) -> Option<RgbaImage> {
    const LARGEST: u32 = 16384;
    let (height, width) = (u32_at(dds, 12)?, u32_at(dds, 16)?);
    let known = dds.starts_with(b"DDS ") && dds.get(84..88)? == b"DX10";
    if !known || !(1..=LARGEST).contains(&width) || !(1..=LARGEST).contains(&height) {
        return None;
    }
    let (image_format, fields, block): (_, &[usize], usize) = match u32_at(dds, 128)? {
        28 => (ImageFormat::Rgba8Unorm, &[], 0),
        71 => (ImageFormat::BC1RgbaUnorm, &[4, 4], 8),
        80 => (ImageFormat::BC4RUnorm, &[2, 6], 8),
        83 => (ImageFormat::BC5RgUnorm, &[2, 6, 2, 6], 16),
        98 => (ImageFormat::BC7RgbaUnorm, &[], 16),
        _ => return None,
    };
    let held = dds.get(HEADER..)?;
    let joined = match (split, image_format) {
        (false, _) => held.to_vec(),
        (true, ImageFormat::BC7RgbaUnorm) => bc7_joined(held)?,
        (true, _) => fields_joined(held, fields),
    };
    let length = match block {
        0 => width as usize * height as usize * 4,
        block => width.div_ceil(4) as usize * height.div_ceil(4) as usize * block,
    };
    let surface = Surface {
        width,
        height,
        depth: 1,
        layers: 1,
        mipmaps: 1,
        image_format,
        data: joined.get(..length)?,
    };
    let read = surface.decode_rgba8().ok()?;
    let mut picture = RgbaImage::from_raw(width, height, read.data)?;
    let from = dds.get(32..36)?;
    if from.iter().any(|&channel| channel != 0) {
        for pixel in picture.pixels_mut() {
            let own = pixel.0;
            for (channel, &from) in from.iter().enumerate() {
                pixel.0[channel] = match from {
                    0 => own[channel],
                    1 => 0,
                    2 => 255,
                    from => *own.get(usize::from(from) - 3)?,
                };
            }
        }
    }
    Some(picture)
}

/// Every block's first field, then every block's second, and so on.
fn fields_joined(split: &[u8], fields: &[usize]) -> Vec<u8> {
    let block: usize = fields.iter().sum();
    let count = split.len().checked_div(block).unwrap_or(0);
    let mut blocks = Vec::with_capacity(count * block);
    for at in 0..count {
        let mut before = 0;
        for &field in fields {
            let from = count * before + at * field;
            blocks.extend_from_slice(&split[from..from + field]);
            before += field;
        }
    }
    blocks
}

/// BC7 blocks taken apart: one byte a block for its kind (its mode, or 8 for one with none,
/// 9 an opaque mode 6, 10 an opaque mode 5 with no separate alpha), then every block's
/// endpoints gathered by kind, then every block's indices gathered likewise.
fn bc7_joined(split: &[u8]) -> Option<Vec<u8>> {
    const ORDER: [usize; 11] = [9, 6, 10, 5, 1, 3, 4, 0, 2, 7, 8];
    const ENDPOINTS: [usize; 11] = [8, 8, 8, 8, 8, 9, 9, 8, 8, 6, 7];
    const INDICES: [usize; 11] = [8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 4];

    // The count is not written: it is what makes the kinds' records fill the rest exactly.
    let (mut count, mut filled) = (0, 0);
    while filled < split.len() {
        let kind = usize::from(*split.get(count)?);
        filled += 1 + ENDPOINTS.get(kind)? + INDICES[kind];
        count += 1;
    }
    if filled != split.len() {
        return None;
    }
    let kinds = &split[..count];
    let mut of_kind = [0usize; 11];
    for &kind in kinds {
        of_kind[usize::from(kind)] += 1;
    }
    let (mut endpoints, mut indices, mut at) = ([0usize; 11], [0usize; 11], count);
    for (starts, lengths) in [(&mut endpoints, ENDPOINTS), (&mut indices, INDICES)] {
        for kind in ORDER {
            starts[kind] = at;
            at += of_kind[kind] * lengths[kind];
        }
    }
    let mut blocks = Vec::with_capacity(count * 16);
    for &kind in kinds {
        let kind = usize::from(kind);
        let e = &split[endpoints[kind]..endpoints[kind] + ENDPOINTS[kind]];
        let x = &split[indices[kind]..indices[kind] + INDICES[kind]];
        endpoints[kind] += e.len();
        indices[kind] += x.len();
        let byte = |at: usize| u64::from(e[at]);
        let (low, high) = match kind {
            6 => (
                0x40 | colours(e, 7) | byte(6) << 49 | byte(7) << 56 | byte(8) << 63,
                u64_at(x, 0)?,
            ),
            9 => (0x40 | colours(e, 7) | 0xFFFE << 48, u64_at(x, 0)?),
            5 => (
                0x20 | byte(0) << 6 | colours(&e[1..], 8) | byte(7) << 50 | byte(8) << 58,
                byte(8) >> 6 | unpadded(x, 0)? << 2 | unpadded(x, 4)? << 33,
            ),
            10 => (
                0x20 | colours(e, 8) | 0xFF << 50 | byte(6) << 58,
                byte(6) >> 6 | unpadded(x, 0)? << 2,
            ),
            _ => (u64_at(e, 0)?, u64_at(x, 0)?),
        };
        blocks.extend(low.to_le_bytes());
        blocks.extend(high.to_le_bytes());
    }
    Some(blocks)
}

/// Six colour values of seven bits, all but the first green written as a difference.
fn colours(e: &[u8], from: u32) -> u64 {
    let plus = |a: u8, b: u8| a.wrapping_add(b) & 0x7F;
    let first = e[2];
    let second = plus(e[3], first);
    let values = [
        plus(e[0], first),
        plus(e[1], second),
        first,
        second,
        plus(e[4], first),
        plus(e[5], second),
    ];
    let placed = values.iter().zip(0..);
    placed.fold(0, |all, (&value, at)| {
        all | u64::from(value) << (from + 7 * at)
    })
}

/// Thirty-one bits of indices, written with a clear second bit so that each pair starts even.
fn unpadded(x: &[u8], at: usize) -> Option<u64> {
    let padded = u32_at(x, at)?;
    Some(u64::from(padded & 1 | padded >> 1 & 0x7FFF_FFFE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_texture_is_named_as_a_mod_names_it() {
        for (entry, name) in [
            (
                "Resources/Textures/Things/Door.psd.dds.split",
                Some("things/door"),
            ),
            ("Textures/UI/Icon.png.dds", Some("ui/icon")),
            ("Textures/UI/Icon.dds", None),
            ("Sounds/Door.ogg", None),
            ("textures.info", None),
        ] {
            assert_eq!(texture_named(entry).as_deref(), name, "{entry}");
        }
    }

    fn dds(width: u32, height: u32, format: u32, channels: [u8; 4], blocks: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER];
        bytes[..4].copy_from_slice(b"DDS ");
        bytes[12..16].copy_from_slice(&height.to_le_bytes());
        bytes[16..20].copy_from_slice(&width.to_le_bytes());
        bytes[32..36].copy_from_slice(&channels);
        bytes[84..88].copy_from_slice(b"DX10");
        bytes[128..132].copy_from_slice(&format.to_le_bytes());
        bytes.extend(blocks);
        bytes
    }

    /// Two opaque blocks of one colour each, red 100, green 50 and blue 25 of 127.
    #[test]
    fn blocks_taken_apart_are_put_together_again() {
        let colour = [50, 50, 50, 0, 103, 103];
        let kinds = [10, 9];
        let endpoints = [&colour[..], &colour[..], &[255]].concat();
        let indices = [&[1, 0, 0, 0, 0, 0, 0, 0][..], &[0; 4]].concat();
        let split = [&kinds[..], &endpoints, &indices].concat();
        let picture = decoded(&dds(8, 4, 98, [0; 4], &split), true).unwrap();
        assert_eq!(picture.get_pixel(0, 0).0, [201, 100, 50, 255]);
        assert_eq!(picture.get_pixel(7, 3).0, [201, 101, 51, 255]);
        assert!(decoded(&dds(8, 4, 98, [0; 4], &split[..20]), true).is_none());
        assert!(decoded(&dds(8, 8, 98, [0; 4], &split), true).is_none());
    }

    #[test]
    fn one_channel_is_read_into_those_it_stands_for() {
        let split = [[200, 200], [90, 90]].concat();
        let split = [&split[..], &[0; 12]].concat();
        let picture = decoded(&dds(8, 4, 80, [3, 3, 3, 2], &split), true).unwrap();
        assert_eq!(picture.get_pixel(0, 0).0, [200, 200, 200, 255]);
        assert_eq!(picture.get_pixel(4, 0).0, [90, 90, 90, 255]);
    }

    #[test]
    fn an_expansion_s_texture_is_found_with_the_game_s_and_read_from_its_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path();
        assert!(packed(game).is_empty());
        std::fs::create_dir_all(game.join("Data/Royalty")).unwrap();
        let red = dds(1, 1, 28, [0; 4], &[255, 0, 0, 255]);
        let own = zips::zip_holding(&[("Resources/Textures/A/B.png.dds", &red), ("x.txt", b"")]);
        let added = zips::zip_holding(&[("Textures/C.psd.dds", b"cut")]);
        std::fs::write(game.join(PACK), own).unwrap();
        std::fs::write(game.join("Data/Royalty").join(PACK), added).unwrap();
        let found = packed(game);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["a/b", "c"]);
        let read = picture(&found["a/b"]).unwrap();
        assert_eq!(read.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert!(picture(&found["c"]).is_err());
    }

    #[test]
    #[ignore = "needs RIMSTACK_GAME: a real 1.7 game"]
    fn every_texture_of_the_real_game_is_read() {
        let game = PathBuf::from(std::env::var_os("RIMSTACK_GAME").unwrap());
        let all = packed(&game);
        println!("{} textures", all.len());
        assert!(all.len() > 3000);
        for (name, packed) in all.iter() {
            picture(packed).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
