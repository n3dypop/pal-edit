//! Spots the game places on its world: fast travel statues, towers,
//! effigies, chests, fishing spots… They are read from the always-loaded
//! level and from the World Partition cells of the local PAK, once per game
//! build, and kept beside the prepared art. Nothing is bundled.
use super::{
    Assets,
    package::{Layouts, Package},
    reflect::Reflection,
    uprops::Value,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Raise when the scan changes, so an earlier result is not reused.
const RECIPE: u32 = 6;
const LEVEL: &str = "Pal/Content/Pal/Maps/MainWorld_5/PL_MainWorld5";
const CELLS: &str = "pal/content/pal/maps/mainworld_5/pl_mainworld5/_generated_/";

/// Why spots were skipped, with how many, for private checks.
pub type Misses = Vec<(String, usize)>;

/// One spot as found: its layer, where it is, and the game's own key for
/// what it is (a fast travel point ID, a relic type, a map object ID…).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spot {
    pub layer: String,
    pub at: [f64; 3],
    pub key: String,
    /// For people (merchants, bounties, camps): every name the spawner
    /// and its class defaults hold, so the save editor can tell which
    /// people appear on the map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// The placed actor's LevelObjectInstanceId as the save's flag maps
    /// spell it (four hex words), or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
}

/// A GUID decoded as 32 hex digits of its bytes, spelt as UE's
/// FGuid::ToString does: four little-endian words in upper case.
fn guid_text(raw: &str) -> Option<String> {
    if raw.len() != 32 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..16)
        .map(|i| u8::from_str_radix(&raw[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect();
    if bytes.iter().all(|b| *b == 0) {
        return None;
    }
    Some(
        bytes
            .chunks(4)
            .map(|w| format!("{:08X}", u32::from_le_bytes([w[0], w[1], w[2], w[3]])))
            .collect(),
    )
}

/// Merchants by the start of their HumanName.
const MERCHANTS: [&str; 6] = [
    "PalDealer",
    "SalesPerson",
    "DarkTrader",
    "MedalTrader",
    "ArenaShop",
    "BountyTrader",
];

/// The layer of an actor class, if it is a spot the map shows.
fn layer(class: &str) -> Option<&'static str> {
    let lower = class.to_ascii_lowercase();
    Some(match class {
        "BP_LevelObject_TowerFastTravelPoint_C" => "travel",
        "BP_LevelObject_UnlockMapPoint_C" => "watchtower",
        "BP_LevelObject_Note_C" => "journal",
        "BP_LevelObject_HealSpring_C" => "spring",
        "BP_PalMapObjectSpawner_WorldTreeOre_C" => "mine",
        c if c.starts_with("BP_PalBossTower") => "tower",
        // The sky islands spell theirs "Alter".
        c if c.starts_with("BP_LevelObject_WarpAltar") => "warp",
        _ if lower.starts_with("bp_levelobject_skylandwarpalter") => "warp",
        c if c.starts_with("BP_LevelObject_Relic") => "effigy",
        c if c.starts_with("BP_FishingSpot_") && !c.contains("Dungeon") => {
            if c.contains("_Rare") {
                "fishing_rare"
            } else {
                "fishing"
            }
        }
        _ if lower.starts_with("bp_palmapobjectspawner_palegg_") => "egg",
        c if c.starts_with("BP_PalMapObjectSpawner_SkillFruits_") => "fruit",
        c if c.starts_with("BP_PalMapObjectSpawner_Treasure_") => "chest",
        c if c.starts_with("BP_PalMapObjectSpawner_Junk_") => "junk",
        c if c.starts_with("BP_PalRandomIncidentSpawner") => "incident",
        c if c.starts_with("BP_MonoNPCSpawnerBossBase_")
            || c.starts_with("BP_SquadNPCSpawnerBossBase_") =>
        {
            "bounty"
        }
        // Tower bosses waiting in their arenas are not out on the map.
        c if c.starts_with("BP_MonoNPCSpawner")
            || (c.starts_with("BP_PalTalkableLevelObject_")
                && !c.contains("TowerBossAwaken")
                && !c.contains("_Note"))
            || c.starts_with("BP_QuestTargetNPCSpawner_") =>
        {
            "merchant"
        }
        c if (c.starts_with("BP_NPCCampSpawner") || c.starts_with("BP_NPCCamp_"))
            && !c.contains("Preset") =>
        {
            "camp"
        }
        c if c.starts_with("BP_PalSpawner_Sheets_") => "predator",
        c if c.starts_with("BP_DungeonPortalMarker_")
            || c.starts_with("BP_DungeonFixedEntrance") =>
        {
            "dungeon"
        }
        c if c.starts_with("BP_PalMapObjectSpawner_Rock") && !c.contains("RockStone") => "ore",
        c if c.starts_with("BP_PalMapObjectSpawner_PalCrystal") => "ore",
        c if c.starts_with("BP_PalMapObjectSpawner_Lotus_") => "lotus",
        c if c.starts_with("BP_SupplySpawner") => "supply",
        "BP_RaidBossAreaSummonAlterPoint_C" => "raid",
        "BP_LevelObject_GoddessStatue_C" => "goddess",
        "BP_DimensionalDistortionSpawner_C" => "distortion",
        "BP_OilrigMachineStartPoint_C" => "oilrig",
        _ => return None,
    })
}

/// Whether a cell's name pool could hold a spot, so only those are read.
fn promising(names: &[String]) -> bool {
    names.iter().any(|n| {
        let Some(l) = layer(n) else { return false };
        l != "predator" || names.iter().any(|m| m.contains("PreBOSS"))
    })
}

/// A UE rotation matrix (rows are the X, Y and Z axes) from degrees.
fn matrix(r: [f64; 3]) -> [[f64; 3]; 3] {
    let [p, y, l] = r.map(f64::to_radians);
    let (sp, cp, sy, cy, sr, cr) = (p.sin(), p.cos(), y.sin(), y.cos(), l.sin(), l.cos());
    [
        [cp * cy, cp * sy, sp],
        [sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, -sr * cp],
        [-(cr * sp * cy + sr * sy), cy * sr - cr * sp * sy, cr * cp],
    ]
}

#[derive(Clone, Copy)]
struct Pose {
    at: [f64; 3],
    m: [[f64; 3]; 3],
    scale: [f64; 3],
}

impl Pose {
    /// `child` relative to this world pose.
    fn then(&self, child: Pose) -> Pose {
        let v: [f64; 3] = std::array::from_fn(|i| child.at[i] * self.scale[i]);
        let at =
            std::array::from_fn(|j| self.at[j] + (0..3).map(|i| v[i] * self.m[i][j]).sum::<f64>());
        let m = std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| child.m[i][k] * self.m[k][j]).sum())
        });
        let scale = std::array::from_fn(|i| child.scale[i] * self.scale[i]);
        Pose { at, m, scale }
    }
}

