use super::{pak::Pak, reader::Reader, tables::Table};
use anyhow::{Context, Result, ensure};
use image::{ImageFormat, RgbaImage};
use std::collections::HashMap;

type Icons = HashMap<String, String>;

pub(super) struct Portraits {
    icons: Icons,
    skins: Icons,
    /// Faces in the game's icon folder by the name in their file
    /// (`T_<name>_icon_normal`), lower case, for characters the icon table
    /// leaves out.
    files: Icons,
}

/// Prefixes and suffixes the game puts on a character it reuses for an
/// arena, a quest, a tower or a raid; the face is the plain character's.
const PREFIXES: [&str; 6] = ["boss_", "gym_", "police_", "raid_", "arena_", "human_"];
const SUFFIXES: [&str; 13] = [
    "_quest", "_ally", "_tower", "_field", "_invader", "_otomo", "_green", "_small", "_old",
    "_head", "_hand", "_left", "_right",
];

/// The names a face may be kept under for `id`, the most specific first.
fn candidates(id: &str) -> Vec<String> {
    let mut out = vec![id.to_ascii_lowercase()];
    let mut i = 0;
    while i < out.len() && out.len() < 64 {
        let name = out[i].clone();
        let mut next = vec![];
        for p in PREFIXES {
            if let Some(rest) = name.strip_prefix(p) {
                next.push(rest.to_owned());
            }
        }
        for s in SUFFIXES {
            if let Some(rest) = name.strip_suffix(s) {
                next.push(rest.to_owned());
            }
        }
        // A trailing number or `_otomo_…` part names a variant.
        if let Some((head, tail)) = name.rsplit_once('_')
            && (tail.chars().all(|c| c.is_ascii_digit()) || head.ends_with("_otomo"))
        {
            next.push(head.to_owned());
        }
        if let Some(pos) = name.find("_otomo_") {
            next.push(name[..pos].to_owned());
        }
        for n in next {
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
        }
        i += 1;
    }
    out
}

pub(super) fn icon_table(pak: &Pak, stem: &str) -> Result<Icons> {
    let t = Table::load(pak, stem)?;
    let (count, mut r) = t.rows()?;
    let mut entries = Icons::new();
    for _ in 0..count {
        let id = r.name(&t.names)?.to_ascii_lowercase();
        if t.data[r.pos..].starts_with(&[0x80, 3, 1]) {
            r.take(3)?;
            continue;
        }
        r.expect(&[0, 3])?;
        let package = r.name(&t.names)?;
        let texture = r.name(&t.names)?;
        r.expect(&[0; 4])?;
        let relative = package
            .strip_prefix("/Game/")
            .context("アイコンの参照先が不正です")?;
        ensure!(
            relative
                .rsplit('/')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(&texture)),
            "テクスチャ名が一致しません"
        );
        if texture.eq_ignore_ascii_case("T_dummy_icon") {
            continue;
        }
        let path = format!("Pal/Content/{relative}");
        if pak.raw_size(&format!("{path}.uexp")).is_ok() {
            ensure!(
                entries.insert(id, path).is_none(),
                "アイコン ID が重複しています"
            );
        }
    }
    t.check_end(&r)?;
    Ok(entries)
}

impl Portraits {
    pub fn load(pak: &Pak) -> Result<Self> {
        let mut files = Icons::new();
        for path in pak.files_in("pal/content/pal/texture/palicon/", "_icon_normal.uasset") {
            let base = path.strip_suffix(".uasset").unwrap_or(path);
            if let Some(name) = base
                .rsplit('/')
                .next()
                .and_then(|n| n.strip_prefix("t_"))
                .and_then(|n| n.strip_suffix("_icon_normal"))
            {
                files
                    .entry(name.to_owned())
                    .or_insert_with(|| base.to_owned());
            }
        }
        Ok(Self {
            icons: icon_table(pak, "DT_PalCharacterIconDataTable")?,
            skins: icon_table(pak, "DT_PalCharacterIconDataTable_SkinOverride")?,
            files,
        })
    }

