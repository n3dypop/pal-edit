//! The guild lab's research tree, as the game's research menu lays it
//! out: a tab for each kind of work, a row for each research level (the
//! number of the topic's `AssignDefineId`), and chains of topics joined to
//! the one each requires.
use super::super::training::WORK_IDS;
use crate::assets::datatable::Value;
use crate::gate::Game;
use std::collections::HashMap;

/// One topic of the lab.
pub struct Research {
    /// The setting's key, `exploration/level/lab/<id>`.
    pub key: String,
    /// The lab's category, as an index into the work list.
    pub work: usize,
    /// The research level, the tree's row, from 1.
    pub level: u8,
    /// The key of the topic it requires.
    pub previous: Option<String>,
    /// The game's effect picture (below `Texture/UI/`), when the topic
    /// does more than speed up its own work.
    pub art: Option<&'static str>,
    /// Whether the topic's work is opening technology (the game's
    /// `TechnologyUnlock` kind), which sits in the chain it continues.
    pub opens: bool,
    /// Technologies it opens, as `player/tech/<id>`.
    pub unlocks: Vec<String>,
    /// What it does, in the game's words.
    pub effect: String,
    /// The game marks some topics essential to the tree's progress.
    pub essential: bool,
}

/// The game's research effect pictures, by effect and, for extra items,
/// the kind of item.
const EFFECT_ART: [(&str, &str); 18] = [
    (
        "LabResearchSpeed",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ResearchSpeed",
    ),
    (
        "DefenseRateBaseCampWorker",
        "IngameMenu/Research/EffectIcon/T_icon_Research_Defense",
    ),
    (
        "AttackRateBaseCampWorker",
        "IngameMenu/Research/EffectIcon/T_icon_Research_Attack",
    ),
    (
        "PalEggHatchingSpeed",
        "IngameMenu/Research/EffectIcon/T_icon_Research_EggHatchingSpeed",
    ),
    (
        "FarmCropGrowupSpeed",
        "IngameMenu/Research/EffectIcon/T_icon_Research_FarmGrowup",
    ),
    (
        "FarmCropHarvestNumRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_FarmHarvest",
    ),
    (
        "ExpeditionTimeCostRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ExpeditionTime",
    ),
    (
        "ExpeditionRewardRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ExpeditionReward",
    ),
    (
        "EnergyStorageRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_EnergyStorage",
    ),
    (
        "ConsumeEnergyRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ConsumeEnergy",
    ),
    (
        "OilExtractionSpeedRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_OilSpeed",
    ),
    (
        "ItemCorruptionSpeedRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ItemCorruptionSpeed",
    ),
    (
        "ProductItemConsumeMaterialNumRate",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductCostDown",
    ),
    (
        "ProductExtraItemProbability_Sphere",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductExtraItem_Sphere",
    ),
    (
        "ProductExtraItemProbability_Bullet",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductExtraItem_Bullet",
    ),
    (
        "ProductExtraItemProbability_Food",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductExtraItem_Food",
    ),
    (
        "ProductExtraItemProbability_Ingot",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductExtraItem_Ingot",
    ),
    (
        "ProductExtraItemProbability_Ore",
        "IngameMenu/Research/EffectIcon/T_icon_Research_ProductExtraItem_Ore",
    ),
];

/// The picture of a topic that opens technology without one of its own.
pub const UNLOCK_ART: &str = "IngameMenu/Research/T_icon_Research_TechnologyPrerequisite";

/// Every picture the tree draws, for the list of prepared menu art.
pub fn art_paths() -> impl Iterator<Item = &'static str> {
    EFFECT_ART
        .iter()
        .map(|(_, p)| *p)
        .chain(std::iter::once(UNLOCK_ART))
}

fn text<'a>(row: &'a Value, name: &str) -> Option<&'a str> {
    row.get(name)
        .and_then(Value::text)
        .filter(|s| !s.is_empty() && *s != "None")
}

