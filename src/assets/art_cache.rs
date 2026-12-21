//! Prepared UI art kept between starts. The first start with a game build
//! decodes each texture from the local PAK, prepares it with `icon_art` and
//! writes the result as PNG under the editor's data folder (Art); later starts
//! read those files. The editor ships none of them: each folder is made on
//! the user's PC from the user's own game files.
use image::{ImageFormat, RgbaImage};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// Raise when the preparation changes, so earlier results are not reused.
const RECIPE: u32 = 5;

/// Present once every image of the build is prepared.
const COMPLETE: &str = "complete";
/// What a complete folder holds; raised when preparation makes more
/// images, so an older folder is completed once more.
const COMPLETE_SET: &[u8] = b"3";

pub(super) struct ArtCache {
    dir: Option<PathBuf>,
}

impl ArtCache {
    /// The folder for one game build. The PAK's length tells apart builds
    /// that share a version number. Without a data folder, or when the
    /// folder cannot be made, every image is prepared again in memory.
    pub(super) fn open(version: &str, pak: &Path) -> Self {
        let dir = crate::home::sub("Art").and_then(|art| {
            let len = std::fs::metadata(pak).ok()?.len();
            let build = format!("v{version}-{len:x}-r");
            let dir = art.join(format!("{build}{RECIPE}"));
            std::fs::create_dir_all(&dir).ok()?;
            // The same build prepared by an earlier recipe is never read
            // again: let it go.
            for e in std::fs::read_dir(&art).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(r) = name.strip_prefix(&build)
                    && r.parse::<u32>().is_ok_and(|r| r < RECIPE)
                {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
            Some(dir)
        });
        Self { dir }
    }

    /// Removes every prepared folder of one game build, whatever recipe.
    pub(super) fn forget(version: &str, pak: &Path) -> std::io::Result<()> {
        let Some(art) = crate::home::sub("Art") else {
            return Ok(());
        };
        let len = std::fs::metadata(pak)?.len();
        let build = format!("v{version}-{len:x}-r");
        for e in std::fs::read_dir(&art).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(&build) {
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(())
    }

    /// Without a cache, for reading tables only and for tests.
    pub(super) fn none() -> Self {
        Self { dir: None }
    }

    /// Whether prepared images are kept on disk at all.
    pub(super) fn stores(&self) -> bool {
        self.dir.is_some()
    }

    /// Whether every image of the build was prepared at once, which a
    /// start from the kept copy needs.
    pub(super) fn complete(&self) -> bool {
        self.dir
            .as_ref()
            .and_then(|d| std::fs::read(d.join(COMPLETE)).ok())
            .is_some_and(|set| set == COMPLETE_SET)
    }

    /// Notes that every image of the build is prepared.
    pub(super) fn mark_complete(&self) {
        if let Some(d) = &self.dir {
            let _ = std::fs::write(d.join(COMPLETE), COMPLETE_SET);
        }
    }

    /// Removes the stored images whose keys start with `prefix`.
    pub(super) fn remove_prefixed(&self, prefix: &str) {
        let Some(dir) = &self.dir else { return };
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".png"))
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Whether the image for `key` is already on disk.
    pub(super) fn has(&self, key: &str) -> bool {
        self.dir
            .as_ref()
            .is_some_and(|d| d.join(format!("{key}.png")).is_file())
    }

    /// The prepared image stored under `key`, or `make`'s result, which is
    /// then stored. A stored file that does not decode is made again. An
    /// image the game lacks (`None`) is not recorded.
    pub(super) fn image(
        &self,
        key: &str,
        make: impl FnOnce() -> Option<RgbaImage>,
    ) -> Option<RgbaImage> {
        let path = self.dir.as_ref().map(|d| d.join(format!("{key}.png")));
        if let Some(stored) = path
            .as_ref()
            .and_then(|p| image::open(p).ok())
            .map(|i| i.into_rgba8())
        {
            return Some(stored);
        }
        // What it reads from the game is not needed again once kept.
        let made = super::pak::unkept(make)?;
        if let (Some(dir), Some(path)) = (&self.dir, &path) {
            // Written beside and renamed, so a stopped start or a second
            // editor never leaves half a file under the final name.
            let _ = tempfile::NamedTempFile::new_in(dir).ok().and_then(|tmp| {
                made.write_to(&mut BufWriter::new(tmp.as_file()), ImageFormat::Png)
                    .ok()?;
                tmp.persist(path).ok()
            });
        }
        Some(made)
    }
}

impl ArtCache {
    /// Bytes stored under `key`, or `make`'s result, which is then stored.
    pub(super) fn data(
        &self,
        key: &str,
        make: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let path = self.dir.as_ref().map(|d| d.join(format!("{key}.json")));
        if let Some(stored) = path.as_ref().and_then(|p| std::fs::read(p).ok()) {
            return Some(stored);
        }
        let made = super::pak::unkept(make)?;
        if let (Some(dir), Some(path)) = (&self.dir, &path) {
            let _ = tempfile::NamedTempFile::new_in(dir).ok().and_then(|tmp| {
                std::fs::write(tmp.path(), &made).ok()?;
                tmp.persist(path).ok()
            });
        }
        Some(made)
    }
}

/// A file name for a key such as `Favorite(2)`: letters, digits and `-`.
pub(super) fn file_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_plain_file_names() {
        assert_eq!(file_key("Favorite(2)"), "Favorite-2");
        assert_eq!(file_key("RankStar(true)"), "RankStar-true");
        assert_eq!(file_key("Lucky"), "Lucky");
    }

    #[test]
    fn stores_and_reuses() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ArtCache {
            dir: Some(dir.path().to_owned()),
        };
        let img = RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 128]));
        assert_eq!(cache.image("a", || Some(img.clone())), Some(img.clone()));
        assert_eq!(cache.image("a", || panic!("made twice")), Some(img));
        assert_eq!(cache.image("b", || None), None);
        assert!(!dir.path().join("b.png").exists());
        assert!(ArtCache::none().image("c", || None).is_none());
    }
}
