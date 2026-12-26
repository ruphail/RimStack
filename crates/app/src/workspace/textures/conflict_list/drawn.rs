use super::{ConflictList, Shown};
use crate::App;
use rimstack_core::base::atomic_file;
use rimstack_core::mods::versions::{self, Source, Version};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

const DRAWN: &str = "drawn-texture-";

/// What an entry's versions are drawn from, by member and version as the list has them.
#[derive(Debug, Clone, Default)]
pub struct Drawn {
    pub files: Vec<Vec<Option<PathBuf>>>,
    /// The same raised where faint.
    pub raised: Vec<Vec<Option<PathBuf>>>,
    /// Of the most opaque pixel, in percent.
    pub peaks: Vec<Vec<Option<u8>>>,
    pub pictures: Vec<Vec<Option<Arc<image::RgbaImage>>>>,
}

impl ConflictList {
    pub fn members_of(&self, entry: usize) -> Vec<Shown> {
        let members = self.entries[entry].item.members.iter();
        members.map(|&t| self.textures[t].clone()).collect()
    }
}

impl App {
    /// The pictures written to draw versions and to raise faint ones, from an earlier reading.
    pub fn forget_drawn(&self) {
        self.forget_cached(DRAWN);
        self.forget_raised();
    }

    /// For an entry's textures, as `ConflictList::members_of` gives them.
    pub fn drawn(&self, members: &[Shown]) -> Drawn {
        let mut drawn = Drawn::default();
        for shown in members {
            let versions = shown.texture.versions.iter().zip(&shown.viewable);
            let read: Vec<(Option<PathBuf>, Option<Arc<image::RgbaImage>>)> = versions
                .map(|(version, viewable)| {
                    let picture = versions::picture_of(version)
                        .inspect_err(|problem| rimstack_core::problem!("{problem}"))
                        .ok();
                    let file = viewable
                        .clone()
                        .or_else(|| self.drawn_file(version, picture.as_ref()?));
                    (file, picture.map(Arc::new))
                })
                .collect();
            let (files, pictures): (Vec<_>, Vec<_>) = read.into_iter().unzip();
            let opacities: Vec<_> = files
                .iter()
                .map(|f| {
                    f.as_ref()
                        .and_then(|f| self.opacity_of(&f.to_string_lossy()))
                })
                .collect();
            drawn.peaks.push(
                opacities
                    .iter()
                    .map(|o| o.as_ref().map(|o| o.peak))
                    .collect(),
            );
            let raised = opacities
                .into_iter()
                .map(|o| o.and_then(|o| o.raised).map(PathBuf::from));
            drawn.raised.push(raised.collect());
            drawn.files.push(files);
            drawn.pictures.push(pictures);
        }
        drawn
    }

    /// Written once for a version the window cannot draw as it is: one in a DDS or a pack.
    fn drawn_file(&self, version: &Version, picture: &image::RgbaImage) -> Option<PathBuf> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let stamp = |file: &PathBuf| std::fs::metadata(file).and_then(|m| m.modified()).ok();
        for file in &version.files {
            (file, stamp(file)).hash(&mut hasher);
        }
        if let Source::Pack(packed) = &version.source {
            (&packed.pack, &packed.entry.name, stamp(&packed.pack)).hash(&mut hasher);
        }
        let to = self
            .data_dir()
            .join("cache")
            .join(format!("{DRAWN}{:016x}.png", hasher.finish()));
        if to.is_file() {
            return Some(to);
        }
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
        atomic_file::write(&to, png.into_inner())
            .inspect_err(|problem| rimstack_core::problem!("{problem}"))
            .ok()?;
        Some(to)
    }
}
