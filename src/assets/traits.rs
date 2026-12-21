//! Species search hints from the local game. A missing class, translation or
//! pool only suppresses that hint and cannot authorize a save modification.
use super::{Assets, Table, reader::Reader, shops, tables};
use crate::learn::Growth;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[path = "hatching.rs"]
mod hatching;

type Pools = BTreeMap<String, BTreeSet<String>>;

fn classes(a: &Assets) -> Result<HashMap<String, String>> {
    let t = Table::load(&a.pak, "DT_PalBPClass")?;
    t.require_type("PalBPClassDataRow")?;
    let (n, r) = t.rows()?;
    shops::paths(&t, n, r)
}

// The actor defaults hold ten rank -> loot row references. Check the
// complete sequence rather than treating arbitrary package names as loot.
fn pool_items(t: &Table, pools: &Pools) -> Option<BTreeSet<String>> {
    let mut found = None;
    for data in t
        .data
        .windows(144)
        .filter(|b| b.starts_with(&[10, 0, 0, 0, 1, 0, 0, 0, 0, 3]))
    {
        let mut r = Reader::new(&data[4..]);
        let mut items = BTreeSet::new();
        for rank in 1..=10 {
            if r.u32().ok()? != rank || r.take(2).ok()? != [0, 3] {
                return None;
            }
            let key = r.name(&t.names).ok()?;
            items.extend(pools.get(&key)?.iter().cloned());
        }
        if found.replace(items).is_some() {
            return None;
        }
    }
    found
}

impl Assets {
    fn ranch(&self, path: &str, pools: &Pools) -> Option<BTreeSet<String>> {
        const PREFIX: &str = "/Game/Pal/Blueprint/Character/Monster/PalActorBP/";
        let actor = |path: &str| {
            let sub = path.strip_prefix(PREFIX)?;
            if !sub
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/_".contains(&c))
            {
                return None;
            }
            Table::package(&self.pak, &path.replacen("/Game/", "Pal/Content/", 1)).ok()
        };
        let t = actor(path)?;
        if t.names.iter().any(|n| n.starts_with("CharacterSpawnItem_")) {
            return pool_items(&t, pools);
        }
        // Some forms inherit the same actor's unmodified defaults. Only
        // follow a sibling package and a matching class default reference.
        let base = path
            .strip_suffix("_BOSS")
            .or_else(|| path.strip_suffix("_BOSS2"))
            .or_else(|| path.strip_suffix("_Normal"))?;
        let class = format!("Default__{}_C", base.rsplit('/').next()?);
        if !t.names.iter().any(|n| n == base) || !t.names.contains(&class) {
            return None;
        }
        pool_items(&actor(base)?, pools)
    }

    pub(crate) fn pal_info(
        &self,
        actors: &BTreeMap<String, String>,
        pools: &Pools,
        allowed: &BTreeSet<String>,
        growth: &BTreeMap<String, Growth>,
    ) -> BTreeMap<String, String> {
        let classes = classes(self).unwrap_or_default();
        let mut hatches = hatching::labels(self, allowed, growth).unwrap_or_default();
        let descriptions = tables::labels(&self.pak, "DT_ItemDescriptionText").unwrap_or_default();
        let mut gear = HashMap::new();
        for item in allowed {
            let Some(kind) = item.strip_prefix("SkillUnlock_") else {
                continue;
            };
            let id = kind.to_ascii_lowercase();
            if descriptions
                .get(&format!("item_desc_skillunlock_{id}"))
                .is_some_and(|d| {
                    d.contains("ライド")
                        && d.to_ascii_lowercase()
                            .contains(&format!("<charactername id=|{id}|/>"))
                })
                && let Some(label) = self.item(item)
            {
                gear.insert(id, label);
            }
        }
        let mut out = BTreeMap::new();
        for (id, class) in actors {
            let Some(spec) = growth.get(id) else { continue };
            let species = id.strip_prefix("boss_").unwrap_or(id);
            let mut labels = Vec::new();
            if let Some(name) = self.names.skill(&format!("partnerskill_{species}")) {
                labels.push(format!("パートナー　{name}"));
            }
            if let Some(label) = gear.get(species) {
                labels.push(format!("騎乗装備　{label}"));
            }
            if spec.base[12] > 0
                && let Some(path) = classes.get(class)
                && let Some(products) = self.ranch(path, pools)
            {
                let names: Vec<_> = products
                    .into_iter()
                    .filter(|k| allowed.contains(k))
                    .filter_map(|k| self.item(&k))
                    .collect();
                if !names.is_empty() {
                    labels.push(format!("牧場の産出候補　{}", names.join("・")));
                }
            }
            if let Some(egg) = hatches.remove(id) {
                labels.push(egg);
            }
            if !labels.is_empty() {
                out.insert(id.clone(), labels.join("\n"));
            }
        }
        out
    }
}
