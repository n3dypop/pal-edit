//! Prepared UI art kept between starts. The first start with a game build
//! decodes each texture from the local PAK, prepares it with `icon_art` and
//! writes the result as PNG under the editor's data folder (Art); later starts
//! read those files. The editor ships none of them: each folder is made on
//! the user's PC from the user's own game files.
use image::{ImageFormat, RgbaImage};
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Raise when the preparation changes, so earlier results are not reused.
const RECIPE: u32 = 8;

/// Present once every image of the build is prepared.
const COMPLETE: &str = "complete";
type Inventory = BTreeMap<String, (u64, std::time::SystemTime)>;

// Directory enumeration supplies size and modification time without
// reopening and decoding thousands of textures at every start.
fn inventory(dir: &Path) -> Option<Inventory> {
    let mut files = Inventory::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name.ends_with(".png") || name.ends_with(".json") || name.ends_with(".bc1") {
            let meta = entry.metadata().ok()?;
            if !meta.is_file() || meta.len() == 0 {
                return None;
            }
            files.insert(name, (meta.len(), meta.modified().ok()?));
        }
    }
    (!files.is_empty()).then_some(files)
}

#[derive(Default)]
pub(super) struct ArtCache {
    pub(super) dir: Option<PathBuf>,
    pub(super) failed: AtomicBool,
}

fn build_name(name: &str) -> Option<(&str, u32)> {
    let (version, rest) = name.strip_prefix('v')?.split_once('-')?;
    let (build, recipe) = rest.split_once("-r")?;
    // Recognize the previous, length-only format for retirement too.
    let len = if let Some((len, time)) = build.split_once("-t") {
        if !time.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(time, 16).ok()?;
        len
    } else {
        build
    };
    if !super::kept::valid_version(version)
        || !len.bytes().all(|b| b.is_ascii_hexdigit())
        || !recipe.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    u64::from_str_radix(len, 16).ok()?;
    Some((version, recipe.parse().ok()?))
}

fn read_image(path: &Path) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::open(path).ok()?;
    let mut limits = image::Limits::default();
    let side = if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("ui-") || n.starts_with("raw-"))
    {
        4096
    } else {
        512
    };
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

impl ArtCache {
    /// The folder for one game build. Use the same size and modification
    /// time as the source cache. Without a data folder, or when the
    /// folder cannot be made, every image is prepared again in memory.
    pub(super) fn open(version: &str, pak: &Path) -> Self {
        Self::in_folder(version, pak, crate::home::sub("Art"))
    }

    pub(super) fn in_folder(version: &str, pak: &Path, folder: Option<PathBuf>) -> Self {
        let dir = folder.and_then(|art| {
            let (len, time) = super::kept::stamp(pak)?;
            let build = format!("v{version}-{len:x}-t{time:x}-r");
            let dir = art.join(format!("{build}{RECIPE}"));
            std::fs::create_dir_all(&dir).ok()?;
            Some(dir)
        });
        Self {
            dir,
            ..Self::default()
        }
    }

