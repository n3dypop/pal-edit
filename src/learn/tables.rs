//! Readers for the unversioned Unreal DataTable rows used by the current
//! game. Reject incompatible headers, missing references and partial tables
//! before exposing any rule to the editor.
use std::collections::{BTreeMap, BTreeSet};

use super::{Learn, bytes, dword, word};
use crate::assets::Assets;
use anyhow::{Context, Result, ensure};

type Enum = BTreeMap<u16, String>;

pub(super) fn load(assets: &Assets, ids: &Enum) -> Result<Learn> {
    let mut rules = Learn::default();
    let mut allowed_items = BTreeSet::new();
    attacks(&Table::open(assets, "DT_WazaDataTable")?, ids, &mut rules)?;
    levels(&Table::open(assets, "DT_WazaMasterLevel")?, ids, &mut rules)?;
    eggs(
        &Table::open(assets, "DT_WazaMasterTamago")?,
        ids,
        &mut rules,
    )?;
    let mut supplied = BTreeSet::new();
    let mut products = BTreeMap::new();
    Table::open(assets, "DT_ItemLotteryDataTable")?
        .loot(&mut supplied, &mut products)
        .context("抽選テーブルの情報が不正です")?;
    Table::open(assets, "DT_ItemShopCreateData")?
        .shops(&mut supplied)
        .context("店の在庫情報が不正です")?;
    Table::open(assets, "DT_ItemDataTable")?
        .items(ids, &mut rules, &mut allowed_items, &supplied)
        .context("技の実の情報が不正です")?;
    super::growth::load(assets, &mut rules, &allowed_items)?;
    let (names, body) = assets.table("BP_PalBossBattleManager")?;
    rules.boss_fruits = tower_fruits(&names, &body, &rules.fruits);
    match high_capture(assets, &names, &body, &rules) {
        Ok((level, moves)) => {
            rules.high_level = Some(level);
            rules.high_moves = moves;
        }
        Err(e) => rules.high_error = Some(format!("{e:#}")),
    }
    rules
        .obtainable_fruits
        .extend(rules.boss_fruits.iter().cloned());
    let items = assets.data_table("DT_ItemDataTable")?;
    farm_fruits(&items, &mut rules);
    rules.special_cake =
        special_cake(assets, &allowed_items).context("配合アイテムの効果を確認できません")?;
    Table::open(assets, "DT_PassiveSkill_Main")?
        .passives(&mut rules)
        .context("パッシブの情報が不正です")?;
    Table::open(assets, "DT_PalWildSpawner")?
        .wild(&mut rules.wild)
        .context("野生個体の出現条件が不正です")?;
    let mut actors = BTreeMap::new();
    Table::open(assets, "DT_PalMonsterParameter")?
        .fixed(&mut rules, &mut actors)
        .context("種族の固定パッシブを確認できません")?;
    rules.pal_info = assets.pal_info(&actors, &products, &allowed_items, &rules.growth);
    rules.expedition_loot = products
        .into_iter()
        .filter(|(key, _)| key.starts_with("Expedition_"))
        .collect();
    Table::open(assets, "DT_OperatingTablePassiveSkillDataTable")?
        .surgery(&allowed_items, &mut rules)
        .context("手術台の情報が不正です")?;
    Table::open(assets, "DT_PalExpTable")?
        .experience(&mut rules)
        .context("パルの経験値表が不正です")?;
    Ok(rules)
}

