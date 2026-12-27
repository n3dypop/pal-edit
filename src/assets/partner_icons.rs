//! The partner skill icon of each species, as the game's status screen
//! draws it: a white symbol on a dark disc, or on a dark diamond for the
//! species the icon table marks square.
//!
//! - DT_PartnerSkillIconDataTable (row = species) holds a texture number
//!   and the square flag. Its row type is a blueprint struct, read here by
//!   its two known fields.
//! - BP_PalUIFunctionLibrary.GetPartnerSkillIcon turns the number into a
//!   texture with a switch; its cases are read from the blueprint's script
//!   (an int case, its skip offset, then the texture it yields). A number
//!   without a case uses T_icon_skill_pal_000, as the switch's default.
use super::reflect::{Field, Kind, StructDef, Type};
use super::{Assets, art_cache::file_key, icon_art, package::Package, portraits};
use anyhow::Result;
use image::{Rgba, RgbaImage, imageops};
use std::collections::HashMap;
use std::sync::Arc;

/// Lowercase species to (texture path, square frame).
pub type IconMap = HashMap<String, (String, bool)>;

const LIBRARY: &str = "Pal/Content/Pal/Blueprint/UI/System/BP_PalUIFunctionLibrary";
const FOLDER: &str = "Pal/Content/Pal/Texture/UI/InGame/SkillIcon";
const FALLBACK: &str = "T_icon_skill_pal_000";
/// The dark disc: linear (0.075, 0.1325, 0.15) in sRGB.
const DISC: [u8; 3] = [78, 103, 108];

/// Texture numbers to texture names, from the switch's cases: an
/// EX_IntConst value (with or without a skip offset after it), then an
/// EX_SoftObjectConst holding the texture's path as an EX_StringConst.
fn switch_cases(body: &[u8]) -> HashMap<i64, String> {
    const MARK: &[u8] = b"\x67\x1f/Game/Pal/Texture/UI/InGame/SkillIcon/";
    let mut out = HashMap::new();
    let mut from = 0;
    while let Some(at) = body[from..]
        .windows(MARK.len())
        .position(|w| w == MARK)
        .map(|p| p + from)
    {
        from = at + MARK.len();
        let value = [5usize, 9].iter().find_map(|&back| {
            let p = at.checked_sub(back)?;
            if body[p] != 0x1d {
                return None;
            }
            Some(i32::from_le_bytes(body[p + 1..p + 5].try_into().ok()?))
        });
        let Some(value) = value else { continue };
        let end = body[from..]
            .iter()
            .position(|&b| b == 0)
            .map_or(body.len(), |e| e + from);
        let path = String::from_utf8_lossy(&body[from..end]);
        let name = path.split('.').next().unwrap_or_default();
        if name.starts_with("T_icon_skill_pal") {
            out.entry(i64::from(value))
                .or_insert_with(|| name.to_owned());
        }
    }
    out
}

impl Assets {
    fn partner_icon_map(&self) -> &IconMap {
        self.partner_icons
            .get_or_init(|| self.read_partner_icons().unwrap_or_default())
    }

    #[doc(hidden)]
    pub fn read_partner_icons(&self) -> Result<IconMap> {
        let field = |name: &str, kind: Kind| Field {
            name: Arc::from(name),
            dim: 1,
            ty: Type::Plain(kind),
        };
        let def = StructDef {
            name: "FPalPartnerSkillIconData".to_owned(),
            size: 8,
            fields: vec![field("TextureID", Kind::Int), field("IsSquare", Kind::Bool)],
        };
        let table = self.decode_table_as("DT_PartnerSkillIconDataTable", &def)?;
        let lib = Package::open(&self.pak, LIBRARY, ".uasset", true)?;
        let cases = switch_cases(lib.body().unwrap_or_default());
        anyhow::ensure!(
            !cases.is_empty(),
            "パートナースキルのアイコンの対応がありません"
        );
        let mut icons: IconMap = table
            .rows
            .iter()
            .map(|(k, r)| {
                let id = r.get("TextureID").and_then(|v| v.number()).unwrap_or(0.) as i64;
                let square = matches!(r.get("IsSquare"), Some(super::datatable::Value::Bool(true)));
                let name = cases.get(&id).map_or(FALLBACK, String::as_str);
                (k.to_ascii_lowercase(), (format!("{FOLDER}/{name}"), square))
            })
            .collect();
        // Resolve variants by the same Tribe field as the name and
        // description. A species with no entry uses the game's default.
        let monsters = self.data_table("DT_PalMonsterParameter")?;
        let own = icons.clone();
        for (id, row) in &monsters.rows {
            let base = crate::dex::partner_species(id, row).to_ascii_lowercase();
            icons.entry(id.to_ascii_lowercase()).or_insert_with(|| {
                own.get(&base)
                    .cloned()
                    .unwrap_or_else(|| (format!("{FOLDER}/{FALLBACK}"), false))
            });
        }
        Ok(icons)
    }

