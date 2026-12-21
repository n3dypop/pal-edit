//! Where items come from beyond shops and drops: the lottery tables of
//! chests, fishing, expeditions and the like, with the chance the game's
//! draw gives each item.
use super::{Ctx, low, num, text};
use std::collections::HashMap;

/// One way an item comes out of a lottery table.
pub(super) struct Source {
    pub label: String,
    pub field: String,
    /// Chance in percent that one draw of the table gives it at least once.
    pub chance: f64,
    pub min: f64,
    pub max: f64,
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
    // Item and table to the chance of missing it, and the count range.
    let mut acc: HashMap<(String, String), (f64, f64, f64)> = HashMap::new();
    for (_, r) in cx.rows("DT_ItemLotteryDataTable") {
        let (Some(f), Some(item)) = (text(r, "FieldName"), text(r, "StaticItemId")) else {
            continue;
        };
        let lf = low(f);
        if lf.starts_with("devtest") || lf.contains("test") {
            continue;
        }
        let slot = num(r, "SlotNo") as i64;
        let p = slot_chance
            .get(&lf)
            .and_then(|v| v.get((slot - 1).max(0) as usize))
            .copied()
            .unwrap_or(100.)
            / 100.;
        let total = weights.get(&(lf, slot)).copied().unwrap_or(0.);
        if total <= 0. {
            continue;
        }
        let chance = p * num(r, "WeightInSlot") / total;
        let e = acc
            .entry((low(item), f.to_owned()))
            .or_insert((1., f64::MAX, 0.));
        e.0 *= 1. - chance;
        e.1 = e.1.min(num(r, "MinNum"));
        e.2 = e.2.max(num(r, "MaxNum"));
    }
    let mut out: HashMap<String, Vec<Source>> = HashMap::new();
    for ((item, field), (miss, min, max)) in acc {
        let chance = (1. - miss) * 100.;
        if chance <= 0. {
            continue;
        }
        out.entry(item).or_default().push(Source {
            label: label(&field),
            field,
            chance: (chance * 100.).round() / 100.,
            min,
            max,
        });
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| {
            b.chance
                .total_cmp(&a.chance)
                .then_with(|| a.field.cmp(&b.field))
        });
    }
    out
}

/// The region a table name points at, as a short Japanese word.
pub(super) fn region(field: &str) -> Option<&'static str> {
    const REGIONS: [(&str, &str); 14] = [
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