// A successful capture on Ultra adds a set of mastered skills to the
// companion row. Neither a matching display name nor an _Ultra suffix is
// evidence of that grant. Verify the cooked class defaults and difficulty.
fn high_capture(
    assets: &Assets,
    encounter_names: &[String],
    encounters: &[u8],
    rules: &Learn,
) -> Result<(u8, Vec<String>)> {
    let (normal_names, normal) = assets.table("BP_AICombatModule_KingWhale_Wild")?;
    let (hard_names, hard) = assets.table("BP_AICombatModule_KingWhale_Wild_Hard")?;
    // Slots 19/20 in the base are the capture source and target. The child
    // overrides 19 and 21/22, inheriting 20. Slot 21 is the FName array.
    ensure!(
        normal.len() == 432
            && hard.len() == 349
            && &normal[90..104] == b"BPTYPE_Normal\0"
            && normal[104..110] == [0, 10, 2, 4, 10, 5]
            && &hard[90..104] == b"BPTYPE_Normal\0"
            && hard[104..114] == [2, 4, 2, 2, 3, 2, 8, 2, 1, 5]
            && hard_names
                .iter()
                .any(|n| n == "Default__BP_AICombatModule_KingWhale_Wild_C")
            && fname(&normal_names, &normal, 408)? == "BOSS_KingWhale"
            && fname(&normal_names, &normal, 416)? == "BOSS_KingWhale_otomo"
            && fname(&hard_names, &hard, 269)? == "BOSS_KingWhale_2"
            && dword(&hard, 277)? == 7,
        "捕獲時の追加習得技を確認できません"
    );
    let mut matches = encounters.windows(44).filter(|row| {
        row[8..16] == [128, 39, 24, 128, 1, 0, 0, 3]
            && fname(encounter_names, row, 0).as_deref().ok()
                == Some("EPalBossBattleDifficulty::Ultra")
            && fname(encounter_names, row, 16).as_deref().ok() == Some("BOSS_KingWhale_2")
            && fname(encounter_names, row, 36).as_deref().ok()
                == Some("BP_MonsterAIController_Wild_KingWhale_Hard_C")
    });
    let level = dword(matches.next().context("覇の出現条件がありません")?, 24)?;
    ensure!(
        matches.next().is_none() && level == u32::from(crate::gate::limits::LEVEL),
        "覇の捕獲レベルまたは出現条件が対応版と異なります"
    );
    let mut moves = Vec::with_capacity(7);
    for start in (281..337).step_by(8) {
        let id = fname(&hard_names, &hard, start)?;
        ensure!(
            rules.actions.contains(&id)
                && rules.blocked.contains(&id)
                && !rules.fruits.contains(&id)
                && !rules
                    .levels
                    .values()
                    .flatten()
                    .any(|(_, entry)| entry == &id)
                && !rules.eggs.values().any(|pool| pool.contains(&id))
                && id.ends_with("_Ultra")
                && !moves.contains(&id),
            "覇の捕獲時に付くハイ技の構成が対応版と異なります"
        );
        moves.push(id);
    }
    Ok((level as u8, moves))
}

// Supported cooked layout of the World Tree tower. A name appearing in a
// package is insufficient. Match the difficulty, numbered boss, controller
// and the complete two-reward array. Only accept active item -> skill links.
/// Fruit a skill fruit farm grows that no other source gives. The farm
/// grows its planted fruit, or a fruit of the same element with rarity 1 to
/// 3, never Psychokinesis (DT_MapObjectFarmSkillFruitsLottery,
/// FarmSkillFruitsLotteryExcludeItemIds; 0x1430BC290).
fn farm_fruits(items: &crate::assets::datatable::DataTable, rules: &mut Learn) {
    let rarity = |id: &str| {
        let key = format!("SkillCard_{}", id.trim_start_matches("EPalWazaID::"));
        items
            .row(&key)
            .and_then(|r| r.get("Rarity"))
            .and_then(|v| v.number())
    };
    let element = |id: &str| rules.action_info.get(id).map(|a| a.element);
    let planted: BTreeSet<u8> = rules
        .obtainable_fruits
        .iter()
        .filter_map(|id| element(id))
        .collect();
    let grown: BTreeSet<String> = rules
        .fruits
        .iter()
        .filter(|id| !FARM_EXCLUDED.contains(&id.as_str()))
        .filter(|id| !rules.obtainable_fruits.contains(*id))
        .filter(|id| element(id).is_some_and(|e| planted.contains(&e)))
        .filter(|id| rarity(id).is_some_and(|r| (1. ..=3.).contains(&r)))
        .cloned()
        .collect();
    rules.obtainable_fruits.extend(grown.iter().cloned());
    rules.farm_fruits = grown;
}

/// FarmSkillFruitsLotteryExcludeItemIds, as moves.
const FARM_EXCLUDED: [&str; 1] = ["EPalWazaID::Psychokinesis"];

