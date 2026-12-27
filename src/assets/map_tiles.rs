//! The map's original BC1 blocks, split into 512-pixel squares. A pan
//! only loads intersecting tiles. The overview stays small and resident.
use super::{Assets, art_cache::ArtCache, portraits};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const SIDE: usize = 8192 / 4; // BC1 blocks per side
const TILE: usize = 512 / 4;
const BYTES: usize = TILE * TILE * 8;

fn path(dir: &Path, tree: bool, x: usize, y: usize) -> PathBuf {
    dir.join(format!("map-{}-{x}-{y}.bc1", u8::from(tree)))
}

fn bounds([l, t, r, b]: [f64; 4]) -> Option<[usize; 4]> {
    if ![l, t, r, b].into_iter().all(f64::is_finite) || l >= r || t >= b {
        return None;
    }
    let [l, t, r, b] = [l, t, r, b].map(|v| v.clamp(0., 1.) * SIDE as f64);
    (l < r && t < b).then_some([
        l.floor() as usize,
        t.floor() as usize,
        r.ceil() as usize,
        b.ceil() as usize,
    ])
}

fn store(dir: &Path, tree: bool, blocks: &[u8]) -> Result<()> {
    ensure!(blocks.len() == SIDE * SIDE * 8, "地図形式が不明です");
    let mut tile = Vec::with_capacity(BYTES);
    for y in 0..SIDE / TILE {
        for x in 0..SIDE / TILE {
            tile.clear();
            for row in y * TILE..(y + 1) * TILE {
                let offset = 8 * (row * SIDE + x * TILE);
                tile.extend_from_slice(&blocks[offset..offset + 8 * TILE]);
            }
            let mut f = crate::assets::kept::temporary(dir)?;
            f.write_all(&tile)?;
            f.as_file().sync_all()?;
            f.persist(path(dir, tree, x, y))?;
        }
    }
    Ok(())
}

fn region(dir: &Path, tree: bool, [x0, y0, x1, y1]: [usize; 4]) -> Result<RgbaImage> {
    let (w, h) = (x1 - x0, y1 - y0);
    let mut blocks = vec![0; w * h * 8];
    for ty in y0 / TILE..y1.div_ceil(TILE) {
        for tx in x0 / TILE..x1.div_ceil(TILE) {
            let tile = std::fs::read(path(dir, tree, tx, ty))?;
            ensure!(tile.len() == BYTES, "地図形式が不明です");
            let left = x0.max(tx * TILE);
            let n = (x1.min((tx + 1) * TILE) - left) * 8;
            for y in y0.max(ty * TILE)..y1.min((ty + 1) * TILE) {
                let from = ((y % TILE) * TILE + left % TILE) * 8;
                let at = ((y - y0) * w + left - x0) * 8;
                blocks[at..at + n].copy_from_slice(&tile[from..from + n]);
            }
        }
    }
    portraits::decode_blocks((w * 4) as u32, (h * 4) as u32, *b"DXT1", &blocks)
}

impl ArtCache {
    fn has_tiles(&self, tree: bool) -> bool {
        self.dir.as_ref().is_some_and(|d| {
            (0..SIDE / TILE).all(|y| {
                (0..SIDE / TILE).all(|x| {
                    path(d, tree, x, y)
                        .metadata()
                        .is_ok_and(|m| m.len() == BYTES as u64)
                })
            })
        })
    }
}

impl Assets {
    pub(crate) fn sheet_preview(&self, texture: &str, tree: bool) -> Result<RgbaImage> {
        if self.is_kept() || !self.art.stores() || self.art.has_tiles(tree) {
            return self.art(texture);
        }
        let preview = super::pak::unkept(|| {
            portraits::with_map(&self.pak, texture, |pixels| {
                if self
                    .art
                    .dir
                    .as_ref()
                    .is_none_or(|dir| store(dir, tree, pixels).is_err())
                {
                    self.art.failed.store(true, Ordering::Relaxed);
                }
            })
        })?;
        let key = format!(
            "raw-{}",
            super::art_cache::file_key(&texture.to_ascii_lowercase())
        );
        self.art
            .image(&key, || Some(preview))
            .context("画像がありません")
    }

    /// Full resolution in normalized map coordinates, rounded out to BC1 boundaries.
    pub fn map_region(&self, tree: bool, rect: [f64; 4]) -> Result<([f64; 4], RgbaImage)> {
        let dir = self.art.dir.as_ref().context("画像がありません")?;
        let area = bounds(rect).context("地図形式が不明です")?;
        Ok((
            area.map(|v| v as f64 / SIDE as f64),
            region(dir, tree, area)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crosses_tile_boundaries_and_clips_to_the_sheet() {
        let dir = tempfile::tempdir().unwrap();
        for (x, y, color) in [
            (0, 0, 0xf800u16),
            (1, 0, 0x07e0),
            (0, 1, 0x001f),
            (1, 1, 0xffff),
        ] {
            let mut block = [0u8; 8];
            block[..2].copy_from_slice(&color.to_le_bytes());
            std::fs::write(path(dir.path(), false, x, y), block.repeat(TILE * TILE)).unwrap();
        }
        let area = [TILE - 1, TILE - 1, TILE + 1, TILE + 1];
        let img = region(dir.path(), false, area).unwrap();
        assert_eq!(img.dimensions(), (8, 8));
        for (x, y, rgb) in [
            (0, 0, [255, 0, 0]),
            (4, 0, [0, 255, 0]),
            (0, 4, [0, 0, 255]),
            (4, 4, [255, 255, 255]),
        ] {
            assert_eq!(img.get_pixel(x, y).0[..3], rgb);
        }
        assert!(region(dir.path(), true, area).is_err());
        assert_eq!(bounds([-1., 0., 2., 1.]), Some([0, 0, SIDE, SIDE]));
        assert!(bounds([1., 0., 2., 1.]).is_none());
        assert!(bounds([0., f64::NAN, 1., 1.]).is_none());
    }
}
