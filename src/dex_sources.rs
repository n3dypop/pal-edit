//! Where items come from beyond shops and drops: the lottery tables of
//! chests, fishing, expeditions and the like, with the chance the game's
//! draw gives each item.
use super::{Ctx, low, num, text};
use std::collections::{BTreeMap, HashMap};

/// One way an item comes out of a lottery table.
pub(super) struct Source {
    pub label: String,
    pub field: String,
    /// Chance in percent that one draw of the table gives it at least once.
    pub chance: Option<f64>,
    pub min: f64,
    pub max: f64,
}

#[derive(Default)]
struct Slots(BTreeMap<i64, (f64, f64, f64)>);
impl Slots {
    fn add(&mut self, slot: i64, p: f64, lo: f64, hi: f64) {
        if !p.is_finite() || p <= 0. {
            return;
        }
        let row = self.0.entry(slot).or_insert((0., lo, hi));
        row.0 = (row.0 + p).min(1.);
        row.1 = row.1.min(lo);
        row.2 = row.2.max(hi);
    }
    fn combined(&self) -> Option<(f64, f64, f64)> {
        // Within a slot the alternatives exclude one another. Across slots
        // count the hits on earlier misses, preserving tiny probabilities.
        let mut hit = 0.;
        let mut guaranteed = 0.;
        let mut highest = 0.;
        let mut smallest = f64::INFINITY;
        for &(p, lo, hi) in self.0.values() {
            hit += (1. - hit) * p;
            highest += hi;
            if p >= 1. - 1e-12 {
                guaranteed += lo;
            }
            smallest = smallest.min(lo);
        }
        (hit > 0.).then_some((
            hit * 100.,
            if guaranteed > 0. {
                guaranteed
            } else {
                smallest
            },
            highest,
        ))
    }
}

/// Every item's lottery sources, likeliest first. Each slot of a table is
/// drawn on its own: it gives anything at its slot chance, then one row by
/// weight (`DT_FieldLotteryNameDataTable`, `DT_ItemLotteryDataTable`).
pub(super) fn lottery_sources(cx: &Ctx) -> HashMap<String, Vec<Source>> {
    let slot_chance: HashMap<String, Vec<f64>> = cx
        .rows("DT_FieldLotteryNameDataTable")
        .iter()
        .map(|(k, r)| {
            let p = (1..=15)
                .map(|n| num(r, &format!("ItemSlot{n}_ProbabilityPercent")))
                .collect();
            (low(k), p)
        })
        .collect();
    let mut weights: HashMap<(String, i64), f64> = HashMap::new();
    for (_, r) in cx.rows("DT_ItemLotteryDataTable") {
        if let Some(f) = text(r, "FieldName") {
            *weights
                .entry((low(f), num(r, "SlotNo") as i64))
                .or_default() += num(r, "WeightInSlot");
        }
    }
    let mut unknown = std::collections::HashSet::new();
    let mut acc: HashMap<(String, String), Slots> = HashMap::new();
    for (_, r) in cx.rows("DT_ItemLotteryDataTable") {
        let (Some(f), Some(item)) = (text(r, "FieldName"), text(r, "StaticItemId")) else {
            continue;
        };
        let lf = low(f);
        if lf.starts_with("devtest") || lf.contains("test") {
            continue;
        }
        let slot = num(r, "SlotNo") as i64;
        let p = slot
            .checked_sub(1)
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|n| slot_chance.get(&lf)?.get(n))
            .copied()
            .filter(|p| (0.0..=100.0).contains(p));
        if p.is_none() {
            unknown.insert((low(item), f.to_owned()));
        }
        let total = weights.get(&(lf, slot)).copied().unwrap_or(0.);
        if total <= 0. {
            continue;
        }
        // An unknown slot contributes to the possible quantity range only.
        let chance = p.map_or(1., |v| v / 100.) * num(r, "WeightInSlot") / total;
        acc.entry((low(item), f.to_owned())).or_default().add(
            slot,
            chance,
            num(r, "MinNum"),
            num(r, "MaxNum"),
        );
    }
    let mut out: HashMap<String, Vec<Source>> = HashMap::new();
    for ((item, field), slots) in acc {
        let Some((chance, min, max)) = slots.combined() else {
            continue;
        };
        out.entry(item.clone()).or_default().push(Source {
            label: label(&field),
            chance: (!unknown.contains(&(item.clone(), field.clone()))).then_some(chance),
            field,
            min,
            max,
        });
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| {
            b.chance
                .unwrap_or(-1.)
                .total_cmp(&a.chance.unwrap_or(-1.))
                .then_with(|| a.field.cmp(&b.field))
        });
    }
    out
}