fn tower_fruits(names: &[String], data: &[u8], legal: &BTreeSet<String>) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    let label = |raw: &[u8]| -> Option<&str> {
        let idx = u32::from_le_bytes(raw.get(..4)?.try_into().ok()?);
        names.get(idx as usize).map(String::as_str)
    };
    for r in data.windows(100) {
        if r[48..52] != 2u32.to_le_bytes()
            || r[4..8] != [0; 4]
            || label(&r[16..]) != Some("GYM_WorldTreeDragon")
        {
            continue;
        }
        let (instance, controller) = match label(r) {
            Some("EPalBossBattleDifficulty::Hard") => {
                (3u32, "BP_MonsterAIController_Boss_WorldTreeDragon_C")
            }
            Some("EPalBossBattleDifficulty::Ultra") => {
                (4u32, "BP_MonsterAIController_Boss_WorldTreeDragon_Ultra_C")
            }
            _ => continue,
        };
        if r[20..24] != instance.to_le_bytes()
            || label(&r[36..]) != Some(controller)
            || r[40..48] != [0; 8]
        {
            continue;
        }
        for item in r[52..].as_chunks::<24>().0 {
            if item[..4] != [0, 9, 0, 3]
                || item[8..12] != [0; 4]
                || item[12..16] != 100f32.to_le_bytes()
                || item[16..20] != 1u32.to_le_bytes()
                || item[20..24] != 1u32.to_le_bytes()
            {
                continue;
            }
            if let Some(skill) = label(&item[4..]).and_then(|s| s.strip_prefix("SkillCard_")) {
                let id = format!("EPalWazaID::{skill}");
                if legal.contains(&id) {
                    result.insert(id);
                }
            }
        }
    }
    result
}

fn special_cake(assets: &Assets, allowed: &BTreeSet<String>) -> Result<bool> {
    // TMap<item, PalBreedingItemEffectData>. Examine the actual inheritance
    // flag so that a localized name change cannot affect the gate.
    let (names, data) = assets.table("DA_BreedingItemEffectData")?;
    ensure!(
        data.starts_with(&[0, 3, 0, 0, 0, 0]),
        "配合アイテム表の形式が未対応です"
    );
    let count = dword(&data, 6)? as usize;
    ensure!(count <= data.len() / 12, "配合アイテム数が不正です");
    let mut rows = &data[10..];
    let mut enabled = false;
    for _ in 0..count {
        ensure!(
            bytes::<2>(rows, 0)? == [0, 3],
            "配合アイテムの形式が未対応です"
        );
        let key = fname(&names, rows, 2)?;
        let (mask, mut pos) = match bytes::<2>(rows, 10)? {
            [0, 15] => (0, 12),
            [128, 15] => (bytes::<1>(rows, 12)?[0], 13),
            _ => anyhow::bail!("配合アイテムの設定形式が未対応です"),
        };
        for field in 0..7 {
            if mask & (1 << field) != 0 {
                continue;
            }
            if field == 5 {
                // bInheritAllActiveSkills
                ensure!(bytes::<1>(rows, pos)? == [1], "継承条件のフラグが不正です");
                enabled |= allowed.contains(&key);
                pos += 1;
            } else {
                pos += 4;
            }
        }
        rows = rows
            .get(pos..)
            .context("配合アイテム表が途中で切れています")?;
    }
    ensure!(
        rows == [0, 0, 0, 0, 0xc1, 0x83, 0x2a, 0x9e],
        "配合アイテム表の末尾が不正です"
    );
    Ok(enabled)
}

pub(super) struct Table {
    pub(super) names: Vec<String>,
    pub(super) count: usize,
    pub(super) rows: Vec<u8>,
}

pub(super) fn fname(names: &[String], data: &[u8], pos: usize) -> Result<String> {
    let index = dword(data, pos)? as usize;
    let n = dword(data, pos + 4)?;
    let name = names.get(index).context("名前の参照が範囲外です")?;
    Ok(if n == 0 {
        name.clone()
    } else {
        format!("{name}_{}", n - 1)
    })
}

// A zero bit means the field is serialized. A set bit means its zero
// value is omitted. The mask starts after the row's FName and fragment.
pub(super) fn present(row: &[u8], field: usize) -> bool {
    row[10 + field / 8] & (1 << (field % 8)) == 0
}

impl Table {
    pub(super) fn open(assets: &Assets, stem: &str) -> Result<Self> {
        let (names, data) = assets.table(stem)?;
        Self::parse(names, data).with_context(|| format!("{stem} のヘッダーが不正です"))
    }

