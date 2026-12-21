//! Read only the presentation data for the two main menu skill widgets.
//! A missing widget/texture never changes skill eligibility.
use super::art_cache::ArtCache;
use super::{Pak, Table, icon_art, portraits, reader::Reader};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::collections::BTreeMap;

const MENU: &str =
    "Pal/Content/Pal/Blueprint/UI/UserInterface/MainMenu/Pal/WBP_MainMenu_Pal_Skill_";
const TEXTURES: &str = "Pal/Content/Pal/Texture/UI/Main_Menu";
const ELEMENTS: [&str; 10] = [
    "None",
    "Normal",
    "Fire",
    "Water",
    "Leaf",
    "Electricity",
    "Ice",
    "Earth",
    "Dark",
    "Dragon",
];

pub struct SkillArt {
    pub accent: u32,
    pub text: u32,
    pub icon: Option<RgbaImage>,
    pub label: String,
}

#[derive(Default)]
pub(crate) struct SkillPalette {
    pub passive: BTreeMap<i8, SkillArt>,
    pub active: BTreeMap<u8, SkillArt>,
    pub world_tree: Option<std::sync::Arc<WorldTreeArt>>,
    pub none_flame: Option<std::sync::Arc<NoneFlameArt>>,
    pub prism: Option<std::sync::Arc<PrismArt>>,
}

struct Export<'a> {
    name: String,
    outer: u32,
    body: &'a [u8],
}

// Cooked export records for the supported game build. Follow object
// references instead of assuming the animations have a fixed order.
fn exports<'a>(header: &[u8], table: &'a Table) -> Result<BTreeMap<u32, Export<'a>>> {
    let mut r = Reader::new(header);
    r.pos = 32;
    r.string()?;
    r.take(28)?;
    let count = r.u32()?;
    r.pos = r.u32()? as usize;
    ensure!(count <= 4096);
    let mut out = BTreeMap::new();
    for i in 1..=count {
        let mut obj = Reader::new(r.take(96)?);
        obj.take(12)?;
        let outer = obj.u32()?;
        let name = obj.name(&table.names)?;
        obj.take(4)?;
        let size = usize::try_from(obj.u64()?)?;
        let pos = usize::try_from(obj.u64()?)?
            .checked_sub(header.len())
            .context("表示素材の先頭位置が不正です")?;
        let body = table
            .data
            .get(pos..)
            .and_then(|d| d.get(..size))
            .context("表示素材の長さが不正です")?;
        out.insert(i, Export { name, outer, body });
    }
    Ok(out)
}

fn srgb(x: f32) -> u32 {
    let v = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u32
}

// A bound widget's ColorAndOpacity track. Each of its R/G/B/A channels
// has two constant MovieSceneFloatValue keys. Returns the sRGB colour and
// the opacity.
fn tint(
    objects: &BTreeMap<u32, Export<'_>>,
    names: &[String],
    scene: u32,
    binding: &str,
) -> Result<(u32, f32)> {
    let id = track(objects, scene, binding, "MovieSceneColorTrack")?;
    let track = &objects[&id];
    let mut r = Reader::new(track.body);
    r.take(6)?;
    ensure!(r.name(names)? == "ColorAndOpacity" && r.name(names)? == "ColorAndOpacity");
    r.expect(&[1, 1, 0, 0, 0])?;
    let part = objects.get(&r.u32()?).context("配色キーがありません")?;
    ensure!(part.outer == id && part.name.starts_with("MovieSceneColorSection"));
    let mut data = Reader::new(part.body);
    data.expect(&[0, 8, 1, 4, 13, 3])?;
    let mut packed = 0;
    let mut alpha = 1.;
    for channel in 0..4 {
        data.expect(&[4, 4])?;
        ensure!(data.u32()? == 4 && data.u32()? == 2);
        data.take(8)?;
        ensure!(data.u32()? == 28 && data.u32()? == 2);
        let value = f32::from_bits(data.u32()?);
        data.take(24)?;
        let end = f32::from_bits(data.u32()?);
        data.take(44)?;
        ensure!((0.0..=1.0).contains(&value) && (value - end).abs() < 0.002);
        if channel < 3 {
            packed = (packed << 8) | srgb(value);
        } else {
            alpha = value;
        }
    }
    Ok((packed, alpha))
}

