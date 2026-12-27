//! Read-only projections. Selecting an atlas entry never bypasses the settings providers.
use super::player::tables::Rules;
use super::settings::{Changes, Setting};
use crate::{assets::atlas::Geography, gate::Game};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::collections::{BTreeMap, HashMap};

#[path = "atlas_fog.rs"]
pub mod fog;
#[path = "atlas_lab.rs"]
pub mod lab;
#[path = "atlas_pins.rs"]
pub mod pins;
#[path = "atlas_spots.rs"]
mod spots;

pub type Point = [f64; 3];

#[derive(Clone, Copy)]
pub struct Bounds {
    pub tree: bool,
    pub min: Point,
    pub max: Point,
}

impl Bounds {
    /// UE +X is north and +Y is east. Normalized texture coordinates start at top left.
    pub fn project(&self, xyz: Point) -> Option<[f64; 2]> {
        let u = (xyz[1] - self.min[1]) / (self.max[1] - self.min[1]);
        let v = (self.max[0] - xyz[0]) / (self.max[0] - self.min[0]);
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([u, v])
    }
    pub fn unproject(&self, uv: [f64; 2]) -> Option<[i64; 2]> {
        if !uv.into_iter().all(|n| (0.0..=1.0).contains(&n)) {
            return None;
        }
        Some([
            (self.max[0] - uv[1] * (self.max[0] - self.min[0])).round() as i64,
            (self.min[1] + uv[0] * (self.max[1] - self.min[1])).round() as i64,
        ])
    }
}

pub struct Tile {
    pub key: String,
    pub level: u32,
    pub ancient: bool,
    pub cost: u32,
    pub previous: Option<String>,
    pub art: Option<RgbaImage>,
}
pub struct Objective {
    pub name: String,
    pub targets: Vec<Point>,
}
/// One spot of a map layer: a fast travel point, a boss, a chest…
pub struct Place {
    /// Index into `LAYERS`.
    pub layer: usize,
    pub at: Point,
    /// What the spot is, when the game names it; else the layer's name.
    pub name: String,
    /// Its own picture in `Atlas::icons`, such as an effigy's statue or a
    /// pal's face; else the layer's.
    pub icon: Option<String>,
    /// The settings keys whose flag marks the spot taken or reached.
    pub flags: Vec<String>,
}

/// The map's layers: key, name, the colour of a pin without art.
pub const LAYERS: &[(&str, &str, u32)] = &[
    ("travel", "ワープポイント", 0x6cd3ff),
    ("warp", "転送装置", 0x8fe9ff),
    ("tower", "塔のボス", 0xff5c5c),
    ("alpha", "フィールドボス", 0xff7979),
    ("predator", "プレデターパル", 0xd24dff),
    ("awakening", "覚醒", 0xfff27a),
    ("incident", "事件", 0xffa24d),
    ("merchant", "商人・NPC", 0xffe07a),
    ("bounty", "指名手配", 0xff8a5c),
    ("camp", "敵の拠点", 0xd0605a),
    ("effigy", "像", 0x7dffb0),
    ("journal", "日誌", 0xe8d1a5),
    ("egg", "タマゴ", 0x9effe2),
    ("fishing", "釣り場", 0x5ab8ff),
    ("fishing_rare", "レア釣り場", 0x2f7dff),
    ("mine", "鉱床", 0xc9a4ff),
    ("fruit", "果樹", 0x8ce36b),
    ("chest", "宝箱", 0xf5b734),
    ("junk", "ガラクタ", 0xb59a7a),
    ("spring", "泉", 0x76f0ff),
    ("watchtower", "見張り台", 0xd1d1d1),
    ("dungeon", "ダンジョン入口", 0x9c7bff),
    ("ore", "鉱石", 0xd99a5b),
    ("lotus", "睡蓮", 0xff9ed8),
    ("supply", "補給物資の落下点", 0x6be0a0),
    ("raid", "レイドの祭壇", 0xff4f8b),
    ("goddess", "女神像", 0xfff3b0),
    ("distortion", "次元の歪み", 0xb07cff),
    ("oilrig", "油田", 0x8a8a8a),
    ("skycloud", "空島の雲", 0xdfe8ef),
];

#[derive(Default)]
pub struct Atlas {
    /// Spots of every layer, ground and world tree alike.
    pub places: Vec<Place>,
    pub maps: Vec<(Bounds, RgbaImage)>,
    pub technology: Vec<Tile>,
    /// The guild lab's research tree.
    pub research: Vec<lab::Research>,
    pub missions: BTreeMap<String, Vec<Vec<Objective>>>,
    pub successors: BTreeMap<String, Vec<String>>,
    pub bosses: HashMap<String, Vec<Point>>,
    pub icons: HashMap<String, RgbaImage>,
    pub warnings: Vec<String>,
}

