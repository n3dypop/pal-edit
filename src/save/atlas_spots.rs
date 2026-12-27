//! The map layers' spots, named and given pictures from the game's own
//! tables: fast travel statues by their point names, effigies by their
//! statues, predators by their faces.
use super::{Atlas, LAYERS, Place, thumbnail};
use crate::gate::Game;
use image::RgbaImage;
use std::collections::HashMap;

/// Compass and map marks the game draws for a layer.
const MARKS: [(&str, &str); 10] = [
    ("clear", "InGame/T_icon_compass_ClearCheck"),
    ("bounty", "InGame/T_icon_compass_bounty"),
    ("camp", "InGame/T_icon_compass_EnemyCamp"),
    ("travel", "InGame/T_icon_compass_FTtower"),
    ("watchtower", "InGame/T_icon_compass_FTunlockmap"),
    ("tower", "InGame/T_icon_compass_tower"),
    ("warp", "InGame/T_icon_compass_Teleport"),
    ("alpha", "Map/T_icon_compass_boss_unknown"),
    ("chest", "InGame/T_icon_compass_Search_Treasure"),
    ("junk", "InGame/T_icon_compass_Search_Junk"),
];

/// Item pictures that stand for a layer.
const ITEMS: [(&str, &str); 6] = [
    ("egg", "PalEgg_Normal_01"),
    ("mine", "WorldTreeOre"),
    ("ore", "CopperOre"),
    ("fishing", "FishingRod_1"),
    ("fishing_rare", "FishingRod_5"),
    ("effigy", "Relic"),
];

/// A merchant's HumanName start and the name row it is called by.
const MERCHANTS: [(&str, &str); 6] = [
    ("PalDealer", "NAME_PAL_DEALER"),
    ("SalesPerson", "NAME_SELESPERSON"),
    ("DarkTrader", "NAME_DarkTrader"),
    ("MedalTrader", "NAME_MedalTrader"),
    ("ArenaShop", "NAME_ArenaShop"),
    ("BountyTrader", "NAME_BountyTrader"),
];

