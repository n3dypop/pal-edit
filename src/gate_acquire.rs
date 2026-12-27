//! Where a Pal or a person can be had in normal play, from the game's own
//! tables and map: eggs, wild and field-boss spawners, fishing, cages,
//! incidents, raids, visitors, merchants placed on the map, Pal shops and
//! recruiters. A way that needs a capture counts only when the character
//! can be caught (not `IsUncapturable`, capture rate above 0).
use crate::assets::{
    datatable::{DataTable, Value},
    places::Spot,
};
use crate::dex::hatch::Hatch;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Way {
    /// Hatched from an egg (see [`Hatch`] for the route).
    Hatch,
    Cage,
    Shop,
    Recruit,
    Wild,
    FieldBoss,
    Fishing,
    Incident,
    Supply,
    Raid,
    Visitor,
    Placed,
    /// Given by the story: the mission egg and rejoin quest of
    /// ゼロヴァース, and グランジーラ, which turns into its companion row
    /// when caught.
    Story,
}

impl Way {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hatch => "タマゴから孵化",
            Self::Cage => "檻から救出",
            Self::Shop => "パル商人から購入",
            Self::Recruit => "勧誘",
            Self::Wild => "野生で捕獲",
            Self::FieldBoss => "フィールドボスを捕獲",
            Self::Fishing => "釣り・生け簀",
            Self::Incident => "ランダムイベントで捕獲",
            Self::Supply => "補給物資のイベントで捕獲",
            Self::Raid => "拠点の襲撃で捕獲",
            Self::Visitor => "拠点の訪問者を捕獲",
            Self::Placed => "マップ上の人物を捕獲",
            Self::Story => "ミッション・ボス戦で入手",
        }
    }
    /// Whether this way ends in a capture.
    pub fn captured(self) -> bool {
        !matches!(
            self,
            Self::Hatch | Self::Cage | Self::Shop | Self::Recruit | Self::Story
        )
    }
}

/// Companion rows given by a mission or a boss fight (lowercase).
pub const STORY_FORMS: &[&str] = &["boss_worldtreedragon_otomo", "boss_kingwhale_otomo"];

#[derive(Clone, Debug, Default)]
pub struct Acquire {
    /// Lowercase character ID to the tables that place it.
    ways: HashMap<String, BTreeSet<Way>>,
    /// Lowercase IDs that cannot be caught.
    uncatchable: HashSet<String>,
    /// Unique NPC rows (lowercase) that appear in normal play.
    unique: HashMap<String, (String, BTreeSet<Way>)>,
    /// Tables that were missing, for the load report.
    pub missing: Vec<&'static str>,
}

fn active_spawn(weight: Option<f64>, maximum: Option<f64>) -> bool {
    weight.is_some_and(|n| n.is_finite() && n > 0.)
        && maximum.is_some_and(|n| n.is_finite() && n > 0.)
}

fn text(v: &Value, name: &str) -> Option<String> {
    key(v.get(name)?)
}
/// A name, or a `{Key: name}` wrapper; `None`, empty and "no" are none.
fn key(v: &Value) -> Option<String> {
    let s = match v {
        Value::Text(s) => s.as_str(),
        Value::Fields(_) => v.get("Key")?.text()?,
        _ => return None,
    };
    (!s.is_empty() && s != "None" && !s.eq_ignore_ascii_case("no")).then(|| s.to_ascii_lowercase())
}