fn triple(v: Option<&Value>, fallback: f64) -> [f64; 3] {
    let list = v.map(Value::list).unwrap_or_default();
    std::array::from_fn(|i| list.get(i).and_then(Value::number).unwrap_or(fallback))
}

fn index(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Int(n)) => *n as i32,
        _ => 0,
    }
}

/// Every text in a value, depth first.
fn texts<'v>(v: &'v Value, out: &mut Vec<&'v str>) {
    match v {
        Value::Text(t) => out.push(t),
        Value::List(l) => l.iter().for_each(|x| texts(x, out)),
        Value::Pairs(p) => p.iter().for_each(|(a, b)| {
            texts(a, out);
            texts(b, out);
        }),
        Value::Fields(f) => f.iter().for_each(|(_, x)| texts(x, out)),
        _ => {}
    }
}

struct Scan<'a> {
    layouts: Layouts<'a>,
    out: Vec<Spot>,
    /// Why spots were skipped, by reason, for private checks.
    misses: std::collections::BTreeMap<String, usize>,
}

impl Scan<'_> {
    /// The world pose of component `index`, up its attachment chain.
    fn pose(&self, p: &Package, index: i32, depth: usize) -> Option<Pose> {
        if depth > 16 || index <= 0 {
            return None;
        }
        let v = self.layouts.decode(p, index).ok()?;
        let own = Pose {
            at: triple(v.get("RelativeLocation"), 0.),
            m: matrix(triple(v.get("RelativeRotation"), 0.)),
            scale: triple(v.get("RelativeScale3D"), 1.),
        };
        match index_of(&v, "AttachParent") {
            parent if parent > 0 => Some(self.pose(p, parent, depth + 1)?.then(own)),
            _ => Some(own),
        }
    }

    fn package(&mut self, p: &Package) {
        let Some(level) = p
            .exports
            .iter()
            .position(|e| e.name == "PersistentLevel")
            .map(|i| i as i32 + 1)
        else {
            return;
        };
        let predators = p.names.iter().any(|n| n.contains("PreBOSS"));
        for (i, e) in p.exports.iter().enumerate() {
            if e.outer != level {
                continue;
            }
            let class = p.class_name(e);
            let Some(layer) = layer(class) else { continue };
            if layer == "predator" && !predators {
                continue;
            }
            let index = i as i32 + 1;
            let actor = match self.layouts.decode(p, index) {
                Ok(a) => a,
                Err(err) => {
                    let why = format!("{layer} {class}: {err:#}");
                    *self
                        .misses
                        .entry(why.chars().take(160).collect())
                        .or_default() += 1;
                    continue;
                }
            };
            let defaults = || self.layouts.defaults(p, e.class);
            let Some(key) = self.key(layer, class, &actor, defaults) else {
                continue;
            };
            let root = index_of(&actor, "RootComponent");
            let Some(mut pose) = self.pose(p, root, 0) else {
                let why = match self.layouts.decode(p, root) {
                    Err(err) => format!("{layer} root {root}: {err:#}"),
                    Ok(_) => format!("{layer} root {root}"),
                };
                *self
                    .misses
                    .entry(why.chars().take(160).collect())
                    .or_default() += 1;
                continue;
            };
            let parent = index_of(&actor, "ParentComponent");
            if parent > 0 {
                let Some(up) = self.pose(p, parent, 0) else {
                    continue;
                };
                pose = up.then(pose);
            }
            if pose.at.iter().all(|v| v.is_finite() && v.abs() < 4.0e6) {
                let mut names = vec![];
                if matches!(layer, "merchant" | "bounty" | "camp") {
                    let d = defaults();
                    let mut all = vec![];
                    texts(&actor, &mut all);
                    if let Some(d) = &d {
                        texts(d, &mut all);
                    }
                    for t in all {
                        if (3..=64).contains(&t.len())
                            && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && !names.iter().any(|n: &String| n == t)
                        {
                            names.push(t.to_owned());
                        }
                    }
                }
                let id = [Some(actor.clone()), defaults()]
                    .into_iter()
                    .flatten()
                    .find_map(|v| {
                        let mut all = vec![];
                        texts(v.get("LevelObjectInstanceId")?, &mut all);
                        all.into_iter().find_map(guid_text)
                    })
                    .unwrap_or_default();
                self.out.push(Spot {
                    layer: layer.to_owned(),
                    at: pose.at,
                    key,
                    names,
                    id,
                });
            }
        }
    }

    /// What a spot is, in the game's words; `None` leaves it off the map.
    fn key(
        &self,
        layer: &str,
        class: &str,
        actor: &Value,
        defaults: impl Fn() -> Option<Value>,
    ) -> Option<String> {
        let find = |pick: &dyn Fn(&str) -> bool| -> Option<String> {
            let mut all = vec![];
            texts(actor, &mut all);
            if let Some(t) = all.into_iter().find(|t| pick(t)) {
                return Some(t.to_owned());
            }
            let d = defaults()?;
            let mut all = vec![];
            texts(&d, &mut all);
            all.into_iter().find(|t| pick(t)).map(str::to_owned)
        };
        match layer {
            "travel" | "watchtower" => Some(
                [Some(actor.clone()), defaults()]
                    .into_iter()
                    .flatten()
                    .find_map(|v| {
                        v.get("FastTravelPointID")
                            .and_then(Value::text)
                            .map(str::to_owned)
                    })
                    .unwrap_or_default(),
            ),
            "effigy" => Some(
                match actor.get("RelicType") {
                    Some(Value::Text(t)) => Some(t.clone()),
                    _ => defaults().and_then(|d| match d.get("RelicType") {
                        Some(Value::Text(t)) => Some(t.clone()),
                        _ => None,
                    }),
                }
                .unwrap_or_else(|| "CapturePower".into()),
            ),
            "merchant" => find(&|t| MERCHANTS.iter().any(|m| t.starts_with(m))).or_else(|| {
                // Other people by their unique NPC row, else by class.
                [Some(actor.clone()), defaults()]
                    .into_iter()
                    .flatten()
                    .find_map(|v| {
                        v.get("UniqueName")?
                            .get("Key")?
                            .text()
                            .filter(|t| !t.is_empty() && *t != "None")
                            .map(|t| format!("unique:{t}"))
                    })
                    .or_else(|| Some(class.trim_end_matches("_C").to_owned()))
            }),
            "bounty" => Some(
                class
                    .trim_start_matches("BP_MonoNPCSpawnerBossBase_")
                    .trim_start_matches("BP_SquadNPCSpawnerBossBase_")
                    .trim_end_matches("_C")
                    .to_owned(),
            ),
            "predator" => {
                find(&|t| t.contains("PreBOSS"))?;
                // The pal comes from the spawner's own class defaults.
                find(&|t| t.starts_with("PREDATOR_"))
                    .map(|t| t.trim_start_matches("PREDATOR_").to_owned())
                    .or_else(|| Some(String::new()))
            }
            "egg" => Some(class.trim_end_matches("_C").to_ascii_lowercase()),
            // A journal by its note row (DT_NoteMasterDataTable).
            "journal" => Some(find(&|t| t.starts_with("Day")).unwrap_or_default()),
            // A fixed entrance names its dungeon; random ones change.
            "dungeon" => {
                Some(find(&|t| t.starts_with("NAME_") && t.contains("Dungeon")).unwrap_or_default())
            }
            "chest" | "junk" | "mine" | "fruit" => Some(
                find(&|t| {
                    t.starts_with("TreasureBox")
                        || t.starts_with("DamagableRock")
                        || t.starts_with("SkillFruits")
                })
                .unwrap_or_default(),
            ),
            _ => Some(class.trim_end_matches("_C").to_owned()),
        }
    }
}