/// The map sheets alone, the ground and the world tree, with their art,
/// and why any could not be read.
pub fn sheets(g: &Game) -> (Vec<(Bounds, RgbaImage)>, Vec<String>) {
    let (mut maps, mut warnings) = (vec![], vec![]);
    let a = &g.assets;
    match a.sheets() {
        Ok(sheets) => {
            for s in sheets {
                match a.sheet_preview(&s.path, s.tree) {
                    Ok(pixels) => maps.push((
                        Bounds {
                            tree: s.tree,
                            min: s.min,
                            max: s.max,
                        },
                        pixels,
                    )),
                    Err(e) => warnings.push(e.to_string()),
                }
            }
        }
        Err(e) => warnings.push(e.to_string()),
    }
    (maps, warnings)
}

impl Atlas {
    pub fn load(g: &Game) -> Self {
        let mut out = Self::default();
        let a = &g.assets;
        (out.maps, out.warnings) = sheets(g);
        match a.bosses() {
            Ok(points) => out.bosses = points,
            Err(e) => out.warnings.push(e.to_string()),
        }
        let alpha = LAYERS.iter().position(|l| l.0 == "alpha").unwrap_or(0);
        let called = a.boss_species().unwrap_or_default();
        for (key, points) in &out.bosses {
            // The boss's face, as the game's map flags a known boss.
            let face = format!("pal:{key}");
            let species = called
                .get(key)
                .map(String::as_str)
                .unwrap_or_else(|| key.strip_prefix("boss_").unwrap_or(key));
            let icon = if out.icons.contains_key(&face) {
                Some(face)
            } else {
                match a.portrait(species, None) {
                    Ok(pix) => {
                        out.icons.insert(face.clone(), thumbnail(pix));
                        Some(face)
                    }
                    Err(_) => None,
                }
            };
            for &at in points {
                out.places.push(Place {
                    layer: alpha,
                    at,
                    name: key.clone(),
                    icon: icon.clone(),
                    flags: vec![format!("exploration/record/NormalBossDefeatFlag/{key}")],
                });
            }
        }
        spots::load(g, &mut out);
        out.research = lab::load(g);
        let Ok(rules) = Rules::load(g) else {
            out.warnings.push("プレイヤーの定義を取得できません".into());
            return out;
        };
        let mut icons = a
            .icon_paths("DT_BuildObjectIconDataTable")
            .unwrap_or_default();
        icons.extend(a.icon_paths("DT_ItemIconDataTable").unwrap_or_default());
        // Several hundred icons, decoded on several threads.
        let paths: Vec<Option<&String>> = rules
            .technologies
            .iter()
            .map(|t| icons.get(&t.icon.to_ascii_lowercase()))
            .collect();
        let mut arts = parallel_map(&paths, |path| {
            path.and_then(|path| a.art(path).ok()).map(thumbnail)
        })
        .into_iter();
        for t in rules.technologies {
            let art = arts.next().flatten();
            out.technology.push(Tile {
                key: format!("player/tech/{}", t.id),
                level: t.level,
                ancient: t.ancient,
                cost: t.cost,
                previous: t.previous.map(|id| format!("player/tech/{id}")),
                art,
            });
        }
        let geo = Geography::load(a);
        for q in rules.quests {
            let mut stages = vec![];
            for (names, classes) in q.blocks.into_iter().zip(q.classes) {
                stages.push(
                    names
                        .into_iter()
                        .zip(classes)
                        .map(|(name, path)| Objective {
                            name,
                            targets: geo.objectives(a, &path).unwrap_or_default(),
                        })
                        .collect(),
                );
            }
            out.successors.insert(q.id.clone(), q.successors);
            out.missions.insert(q.id, stages);
        }
        // The character maker's pictures of each body, face, hair and eye
        // choice, by the setting's field and the row it names.
        let mut looks: Vec<(String, String)> = vec![];
        for (field, table) in [
            ("BodyMeshName", "DT_CharacterCreationMeshPresetTable_Body"),
            ("HeadMeshName", "DT_CharacterCreationMeshPresetTable_Head"),
            ("HairMeshName", "DT_CharacterCreationMeshPresetTable_Hair"),
            (
                "EyeMaterialName",
                "DT_CharacterCreationEyeMaterialPresetTable",
            ),
        ] {
            for (row, r) in a.data_table(table).map(|t| t.rows).unwrap_or_default() {
                // The bodies name the game's stand-in (T_dummy_icon): left
                // for the presets' pictures below.
                if let Some(path) = r
                    .get("IconTexture")
                    .and_then(|v| v.text())
                    .filter(|p| !p.contains("T_dummy_icon"))
                    .and_then(|p| p.strip_prefix("/Game/"))
                    .map(|p| format!("Pal/Content/{}", p.split('.').next().unwrap_or(p)))
                {
                    looks.push((format!("look/{field}/{row}"), path));
                }
            }
        }
        // Each character maker preset by its picture, and a body without
        // one by the first preset of that body.
        let mut presets = a
            .data_table("DT_CharacterCreationMakeInfoPreset")
            .map(|t| t.rows)
            .unwrap_or_default();
        presets.sort_by(|x, y| x.0.cmp(&y.0));
        for (row, r) in presets {
            let Some(path) = r
                .get("IconTexture")
                .and_then(|v| v.text())
                .and_then(|p| p.strip_prefix("/Game/"))
                .map(|p| format!("Pal/Content/{}", p.split('.').next().unwrap_or(p)))
            else {
                continue;
            };
            if let Some(body) = r
                .get("MakeInfo")
                .and_then(|m| m.get("BodyMeshName"))
                .and_then(|v| v.text())
            {
                let key = format!("look/BodyMeshName/{body}");
                if !looks.iter().any(|(k, _)| *k == key) {
                    looks.push((key, path.clone()));
                }
            }
            looks.push((format!("look/preset/{row}"), path));
        }
        let arts = parallel_map(&looks, |(_, path)| a.art(path).ok().map(thumbnail));
        for ((key, _), art) in looks.into_iter().zip(arts) {
            if let Some(art) = art {
                out.icons.insert(key, art);
            }
        }
        // Each expedition stage's banner, as the game's stage list draws
        // it behind the stage, by its settings key.
        let banners = a.expedition_stages();
        for (n, banner) in super::expedition::stage_banners(g).into_iter().enumerate() {
            if let Some(p) = banners.get(&banner)
                && let Ok(pix) = a.ui_art(&format!("Pal/Content/Pal/Texture/UI/{p}"))
            {
                out.icons
                    .insert(format!("banner:expedition/route/{n}"), pix);
            }
        }
        for (key, p) in [
            ("main", "InGame/T_icon_Compass_Quest_0"),
            ("sub", "InGame/T_icon_Compass_Quest_1"),
            ("done", "Main_Menu/T_icon_Quest_ClearMark"),
        ] {
            if let Ok(pix) = a.ui_art(&format!("Pal/Content/Pal/Texture/UI/{p}")) {
                out.icons.insert(key.into(), thumbnail(pix));
            }
        }
        out
    }
    pub fn item_icons<'a>(
        g: &Game,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<String, RgbaImage>> {
        let a = &g.assets;
        let table = a.icon_paths("DT_ItemIconDataTable")?;
        let keys = super::inventory::icon_keys(g)?;
        let mut wanted: Vec<(&str, &String)> = vec![];
        for key in ids.take(2048) {
            if !wanted.iter().any(|(k, _)| *k == key)
                && let Some(id) = keys.get(&key.to_ascii_lowercase())
                && let Some(p) = table.get(id)
            {
                wanted.push((key, p));
            }
        }
        let mut out = decode_all(a, &wanted);
        // A blueprint shows what it makes, as the game's item icon does:
        // that picture at four fifths, centred over the blueprint's.
        let builds = a
            .icon_paths("DT_BuildObjectIconDataTable")
            .unwrap_or_default();
        let made: Vec<(&str, String)> = wanted
            .iter()
            .filter_map(|(key, _)| {
                let path = match g.blueprint_made(key)? {
                    crate::gate::Made::Item(id) => {
                        table.get(keys.get(&id.to_ascii_lowercase())?)?
                    }
                    crate::gate::Made::Build(id) => builds.get(&id.to_ascii_lowercase())?,
                };
                Some((*key, path.clone()))
            })
            .collect();
        let refs: Vec<(&str, &String)> = made.iter().map(|(k, p)| (*k, p)).collect();
        for (key, product) in decode_all(a, &refs) {
            if let Some(base) = out.get_mut(&key) {
                over_blueprint(base, &product);
            }
        }
        Ok(out)
    }
    /// Icons by their row in the building or item icon tables, as the
    /// technology screen names them.
    pub fn art_icons<'a>(
        g: &Game,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<String, RgbaImage>> {
        let a = &g.assets;
        let mut table = a.icon_paths("DT_ItemIconDataTable")?;
        table.extend(a.icon_paths("DT_BuildObjectIconDataTable")?);
        // A key may also be a texture of its own (Pal/Content/…), for a
        // guide page the icon tables do not draw, such as the arena.
        let mut paths: Vec<(String, String)> = Vec::new();
        let mut wanted: Vec<(&str, &String)> = vec![];
        let ids: Vec<&str> = ids.take(2048).collect();
        for key in &ids {
            if key.starts_with("Pal/Content/") && !paths.iter().any(|(k, _)| k == key) {
                paths.push(((*key).to_owned(), (*key).to_owned()));
            }
        }
        for key in ids {
            if wanted.iter().any(|(k, _)| *k == key) {
                continue;
            }
            if let Some(p) = table.get(&key.to_ascii_lowercase()) {
                wanted.push((key, p));
            } else if let Some((_, p)) = paths.iter().find(|(k, _)| k == key) {
                wanted.push((key, p));
            }
        }
        Ok(decode_all(a, &wanted))
    }
    /// The build menu's icons of buildings, by map object ID.
    pub fn build_icons<'a>(
        g: &Game,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<String, RgbaImage>> {
        let a = &g.assets;
        let table = a.icon_paths("DT_BuildObjectIconDataTable")?;
        let mut wanted: Vec<(&str, &String)> = vec![];
        for key in ids.take(2048) {
            if !wanted.iter().any(|(k, _)| *k == key)
                && let Some(p) = table.get(&key.to_ascii_lowercase())
            {
                wanted.push((key, p));
            }
        }
        Ok(decode_all(a, &wanted))
    }
}
/// Icons are kept at 128 pixels; the UI resamples them for each size.
/// `f` of each item, in order, worked out on up to eight threads.
fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 8);
    let chunk = items.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(&f).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|p| p.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