    /// Removes every prepared folder of one game build, whatever recipe.
    pub(super) fn forget(version: &str, pak: &Path) -> std::io::Result<()> {
        let Some(art) = crate::home::sub("Art") else {
            return Ok(());
        };
        let (len, time) = super::kept::stamp(pak)
            .ok_or_else(|| std::io::Error::other("ゲーム本体の PAK が見つかりません"))?;
        let build = format!("v{version}-{len:x}-t{time:x}-r");
        let legacy = format!("v{version}-{len:x}-r");
        for e in std::fs::read_dir(&art).into_iter().flatten().flatten() {
            let name = e.file_name();
            if e.file_type()?.is_dir()
                && name.to_str().is_some_and(|s| {
                    (s.starts_with(&build) || s.starts_with(&legacy)) && build_name(s).is_some()
                })
            {
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(())
    }

    pub(super) fn retire(&self, version: &str) {
        let Some(dir) = &self.dir else { return };
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_file()) && super::kept::expired_temp(&e) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let Some(parent) = dir.parent() else { return };
        for e in std::fs::read_dir(parent).into_iter().flatten().flatten() {
            let name = e.file_name();
            if e.file_type().is_ok_and(|t| t.is_dir())
                && let Some((old, recipe)) = name.to_str().and_then(build_name)
                && (super::kept::older(old, version) || (old == version && recipe < RECIPE))
                && e.path().join(COMPLETE).is_file()
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Without a cache, for reading tables only and for tests.
    pub(super) fn none() -> Self {
        Self::default()
    }

    /// Whether prepared images are kept on disk at all.
    pub(super) fn stores(&self) -> bool {
        self.dir.is_some()
    }

    /// Whether every image of the build was prepared at once, which a
    /// start from the kept copy needs.
    pub(super) fn complete(&self) -> bool {
        let Some(dir) = &self.dir else {
            return false;
        };
        let Some(expected) = std::fs::read(dir.join(COMPLETE))
            .ok()
            .and_then(|v| serde_json::from_slice::<Inventory>(&v).ok())
        else {
            return false;
        };
        !expected.is_empty()
            && inventory(dir).is_some_and(|found| {
                expected
                    .iter()
                    .all(|(name, info)| found.get(name) == Some(info))
            })
    }

    pub(super) fn mark_complete(&self) -> bool {
        self.write_inventory().is_some()
    }

    fn write_inventory(&self) -> Option<()> {
        let dir = self.dir.as_ref()?;
        if self.failed.load(Ordering::Relaxed) {
            return None;
        }
        let list = inventory(dir)?;
        let mut tmp = crate::assets::kept::temporary(dir).ok()?;
        serde_json::to_writer(tmp.as_file_mut(), &list).ok()?;
        tmp.as_file().sync_all().ok()?;
        tmp.persist(dir.join(COMPLETE)).ok()?;
        Some(())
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
            .is_some_and(|d| read_image(&d.join(format!("{key}.png"))).is_some())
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
        if let Some(stored) = path.as_ref().and_then(|p| read_image(p)) {
            return Some(stored);
        }
        // What it reads from the game is not needed again once kept.
        let made = super::pak::unkept(make)?;
        if let (Some(dir), Some(path)) = (&self.dir, &path) {
            // Written beside and renamed, so a stopped start or a second
            // editor never leaves half a file under the final name.
            let saved = crate::assets::kept::temporary(dir).ok().and_then(|tmp| {
                {
                    let mut writer = BufWriter::new(tmp.as_file());
                    made.write_to(&mut writer, ImageFormat::Png).ok()?;
                    writer.flush().ok()?;
                }
                tmp.as_file().sync_all().ok()?;
                tmp.persist(path).ok()
            });
            if saved.is_none() {
                self.failed.store(true, Ordering::Relaxed);
            }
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
        if let Some(stored) = path.as_ref().and_then(|p| std::fs::read(p).ok())
            && serde_json::from_slice::<serde::de::IgnoredAny>(&stored).is_ok()
        {
            return Some(stored);
        }
        let made = super::pak::unkept(make)?;
        if let (Some(dir), Some(path)) = (&self.dir, &path) {
            let saved = crate::assets::kept::temporary(dir).ok().and_then(|tmp| {
                std::fs::write(tmp.path(), &made).ok()?;
                tmp.as_file().sync_all().ok()?;
                tmp.persist(path).ok()
            });
            if saved.is_none() {
                self.failed.store(true, Ordering::Relaxed);
            }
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
    fn updated_pak_has_its_own_image_cache_even_at_the_same_length() {
        let dir = tempfile::tempdir().unwrap();
        let pak = dir.path().join("test.pak");
        let f = std::fs::File::create(&pak).unwrap();
        let open = || ArtCache::in_folder("1.2.3.4", &pak, Some(dir.path().to_owned()));
        let old = open();
        old.image("face", || Some(RgbaImage::new(2, 2))).unwrap();
        assert!(open().has("face"));
        let time = f.metadata().unwrap().modified().unwrap();
        f.set_modified(time + std::time::Duration::from_secs(10))
            .unwrap();
        let next = open();
        assert!(next.stores() && !next.has("face"));
        assert_ne!(old.dir, next.dir);
    }

    #[test]
    fn stores_and_reuses() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ArtCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        };
        let img = RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 128]));
        assert_eq!(cache.image("a", || Some(img.clone())), Some(img.clone()));
        assert!(cache.mark_complete());
        assert!(cache.complete());
        assert_eq!(cache.image("a", || panic!("made twice")), Some(img.clone()));
        let file = dir.path().join("a.png");
        std::fs::write(&file, b"truncated").unwrap();
        assert!(!cache.complete() && !cache.has("a"));
        assert!(cache.image("a", || Some(img)).is_some());
        assert!(cache.mark_complete() && cache.complete());
        std::fs::remove_file(file).unwrap();
        assert!(!cache.complete());
        assert_eq!(cache.image("b", || None), None);
        assert!(!dir.path().join("b.png").exists());
        assert!(ArtCache::none().image("c", || None).is_none());
    }
}

#[cfg(test)]
#[test]
fn only_generated_art_names_can_be_retired() {
    assert_eq!(build_name("v1.2.3.4-ff-r3"), Some(("1.2.3.4", 3)));
    assert_eq!(build_name("v1.2.3.4-ff-tabc-r8"), Some(("1.2.3.4", 8)));
    for name in [
        "v1.2.3.4-ff-t-r8",
        "v1.2.3.4-ff-t+1-r8",
        "v1.2.3.4-ff-tabc-r8-backup",
        "v1.2.3.4-ff-r3-backup",
        "v1.2.3.4-ff-r+4",
        "v1.2.3.4-ff-rbackup",
        "v1.2.3.4--r3",
    ] {
        assert!(build_name(name).is_none());
    }
}

#[cfg(test)]
#[test]
fn oversized_images_are_not_opened_as_faces() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face-a.png");
    RgbaImage::new(513, 1).save(&path).unwrap();
    assert!(read_image(&path).is_none());
    let path = dir.path().join("raw-a.png");
    RgbaImage::new(11000, 1).save(&path).unwrap();
    assert!(read_image(&path).is_none());
}