// The track of `class` that `scene` binds to `binding`. The binding table
// lists each label with its track count and tracks; the possession table
// before it follows the label with other bytes. A label names the widget
// the binding was made for, which may since have been renamed.
fn track(
    objects: &BTreeMap<u32, Export<'_>>,
    scene: u32,
    binding: &str,
    class: &str,
) -> Result<u32> {
    let d = objects[&scene].body;
    let mut key = ((binding.len() + 1) as u32).to_le_bytes().to_vec();
    key.extend(binding.as_bytes());
    key.push(0);
    let mut found = None;
    let mut listed = false;
    for (offset, _) in d.windows(key.len()).enumerate().filter(|(_, v)| *v == key) {
        let mut r = Reader::new(&d[offset + key.len()..]);
        let count = r.u32()?;
        if !(1..=8).contains(&count) {
            continue;
        }
        ensure!(!listed, "演出の対象が重複しています");
        listed = true;
        for _ in 0..count {
            let id = r.u32()?;
            if objects
                .get(&id)
                .is_some_and(|t| t.outer == scene && t.name.starts_with(class))
            {
                found = Some(id);
            }
        }
    }
    found.context("演出の対象がありません")
}

// The body of the first section of `class` in track `id`.
fn section<'a>(objects: &BTreeMap<u32, Export<'a>>, id: u32, class: &str) -> Result<&'a [u8]> {
    objects
        .values()
        .find(|e| e.outer == id && e.name.starts_with(class))
        .map(|e| e.body)
        .context("演出のキーがありません")
}

/// A channel's keys: seconds into the animation and values.
pub type Keys = Vec<(f32, f32)>;