    /// Draws every partner badge once, so no page makes one later.
    pub(super) fn prepare_partner_badges(&self) {
        let mut done = std::collections::HashSet::new();
        let species: Vec<String> = self.partner_icon_map().keys().cloned().collect();
        for s in species {
            if let Some(v) = self.partner_icon_map().get(&s)
                && done.insert(v.clone())
            {
                let _ = self.partner_badge(&s);
            }
        }
    }

    /// The partner skill badge of a species (its ID, or a variant's base),
    /// drawn once and kept with the other prepared art.
    pub fn partner_badge(&self, species: &str) -> Option<RgbaImage> {
        let map = self.partner_icon_map();
        let (path, square) = map.get(&species.to_ascii_lowercase())?.clone();
        let key = format!(
            "partner-{}-{}",
            file_key(&path.to_ascii_lowercase()),
            u8::from(square)
        );
        self.art.image(&key, || {
            let raw = portraits::texture(&self.pak, &path).ok()?;
            Some(badge(&raw, square))
        })
    }
}

/// The game's badge at 128 pixels: the frame, the dark shape, the symbol.
fn badge(raw: &RgbaImage, square: bool) -> RgbaImage {
    const S: u32 = 128;
    let c = S as f32 / 2.;
    // Coverage of the shape at a pixel centre: signed distance, softened
    // over one pixel.
    let inside = |x: u32, y: u32, r: f32| {
        let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
        let d = if square {
            (dx.abs() + dy.abs()) / std::f32::consts::SQRT_2
        } else {
            (dx * dx + dy * dy).sqrt()
        };
        (r - d + 0.5).clamp(0., 1.)
    };
    let shape = if square { 0.31 } else { 0.435 } * S as f32;
    let rim = if square {
        0.49 / std::f32::consts::SQRT_2
    } else {
        0.49
    } * S as f32;
    let mut out = RgbaImage::from_fn(S, S, |x, y| {
        // The frame: white at 8% between the shape and the rim.
        let frame = inside(x, y, rim) * (1. - inside(x, y, rim - 2.)) * 0.08;
        let body = inside(x, y, shape);
        let a = body + frame * (1. - body);
        if a <= 0. {
            return Rgba([0, 0, 0, 0]);
        }
        let mix = |d: u8| ((f32::from(d) * body + 255. * frame * (1. - body)) / a).round() as u8;
        Rgba([
            mix(DISC[0]),
            mix(DISC[1]),
            mix(DISC[2]),
            (a * 255.).round() as u8,
        ])
    });
    // The symbol, white, at the size the game's 80-pixel disc holds it.
    let mark = icon_art::symbol(white(raw));
    let side = (S as f32 * if square { 0.5 } else { 0.56 }).round() as u32;
    let (w, h) = mark.dimensions();
    let f = side as f32 / w.max(h).max(1) as f32;
    let (tw, th) = (
        ((w as f32 * f).round() as u32).max(1),
        ((h as f32 * f).round() as u32).max(1),
    );
    let mark = imageops::resize(&mark, tw, th, imageops::FilterType::CatmullRom);
    imageops::overlay(
        &mut out,
        &mark,
        i64::from((S - tw) / 2),
        i64::from((S - th) / 2),
    );
    out
}

/// White with the symbol's light parts as coverage, as the game tints it.
fn white(image: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let p = image.get_pixel(x, y);
        let lum = (0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])) / 255.;
        Rgba([
            255,
            255,
            255,
            (f32::from(p[3]) * lum.clamp(0., 1.)).round() as u8,
        ])
    })
}

#[cfg(test)]
#[test]
fn diamond_has_four_complete_tips() {
    let image = badge(&RgbaImage::new(8, 8), true);
    for x in 0..128 {
        for (i, j) in [(x, 0), (x, 127), (0, x), (127, x)] {
            assert_eq!(image.get_pixel(i, j)[3], 0);
        }
    }
    for (x, y) in [(64, 2), (64, 125), (2, 64), (125, 64)] {
        assert!(image.get_pixel(x, y)[3] > 0);
    }
}