    /// Every face texture the game has, each once.
    pub fn paths(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self
            .icons
            .values()
            .chain(self.skins.values())
            .chain(self.files.values())
            .map(String::as_str)
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The textures that may hold the face of `id` (in `skin`), best
    /// first; `base` is its species.
    pub fn paths_for(&self, id: &str, skin: Option<&str>, base: Option<&str>) -> Vec<&str> {
        let mut paths: Vec<&String> = [
            skin.and_then(|s| self.skins.get(&s.to_ascii_lowercase())),
            self.icons.get(&id.to_ascii_lowercase()),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Characters reused for an arena, a quest or a raid share the
        // plain character's face; a few faces are only in the icon folder.
        // A boss form's own variant (BOSS_ChickenPal_Gold) comes before its
        // species' face.
        let names = candidates(id);
        for name in &names[1..] {
            paths.extend(self.icons.get(name));
        }
        paths.extend(
            base.filter(|s| !s.eq_ignore_ascii_case(id))
                .and_then(|s| self.icons.get(&s.to_ascii_lowercase())),
        );
        for name in &names {
            paths.extend(self.files.get(name));
            paths.extend(self.files.get(&format!("human_{name}")));
        }
        // Then a character whose ID ends in the name, as a merchant
        // `DarkTrader` is `Male_DarkTrader01`; the shortest such ID.
        for name in &names {
            if name.len() < 5 || !name.bytes().any(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            // A numbered outfit, as `Ranger04` is `Female_Ranger01_v04`.
            let split = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            if name.len() - split == 2 {
                let outfit = format!("{}01_v{}", &name[..split], &name[split..]);
                let mut near: Vec<(&String, &String)> = self
                    .files
                    .iter()
                    .chain(self.icons.iter())
                    .filter(|(k, _)| k.ends_with(&outfit))
                    .collect();
                near.sort_by_key(|(k, _)| (k.len(), *k));
                paths.extend(near.into_iter().map(|(_, v)| v).take(1));
            }
            let mut near: Vec<(&String, &String)> = self
                .icons
                .iter()
                .chain(self.files.iter())
                .filter(|(k, _)| {
                    k.trim_end_matches(|c: char| c.is_ascii_digit())
                        .ends_with(name.trim_end_matches(|c: char| c.is_ascii_digit()))
                })
                .collect();
            near.sort_by_key(|(k, _)| (k.len(), *k));
            paths.extend(near.into_iter().map(|(_, v)| v).take(1));
        }
        let mut out: Vec<&str> = Vec::with_capacity(paths.len());
        for p in paths {
            if !out.contains(&p.as_str()) {
                out.push(p);
            }
        }
        out
    }
}

/// Small menu icons use an inline, uncompressed BGRA mip instead of DXT.
pub(super) fn bgra_icon(pak: &Pak, path: &str, side: u32) -> Result<RgbaImage> {
    let image = bgra_icon_auto(pak, path)?;
    ensure!(image.dimensions() == (side, side));
    Ok(image)
}

pub(super) fn bgra_icon_auto(pak: &Pak, path: &str) -> Result<RgbaImage> {
    let export = pak.load(&format!("{path}.uexp"))?;
    let fmt = b"PF_B8G8R8A8\0";
    let mut r = Reader::new(&export);
    r.pos = export
        .windows(fmt.len())
        .position(|v| v == fmt)
        .and_then(|pos| pos.checked_sub(16))
        .context("未対応のアイコン形式です")?;
    let (w, h) = (r.u32()?, r.u32()?);
    ensure!((1..=512).contains(&w) && (1..=512).contains(&h));
    for value in [1, 12] {
        ensure!(r.u32()? == value);
    }
    r.expect(fmt)?;
    let size = w * h * 4;
    for value in [0, 1, 72, size, size] {
        ensure!(r.u32()? == value);
    }
    let position = r.u64()?;
    ensure!(position == pak.raw_size(&format!("{path}.uasset"))? + r.pos as u64);
    let mut buf = r.take(size as usize)?.to_vec();
    ensure!(r.u32()? == w && r.u32()? == h && r.u32()? == 1);
    for p in buf.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    RgbaImage::from_raw(w, h, buf).context("アイコンの寸法が不正です")
}

/// A one-channel texture (PF_G8) stored inline, such as a noise map:
/// width, height and one byte a pixel.
pub(super) fn g8(pak: &Pak, path: &str) -> Result<(u32, u32, Vec<u8>)> {
    let export = pak.load(&format!("{path}.uexp"))?;
    let fmt = b"PF_G8\0";
    let mut r = Reader::new(&export);
    r.pos = export
        .windows(fmt.len())
        .position(|v| v == fmt)
        .and_then(|pos| pos.checked_sub(16))
        .context("未対応のテクスチャです")?;
    let (w, h) = (r.u32()?, r.u32()?);
    ensure!((1..=1024).contains(&w) && (1..=1024).contains(&h));
    ensure!(r.u32()? == 1 && r.u32()? == 6);
    r.expect(fmt)?;
    let size = w * h;
    for value in [0, 1, 72, size, size] {
        ensure!(r.u32()? == value, "未対応の画像格納形式です");
    }
    let position = r.u64()?;
    ensure!(position == pak.raw_size(&format!("{path}.uasset"))? + r.pos as u64);
    let pixels = r.take(size as usize)?.to_vec();
    ensure!(r.u32()? == w && r.u32()? == h && r.u32()? == 1);
    Ok((w, h, pixels))
}

pub(super) fn tint(icon: &mut RgbaImage, color: u32) {
    let [_, r, g, b] = color.to_be_bytes();
    for p in icon.pixels_mut() {
        for (c, mul) in p.0.iter_mut().zip([r, g, b]) {
            *c = ((u16::from(*c) * u16::from(mul) + 127) / 255) as u8;
        }
    }
}

/// Decode the first mip from either inline or external Unreal bulk data.
/// The DDS wrapper lives only for the duration of image decoding.
pub(super) fn texture(pak: &Pak, path: &str) -> Result<RgbaImage> {
    with_map(pak, path, |_| {})
}

pub(super) fn with_map(pak: &Pak, path: &str, save: impl FnOnce(&[u8])) -> Result<RgbaImage> {
    let export = pak.load(&format!("{path}.uexp"))?;
    let offset = export
        .windows(6)
        .position(|w| w == b"PF_DXT")
        .and_then(|pos| pos.checked_sub(16))
        .context("未対応のテクスチャです")?;
    let mut r = Reader::new(&export);
    r.pos = offset;
    let (w, h, depth) = (r.u32()?, r.u32()?, r.u32()?);
    // The map folder holds the 8192-pixel sheets, and small marks too.
    let in_map = path
        .to_ascii_lowercase()
        .starts_with("pal/content/pal/texture/ui/map/");
    let limit = if in_map { 8192 } else { 4096 };
    let map = in_map && w == 8192 && h == 8192;
    ensure!(
        (1..=limit).contains(&w) && (1..=limit).contains(&h) && depth == 1,
        "テクスチャの解像度が不正です"
    );
    ensure!(r.u32()? == 8, "テクスチャ形式が不正です");
    let (fourcc, block_bytes) = match r.take(8)? {
        b"PF_DXT1\0" => (*b"DXT1", 8),
        b"PF_DXT5\0" => (*b"DXT5", 16),
        _ => anyhow::bail!("未対応の DXT 形式です"),
    };
    ensure!(
        r.u32()? == 0 && r.u32()? > 0,
        "最上位のミップマップがありません"
    );
    let (flags, size, stored, position) = (r.u32()?, r.u32()?, r.u32()?, r.u64()?);
    ensure!(
        size == stored && size == w.div_ceil(4) * h.div_ceil(4) * block_bytes,
        "テクスチャのサイズが不正です"
    );
    let bulk;
    let pixels = if flags == 72 {
        let package_size = pak.raw_size(&format!("{path}.uasset"))?;
        ensure!(
            position == package_size + r.pos as u64,
            "インライン画像の位置が不正です"
        );
        r.take(size as usize)?
    } else {
        ensure!(flags & 1 != 0 && position == 0, "未対応の画像格納形式です");
        bulk = pak.load(&format!("{path}.ubulk"))?;
        bulk.get(..size as usize)
            .context("画像データが途中で切れています")?
    };
    ensure!(
        r.u32()? == w && r.u32()? == h && r.u32()? == depth,
        "ミップマップの寸法が一致しません"
    );

    if map {
        ensure!(
            fourcc == *b"DXT1" && w == 8192 && h == 8192,
            "地図形式が不明です"
        );
        save(pixels);
        // Average each 4x4 BC1 block directly. Avoid a 256 MiB temporary RGBA map.
        let mut preview = RgbaImage::new(w / 4, h / 4);
        for (p, block) in preview.pixels_mut().zip(pixels.as_chunks::<8>().0) {
            let color = |lo, hi| {
                let v = u32::from(u16::from_le_bytes([lo, hi]));
                [
                    (v >> 11) * 255 / 31,
                    ((v >> 5) & 63) * 255 / 63,
                    (v & 31) * 255 / 31,
                ]
            };
            let a = color(block[0], block[1]);
            let b = color(block[2], block[3]);
            let four =
                u16::from_le_bytes([block[0], block[1]]) > u16::from_le_bytes([block[2], block[3]]);
            let index = u32::from_le_bytes(block[4..].try_into()?);
            let lo = index & 0x55555555;
            let hi = (index >> 1) & 0x55555555;
            let n2 = (!lo & hi).count_ones();
            let n3 = (lo & hi).count_ones();
            let n1 = (lo & !hi).count_ones();
            let n0 = 16 - n1 - n2 - n3;
            let (wa, wb, total) = if four {
                (3 * n0 + 2 * n2 + n3, 3 * n1 + n2 + 2 * n3, 48)
            } else {
                (2 * n0 + n2, 2 * n1 + n2, 32)
            };
            for i in 0..3 {
                p[i] = ((a[i] * wa + b[i] * wb) / total) as u8;
            }
            p[3] = 255;
        }
        return Ok(preview);
    }
    decode_blocks(w, h, fourcc, pixels)
}

pub(super) fn decode_blocks(w: u32, h: u32, fourcc: [u8; 4], pixels: &[u8]) -> Result<RgbaImage> {
    let size = u32::try_from(pixels.len())?;
    let mut header = [0u32; 31];
    header[..7].copy_from_slice(&[124, 0x81007, h, w, size, 0, 1]);
    header[18..21].copy_from_slice(&[32, 4, u32::from_le_bytes(fourcc)]);
    header[26] = 4096;
    let mut dds = Vec::with_capacity(128 + pixels.len());
    dds.extend_from_slice(b"DDS ");
    dds.extend(header.into_iter().flat_map(u32::to_le_bytes));
    dds.extend_from_slice(pixels);
    Ok(image::load_from_memory_with_format(&dds, ImageFormat::Dds)?.into_rgba8())
}

#[cfg(test)]
#[test]
fn outfit_search_includes_the_original_id_after_exact_hits() {
    let mut p = Portraits {
        icons: Icons::new(),
        skins: Icons::new(),
        files: [
            ("male_darktrader01".into(), "merchant".into()),
            ("female_ranger01_v04".into(), "ranger".into()),
        ]
        .into(),
    };
    for (id, key) in [("DarkTrader", "merchant"), ("Ranger04", "ranger")] {
        assert_eq!(p.paths_for(id, None, None)[0], key);
        p.icons.insert(id.to_ascii_lowercase(), "exact".into());
        assert_eq!(p.paths_for(id, None, None)[0], "exact");
    }
}
