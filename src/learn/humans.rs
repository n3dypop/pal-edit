//! Captured human NPCs have their own starter skills and fixed passives.
//! Resolve the character row separately from the unique NPC's display name.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};

use super::{
    Learn, bytes, dword, enumeration,
    tables::{Table, fname, present},
    word,
};
use crate::assets::Assets;

const PUNCH: &str = "EPalWazaID::Human_Punch";
const USE: &str = "EPalWazaID::Weapon_Use";

pub(super) struct Human {
    obtainable: bool,
    use_action: bool,
    fixed: Vec<String>,
}

impl Learn {
    pub(crate) fn human_passives(&self, id: &str) -> Option<Vec<String>> {
        let row = self.humans.get(&id.to_ascii_lowercase())?;
        row.obtainable
            .then(|| row.fixed.iter().rev().cloned().collect())
    }

    pub fn is_human(&self, character_id: &str) -> bool {
        self.humans.contains_key(&character_id.to_ascii_lowercase())
    }

    /// Human skills never use the Pal breeding graph. Explicit level tables
    /// take precedence over the ordinary capture defaults.
    pub fn human_source(
        &self,
        character_id: &str,
        level: u8,
        id: &str,
        passive: bool,
    ) -> Result<String, String> {
        let key = character_id.to_ascii_lowercase();
        let human = self
            .humans
            .get(&key)
            .ok_or("本体の人間用テーブルにない ID")?;
        if !human.obtainable {
            return Err("仲間としての取得条件を確認できません".into());
        }
        if passive {
            if human.fixed.iter().any(|v| v == id) {
                return Ok("人間の固定パッシブ".into());
            }
            if self.surgery.contains(id) {
                return Ok("人間・手術台".into());
            }
            return Err("人間の固定枠・手術台での取得を確認できません".into());
        }
        if !self.actions.contains(id) {
            return Err("本体の有効技にない ID".into());
        }
        if let Some(entries) = self.levels.get(&key) {
            if let Some((lv, _)) = entries
                .iter()
                .find(|(lv, skill)| *lv <= level && skill == id)
            {
                return Ok(format!("人間・Lv.{lv} で習得"));
            }
        } else if level > 0 && (id == PUNCH || (id == USE && human.use_action)) {
            return Ok("人間・初期技".into());
        }
        if self.obtainable_fruits.contains(id) {
            return Ok(if self.boss_fruits.contains(id) {
                "人間・技の実（塔の報酬）".into()
            } else {
                "人間・技の実".into()
            });
        }
        Err("人間の初期技・習得表・技の実に該当しません".into())
    }
}

pub(super) fn load(assets: &Assets, rules: &Learn) -> Result<BTreeMap<String, Human>> {
    let roles = use_action_roles(assets)?;
    let tribes = enumeration(assets.path(), "EPalTribeID::")?;
    let table = Table::open(assets, "DT_PalHumanParameter")?;
    let mut result = BTreeMap::new();
    table.masked_rows(91, |key, row| {
        ensure!(!present(row, 4) && present(row, 5), "人間の分類が不正です");
        // The first four optional fields are text IDs, followed by Tribe,
        // BPClass, index, index suffix, size, rarity and five enum fields.
        let mut pos = 22 + 8 * (0..4).filter(|&i| present(row, i)).count();
        ensure!(
            tribes
                .get(&word(row, pos)?)
                .is_some_and(|name| name == "EPalTribeID::Human"),
            "人間用テーブルの種族IDが一致しません"
        );
        pos += 2;
        for (i, width) in [8, 4, 8, 1, 4, 1, 1, 1, 1].into_iter().enumerate() {
            if present(row, 6 + i) {
                pos += width;
            }
        }
        let use_action = present(row, 15) && roles.contains(&bytes::<1>(row, pos)?[0]);
        let mut end = row.len() - usize::from(present(row, 90)) - 8 * usize::from(present(row, 89));
        let mut fixed = Vec::new();
        for i in (85..=88).rev() {
            if present(row, i) {
                end = end.checked_sub(8).context("人間の固定パッシブが不正です")?;
                ensure!(end > pos, "人間の固定枠が重複しています");
                let name = fname(&table.names, row, end)?;
                ensure!(rules.passives.contains(&name), "未定義の人間用パッシブです");
                fixed.push(name);
            }
        }
        let id = key.to_ascii_lowercase();
        let obtainable = !present(row, 90) && !id.contains("test");
        let human = Human {
            obtainable,
            use_action,
            fixed,
        };
        ensure!(
            result.insert(id, human).is_none(),
            "人間のIDが重複しています"
        );
        Ok(())
    })?;
    Ok(result)
}

/// The default NPC blueprint has two paired enum -> FName maps. Only
/// the companion map can supply the generic action. The melee category
/// uses punch or its explicit character-specific combo instead.
fn use_action_roles(assets: &Assets) -> Result<BTreeSet<u8>> {
    let roles = enumeration(assets.path(), "EPalWeaponType::")?;
    let (names, data) = assets.table("BP_NPCWeaponGenerator")?;
    let marker = b"BPTYPE_Normal\0\0\x07\0\x01";
    let start = data
        .windows(marker.len())
        .position(|w| w == marker)
        .context("仲間NPCの設定がありません")?
        + marker.len();
    let mut rows = &data[start..];
    let mut mapping = BTreeMap::new();
    for companion in [false, true] {
        ensure!(
            dword(rows, 0)? == 0,
            "人間の設定に未対応の削除項目があります"
        );
        let count = dword(rows, 4)? as usize;
        ensure!(
            count > 0 && count <= roles.len(),
            "人間の設定件数が不正です"
        );
        rows = &rows[8..];
        for _ in 0..count {
            let role = fname(&names, rows, 0)?;
            let item = fname(&names, rows, 8)?;
            if companion {
                let (&code, _) = roles
                    .iter()
                    .find(|(_, n)| **n == role)
                    .context("人間の設定IDが不正です")?;
                ensure!(
                    item.ends_with("_Otomo") && mapping.insert(item, u8::try_from(code)?).is_none(),
                    "仲間NPCの参照先が不正です"
                );
            }
            rows = &rows[16..];
        }
    }
    let mut eligible = BTreeSet::new();
    Table::open(assets, "DT_ItemDataTable")?.masked_rows(53, |key, row| {
        let Some(role) = mapping.remove(&key) else {
            return Ok(());
        };
        ensure!(
            present(row, 3) && present(row, 4),
            "仲間NPCの分類がありません"
        );
        let type_pos = 18 + 8 * (0..3).filter(|&i| present(row, i)).count();
        let [kind, subcategory] = bytes::<2>(row, type_pos)?;
        ensure!(kind == 1, "仲間NPCの分類が異なります");
        if subcategory != 1 {
            eligible.insert(role);
        }
        Ok(())
    })?;
    ensure!(mapping.is_empty(), "仲間NPCの設定に未定義の参照があります");
    Ok(eligible)
}