    fn parse(names: Vec<String>, mut data: Vec<u8>) -> Result<Self> {
        let offset = match bytes::<2>(&data, 0)? {
            [0, 2] => 20, // composite table
            [0, 3] => 10, // data table
            _ => anyhow::bail!("未対応のテーブル形式です"),
        };
        let count = dword(&data, offset)? as usize;
        ensure!(
            data.ends_with(&[0xc1, 0x83, 0x2a, 0x9e]) && count > 0 && count <= data.len() / 10,
            "テーブルの末尾または行数が不正です"
        );
        data.truncate(data.len() - 4);
        ensure!(data.len() >= offset + 4, "テーブルの本体がありません");
        data.drain(..offset + 4);
        Ok(Self {
            names,
            count,
            rows: data,
        })
    }

    /// Variable-sized tables each use a single fragment with a zero mask.
    /// Its property count is specific to the schema. Do not guess boundaries
    /// when the signature also appears in payload data.
    pub(super) fn masked_rows(
        &self,
        fields: usize,
        mut visit: impl FnMut(String, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let fragment = [0x80, (fields as u8) * 2 + 1];
        let mut starts: Vec<usize> = self
            .rows
            .windows(2)
            .enumerate()
            .filter(|(_, b)| *b == fragment)
            .filter_map(|(i, _)| i.checked_sub(8))
            .take(self.count + 1)
            .collect();
        ensure!(
            starts.len() == self.count && starts[0] == 0,
            "行の境界を検証できません"
        );
        starts.push(self.rows.len());
        let mut keys = BTreeSet::new();
        for pos in starts.windows(2) {
            let row = &self.rows[pos[0]..pos[1]];
            ensure!(
                row.len() >= 10 + fields.div_ceil(32) * 4,
                "プロパティのビット列が不足しています"
            );
            let key = fname(&self.names, row, 0)?;
            ensure!(keys.insert(key.clone()), "行名が重複しています");
            visit(key, row)?;
        }
        Ok(())
    }

    fn loot(
        &self,
        supplied: &mut BTreeSet<String>,
        products: &mut BTreeMap<String, BTreeSet<String>>,
    ) -> Result<()> {
        let mut rows = &self.rows[..];
        for _ in 0..self.count {
            // Nine properties, with optional WeightInSlot (field 2) and
            // TreasureBoxGrade (field 7). An omitted weight is zero.
            let (start, mask) = match bytes::<2>(rows, 8)? {
                [0, 19] => (10, 0),
                [128, 19] => (12, word(rows, 10)?),
                _ => anyhow::bail!("未対応の抽選形式です"),
            };
            ensure!(mask & !0x84 == 0, "未対応の抽選条件です");
            let size = start + 36 + 4 * usize::from(mask & 4 == 0) + usize::from(mask & 128 == 0);
            if mask & 4 == 0
                && f32::from_le_bytes(bytes(rows, start + 12)?) > 0.0
                && i32::from_le_bytes(bytes(rows, start + 28)?) > 0
            // MaxNum
            {
                let item = fname(&self.names, rows, start + 16)?;
                if item.starts_with("SkillCard_") {
                    supplied.insert(item.to_ascii_lowercase());
                }
                if let Ok(pool) = fname(&self.names, rows, start)
                    && (pool.starts_with("CharacterSpawnItem_") || pool.starts_with("Expedition_"))
                {
                    products.entry(pool).or_default().insert(item);
                }
            }
            rows = rows.get(size..).context("抽選表の行が不足しています")?;
        }
        ensure!(rows.is_empty(), "抽選表の行数が一致しません");
        Ok(())
    }

    fn shops(&self, supplied: &mut BTreeSet<String>) -> Result<()> {
        let mut rows = &self.rows[..];
        for _ in 0..self.count {
            ensure!(bytes::<2>(rows, 8)? == [0, 3], "未対応の店データです");
            let n = dword(rows, 10)? as usize;
            rows = &rows[14..];
            ensure!(n <= rows.len() / 16, "店の在庫件数が不正です");
            for _ in 0..n {
                let size = match bytes::<3>(rows, 0)? {
                    [128, 11, 20] => 16,
                    [128, 11, 4 | 16] => 20,
                    _ => anyhow::bail!("未対応の在庫形式です"),
                };
                let item = fname(&self.names, rows, 3)?;
                if item.starts_with("SkillCard_") {
                    supplied.insert(item.to_ascii_lowercase());
                }
                rows = rows.get(size..).context("在庫データが不足しています")?;
            }
        }
        ensure!(rows.is_empty(), "店の数が一致しません");
        Ok(())
    }

    fn items(
        &self,
        ids: &Enum,
        rules: &mut Learn,
        allowed: &mut BTreeSet<String>,
        supplied: &BTreeSet<String>,
    ) -> Result<()> {
        self.masked_rows(53, |key, row| {
            // bLegalInGame
            if !present(row, 15) {
                return Ok(());
            }
            if present(row, 50) {
                // WazaID, followed by up to two optional floats
                let tail = 2 + 4 * (usize::from(present(row, 51)) + usize::from(present(row, 52)));
                let id = action(ids, row, row.len() - tail)?;
                ensure!(
                    key == format!("SkillCard_{}", id.trim_start_matches("EPalWazaID::")),
                    "技の実の名前と技 ID が一致しません"
                );
                if rules.actions.contains(id) {
                    rules.fruits.insert(id.to_owned());
                    if supplied.contains(&key.to_ascii_lowercase()) {
                        rules.obtainable_fruits.insert(id.to_owned());
                    }
                }
            }
            allowed.insert(key);
            Ok(())
        })
    }

    fn passives(&self, rules: &mut Learn) -> Result<()> {
        self.masked_rows(40, |key, row| {
            // Category::SortDisplayable == 0. Excludes equipment, partner
            // effects, etc., even when those rows have localized names.
            let displayable = !present(row, 36);
            let mut effects = [None; 4];
            // Four optional effect/value/target triples. On this revision
            // effect 1 modifies HP, and target 1 means the Pal itself.
            let mut off = 18
                + [4, 4, 8, 1]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, n)| present(row, i).then_some(n))
                    .sum::<usize>();
            for i in [4, 7, 10, 13] {
                let kind = if present(row, i) {
                    let k = word(row, off)?;
                    off += 2;
                    k
                } else {
                    0
                };
                let amount = if present(row, i + 1) {
                    let v = f32::from_le_bytes(bytes(row, off)?);
                    off += 4;
                    v
                } else {
                    0.
                };
                let target = if present(row, i + 2) {
                    let k = bytes::<1>(row, off)?[0];
                    off += 1;
                    k
                } else {
                    0
                };
                if kind != 0 {
                    effects[(i - 4) / 3] = Some(super::PassiveEffect {
                        kind,
                        amount: (present(row, i + 1) && amount.is_finite()).then_some(amount),
                        target,
                    });
                }
                if displayable && kind == 1 && target == 1 {
                    ensure!(
                        present(row, 21) && amount.is_finite() && amount.abs() <= 100.,
                        "HP補正の条件を確認できません"
                    );
                    *rules.hp_modifiers.entry(key.clone()).or_default() += amount;
                }
            }
            rules.passive_values.insert(key.clone(), effects);
            if !displayable {
                return Ok(());
            }
            rules.passives.insert(key.clone());
            if present(row, 0)
                && let Ok(rank) = i8::try_from(dword(row, 18)? as i32)
            {
                rules.passive_ranks.insert(key.clone(), rank);
            }
            if present(row, 1) {
                // LotteryWeight, after optional Rank
                let weight = i32::from_le_bytes(bytes(row, 18 + 4 * usize::from(present(row, 0)))?);
                if weight > 0 {
                    for (field, pool) in [
                        (25, &mut rules.random_passives),   // AddPal
                        (26, &mut rules.rare_passives),     // AddRarePal
                        (27, &mut rules.world_passives),    // AddWorldTreePal
                        (28, &mut rules.mutation_passives), // AddMutationPal
                    ] {
                        if present(row, field) {
                            pool.insert(key.clone());
                        }
                    }
                }
            }
            Ok(())
        })
    }

    fn wild(&self, species: &mut BTreeSet<String>) -> Result<()> {
        self.masked_rows(25, |_, row| {
            // Only default spawns without a forced World Tree aura can
            // seed a lucky route. A boss encounter alone is insufficient.
            if present(row, 1) || present(row, 24) || !present(row, 2) {
                return Ok(());
            }
            ensure!(present(row, 0), "出現元が設定されていません");
            let weight = f32::from_le_bytes(bytes(row, 22)?);
            let mut pos = 26 + usize::from(present(row, 3)) + usize::from(present(row, 4));
            // Up to three groups: Pal and NPC FNames, min/max level, min/max count.
            for group in [5, 11, 17] {
                let start = pos;
                for (i, width) in [8, 8, 4, 4, 4, 4].into_iter().enumerate() {
                    if present(row, group + i) {
                        pos += width;
                    }
                }
                if weight > 0.0
                    && present(row, group)
                    && !present(row, group + 1)
                    && present(row, group + 5)
                    && i32::from_le_bytes(bytes(row, pos - 4)?) > 0
                {
                    species.insert(fname(&self.names, row, start)?.to_ascii_lowercase());
                }
            }
            ensure!(
                pos + usize::from(present(row, 23)) == row.len(),
                "出現条件の長さが不正です"
            );
            Ok(())
        })
    }

    fn fixed(&self, rules: &mut Learn, actors: &mut BTreeMap<String, String>) -> Result<()> {
        self.masked_rows(91, |key, row| {
            // Optional text keys, one flag and a tribe precede BPClass.
            if present(row, 6) {
                let at = 22
                    + 8 * (0..4).filter(|&i| present(row, i)).count()
                    + usize::from(present(row, 4))
                    + 2 * usize::from(present(row, 5));
                if let Ok(class) = fname(&self.names, row, at) {
                    actors.insert(key.to_ascii_lowercase(), class.to_ascii_lowercase());
                }
            }
            // Walk backwards from IsUncapturable and FirstDefeatRewardItemID
            // to the four optional PassiveSkill FNames.
            let mut end =
                row.len() - usize::from(present(row, 90)) - 8 * usize::from(present(row, 89));
            let mut values = Vec::new();
            for field in (85..=88).rev() {
                if present(row, field) {
                    end = end.checked_sub(8).context("固定パッシブの位置が不正です")?;
                    ensure!(end >= 22, "固定パッシブの位置がヘッダーと重なります");
                    let passive = fname(&self.names, row, end)?;
                    ensure!(
                        rules.passives.contains(&passive),
                        "未定義の固定パッシブです"
                    );
                    values.push(passive);
                }
            }
            if !values.is_empty() {
                values.reverse();
                rules.fixed.insert(key.to_ascii_lowercase(), values);
            }
            Ok(())
        })
    }

    fn surgery(&self, items: &BTreeSet<String>, rules: &mut Learn) -> Result<()> {
        let mut rows = &self.rows[..];
        for _ in 0..self.count {
            let (mask, mut pos) = match bytes::<2>(rows, 8)? {
                [0, 7] => (0, 10),
                [128, 7] => (bytes::<1>(rows, 10)?[0], 11),
                _ => anyhow::bail!("手術台の設定形式が未対応です"),
            };
            ensure!(mask & 1 == 0, "手術台のパッシブが未設定です");
            let passive = fname(&self.names, rows, pos)?;
            ensure!(
                fname(&self.names, rows, 0)? == passive && rules.passives.contains(&passive),
                "手術台に未定義のパッシブがあります"
            );
            pos += 8;
            if mask & 2 == 0 {
                // Price
                pos += 4;
            }
            let available = if mask & 4 == 0 {
                let item = fname(&self.names, rows, pos)?;
                pos += 8;
                items.contains(&item)
            } else {
                true
            };
            if available {
                rules.surgery.insert(passive);
            }
            rows = rows.get(pos..).context("手術台の行が不足しています")?;
        }
        ensure!(rows.is_empty(), "手術台の行数が一致しません");
        Ok(())
    }

    fn experience(&self, rules: &mut Learn) -> Result<()> {
        let mut rows = &self.rows[..];
        for _ in 0..self.count {
            let level: u8 = fname(&self.names, rows, 0)?.parse()?;
            let (mask, mut pos) = match bytes::<2>(rows, 8)? {
                [0, 19] => (0, 10),
                [128, 19] => (word(rows, 10)?, 12),
                _ => anyhow::bail!("経験値の設定形式が未対応です"),
            };
            let mut total = 0;
            for field in 0..9 {
                if mask & (1 << field) != 0 {
                    continue;
                }
                if field == 4 {
                    // PalTotalEXP, distinct from TotalEXP for players
                    total = i64::from_le_bytes(bytes(rows, pos)?);
                }
                pos += 8;
            }
            ensure!(
                rules.exp.insert(level, total).is_none(),
                "レベルが重複しています"
            );
            rows = rows.get(pos..).context("経験値の行が不足しています")?;
        }
        ensure!(
            rows.is_empty()
                && rules.exp.get(&1) == Some(&0)
                && rules
                    .exp
                    .iter()
                    .zip(rules.exp.iter().skip(1))
                    .all(|((a, x), (b, y))| a.checked_add(1) == Some(*b) && x < y),
            "経験値とレベルの順序が一致しません"
        );
        Ok(())
    }
}