impl Acquire {
    pub fn build(tables: &BTreeMap<String, DataTable>, hatch: &Hatch, spots: &[Spot]) -> Self {
        let mut a = Self::default();
        let rows = |a: &mut Self, stem: &'static str| -> Vec<&Value> {
            match tables.get(&stem.to_ascii_lowercase()) {
                Some(t) => t.rows.iter().map(|r| &r.1).collect(),
                None => {
                    a.missing.push(stem);
                    vec![]
                }
            }
        };
        for stem in ["DT_PalMonsterParameter", "DT_PalHumanParameter"] {
            let t = tables.get(&stem.to_ascii_lowercase());
            if t.is_none() {
                a.missing.push(stem);
            }
            for (id, r) in t.map_or(&[][..], |t| &t.rows) {
                let rate = r
                    .get("CaptureRateCorrect")
                    .and_then(Value::number)
                    .unwrap_or(1.);
                if r.get("IsUncapturable") == Some(&Value::Bool(true)) || rate <= 0. {
                    a.uncatchable.insert(id.to_ascii_lowercase());
                }
            }
        }
        for r in rows(&mut a, "DT_PalWildSpawner") {
            if text(r, "SpawnerName").is_some_and(|n| n.contains("test")) {
                continue;
            }
            let weight = r.get("Weight").and_then(Value::number);
            for n in 1..=3 {
                if !active_spawn(
                    weight,
                    r.get(&format!("NumMax_{n}")).and_then(Value::number),
                ) {
                    continue;
                }
                for f in [format!("Pal_{n}"), format!("NPC_{n}")] {
                    if let Some(id) = text(r, &f) {
                        a.add(id, Way::Wild);
                    }
                }
            }
        }
        for r in rows(&mut a, "DT_BossSpawnerLoactionData") {
            for f in ["CharacterID", "SpawnerID"] {
                if let Some(id) = text(r, f) {
                    a.add(id, Way::FieldBoss);
                }
            }
        }
        for (stem, f) in [
            ("DT_PalFishShadowDataTable", "PalId"),
            ("DT_PalFishingSpotPalSpawnerDataTable", "PalName"),
            ("DT_PalFishPondLotteryDataTable", "CharacterId"),
        ] {
            for r in rows(&mut a, stem) {
                if let Some(id) = text(r, f) {
                    a.add(id, Way::Fishing);
                }
            }
        }
        for r in rows(&mut a, "DT_CapturedCagePal") {
            if let Some(id) = text(r, "PalID") {
                a.add(id, Way::Cage);
            }
        }
        for (stem, way, sides) in [
            ("DT_PalInvader", Way::Raid, "ABCDE"),
            ("DT_PalVisitorNPC", Way::Visitor, "ABCD"),
        ] {
            for r in rows(&mut a, stem) {
                for s in sides.chars() {
                    for f in [format!("CharactorID_{s}"), format!("Otomo_{s}")] {
                        if let Some(id) = text(r, &f) {
                            a.add(id, way);
                        }
                    }
                }
            }
        }
        if let Some(t) = tables.get("dt_palshopcreatedata") {
            for (name, r) in &t.rows {
                if name.to_ascii_lowercase().starts_with("test") {
                    continue;
                }
                if let Some(Value::List(list)) = r.get("CharacterIDArray") {
                    for id in list.iter().filter_map(key) {
                        a.add(id, Way::Shop);
                    }
                }
            }
        } else {
            a.missing.push("DT_PalShopCreateData");
        }
        let uniques: HashMap<String, String> = tables
            .get("dt_uniquenpc")
            .map(|t| {
                t.rows
                    .iter()
                    .filter_map(|(k, r)| Some((k.to_ascii_lowercase(), text(r, "CharacterID")?)))
                    .collect()
            })
            .unwrap_or_default();
        // The many incident tables, by their stem.
        for (stem, t) in tables {
            let way = if stem.starts_with("dt_randomincidentmonster_")
                || stem.starts_with("dt_randomincidentnpc_")
            {
                Way::Incident
            } else if stem.starts_with("dt_supplyincident_") {
                Way::Supply
            } else if stem.starts_with("dt_palrecruitmonster_") {
                Way::Recruit
            } else {
                continue;
            };
            if stem.contains("test") {
                continue;
            }
            for (_, r) in &t.rows {
                for f in ["CharacterId", "OtomoName", "PalName"] {
                    if let Some(id) = text(r, f) {
                        a.add(id, way);
                    }
                }
                if let Some(u) = text(r, "UniqueNPCId")
                    && let Some(id) = uniques.get(&u)
                {
                    a.add_unique(u, id, way);
                }
            }
        }
        // People standing on the map: merchants by their HumanName, others
        // by their unique NPC row; bounty targets by their spawner class.
        let known: HashSet<String> = tables
            .get("dt_palhumanparameter")
            .map(|t| t.rows.iter().map(|r| r.0.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        for s in spots {
            let way = match s.layer.as_str() {
                "merchant" | "camp" => Way::Placed,
                "bounty" => Way::FieldBoss,
                _ => continue,
            };
            let k = s.key.to_ascii_lowercase();
            let mut names: Vec<String> = s.names.iter().map(|n| n.to_ascii_lowercase()).collect();
            names.push(k.strip_prefix("unique:").unwrap_or(&k).to_owned());
            if way == Way::FieldBoss {
                names.push(format!("boss_{k}"));
            }
            for n in names {
                if let Some(id) = uniques.get(&n) {
                    a.add_unique(n.clone(), id, way);
                } else if known.contains(&n) {
                    a.add(n, way);
                }
            }
        }
        // The companion rows the story hands over. Their own rows are not
        // placed by any spawner, so the tables above never list them.
        let monsters = tables.get("dt_palmonsterparameter");
        for id in STORY_FORMS {
            if monsters.is_some_and(|t| t.rows.iter().any(|r| r.0.eq_ignore_ascii_case(id))) {
                a.add((*id).to_owned(), Way::Story);
            }
        }
        for id in hatch.hatched() {
            a.add(id.to_owned(), Way::Hatch);
        }
        a
    }

    // Only the companion and NPC explicitly awarded together by a
    // supported quest. The encounter's own GYM row is not the reward.
    pub(super) fn add_pair(&mut self, npc: String, companion: String) {
        self.add_unique(npc.clone(), &npc, Way::Story);
        self.add(companion, Way::Story);
    }

    fn add_unique(&mut self, npc: String, id: &str, way: Way) {
        self.unique
            .entry(npc)
            .or_insert_with(|| (id.to_owned(), BTreeSet::new()))
            .1
            .insert(way);
        self.add(id.to_owned(), way);
    }

    fn add(&mut self, id: String, way: Way) {
        self.ways.entry(id).or_default().insert(way);
    }

    /// The ways a character is had, those needing a capture only when it
    /// can be caught. A unique NPC also needs its row to appear in play.
    pub fn ways(&self, id: &str, npc: Option<&str>) -> Vec<Way> {
        let key = id.to_ascii_lowercase();
        let catchable = !self.uncatchable.contains(&key);
        let routes = match npc {
            Some(n) => self
                .unique
                .get(&n.to_ascii_lowercase())
                .filter(|(character, _)| *character == key)
                .map(|(_, routes)| routes),
            None => self.ways.get(&key),
        };
        routes
            .into_iter()
            .flatten()
            .copied()
            .filter(|w| catchable || !w.captured())
            .collect()
    }

    pub fn available(&self, id: &str, npc: Option<&str>) -> bool {
        !id.eq_ignore_ascii_case("worldtreedragon") && !self.ways(id, npc).is_empty()
    }

    pub fn catchable(&self, id: &str) -> bool {
        !self.uncatchable.contains(&id.to_ascii_lowercase())
    }

    /// The ways in words, for messages.
    pub fn describe(ways: &[Way]) -> String {
        ways.iter()
            .map(|w| w.label())
            .collect::<Vec<_>>()
            .join("・")
    }
}

#[cfg(test)]
mod tests {
    use super::{Acquire, Way};

    #[test]
    fn incident_npc_keeps_its_character_and_routes() {
        let mut a = Acquire::default();
        a.add_unique("person".into(), "doctor", Way::Incident);
        a.add("doctor".into(), Way::Placed);
        a.add("other".into(), Way::Wild);
        assert_eq!(a.ways("Doctor", Some("Person")), vec![Way::Incident]);
        assert!(a.available("Doctor", None));
        assert!(!a.available("Other", Some("Person")));
        assert!(!a.available("Doctor", Some("missing")));
        a.uncatchable.insert("doctor".into());
        assert!(!a.available("Doctor", Some("Person")));
    }
}

#[test]
fn wild_rows_need_positive_weight_and_count() {
    for v in [None, Some(0.), Some(-1.), Some(f64::NAN)] {
        assert!(!active_spawn(v, Some(1.)));
        assert!(!active_spawn(Some(1.), v));
    }
    assert!(active_spawn(Some(f64::MIN_POSITIVE), Some(1.)));
    assert!(active_spawn(Some(10.), Some(3.)));
}