fn index_of(v: &Value, name: &str) -> i32 {
    index(v.get(name))
}

impl Assets {
    /// Every spot of the map layers, scanned once per game build.
    pub fn map_spots(&self) -> Result<Vec<Spot>> {
        let key = format!("map-spots-r{RECIPE}");
        let made = self.art.data(&key, || {
            let spots = self.scan_spots(self.reflection().ok()?).ok()?;
            serde_json::to_vec(&spots).ok()
        });
        let bytes = made.ok_or_else(|| anyhow::anyhow!("地図の地点を読めません"))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// The scan without the cache, for private checks only.
    #[doc(hidden)]
    pub fn scan_spots_for_qa(&self) -> Result<(Vec<Spot>, Misses)> {
        let (spots, misses) = self.scan(self.reflection()?)?;
        Ok((spots, misses.into_iter().collect()))
    }

    fn scan_spots(&self, reflection: &Reflection) -> Result<Vec<Spot>> {
        Ok(self.scan(reflection)?.0)
    }

    fn scan(
        &self,
        reflection: &Reflection,
    ) -> Result<(Vec<Spot>, std::collections::BTreeMap<String, usize>)> {
        let mut scan = Scan {
            layouts: Layouts::new(&self.pak, reflection),
            out: vec![],
            misses: Default::default(),
        };
        // Awakening auras are spawner sheets listed in a table of their own.
        if let Ok(t) = self.data_table("DT_PalSpawnerPlacement") {
            for (_, row) in &t.rows {
                let aura = row
                    .get("SpawnerName")
                    .and_then(Value::text)
                    .is_some_and(|n| n.contains("WorldTreeAura"));
                let at = triple(row.get("Location"), f64::NAN);
                if aura && at.iter().all(|v| v.is_finite()) {
                    scan.out.push(Spot {
                        layer: "awakening".into(),
                        at,
                        key: String::new(),
                        names: vec![],
                        id: String::new(),
                    });
                }
            }
        }
        let level = Package::open(&self.pak, LEVEL, ".umap", false)?;
        *scan
            .misses
            .entry(format!("level exports {}", level.exports.len()))
            .or_default() += 1;
        scan.package(&level);
        drop(level);
        let mut cells = self.pak.files_in(CELLS, ".umap");
        cells.sort_unstable();
        for cell in cells {
            let base = cell.trim_end_matches(".umap");
            let Ok(head) = Package::open(&self.pak, base, ".umap", false) else {
                continue;
            };
            if !promising(&head.names) {
                continue;
            }
            if let Ok(full) = head.with_body(&self.pak) {
                scan.package(&full);
            }
        }
        Ok((scan.out, scan.misses))
    }
}

impl Assets {
    /// Class names in the level and its cells containing `part`, with the
    /// number of cells naming each, for private checks only.
    #[doc(hidden)]
    pub fn cell_classes_for_qa(&self, part: &str) -> Vec<(String, usize)> {
        let mut out = std::collections::BTreeMap::new();
        let mut cells = self.pak.files_in(CELLS, ".umap");
        cells.sort_unstable();
        for cell in cells {
            let Ok(head) = Package::open(&self.pak, cell.trim_end_matches(".umap"), ".umap", false)
            else {
                continue;
            };
            for n in &head.names {
                if n.contains(part) && n.ends_with("_C") {
                    *out.entry(n.clone()).or_insert(0) += 1;
                }
            }
        }
        out.into_iter().collect()
    }
}