fn action<'a>(ids: &'a Enum, row: &[u8], pos: usize) -> Result<&'a str> {
    ids.get(&word(row, pos)?)
        .map(String::as_str)
        .context("未定義の技番号です")
}

fn action_info(row: &[u8]) -> Result<super::ActionInfo> {
    // Masked PalWazaDatabaseRaw fields 0..12. Use DisplayPower (5), not the
    // raw per-hit Power (4). Skip fields omitted by the unversioned zero mask.
    let mut pos = 14;
    let mut info = super::ActionInfo {
        element: 0,
        display_power: None,
        cooldown: None,
    };
    for (field, width) in [2, 1, 1, 1, 4, 4, 1, 1, 1, 4, 4, 4, 4]
        .into_iter()
        .enumerate()
    {
        if !present(row, field) {
            continue;
        }
        match field {
            1 => {
                let [element] = bytes(row, pos)?;
                ensure!((1..=9).contains(&element), "技の属性を確認できません");
                info.element = element;
            }
            5 => {
                let value = dword(row, pos)?;
                ensure!(
                    value > 0 && value <= i32::MAX as u32,
                    "技の表示威力が不正です"
                );
                info.display_power = Some(value);
            }
            12 => {
                let seconds = f32::from_le_bytes(bytes(row, pos)?);
                ensure!(
                    seconds.is_finite() && seconds > 0.,
                    "技の再使用時間が不正です"
                );
                info.cooldown = Some(seconds);
            }
            _ => {}
        }
        pos += width;
    }
    Ok(info)
}

