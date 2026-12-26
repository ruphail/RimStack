use super::conflict_list::ConflictList;
use crate::App;
use rayon::prelude::*;
use rimstack_core::mods::opacity;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

const RAISED: &str = "raised-texture-";

/// Three quarters: 3% of the game's textures peak lower, and raising one that does not
/// hardly shows.
const FAINT: u8 = 191;

#[derive(Debug, Clone, PartialEq)]
pub struct Opacity {
    /// Of its most opaque pixel, in percent.
    pub peak: u8,
    /// Where the picture is, its opacity raised, when it is faint.
    pub raised: Option<String>,
}

impl App {
    /// `None` for a file that is no picture.
    pub fn opacity_of(&self, file: &str) -> Option<Opacity> {
        let written = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (file, written).hash(&mut hasher);
        let name = format!("{RAISED}{:016x}.png", hasher.finish());
        let to = self.data_dir().join("cache").join(name);
        let peak = opacity::read(Path::new(file), FAINT, &to)
            .inspect_err(|problem| rimstack_core::problem!("{problem}"))
            .ok()?;
        Some(Opacity {
            peak: ((f32::from(peak) / 2.55).round() as u8).max(peak.min(1)),
            raised: (1..FAINT)
                .contains(&peak)
                .then(|| to.to_string_lossy().into_owned()),
        })
    }

    /// By texture and version, as the list has them: whether it is faint.
    pub fn faint_in(&self, list: &ConflictList) -> Vec<Vec<bool>> {
        let digests = self.texture_digests();
        let faint = |file: &Option<PathBuf>| {
            let file = file.as_deref()?;
            digests.peak_of(file, || {
                opacity::peak_of(file)
                    .inspect_err(|problem| rimstack_core::problem!("{problem}"))
                    .ok()
            })
        };
        let is_faint = |file| faint(file).is_some_and(|peak| (1..FAINT).contains(&peak));
        let read = list
            .textures
            .par_iter()
            .map(|t| t.viewable.iter().map(is_faint).collect())
            .collect();
        self.keep_texture_digests();
        read
    }

    pub fn forget_raised(&self) {
        self.forget_cached(RAISED);
    }
}

#[cfg(test)]
mod tests {
    use crate::workspace::tests::installed;
    use image::{Rgba, RgbaImage};

    #[test]
    fn only_a_texture_seen_through_everywhere_is_raised() {
        let (tmp, app) = installed();
        let file = tmp.path().join("picture.png");
        let read = |alpha: u8| {
            RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, alpha]))
                .save(&file)
                .unwrap();
            app.forget_raised();
            app.opacity_of(&file.to_string_lossy()).unwrap()
        };
        let cloud = read(12);
        assert_eq!(cloud.peak, 5);
        let raised = image::open(cloud.raised.unwrap()).unwrap().to_rgba8();
        assert_eq!(raised.get_pixel(0, 0).0, [1, 2, 3, 255]);
        assert_eq!(read(1).peak, 1, "never told as fully clear");
        assert_eq!(read(219).raised, None);
        assert_eq!(read(0).raised, None);
    }
}
