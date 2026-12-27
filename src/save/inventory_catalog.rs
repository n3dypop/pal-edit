//! Narrow reader for DT_ItemDataTable in the supported local game build.
use super::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Class {
    Stack,
    Gear,
    Tool,
    Other,
}

pub(super) struct Item {
    pub id: String,
    pub icon: Option<String>,
    pub egg: bool,
    pub label: String,
    pub class: Class,
    pub category: u8,
    pub subtype: u8,
    sort_id: i32,
    pub max: u32,
    pub durability: u32,
    pub extra_slots: Option<f32>,
    pub legal: bool,
    /// An old ID the game replaces on load (DT_PalStaticItemIdRedirectData).
    pub redirected: bool,
}

pub(super) type Catalog = BTreeMap<String, Item>;

impl Item {
    pub(super) fn order(&self) -> (u8, u8, i32) {
        (self.category, self.subtype, self.sort_id)
    }

    pub fn enabled(&self, mode: Mode) -> bool {
        !super::super::egg::reserved(&self.id)
            && !self.redirected
            && self.class != Class::Other
            && (mode == Mode::Cheat || self.legal)
    }
    pub fn limit(&self) -> u32 {
        if self.category == 9 || self.class != Class::Stack {
            1
        } else {
            self.max
        }
    }
}

fn num(bytes: &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(
        *bytes
            .first_chunk::<4>()
            .context("アイテム表が途中で切れています")?,
    ))
}
fn key(names: &[String], data: &[u8]) -> Result<String> {
    let idx = num(data)?;
    let n = num(&data[4..])?;
    let s = names
        .get(idx as usize)
        .context("アイテム名の参照が不正です")?;
    Ok(if n == 0 {
        s.clone()
    } else {
        format!("{s}_{}", n - 1)
    })
}

fn arena_reward(g: &Game, id: &str) -> bool {
    // Only the verified exception in this build. Test and redirected
    // items must not become available just because a table mentions them.
    id == "Blueprint_Launcher_Meteor_5"
        && g.assets
            .data_table("DT_ArenaSoloRewardTable")
            .is_ok_and(|table| {
                table
                    .row("Platinum")
                    .is_some_and(|row| has_first_clear_reward(row, id))
            })
}

fn has_first_clear_reward(row: &crate::assets::datatable::Value, id: &str) -> bool {
    row.get("FirstClearReward").is_some_and(|list| {
        list.list().iter().any(|reward| {
            reward
                .get("ItemName")
                .and_then(|name| name.get("Key"))
                .and_then(|key| key.text())
                == Some(id)
                && ["Rate", "Min", "Max"].iter().all(|key| {
                    reward
                        .get(key)
                        .and_then(|v| v.number())
                        .is_some_and(|v| v > 0.)
                })
        })
    })
}

pub(super) fn read(g: &Game) -> Result<Catalog> {
    let (names, b) = g.assets.table("DT_ItemDataTable")?;
    ensure!(
        names.iter().any(|v| v == "PalStaticItemDataStruct") && b.len() >= 28,
        "未対応のアイテム表です"
    );
    let n = num(&b[20..])? as usize;
    let body = &b[24..b.len() - 4];
    let starts = body
        .windows(2)
        .enumerate()
        .skip(8)
        .filter(|(_, s)| *s == [0x80, 0x6b])
        .map(|(i, _)| i - 8)
        .collect::<Vec<_>>();
    ensure!(
        n <= 10_000 && n == starts.len() && starts.first() == Some(&0),
        "アイテム表の境界が不明です"
    );
    // Old IDs the game rewrites to their successor when it loads a save.
    let redirected: std::collections::HashSet<String> = g
        .assets
        .data_table("DT_PalStaticItemIdRedirectData")?
        .rows
        .iter()
        .flat_map(|(_, r)| r.get("SourceItemIds").map(|v| v.list()).unwrap_or_default())
        .filter_map(|v| v.get("Key").and_then(|k| k.text()))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut out = Catalog::new();
    for (i, &start) in starts.iter().enumerate() {
        let row = &body[start..starts.get(i + 1).copied().unwrap_or(body.len())];
        ensure!((40..=160).contains(&row.len()), "未対応のアイテム行です");
        let id = key(&names, row)?;
        let mask = u64::from_le_bytes(row[10..18].try_into()?);
        ensure!(mask >> 53 == 0, "アイテム表のマスクが不正です");
        let mut at = 18;
        let mut data = [&[][..]; 53];
        for (i, part) in data.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                continue;
            }
            let size = match i {
                0..=2 | 16..=21 | 29 | 31 | 33 | 46..=49 => 8,
                3 | 4 | 11..=15 | 23 | 36 | 37 => 1,
                22 => 20,
                50 => 2,
                _ => 4,
            };
            *part = row
                .get(at..at + size)
                .context("アイテム行の長さが不正です")?;
            at += size;
        }
        ensure!(at == row.len(), "アイテム表に未確認の値があります");
        let category = data[3].first().copied().unwrap_or(0);
        let subtype = data[4].first().copied().unwrap_or(0);
        let max = num(data[7])?;
        let durability = if data[35].is_empty() {
            0
        } else {
            num(data[35])?
        };
        let class = if data[18].is_empty() {
            Class::Stack
        } else {
            match key(&names, data[18])?.as_str() {
                "CommonArmor" => Class::Gear,
                "CommonWeapon" => Class::Tool,
                _ => Class::Other,
            }
        };
        ensure!(
            (1..=i32::MAX as u32).contains(&max) && durability <= i32::MAX as u32,
            "アイテム上限が不正です"
        );
        let label = g.assets.item(&id).unwrap_or_else(|| id.clone());
        let old = redirected.contains(&id.to_ascii_lowercase());
        let legal = (data[15] == [1] || arena_reward(g, &id))
            && id.strip_prefix("SkillCard_").is_none_or(|suffix| {
                g.learn
                    .obtainable_fruits
                    .contains(&format!("EPalWazaID::{suffix}"))
            });
        ensure!(
            out.insert(
                id.to_ascii_lowercase(),
                Item {
                    id,
                    icon: key(&names, data[2]).ok(),
                    egg: !data[18].is_empty() && key(&names, data[18])? == "PalEgg",
                    label,
                    class,
                    category,
                    subtype,
                    sort_id: data[10]
                        .first_chunk::<4>()
                        .map_or(0, |v| i32::from_le_bytes(*v)),
                    max,
                    durability,
                    extra_slots: data[52].first_chunk::<4>().map(|b| f32::from_le_bytes(*b)),
                    legal,
                    redirected: old,
                }
            )
            .is_none(),
            "アイテム表の ID が重複しています"
        );
    }
    Ok(out)
}

#[cfg(test)]
mod reward_tests {
    use super::*;
    use crate::assets::datatable::Value::*;
    #[test]
    fn first_clear_reward_needs_a_positive_rate_and_quantity() {
        let row = |rate, min| {
            Fields(vec![(
                "FirstClearReward".into(),
                List(vec![Fields(vec![
                    (
                        "ItemName".into(),
                        Fields(vec![("Key".into(), Text("recipe".into()))]),
                    ),
                    ("Rate".into(), Int(rate)),
                    ("Min".into(), Int(min)),
                    ("Max".into(), Int(1)),
                ])]),
            )])
        };
        assert!(has_first_clear_reward(&row(1, 1), "recipe"));
        assert!(!has_first_clear_reward(&row(0, 1), "recipe"));
        assert!(!has_first_clear_reward(&row(1, 0), "recipe"));
        assert!(!has_first_clear_reward(&row(1, 1), "test"));
    }
}