fn attacks(table: &Table, ids: &Enum, rules: &mut Learn) -> Result<()> {
    table.masked_rows(27, |_, row| {
        ensure!(present(row, 0), "技番号がありません");
        let id = action(ids, row, 14)?;
        if !present(row, 24) {
            // DisabledData
            ensure!(
                rules.actions.insert(id.to_owned()),
                "技番号が重複しています"
            );
            rules.action_info.insert(id.to_owned(), action_info(row)?);
            if present(row, 2) {
                // IgnoreRandomInherit
                rules.blocked.insert(id.to_owned());
            }
        }
        Ok(())
    })
}

fn levels(table: &Table, ids: &Enum, rules: &mut Learn) -> Result<()> {
    ensure!(
        table.count * 24 == table.rows.len(),
        "習得表の長さが不正です"
    );
    for row in table.rows.as_chunks::<24>().0 {
        let pal = fname(&table.names, row, 10)?.to_ascii_lowercase();
        let id = action(ids, row, 18)?;
        let level = u8::try_from(dword(row, 20)?)?;
        ensure!(
            row[8..10] == [0, 7] && level > 0 && rules.actions.contains(id),
            "習得技の条件が不正です"
        );
        rules
            .levels
            .entry(pal)
            .or_default()
            .push((level, id.to_owned()));
    }
    for list in rules.levels.values_mut() {
        list.sort_by_key(|(level, _)| *level);
    }
    Ok(())
}

fn eggs(table: &Table, ids: &Enum, rules: &mut Learn) -> Result<()> {
    ensure!(
        table.count * 20 == table.rows.len(),
        "タマゴ技表の長さが不正です"
    );
    for row in table.rows.as_chunks::<20>().0 {
        let pal = fname(&table.names, row, 10)?.to_ascii_lowercase();
        let id = action(ids, row, 18)?;
        ensure!(
            row[8..10] == [0, 5] && rules.actions.contains(id),
            "タマゴ技の条件が不正です"
        );
        rules.eggs.entry(pal).or_default().insert(id.to_owned());
    }
    Ok(())
}