pub(super) fn load(g: &Game, out: &mut Atlas) {
    let a = &g.assets;
    let spots = match a.map_spots() {
        Ok(s) => s,
        Err(e) => {
            out.warnings.push(e.to_string());
            return;
        }
    };
    let layer_of = |key: &str| LAYERS.iter().position(|l| l.0 == key);
    let points = a.texts("DT_MapRespawnPointInfoText").unwrap_or_default();
    let humans = a.texts("DT_HumanNameText").unwrap_or_default();
    let objects = a.texts("DT_MapObjectNameText").unwrap_or_default();
    let people = a.texts("DT_UniqueNPCText").unwrap_or_default();
    let dungeons = a.texts("DT_DungeonNameText").unwrap_or_default();
    // A unique NPC's row names the text it is called by.
    let unique: HashMap<String, String> = a
        .data_table("DT_UniqueNPC")
        .map(|t| {
            t.rows
                .iter()
                .filter_map(|(k, v)| {
                    let id = v.get("NameTextID")?.text()?;
                    Some((k.to_ascii_lowercase(), id.to_ascii_lowercase()))
                })
                .collect()
        })
        .unwrap_or_default();
    let items = a.icon_paths("DT_ItemIconDataTable").unwrap_or_default();
    let item_art = |id: &str| {
        items
            .get(&id.to_ascii_lowercase())
            .and_then(|p| a.ui_art(p).ok())
            .map(thumbnail)
    };
    let mut faces: HashMap<String, bool> = HashMap::new();
    // A wanted man's face (DT_PalBossNPCIcon), by the spawner's character.
    let wanted: HashMap<String, String> = a
        .data_table("DT_PalBossNPCIcon")
        .map(|t| {
            t.rows
                .iter()
                .filter_map(|(k, v)| {
                    let path = v.get("Icon")?.text()?.strip_prefix("/Game/")?;
                    let path = path.split('.').next()?;
                    Some((k.to_ascii_lowercase(), format!("Pal/Content/{path}")))
                })
                .collect()
        })
        .unwrap_or_default();
    for s in spots {
        // Boss arena summon points use a separate instance of the level.
        // They do not represent altars in the overworld.
        if s.layer == "raid" {
            continue;
        }
        let Some(layer) = layer_of(&s.layer) else {
            continue;
        };
        if !out.maps.iter().any(|(b, _)| b.project(s.at).is_some()) {
            continue;
        }
        let text = |table: &HashMap<String, String>, key: &str| {
            table
                .get(&key.to_ascii_lowercase())
                .filter(|t| !t.is_empty() && t.as_str() != "-")
                .cloned()
        };
        let (name, icon) = match s.layer.as_str() {
            "travel" | "watchtower" => (text(&points, &s.key), None),
            "effigy" => {
                let kind = s.key.rsplit("::").next().unwrap_or_default();
                let Some(index) = crate::save::player::tables::RELICS
                    .iter()
                    .position(|&name| name == kind)
                else {
                    continue;
                };
                let item = crate::save::player::tables::relic_item(index);
                let key = format!("relic:{item}");
                if !out.icons.contains_key(&key)
                    && let Some(art) = item_art(&item)
                {
                    out.icons.insert(key.clone(), art);
                }
                (a.item(&item), Some(key))
            }
            "merchant" => (
                match s.key.strip_prefix("unique:") {
                    Some(row) => unique
                        .get(&row.to_ascii_lowercase())
                        .and_then(|id| text(&people, id)),
                    None => MERCHANTS
                        .iter()
                        .find(|m| s.key.starts_with(m.0))
                        .and_then(|m| text(&humans, m.1))
                        .or_else(|| {
                            // A talking pal by its species.
                            let pal = s.key.strip_prefix("BP_PalTalkableLevelObject_")?;
                            a.character(pal, None)
                        }),
                },
                None,
            ),
            "bounty" => {
                let lower = s.key.to_ascii_lowercase();
                let row = [lower.clone(), format!("boss_{lower}")]
                    .into_iter()
                    .find(|k| wanted.contains_key(k));
                let icon = row.and_then(|row| {
                    let key = format!("npc:{row}");
                    if !out.icons.contains_key(&key)
                        && let Ok(face) = a.ui_art(&wanted[&row])
                    {
                        out.icons.insert(key.clone(), thumbnail(face));
                    }
                    out.icons.contains_key(&key).then_some(key)
                });
                (a.character(&s.key, None), icon)
            }
            "predator" if !s.key.is_empty() => {
                let key = format!("pal:{}", s.key);
                let ok =
                    *faces
                        .entry(s.key.clone())
                        .or_insert_with(|| match a.portrait(&s.key, None) {
                            Ok(face) => {
                                out.icons.insert(key.clone(), thumbnail(face));
                                true
                            }
                            Err(_) => false,
                        });
                (a.character(&s.key, None), ok.then_some(key))
            }
            "egg" if s.key.contains("worldtree") => {
                let key = "egg:tree".to_owned();
                if !out.icons.contains_key(&key)
                    && let Some(art) = item_art("PalEgg_WorldTree_01")
                {
                    out.icons.insert(key.clone(), art);
                }
                (a.item("PalEgg_WorldTree_01"), Some(key))
            }
            "egg" => (text(&objects, "MAPOBJECT_NAME_PalEgg"), None),
            "chest" if !s.key.is_empty() => {
                (text(&objects, &format!("MAPOBJECT_NAME_{}", s.key)), None)
            }
            "mine" => (a.item("WorldTreeOre"), None),
            "ore" => {
                let item = ore_item(&s.key);
                let key = format!("item:{item}");
                if !out.icons.contains_key(&key)
                    && let Some(art) = item_art(item)
                {
                    out.icons.insert(key.clone(), art);
                }
                let ok = out.icons.contains_key(&key);
                (a.item(item), ok.then_some(key))
            }
            "lotus" => match lotus(&s.key) {
                Some((item, chance)) => {
                    let key = format!("item:{item}");
                    if !out.icons.contains_key(&key)
                        && let Some(art) = item_art(&item)
                    {
                        out.icons.insert(key.clone(), art);
                    }
                    let ok = out.icons.contains_key(&key);
                    (
                        a.item(&item).map(|n| format!("{n}・出現率 {chance}%")),
                        ok.then_some(key),
                    )
                }
                None => (None, None),
            },
            "dungeon" if !s.key.is_empty() => (text(&dungeons, &s.key), None),
            _ => (None, None),
        };
        // The save's flag for what the spot holds or opens.
        let id = &s.id;
        let flags = match s.layer.as_str() {
            "effigy" if !id.is_empty() => {
                let kind = s.key.rsplit("::").next().unwrap_or_default();
                vec![format!(
                    "exploration/record/relic/EPalRelicType::{kind}/{id}"
                )]
            }
            "travel" | "watchtower" if !id.is_empty() => vec![
                format!("exploration/record/FastTravelPointUnlockFlag/{id}"),
                format!("exploration/record/FastTravelPointUnlockFlag/{}", s.key),
            ],
            "journal" if !s.key.is_empty() => {
                vec![format!(
                    "exploration/record/NoteObtainForInstanceFlag/{}",
                    s.key
                )]
            }
            "camp" if !id.is_empty() => {
                vec![format!("exploration/record/AreaBarrierUnlockFlags/{id}")]
            }
            _ => vec![],
        };
        out.places.push(Place {
            layer,
            at: s.at,
            name: name.unwrap_or_default(),
            icon,
            flags,
        });
    }
    sky_clouds(g, out);
    for kind in 0..super::pins::KINDS {
        if let Ok(pix) = a.ui_art(&format!(
            "Pal/Content/Pal/Texture/UI/InGame/T_icon_compass_{kind:02}"
        )) {
            out.icons.insert(format!("pin:{kind}"), thumbnail(pix));
        }
    }
    for (key, path) in MARKS {
        if let Ok(pix) = a.ui_art(&format!("Pal/Content/Pal/Texture/UI/{path}")) {
            out.icons.insert(format!("layer:{key}"), thumbnail(pix));
        }
    }
    for (key, item) in ITEMS {
        if let Some(art) = item_art(item) {
            out.icons.insert(format!("layer:{key}"), art);
        }
    }
}