/// The icons at these art paths, decoded on several threads.
fn decode_all(a: &crate::assets::Assets, wanted: &[(&str, &String)]) -> HashMap<String, RgbaImage> {
    parallel_map(wanted, |(key, path)| {
        a.ui_art(path)
            .ok()
            .map(|pix| ((*key).to_owned(), thumbnail(pix)))
    })
    .into_iter()
    .flatten()
    .collect()
}

/// `product` at four fifths of `base`, centred over it, as the game's
/// item icon draws a blueprint's product (its image scaled by 0.8).
fn over_blueprint(base: &mut RgbaImage, product: &RgbaImage) {
    let side = base.width().max(base.height());
    let small = crate::assets::icon_art::fit(product, side * 4 / 5);
    let x = i64::from(base.width().saturating_sub(small.width()) / 2);
    let y = i64::from(base.height().saturating_sub(small.height()) / 2);
    image::imageops::overlay(base, &small, x, y);
}

fn thumbnail(img: RgbaImage) -> RgbaImage {
    crate::assets::icon_art::fit(&img, 128)
}

/// Coordinate edits also entered through plain numeric fields must remain on
/// the same sheet. The player transform alone cannot transfer a world region.
pub(super) fn validate_coordinates(g: &Game, fields: &[Setting], changes: &Changes) -> Result<()> {
    let mut pairs = std::collections::BTreeSet::new();
    for key in changes.keys() {
        let Some((base, axis)) = key.rsplit_once('/') else {
            continue;
        };
        match base {
            "player/position" => {
                pairs.insert((base, "0", "1"));
            }
            s if s.starts_with("exploration/local/marker/") && matches!(axis, "X" | "Y") => {
                pairs.insert((base, "X", "Y"));
            }
            s if s.starts_with("structures/move/") => {
                pairs.insert((base, "x", "y"));
            }
            _ => {}
        }
    }
    if pairs.is_empty() {
        return Ok(());
    }
    let sheets = g.assets.sheets()?;
    let lookup = fields
        .iter()
        .map(|f| (f.key.as_str(), f.value.as_str()))
        .collect::<HashMap<_, _>>();
    for (base, x, y) in pairs {
        let mut before = [0.; 3];
        let mut after = before;
        for (i, axis) in [x, y].into_iter().enumerate() {
            let k = format!("{base}/{axis}");
            let val = *lookup
                .get(k.as_str())
                .context("移動元の座標が不足しています")?;
            before[i] = val.parse()?;
            after[i] = changes.get(&k).map_or(val, String::as_str).parse()?;
        }
        ensure!(
            sheets.iter().any(|s| {
                let b = Bounds {
                    tree: s.tree,
                    min: s.min,
                    max: s.max,
                };
                b.project(before).is_some() && b.project(after).is_some()
            }),
            "地図外または異なるマップへの移動はできません　{base}"
        );
    }
    Ok(())
}
