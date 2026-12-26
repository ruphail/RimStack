use crate::App;
use rimstack_core::mods::conflicts;
use rimstack_core::mods::library::ModId;
use rimstack_core::rimworld::gametextures::{self, Packed};
use rimstack_core::rimworld::paths::Source;
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;
use std::sync::Arc;

impl App {
    pub(super) fn game_textures(&self) -> Arc<BTreeMap<String, Packed>> {
        let game = self.paths().game.clone();
        game.map(|game| gametextures::packed(&game))
            .unwrap_or_default()
    }

    /// How many of the game's own textures a mod has its own version of, those set aside too.
    pub fn game_textures_replaced(&self, id: ModId) -> usize {
        let loaded = self.library();
        let Ok((library, _)) = &*loaded else {
            return 0;
        };
        if library.get(id).is_none_or(|m| m.source == Source::Official) {
            return 0;
        }
        let own = conflicts::files_with_hidden(&self.loaded_folders(library, id));
        if own.is_empty() {
            return 0;
        }
        let game = self.game_textures();
        own.keys().filter(|name| game.contains_key(*name)).count()
    }
}

/// A zip holding the files as they are.
#[cfg(test)]
pub(crate) fn pack(at: &Path, files: &[(&str, &[u8])]) {
    let (mut bytes, mut listed) = (Vec::new(), Vec::new());
    for (name, held) in files {
        let start = bytes.len() as u32;
        let length = (held.len() as u32).to_le_bytes();
        let named = (name.len() as u16).to_le_bytes();
        bytes.extend(0x0403_4b50u32.to_le_bytes());
        bytes.extend([0u8; 14]);
        bytes.extend([&length[..], &length, &named, &[0; 2]].concat());
        bytes.extend(name.as_bytes());
        bytes.extend(*held);
        listed.extend(0x0201_4b50u32.to_le_bytes());
        listed.extend([0u8; 16]);
        listed.extend([&length[..], &length, &named, &[0; 12]].concat());
        listed.extend(start.to_le_bytes());
        listed.extend(name.as_bytes());
    }
    let start = bytes.len() as u32;
    bytes.extend(&listed);
    bytes.extend(0x0605_4b50u32.to_le_bytes());
    bytes.extend([0u8; 8]);
    bytes.extend((listed.len() as u32).to_le_bytes());
    bytes.extend(start.to_le_bytes());
    bytes.extend([0u8; 2]);
    std::fs::write(at, bytes).unwrap();
}

/// A texture of one colour as the game packs it.
#[cfg(test)]
pub(crate) fn packed_square(side: u32, colour: [u8; 4]) -> Vec<u8> {
    let mut dds = vec![0u8; 148];
    dds[..4].copy_from_slice(b"DDS ");
    dds[12..16].copy_from_slice(&side.to_le_bytes());
    dds[16..20].copy_from_slice(&side.to_le_bytes());
    dds[84..88].copy_from_slice(b"DX10");
    dds[128] = 28;
    dds.extend(colour.repeat((side * side) as usize));
    dds
}