/// The clouds the game's world map lays over the sky islands
/// (WBP_Map_Body's WBP_SkyIslandCloud): a 400 px square centred at
/// (968, 1586) of the 2048 px map, three scrolling cloud layers inside the
/// islands' mask. Drawn here as one still picture, its one place in the
/// layer "skycloud" at the square's centre.
fn sky_clouds(g: &Game, out: &mut Atlas) {
    const CENTRE: [f64; 2] = [968. / 2048., 1586. / 2048.];
    let Some(layer) = LAYERS.iter().position(|l| l.0 == "skycloud") else {
        return;
    };
    let Some(at) = out
        .maps
        .iter()
        .find(|(b, _)| !b.tree)
        .and_then(|(b, _)| b.unproject(CENTRE))
    else {
        return;
    };
    let a = &g.assets;
    let tex = |n: &str| a.art(&format!("Pal/Content/Pal/Texture/UI/Map/{n}")).ok();
    let (Some(mask), Some(c0), Some(c1), Some(c2)) = (
        tex("T_UI_Map_Skyland_Mask"),
        tex("T_UI_Map_Skyland_Cloud_0"),
        tex("T_UI_Map_Skyland_Cloud_1"),
        tex("T_UI_Map_Skyland_Cloud_2"),
    ) else {
        return;
    };
    let sample = |img: &RgbaImage, u: f64, v: f64| -> f64 {
        let (w, h) = img.dimensions();
        let x = ((u.rem_euclid(1.) * f64::from(w)) as u32).min(w - 1);
        let y = ((v.rem_euclid(1.) * f64::from(h)) as u32).min(h - 1);
        f64::from(img.get_pixel(x, y)[3]) / 255.
    };
    // Bottom to top, as WBP_SkyIslandCloud stacks them: Cloud_1 tinted
    // linear (0.068, 0.119, 0.16) at 95 %, Cloud_2 white at 90 % tiled
    // three times (MI_1 UVTiling 3), Cloud_0 at 50 %.
    let layers: [(&RgbaImage, [f64; 3], f64, f64); 3] = [
        (&c1, [74., 97., 111.], 0.95, 1.),
        (&c2, [255., 255., 255.], 0.9, 3.),
        (&c0, [255., 255., 255.], 0.5, 1.),
    ];
    const SIDE: u32 = 256;
    let picture = RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let (u, v) = (
            (f64::from(x) + 0.5) / f64::from(SIDE),
            (f64::from(y) + 0.5) / f64::from(SIDE),
        );
        let m = sample(&mask, u, v);
        let (mut rgb, mut alpha) = ([0f64; 3], 0f64);
        for (img, colour, opacity, tiles) in &layers {
            let s = sample(img, u * tiles, v * tiles) * opacity * m;
            let out_a = s + alpha * (1. - s);
            if out_a > 0. {
                for (c, k) in rgb.iter_mut().zip(colour) {
                    *c = (k * s + *c * alpha * (1. - s)) / out_a;
                }
            }
            alpha = out_a;
        }
        image::Rgba([
            rgb[0].round() as u8,
            rgb[1].round() as u8,
            rgb[2].round() as u8,
            (alpha * 255.).round() as u8,
        ])
    });
    out.icons.insert("skycloud".into(), picture);
    out.places.push(Place {
        layer,
        at: [at[0] as f64, at[1] as f64, 0.],
        name: String::new(),
        icon: Some("skycloud".into()),
        flags: vec![],
    });
}

/// The item an ore deposit's class gives.
fn ore_item(class: &str) -> &'static str {
    let c = class.trim_start_matches("BP_PalMapObjectSpawner_");
    match c {
        _ if c.starts_with("RockCoal") => "Coal",
        _ if c.starts_with("RockIron") => "IronOre",
        _ if c.starts_with("RockQuartz") => "Quartz",
        _ if c.starts_with("RockSulfur") => "Sulfur",
        _ if c.starts_with("PalCrystal") => "Pal_crystal_S",
        _ => "CopperOre",
    }
}

/// A lotus's item and how likely it blooms, from its class
/// (BP_PalMapObjectSpawner_Lotus_<kind>_<grade>_<chance>percent).
fn lotus(class: &str) -> Option<(String, String)> {
    let mut parts = class
        .trim_start_matches("BP_PalMapObjectSpawner_Lotus_")
        .trim_end_matches("_C")
        .split('_');
    let kind = parts.next()?.to_ascii_lowercase();
    let grade = parts.next()?;
    let chance = parts.next()?.strip_suffix("percent")?;
    Some((format!("Lotus_{kind}_{grade}"), chance.to_owned()))
}