// Every float channel of a section, in order. Each is its key times
// (FFrameNumber, 4 bytes each, after their size and count), its values
// (FMovieSceneFloatValue, 28 bytes each, value first) and then, after the
// default value, its tick rate (numerator, denominator 1).
fn channels(d: &[u8]) -> Vec<Keys> {
    let u = |k: usize| {
        d.get(k..k + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut out = Vec::new();
    let mut k = 0;
    while k + 8 <= d.len() {
        let n = u(k + 4).unwrap_or(0) as usize;
        let values = k + 8 + 4 * n;
        if u(k) != Some(4)
            || !(1..=32).contains(&n)
            || u(values) != Some(28)
            || u(values + 4) != Some(n as u32)
        {
            k += 1;
            continue;
        }
        let end = values + 8 + 28 * n;
        let rate = (end..end + 24).find_map(|j| {
            let r = u(j)?;
            ((1000..=1_000_000).contains(&r) && u(j + 4) == Some(1)).then_some(r as f32)
        });
        let keys: Option<Keys> = rate.and_then(|rate| {
            (0..n)
                .map(|i| {
                    let t = u(k + 8 + 4 * i)? as i32 as f32 / rate;
                    let v = f32::from_bits(u(values + 8 + 28 * i)?);
                    (v.is_finite() && t >= 0.).then_some((t, v))
                })
                .collect()
        });
        match keys {
            Some(keys) => {
                out.push(keys);
                k = end;
            }
            None => k += 1,
        }
    }
    out
}

// The values of a byte channel (a visibility track): its key times after
// their count, then the same count and one byte a key.
fn byte_values(d: &[u8]) -> Option<Vec<u8>> {
    let u = |k: usize| {
        d.get(k..k + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    (0..d.len()).find_map(|k| {
        let n = u(k)? as usize;
        if !(1..=8).contains(&n) || u(k + 4 + 4 * n)? != n as u32 {
            return None;
        }
        let times: Vec<u32> = (0..n).map(|i| u(k + 4 + 4 * i)).collect::<Option<_>>()?;
        if times.windows(2).any(|w| w[0] > w[1]) || times.iter().any(|t| *t > 10_000_000) {
            return None;
        }
        let at = k + 8 + 4 * n;
        let values = d.get(at..at + n)?;
        values.iter().all(|v| *v <= 4).then(|| values.to_vec())
    })
}

// The first value of `binding`'s float track of `class` in `scene`, such
// as its RenderOpacity; None when the scene does not animate it.
fn first_value(objects: &BTreeMap<u32, Export<'_>>, scene: u32, binding: &str) -> Option<f32> {
    let id = track(objects, scene, binding, "MovieSceneFloatTrack").ok()?;
    let body = section(objects, id, "MovieSceneFloatSection").ok()?;
    channels(body).first()?.first().map(|k| k.1)
}

// A text or arrow colour is fully opaque.
fn color(
    objects: &BTreeMap<u32, Export<'_>>,
    names: &[String],
    scene: u32,
    binding: &str,
) -> Result<u32> {
    let (color, alpha) = tint(objects, names, scene, binding)?;
    ensure!(alpha == 1.);
    Ok(color)
}

/// The rising light of the world-tree passives (rank 5), which the passive
/// widget shows as Overlay_WorldTreeEff in Anm_Rare3_Normal_WorldTree: the
/// overlay's textures, its materials' parameters and the animation's
/// colours. The editor draws them as the game's compiled UI shaders do.
pub struct WorldTreeArt {
    /// The light dashes of T_prt_gameover_uvscroll: centre x and y, width
    /// and height as fractions of the texture, and opacity.
    pub dashes: Vec<[f32; 5]>,
    /// T_prt_gameover_mask's opacity, turned half round as MaskRotate 0.5
    /// turns it: width, height and one byte a pixel.
    pub mask: (u32, u32, Vec<u8>),
    /// MI_UI_GameOver_Scroll_3: texture heights a second, and repeats.
    pub scroll: f32,
    pub tiling: f32,
    /// SkillBase_Eff_Curse_3's colour, the overlay's light: M_UI_BaseGrd
    /// along curve 54 of CA_UI_ColorSet, full for the bottom tenth and
    /// easing out to the top.
    pub glow: u32,
    /// The overlay's haze, SkillBase_Eff_Curse: its mask
    /// (T_prt_BGParticle_Mask_0, MI_UI_Dissolve_0_PalPassiveSkill's
    /// Target) as opacity at 64 by 64, a soft light filling the row from
    /// its bottom edge.
    pub haze: (u32, u32, Vec<u8>),
    /// The haze's colour and its brush's opacity.
    pub haze_color: (u32, f32),
    /// M_UI_Dissolve_0 eats the haze away with moving noise: 3D gradient
    /// noise of the screen position over `2 * haze_param` px, drifting half
    /// a cell a second in depth, its magnitude looked up in
    /// T_UI_BossBattle_RG (at magnitude * 0.6 - 0.4, wrapped). `haze_ramp`
    /// is that lookup at 32 even steps of magnitude from 0 to 1.
    pub haze_param: f32,
    pub haze_ramp: [f32; 32],
    /// SkillBase_Eff_Curse_2's colour, which tints the dashes.
    pub dash: u32,
}

/// The flame the game lights beside the plate of a move of no element
/// (WBP_MainMenu_Pal_Skill_Active): Image_Element_None_1, a 60 px square of
/// MI_UI_Fire_0 drawn over the plate's slanted left edge in the plate's own
/// tint. M_UI_Fire's compiled pixel shader multiplies two samples of a
/// noise map, each scrolling sideways at its speed and swaying up and down,
/// adds a ramp across the square (turned by Rotate), fades it towards the
/// square's rim and cuts it sharply: a flame whose tongues lick away from
/// the plate.
pub struct NoneFlameArt {
    /// T_UI_Noise_1: width, height and one byte a pixel.
    pub noise: (u32, u32, Vec<u8>),
    /// M_UI_Fire's two scroll speeds (SpeedV_1, SpeedV_2), in texture
    /// widths a second.
    pub speeds: [f32; 2],
    /// Its OffsetU, the first layer's shift, and Rotate, in turns.
    pub offset: f32,
    pub rotate: f32,
    /// How far the plate's left edge leans, in px across for each px up
    /// (T_prt_pal_skill_base_element_None).
    pub slant: f32,
}

// A scalar parameter of a material instance: FMaterialParameterInfo
// (name, association 2 = global, index -1) followed by the value. A value
// of zero is left out of the cooked record and reads as missing here.
// The scalars come before the other kinds, so a texture parameter of the
// same name (MI_UI_Dissolve_0_PalPassiveSkill has both a scalar and a
// texture "Param") comes later and is passed over.
fn scalar(pak: &Pak, path: &str, name: &str) -> Result<f32> {
    let table = Table::package(pak, path)?;
    let index = table
        .names
        .iter()
        .position(|n| n == name)
        .context("材質の項目がありません")? as u32;
    let mut key = vec![0, 7, 0, 7];
    key.extend(index.to_le_bytes());
    key.extend([0, 0, 0, 0, 2, 0xff, 0xff, 0xff, 0xff]);
    let at = table
        .data
        .windows(key.len())
        .position(|v| v == key)
        .context("材質の値がありません")?
        + key.len();
    let value = Reader::new(&table.data[at..]).u32().map(f32::from_bits)?;
    ensure!(value.is_finite());
    Ok(value)
}

// Each light dash is a small opaque rectangle; find them by flood fill.
fn dashes(texture: &RgbaImage) -> Vec<[f32; 5]> {
    let (w, h) = texture.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if seen[(y * w + x) as usize] || texture.get_pixel(x, y)[3] <= 8 {
                continue;
            }
            seen[(y * w + x) as usize] = true;
            let mut stack = vec![(x, y)];
            let (mut x0, mut y0, mut x1, mut y1, mut peak) = (x, y, x, y, 0u8);
            while let Some((a, b)) = stack.pop() {
                (x0, y0, x1, y1) = (x0.min(a), y0.min(b), x1.max(a), y1.max(b));
                peak = peak.max(texture.get_pixel(a, b)[3]);
                for (c, d) in [
                    (a + 1, b),
                    (a.wrapping_sub(1), b),
                    (a, b + 1),
                    (a, b.wrapping_sub(1)),
                ] {
                    if c < w
                        && d < h
                        && !seen[(d * w + c) as usize]
                        && texture.get_pixel(c, d)[3] > 8
                    {
                        seen[(d * w + c) as usize] = true;
                        stack.push((c, d));
                    }
                }
            }
            if out.len() < 256 {
                out.push([
                    (x0 + x1 + 1) as f32 / 2. / w as f32,
                    (y0 + y1 + 1) as f32 / 2. / h as f32,
                    (x1 - x0 + 1) as f32 / w as f32,
                    (y1 - y0 + 1) as f32 / h as f32,
                    f32::from(peak) / 255.,
                ]);
            }
        }
    }
    out
}

// A widget's own ColorAndOpacity, as sRGB, and its brush's opacity. The
// colour is the last four floats in 0..=1 ending in an opaque alpha (the
// brush's tint and margins come before it); the brush's tint is white
// with its opacity.
fn widget_color(objects: &BTreeMap<u32, Export<'_>>, name: &str) -> Result<(u32, f32)> {
    let body = objects
        .values()
        .find(|e| e.name == name)
        .context("表示部品がありません")?
        .body;
    let at = |k: usize| f32::from_le_bytes([body[k], body[k + 1], body[k + 2], body[k + 3]]);
    let (mut color, mut alpha) = (None, 1.);
    for k in 0..body.len().saturating_sub(15) {
        let v = [at(k), at(k + 4), at(k + 8), at(k + 12)];
        if v.iter().all(|x| (0.0..=1.0).contains(x))
            && v[3] == 1.
            && !(v[0] == v[1] && v[1] == v[2])
        {
            color = Some(v);
        }
        if v[..3] == [1., 1., 1.] && v[3] > 0. && v[3] < 1. {
            alpha = v[3];
        }
    }
    let v = color.context("表示部品の色がありません")?;
    Ok(((srgb(v[0]) << 16) | (srgb(v[1]) << 8) | srgb(v[2]), alpha))
}

// A material's own scalar parameters and their defaults, in order: the
// cached parameter entries (0, 7, name, number, association 2, index -1)
// after their count, then the values after the same count.
fn material_scalars(pak: &Pak, path: &str) -> Result<Vec<(String, f32)>> {
    let table = Table::package(pak, path)?;
    let d = &table.data;
    let entry = |k: usize| -> Option<String> {
        let e = d.get(k..k + 15)?;
        if e[..2] != [0, 7] || e[10] != 2 || e[11..] != [0xff; 4] {
            return None;
        }
        let r = &mut Reader::new(&e[2..10]);
        let (index, number) = (r.u32().ok()?, r.u32().ok()?);
        let name = table.names.get(index as usize)?;
        Some(match number {
            0 => name.clone(),
            n => format!("{name}_{}", n - 1),
        })
    };
    let first = (4..d.len())
        .find(|&k| entry(k).is_some())
        .context("材質の項目がありません")?;
    let count = Reader::new(&d[first - 4..]).u32()? as usize;
    ensure!((1..=32).contains(&count));
    let names: Vec<String> = (0..count)
        .map(|i| entry(first + 15 * i))
        .collect::<Option<_>>()
        .context("材質の項目が途中で切れています")?;
    let key = (count as u32).to_le_bytes();
    let values = (first + 15 * count..d.len().saturating_sub(4 + 4 * count))
        .filter(|&k| d[k..k + 4] == key)
        .find_map(|k| {
            let r = &mut Reader::new(&d[k + 4..]);
            let v: Vec<f32> = (0..count)
                .filter_map(|_| r.u32().ok().map(f32::from_bits))
                .collect();
            v.iter()
                .all(|x| x.is_finite() && x.abs() < 1000.)
                .then_some(v)
        })
        .context("材質の値がありません")?;
    Ok(names.into_iter().zip(values).collect())
}

fn none_flame(pak: &Pak) -> Result<NoneFlameArt> {
    let scalars = material_scalars(pak, "Pal/Content/Pal/Material/UI/Common/M_UI_Fire")?;
    let get = |name: &str| {
        scalars
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .context("炎の材質の値がありません")
    };
    let speeds = [get("SpeedV_1")?, get("SpeedV_2")?];
    ensure!(speeds.iter().all(|s| (0.01..=2.).contains(s)));
    let (offset, rotate) = (get("OffsetU")?, get("Rotate")?);
    ensure!((-1.0..=1.).contains(&offset) && (-1.0..=1.).contains(&rotate));
    let noise = portraits::g8(pak, "Pal/Content/Pal/Material/UI/Texture/T_UI_Noise_1")?;
    // The plate's left edge: its first opaque pixel on each row, fitted
    // to a line from its upper to its lower quarter.
    let plate = portraits::texture(
        pak,
        &format!("{TEXTURES}/T_prt_pal_skill_base_element_None"),
    )?;
    let edge = |y: u32| (0..plate.width()).find(|&x| plate.get_pixel(x, y)[3] > 127);
    let (y0, y1) = (plate.height() / 4, plate.height() * 3 / 4);
    let (x0, x1) = (
        edge(y0).context("板の形がありません")?,
        edge(y1).context("板の形がありません")?,
    );
    let slant = (x0 as f32 - x1 as f32) / (y1 - y0) as f32;
    ensure!((0.0..=2.).contains(&slant));
    Ok(NoneFlameArt {
        noise,
        speeds,
        offset,
        rotate,
        slant,
    })
}

fn world_tree(pak: &Pak) -> Result<WorldTreeArt> {
    let path = format!("{MENU}Passive");
    let table = Table::package(pak, &path)?;
    let header = pak.load(&format!("{path}.uasset"))?;
    let objects = exports(&header, &table)?;
    let (&scene, _) = objects
        .iter()
        .find(|(_, v)| v.name == "Anm_Rare3_Normal_WorldTree")
        .context("世界樹の演出がありません")?;
    let (glow, _) = tint(&objects, &table.names, scene, "SkillBase_Eff_Curse_3")?;
    let material = "Pal/Content/Pal/Material/UI/Ingame/MI_UI_GameOver_Scroll_3";
    let scroll = scalar(pak, material, "V Scroll")?;
    let tiling = scalar(pak, material, "UVTiling")?;
    ensure!((0.01..=2.).contains(&scroll) && (0.25..=8.).contains(&tiling));
    let ui = "Pal/Content/Pal/Texture/UI";
    let dashes = dashes(&portraits::texture(
        pak,
        &format!("{ui}/InGame/T_prt_gameover_uvscroll_0"),
    )?);
    ensure!(!dashes.is_empty());
    let mut mask = portraits::texture(pak, &format!("{ui}/InGame/T_prt_gameover_mask_0"))?;
    image::imageops::rotate180_in_place(&mut mask);
    let mask = (
        mask.width(),
        mask.height(),
        mask.pixels().map(|p| p[3]).collect(),
    );
    let haze_color = widget_color(&objects, "SkillBase_Eff_Curse")?;
    let (dash, _) = widget_color(&objects, "SkillBase_Eff_Curse_2")?;
    let big = portraits::texture(pak, &format!("{ui}/Common/T_prt_BGParticle_Mask_0"))?;
    let haze = image::imageops::resize(&big, 64, 64, image::imageops::FilterType::Triangle);
    let haze = (64, 64, haze.pixels().map(|p| p[3]).collect());
    let dissolve = "Pal/Content/Pal/Material/UI/Common/MI_UI_Dissolve_0_PalPassiveSkill";
    let haze_param = scalar(pak, dissolve, "Param")?;
    ensure!((1.0..=512.).contains(&haze_param));
    // The lookup samples the texture's red at (r, r), r wrapped into 0..1.
    let lookup = portraits::texture(
        pak,
        "Pal/Content/Pal/Material/UI/Texture/T_UI_BossBattle_RG",
    )?;
    let mut haze_ramp = [0.; 32];
    for (i, v) in haze_ramp.iter_mut().enumerate() {
        let r = (i as f32 / 31. * 0.6 - 0.4).rem_euclid(1.);
        let x = ((r * lookup.width() as f32) as u32).min(lookup.width() - 1);
        let y = ((r * lookup.height() as f32) as u32).min(lookup.height() - 1);
        *v = f32::from(lookup.get_pixel(x, y)[0]) / 255.;
    }
    Ok(WorldTreeArt {
        dashes,
        mask,
        scroll,
        tiling,
        glow,
        haze,
        haze_color,
        haze_param,
        haze_ramp,
        dash,
    })
}

/// What the passive widget's Canvas_PrismEff and its neighbours add to a
/// rare passive's row, by rank, as each rank's animation sets them.
pub struct PrismArt {
    /// Base_Grd: a colour and opacity over T_prt_menu_bggrd's ramp (its
    /// opacity across the row at 16 even steps), where the rank shows it.
    pub ground: BTreeMap<i8, (u32, f32)>,
    pub ramp: [f32; 16],
    /// SkillBase_Pattern: T_prt_pal_skill_base_02's grey triangles, 252
    /// by 27 px from the row's left, in a colour and opacity by rank.
    pub pattern: RgbaImage,
    pub pattern_tint: BTreeMap<i8, (u32, f32)>,
    /// HorizontalBox_1: 13 plain triangles 44.1 by 31 px, every other one
    /// upside down and each overlapping the last by 23 px, in Image_Tri's
    /// colour and brush opacity. Each one's opacity rises and falls on its
    /// own keys through a loop of `tri_loop` seconds, in strip order.
    pub tri_ranks: Vec<i8>,
    pub tri_tint: (u32, f32),
    pub tri_keys: Vec<Keys>,
    pub tri_loop: f32,
    /// Image_Mutation_Deco_0 and _1: T_prt_eff_Twinkle_1 (opacity, one
    /// byte a pixel) at the row's top left (24 px) and bottom right
    /// (16 px), in their colour, where the rank shows them.
    pub twinkle: (u32, u32, Vec<u8>),
    pub twinkle_tint: u32,
    pub twinkle_ranks: Vec<i8>,
    /// Anm_SkillUpdate, played when a passive is newly set.
    pub update: UpdateArt,
}

/// Anm_SkillUpdate: over the row's dark cover (Image_SkillUpdate_1) a bar
/// of Image_SkillUpdate's colour sweeps in from the left (its right
/// margin shrinking) and out to the right (its left margin growing), as
/// fractions of the row; the cover then the whole overlay fade out.
pub struct UpdateArt {
    pub bar: (u32, f32),
    pub cover: (u32, f32),
    pub right: Keys,
    pub left: Keys,
    pub cover_keys: Keys,
    pub fade: Keys,
}

impl PrismArt {
    /// Whether a passive of `rank` gets any of these.
    pub fn shows(&self, rank: i8) -> bool {
        self.ground.contains_key(&rank)
            || self.pattern_tint.contains_key(&rank)
            || self.tri_ranks.contains(&rank)
            || self.twinkle_ranks.contains(&rank)
    }
}

fn prism(pak: &Pak) -> Result<PrismArt> {
    let path = format!("{MENU}Passive");
    let table = Table::package(pak, &path)?;
    let header = pak.load(&format!("{path}.uasset"))?;
    let objects = exports(&header, &table)?;
    let names = &table.names;
    let scene = |name: &str| {
        objects
            .iter()
            .find(|(_, v)| v.name == name)
            .map(|(&id, _)| id)
    };
    let (mut ground, mut pattern_tint) = (BTreeMap::new(), BTreeMap::new());
    let (mut tri_ranks, mut twinkle_ranks) = (Vec::new(), Vec::new());
    for rank in -3i8..=6 {
        let Some(s) = rank_scene(rank).and_then(|(name, _)| scene(name)) else {
            continue;
        };
        let shown = |binding| first_value(&objects, s, binding).is_some_and(|v| v > 0.5);
        if shown("Base_Grd") {
            ground.insert(rank, tint(&objects, names, s, "Base_Grd")?);
        }
        // SkillBase_Pattern, bound under its first name.
        if shown("SkillBase_2") {
            pattern_tint.insert(rank, tint(&objects, names, s, "SkillBase_2")?);
        }
        if shown("HorizontalBox_1") {
            tri_ranks.push(rank);
        }
        // Visible unless Collapsed (1) or Hidden (2).
        let deco = track(&objects, s, "Image_Mutation_Deco_0", "MovieSceneByteTrack")
            .and_then(|id| section(&objects, id, "MovieSceneByteSection"))
            .ok()
            .and_then(byte_values);
        if deco.is_some_and(|v| v.iter().any(|b| !matches!(b, 1 | 2))) {
            twinkle_ranks.push(rank);
        }
    }
    // The triangles' keys, in strip order: Image_Tri, then Image_Tri_1 to
    // _12, bound as Image_Tri_0 to _11.
    let s = tri_ranks
        .first()
        .and_then(|r| rank_scene(*r))
        .and_then(|(name, _)| scene(name))
        .context("三角の演出がありません")?;
    let tri_keys: Vec<Keys> = std::iter::once("Image_Tri".to_owned())
        .chain((0..12).map(|i| format!("Image_Tri_{i}")))
        .map(|binding| {
            let id = track(&objects, s, &binding, "MovieSceneFloatTrack")?;
            channels(section(&objects, id, "MovieSceneFloatSection")?)
                .into_iter()
                .next()
                .filter(|k| k.len() >= 2)
                .context("三角のキーがありません")
        })
        .collect::<Result<_>>()?;
    let tri_loop = tri_keys.iter().flatten().map(|k| k.0).fold(0., f32::max);
    ensure!((0.5..=30.).contains(&tri_loop));
    let ui = "Pal/Content/Pal/Texture/UI";
    let grd = portraits::texture(pak, &format!("{ui}/Main_Menu/T_prt_menu_bggrd"))?;
    let mut ramp = [0.; 16];
    for (i, r) in ramp.iter_mut().enumerate() {
        let x = ((i as f32 + 0.5) / 16. * grd.width() as f32) as u32;
        *r = f32::from(grd.get_pixel(x.min(grd.width() - 1), grd.height() / 2)[3]) / 255.;
    }
    let pattern = portraits::texture(pak, &format!("{TEXTURES}/T_prt_pal_skill_base_02"))?;
    let star = portraits::texture(
        pak,
        "Pal/Content/Pal/Material/UI/Texture/T_prt_eff_Twinkle_1",
    )?;
    let twinkle = (
        star.width(),
        star.height(),
        star.pixels()
            .map(|p| {
                let lum = u16::from(p[0].max(p[1]).max(p[2]));
                (lum * u16::from(p[3]) / 255) as u8
            })
            .collect(),
    );
    let (twinkle_tint, _) = widget_color(&objects, "Image_Mutation_Deco_0")?;
    Ok(PrismArt {
        ground,
        ramp,
        pattern,
        pattern_tint,
        tri_ranks,
        tri_tint: widget_color(&objects, "Image_Tri")?,
        tri_keys,
        tri_loop,
        twinkle,
        twinkle_tint,
        twinkle_ranks,
        update: update(&objects)?,
    })
}

fn update(objects: &BTreeMap<u32, Export<'_>>) -> Result<UpdateArt> {
    let s = objects
        .iter()
        .find(|(_, v)| v.name == "Anm_SkillUpdate")
        .map(|(&id, _)| id)
        .context("更新の演出がありません")?;
    let float = |binding| -> Result<Keys> {
        let id = track(objects, s, binding, "MovieSceneFloatTrack")?;
        channels(section(objects, id, "MovieSceneFloatSection")?)
            .into_iter()
            .next()
            .context("更新のキーがありません")
    };
    // The bar's slot padding: of its margins, the one that shrinks is its
    // right and the one that grows its left; the widest is the row.
    let id = track(objects, s, "OverlaySlot_0", "MovieSceneMarginTrack")?;
    let margins = channels(section(objects, id, "MovieSceneMarginSection")?);
    let width = margins.iter().flatten().map(|k| k.1).fold(0., f32::max);
    ensure!(width > 1.);
    let moving = |shrinks: bool| {
        margins
            .iter()
            .find(|c| {
                let (a, b) = (c[0].1, c[c.len() - 1].1);
                if shrinks { a > b + 1. } else { b > a + 1. }
            })
            .map(|c| c.iter().map(|&(t, v)| (t, v / width)).collect::<Keys>())
            .context("更新の動きがありません")
    };
    Ok(UpdateArt {
        bar: widget_color(objects, "Image_SkillUpdate")?,
        cover: widget_color(objects, "Image_SkillUpdate_1")?,
        right: moving(true)?,
        left: moving(false)?,
        cover_keys: float("Image_SkillUpdate_1")?,
        fade: float("Overlay_SkillUpdate")?,
    })
}

fn rank_icon(pak: &Pak, cache: &ArtCache, rank: i8, tint: u32) -> Option<RgbaImage> {
    let key = format!(
        "rank{}{}-{tint:06x}",
        if rank < 0 { "-minus" } else { "" },
        rank.abs()
    );
    cache.image(&key, || rank_master(pak, rank, tint))
}

fn rank_master(pak: &Pak, rank: i8, tint: u32) -> Option<RgbaImage> {
    let path = format!("{TEXTURES}/T_icon_skillstatus_rank_arrow_{:02}", rank.abs());
    let mut icon = if rank == 6 {
        portraits::bgra_icon(pak, &path, 24).ok()?
    } else {
        portraits::texture(pak, &path).ok()?
    };
    if rank < 0 {
        image::imageops::rotate180_in_place(&mut icon);
    }
    portraits::tint(&mut icon, tint);
    Some(icon_art::mark_in_canvas(icon))
}

// The animation the passive widget plays for a rank and the rank's name.
// SetPassiveSkill switches on the rank: below 0 AnmEvent_Bad, 0 and 1
// AnmEvent_Common, 2 and 3 AnmEvent_Rare, 4 AnmEvent_Rare2, 5
// AnmEvent_TreePassive and 6 AnmEvent_Rare4_Mutant, each of which plays
// the animation below.
fn rank_scene(rank: i8) -> Option<(&'static str, &'static str)> {
    Some(match rank {
        -3..=-1 => ("Anm_Debuff_Normal", "マイナス"),
        1 => ("Anm_Buff_Normal", "通常"),
        2 | 3 => ("Anm_Rare_Normal", "レア"),
        4 => ("Anm_Rare2_Normal", "レインボー"),
        5 => ("Anm_Rare3_Normal_WorldTree", "世界樹"),
        6 => ("Anm_Rare4_Normal_Mutation", "変異"),
        _ => return None,
    })
}

fn passive(pak: &Pak, cache: &ArtCache) -> Result<BTreeMap<i8, SkillArt>> {
    let path = format!("{MENU}Passive");
    let table = Table::package(pak, &path)?;
    let header = pak.load(&format!("{path}.uasset"))?;
    let objects = exports(&header, &table)?;
    let mut out = BTreeMap::new();
    for rank in -3i8..=6 {
        let Some((scene, title)) = rank_scene(rank) else {
            continue;
        };
        let (&id, _) = objects
            .iter()
            .find(|(_, v)| v.name == scene)
            .context("配色の参照元がありません")?;
        let text = color(&objects, &table.names, id, "Text_SkillName")?;
        let accent = color(&objects, &table.names, id, "IconRankArrow")?;
        let icon = rank_icon(pak, cache, rank, accent);
        out.insert(
            rank,
            SkillArt {
                accent,
                text,
                icon,
                label: format!("{title}　ランク {rank}"),
            },
        );
    }
    Ok(out)
}

fn active(pak: &Pak, cache: &ArtCache) -> Result<BTreeMap<u8, SkillArt>> {
    let table = Table::package(pak, &format!("{MENU}Active"))?;
    let mut out = BTreeMap::new();
    let mut r = Reader::new(&table.data);
    let prefix = "/Game/Pal/Texture/UI/Main_Menu/T_prt_pal_skill_base_element_";
    // One 10-entry map from EPalElementType to soft texture paths.
    for (pos, _) in table
        .data
        .windows(4)
        .enumerate()
        .filter(|(_, b)| *b == 10u32.to_le_bytes())
    {
        r.pos = pos + 4;
        let mut entries = BTreeMap::new();
        for _ in 0..10 {
            let Ok(name) = r.name(&table.names) else {
                break;
            };
            let Some(element) = name
                .strip_prefix("EPalElementType::")
                .and_then(|x| ELEMENTS.iter().position(|s| *s == x))
            else {
                break;
            };
            let path = r.name(&table.names)?;
            let file = r.name(&table.names)?;
            ensure!(path.rsplit('/').next() == Some(&file) && r.u32()? == 0);
            let index = path.strip_prefix(prefix).context("技の素材が不明です")?;
            ensure!(
                (element == 0 && index == "None")
                    || (index.len() == 2 && index.parse::<u8>().is_ok_and(|v| v <= 8))
            );
            entries.insert(element as u8, index.to_string());
        }
        if entries.len() != 10 {
            continue;
        }
        for (element, index) in entries {
            let path = format!("{TEXTURES}/T_prt_pal_skill_base_element_{index}");
            let Ok(bg) = portraits::texture(pak, &path) else {
                continue;
            };
            let Some(accent) = representative(&bg) else {
                continue;
            };
            // The game has no symbol for "no element"; only its plate.
            let icon = (index != "None")
                .then(|| {
                    cache.image(&format!("element-{index}"), || {
                        portraits::texture(pak, &format!("{TEXTURES}/T_Icon_element_{index}"))
                            .ok()
                            .map(icon_art::mark)
                    })
                })
                .flatten();
            let label = [
                "属性なし",
                "無",
                "炎",
                "水",
                "草",
                "雷",
                "氷",
                "地",
                "闇",
                "竜",
            ][element as usize]
                .to_owned();
            out.insert(
                element,
                SkillArt {
                    accent,
                    text: accent,
                    icon,
                    label,
                },
            );
        }
        break;
    }
    Ok(out)
}

fn representative(bg: &RgbaImage) -> Option<u32> {
    let mut weights = BTreeMap::<u32, u64>::new();
    for p in bg.pixels() {
        let [r, g, b, a] = p.0;
        if a > 0 && r.max(g).max(b) > 16 {
            *weights.entry(u32::from_be_bytes([0, r, g, b])).or_default() += u64::from(a);
        }
    }
    weights
        .into_iter()
        .max_by_key(|(_, weight)| *weight)
        .map(|(color, _)| color)
}

impl SkillPalette {
    pub(super) fn load(pak: &Pak, cache: &ArtCache) -> Self {
        Self {
            passive: passive(pak, cache).unwrap_or_default(),
            active: active(pak, cache).unwrap_or_default(),
            world_tree: world_tree(pak).ok().map(std::sync::Arc::new),
            none_flame: none_flame(pak).ok().map(std::sync::Arc::new),
            prism: prism(pak).ok().map(std::sync::Arc::new),
        }
    }
}