/// The game's rich text without its style tags.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if v > 0. {
        format!("+{s}")
    } else {
        s.to_owned()
    }
}

/// The lab's topics in the table's order, or none when the game's tables
/// cannot be read.
pub fn load(g: &Game) -> Vec<Research> {
    let a = &g.assets;
    let Ok(table) = a.data_table("DT_LabResearchDataTable") else {
        return vec![];
    };
    // The translated `_Common` table first: a text it lacks keeps the
    // original's.
    let mut words: HashMap<String, String> = HashMap::new();
    for stem in [
        "DT_LabResearchText_Common",
        "DT_LabResearchText",
        "DT_UI_Common_Text_Common",
        "DT_UI_Common_Text",
    ] {
        let Ok(t) = a.data_table(stem) else {
            continue;
        };
        for (k, v) in &t.rows {
            if let Some(s) = v.get("TextData").and_then(Value::text)
                && !matches!(s.trim(), "" | "-")
                // An untranslated text reads `zh-Hans Text` and the like.
                && !(s.len() <= 16 && s.ends_with(" Text"))
            {
                words
                    .entry(k.to_ascii_lowercase())
                    .or_insert_with(|| plain(s));
            }
        }
    }
    let say = |key: &str| words.get(&key.to_ascii_lowercase()).cloned();
    let mut unlocks: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(t) = a.data_table("DT_TechnologyRecipeUnlock") {
        for (k, r) in &t.rows {
            if let Some(req) = text(r, "RequireResearchId") {
                unlocks
                    .entry(req.to_ascii_lowercase())
                    .or_default()
                    .push(format!("player/tech/{k}"));
            }
        }
    }
    let mut out = vec![];
    for (id, r) in &table.rows {
        let Some(work) = text(r, "LabCategoryWorkSuitability")
            .and_then(|w| WORK_IDS.iter().position(|x| x.eq_ignore_ascii_case(w)))
        else {
            continue;
        };
        let level = text(r, "AssignDefineId")
            .and_then(|s| s.rsplit('_').next())
            .and_then(|n| n.parse::<u8>().ok())
            .unwrap_or(1)
            .max(1);
        let sub = text(r, "LabCategorySubType").unwrap_or("");
        let kind = text(r, "EffectType");
        let art = EFFECT_ART
            .iter()
            .find(|(k, _)| *k == sub || Some(*k) == kind)
            .map(|(_, p)| *p);
        let value = r.get("EffectValue").and_then(Value::number).unwrap_or(0.);
        let effect = kind
            .map(|e| {
                let work = text(r, "EffectOptionWorkSuitability")
                    .and_then(|w| say(&format!("COMMON_WORK_SUITABILITY_{w}")))
                    .unwrap_or_default();
                let item = text(r, "EffectOptionItemType")
                    .and_then(|i| say(&format!("EFFECT_OPTION_ITEM_{i}")))
                    .unwrap_or_default();
                let key = text(r, "EffectDescriptionTextIdOverwrite")
                    .map(str::to_owned)
                    .unwrap_or(format!("DESC_EFFECT_{e}"));
                match say(&key) {
                    Some(t) => t
                        .replace("{WorkSuitability}", &work)
                        .replace("{ItemType}", &item)
                        .replace("{EffectValue}", &number(value)),
                    None => format!("{e} {}", number(value)),
                }
            })
            .unwrap_or_default();
        out.push(Research {
            key: format!("exploration/level/lab/{id}"),
            work,
            level,
            previous: text(r, "RequiredResearchId").map(|p| format!("exploration/level/lab/{p}")),
            art,
            opens: sub == "TechnologyUnlock",
            unlocks: unlocks.remove(&id.to_ascii_lowercase()).unwrap_or_default(),
            effect,
            essential: r.get("bIsEssential") == Some(&Value::Bool(true)),
        });
    }
    out
}
