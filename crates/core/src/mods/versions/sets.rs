//! The game finds a directional graphic's sides as `<path>_north` to `_west` and their masks
//! with an `m` after (`Graphic_Multi`), a single graphic's mask as `<path>_m`
//! (`Graphic_Single.MaskSuffix`): these are chosen together.

use super::Texture;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// A set of sides: their base with `*` after, so it never equals a lone texture of that
    /// name. A single graphic: its name, its mask's too.
    pub key: String,
    /// Into the textures given, in name order.
    pub members: Vec<usize>,
}

const SIDES: [&str; 4] = ["_north", "_east", "_south", "_west"];

fn key_of(name: &str) -> String {
    let real = |base: &&str| !base.is_empty() && !base.ends_with('/');
    let unmasked = name.strip_suffix('m').unwrap_or(name);
    let sided = SIDES.iter().find_map(|side| unmasked.strip_suffix(side));
    if let Some(base) = sided.filter(real) {
        return format!("{base}*");
    }
    match name.strip_suffix("_m").filter(real) {
        Some(texture) => texture.to_string(),
        None => name.to_string(),
    }
}

pub fn sets(textures: &[Texture]) -> Vec<Item> {
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, texture) in textures.iter().enumerate() {
        by_key.entry(key_of(&texture.name)).or_default().push(at);
    }
    by_key
        .into_iter()
        .map(|(key, members)| Item { key, members })
        .collect()
}