/// The region a table name points at, as a short Japanese word.
pub(super) fn region(field: &str) -> Option<&'static str> {
    const REGIONS: [(&str, &str); 16] = [
        ("Grass", "草原"),
        ("Meadow", "草原"),
        ("Forest", "森"),
        ("Dessert", "砂漠"),
        ("Desert", "砂漠"),
        ("Volcano", "火山"),
        ("Snow", "雪原"),
        ("Sakura", "桜島"),
        ("DarkIsland", "闇の島"),
        ("Yamijima", "闇の島"),
        ("SkyIsland", "空島"),
        ("Skyisland", "空島"),
        ("Viking", "天落"),
        ("Skyland", "空島"),
        ("WorldTree", "世界樹"),
        ("Yakushima", "屋久島"),
    ];
    REGIONS
        .iter()
        .find(|(k, _)| field.contains(k))
        .map(|(_, v)| *v)
}

/// What kind of lottery a table is, from its name.
pub(super) fn label(field: &str) -> String {
    let lf = field.to_ascii_lowercase();
    let kind = if field.starts_with("Expedition_") {
        if field.ends_with("_Hard") {
            "遠征（難しい）"
        } else {
            "遠征"
        }
    } else if lf.contains("_fishing") {
        "釣り"
    } else if lf.contains("fishpond") {
        "生け簀"
    } else if field.starts_with("EnemyCamp_") {
        "敵の拠点の宝箱"
    } else if field.ends_with("_Supply") {
        "補給物資"
    } else if field.contains("ElectricTreasure") {
        "電気で開く宝箱"
    } else if field.contains("FireTreasure") {
        "炎で開く宝箱"
    } else if field.contains("WaterTreasure") {
        "水で開く宝箱"
    } else if field.starts_with("TreasureMap") {
        "宝の地図"
    } else if field.contains("Treasure") {
        "宝箱"
    } else if field.starts_with("Oilrig") {
        "油田"
    } else if field.starts_with("Salvage_") {
        "サルベージ"
    } else if field.starts_with("Junk_") {
        "がらくた"
    } else if field.contains("_Dungeon_") {
        "ダンジョンの報酬"
    } else if field.starts_with("CharacterSpawnItem_") {
        "牧場"
    } else if field.starts_with("Fruits") {
        "木の実の木"
    } else if field.starts_with("AncientRelicRecycler") {
        "遺物の再生"
    } else if field.contains("_Drop") {
        "落とし物"
    } else if region(field).is_some() {
        "宝箱"
    } else {
        "抽選"
    };
    match region(field) {
        Some(r) => format!("{kind}（{r}）"),
        None => kind.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::Slots;
    #[test]
    fn exclusive_rows_and_independent_slots() {
        let mut slots = Slots::default();
        slots.add(1, 0.1, 2., 4.);
        slots.add(1, 0.2, 3., 5.);
        slots.add(2, 0.5, 1., 2.);
        assert_eq!(slots.combined(), Some((65., 1., 7.)));
        slots.add(3, 1., 3., 3.);
        slots.add(4, 1., 5., 5.);
        assert_eq!(slots.combined(), Some((100., 8., 15.)));
        let mut tiny = Slots::default();
        tiny.add(1, 1e-19, 1., 1.);
        assert!(tiny.combined().unwrap().0 > 0.);
    }
}
