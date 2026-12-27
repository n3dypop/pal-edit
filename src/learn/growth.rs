//! Per-form data from the cooked character tables. Fields 64..90 form
//! the fixed-width tail also used for breeding and fixed passive skills.
use super::{
    Learn, bytes, dword,
    tables::{Table, fname, present},
};
use crate::assets::Assets;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct Growth {
    /// -1 is genderless, 0 and 100 are fixed.
    pub male_percent: i32,
    pub(crate) rarity: u32,
    pub(crate) base_hp: Option<u32>,
    pub(crate) friend_hp: Option<f32>,
    pub(crate) max_food: Option<u32>,
    /// Food icons the status screen fills (FoodAmount).
    pub(crate) food_amount: Option<u32>,
    /// HP, melee attack, ranged attack, defense, support, craft speed.
    pub(crate) stats: [u32; 6],
    /// Trust coefficients for HP, ranged attack, defense and craft speed.
    pub(crate) friend: [f32; 4],
    pub(crate) capturable: bool,
    pub elements: [u8; 2],
    /// Paldeck number and suffix (`12` and `B` for No.012B); 0 if none.
    pub zukan: u32,
    pub zukan_suffix: String,
    pub base: [u8; 13],
    best: Option<usize>,
}

fn suffix(row: &[u8], pos: &mut usize) -> Result<String> {
    let len = dword(row, *pos)? as i32;
    ensure!(len.unsigned_abs() <= 256, "図鑑番号の接尾辞が長すぎます");
    let start = *pos + 4;
    let end = start + len.unsigned_abs() as usize * if len < 0 { 2 } else { 1 };
    let text = row
        .get(start..end)
        .context("図鑑番号の接尾辞が途中で切れています")?;
    let value = if len < 0 {
        let units: Vec<_> = text
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        String::from_utf16(&units).context("図鑑番号の接尾辞を読み取れません")?
    } else {
        std::str::from_utf8(text)
            .context("図鑑番号の接尾辞を読み取れません")?
            .to_owned()
    };
    *pos = end;
    Ok(value.trim_end_matches('\0').to_owned())
}

impl Growth {
    fn from_row(row: &[u8]) -> Result<Self> {
        let mut pos = 22;
        let mut zukan = 0;
        for (field, width) in [8, 8, 8, 8, 1, 2, 8, 4].into_iter().enumerate() {
            if present(row, field) {
                if field == 7 {
                    zukan = (dword(row, pos)? as i32).max(0) as u32;
                }
                pos += width;
            }
        }
        // The optional index suffix is a serialized FString, not an FName.
        let zukan_suffix = if present(row, 8) {
            suffix(row, &mut pos)?
        } else {
            String::new()
        };
        pos += usize::from(present(row, 9));
        let rarity = if present(row, 10) {
            let n = dword(row, pos)?;
            pos += 4;
            n
        } else {
            0
        };
        let mut elements = [0; 2];
        for (j, el) in elements.iter_mut().enumerate() {
            if present(row, 11 + j) {
                *el = bytes::<1>(row, pos)?[0];
                ensure!((1..=9).contains(el), "未対応の属性です");
                pos += 1;
            }
        }

        // Fields 13..16 are each one byte when present. In particular
        // the bounty trader serializes field 16 before its HP coefficient.
        pos += (13..17).filter(|&i| present(row, i)).count();
        let base_hp = if present(row, 17) {
            dword(row, pos).ok().filter(|v| (1..=1000).contains(v))
        } else {
            None
        };
        // HP, melee/ranged attack, defense, support and craft speed are
        // serialized as Int32 just before the friendship coefficients for
        // HP, ranged attack, defense and craft speed (Float). An absent
        // field holds zero.
        let mut stats = [0u32; 6];
        for (j, field) in (17..23).enumerate() {
            if present(row, field) {
                stats[j] = dword(row, pos)?;
                pos += 4;
            }
        }
        let mut friend = [0f32; 4];
        let mut at = pos;
        for (j, field) in (23..27).enumerate() {
            if present(row, field) {
                friend[j] = f32::from_le_bytes(bytes(row, at)?);
                at += 4;
            }
        }
        let friend_hp = Some(friend[0]).filter(|v| (0.0..=100.0).contains(v));
        let friend = friend.map(|v| if (0.0..=100.0).contains(&v) { v } else { 0. });
        let mut max_food = None;
        let mut food_amount = None;
        let mut male_percent = 0;
        let mut end = row.len();
        let mut base = [0; 13];
        let mut best = None;
        for field in (52..=90).rev().filter(|&i| present(row, i)) {
            let size = match field {
                58 | 59 | 61 | 62 | 67 | 71 | 90 => 1,
                70 => 24,
                85..=89 => 8,
                _ => 4,
            };
            end = end
                .checked_sub(size)
                .context("育成データが途中で切れています")?;
            match field {
                52 => max_food = Some(dword(row, end)?).filter(|v| (1..=2000).contains(v)),
                54 => food_amount = Some(dword(row, end)?).filter(|v| (1..=20).contains(v)),
                64 => male_percent = dword(row, end)? as i32,
                71 => {
                    ensure!((1..=13).contains(&row[end]), "得意作業の ID が不正です");
                    best = Some(row[end] as usize - 1);
                }
                72..=84 => {
                    let n = dword(row, end)?;
                    ensure!(n <= 10, "作業適性の基礎値が上限を超えています");
                    base[field - 72] = n as u8;
                }
                _ => {}
            }
        }
        ensure!(
            end >= pos && (-1..=100).contains(&male_percent),
            "種別の育成データが不正です"
        );
        Ok(Self {
            male_percent,
            rarity,
            base_hp,
            friend_hp,
            max_food,
            food_amount,
            stats,
            friend,
            capturable: !present(row, 90),
            elements,
            zukan,
            zukan_suffix,
            base,
            best,
        })
    }

    /// Derived ranks are never written into the handbook array. Ties use
    /// the order of the game's work enum. The last star raises every job.
    pub fn minimum(&self, rank: u8) -> [u8; 13] {
        let mut values = self.base;
        let jobs = values.iter().filter(|&&x| x > 0).count();
        if jobs == 0 {
            return values;
        }
        let preferred = self.best.filter(|&i| self.base[i] > 0);
        for star in 1..rank.clamp(1, 5) {
            if star == 4 {
                for level in values.iter_mut().filter(|v| **v > 0) {
                    *level += 1;
                }
                break;
            }
            let levels = values
                .into_iter()
                .filter(|&v| v > 0)
                .collect::<BTreeSet<_>>();
            let distinct = |n| {
                levels
                    .iter()
                    .rev()
                    .nth(n)
                    .and_then(|v| values.iter().position(|x| x == v))
            };
            let target = match (star, jobs) {
                (_, 1) => distinct(0),
                (1, _) | (3, 2) => preferred,
                (2, _) => distinct(1).or(preferred),
                _ => distinct(2).or_else(|| distinct(1)).or(preferred),
            };
            if let Some(i) = target {
                values[i] += 1;
            }
        }
        values.map(|v| v.min(10))
    }
}

fn items(t: Table, prefix: &str, allowed: &BTreeSet<String>) -> Result<BTreeMap<u8, String>> {
    ensure!(
        t.rows.len() == 11 * t.count,
        "育成アイテム表の長さが不正です"
    );
    let mut map = BTreeMap::new();
    for row in t.rows.as_chunks::<11>().0 {
        let id = fname(&t.names, row, 0)?;
        ensure!(
            row[8..10] == [0, 3] && row[10] != 0,
            "未対応の育成アイテム表です"
        );
        if let Some(suffix) = id.strip_prefix(prefix)
            && allowed.contains(&id)
        {
            ensure!(
                map.insert(row[10], suffix.to_owned()).is_none(),
                "育成アイテムが重複しています"
            );
        }
    }
    Ok(map)
}

pub(super) fn load(assets: &Assets, rules: &mut Learn, allowed: &BTreeSet<String>) -> Result<()> {
    for name in ["DT_PalMonsterParameter", "DT_PalHumanParameter"] {
        Table::open(assets, name)?.masked_rows(91, |key, row| {
            let traits = Growth::from_row(row)
                .with_context(|| format!("育成条件を取得できません　{key}"))?;
            ensure!(
                rules
                    .growth
                    .insert(key.to_ascii_lowercase(), traits)
                    .is_none(),
                "種別の重複があります"
            );
            Ok(())
        })?;
    }
    rules.crystals = items(
        Table::open(assets, "DT_PalAwakeningItemElement")?,
        "PalAwakening_",
        allowed,
    )?;
    rules.books = items(
        Table::open(assets, "DT_GainWorkSuitabilityRankItem")?,
        "WorkSuitability_AddTicket_",
        allowed,
    )?;
    let table = Table::open(assets, "DT_FriendshipRankTable")?;
    let mut entries = table.rows.as_slice();
    for _ in 0..table.count {
        let (level, threshold, width) = match bytes::<2>(entries, 8)? {
            [0, 5] => (dword(entries, 10)? as i32, dword(entries, 14)? as i32, 18),
            [128, 5] if bytes::<1>(entries, 10)? == [3] => (0, 0, 11),
            _ => anyhow::bail!("未対応の信頼度テーブルです"),
        };
        ensure!(
            rules.trust.insert(level, threshold).is_none(),
            "信頼度ランクの重複があります"
        );
        entries = &entries[width..];
    }
    ensure!(
        entries.is_empty()
            && rules.trust.keys().copied().eq(-3..=10)
            && rules.trust.values().is_sorted(),
        "信頼度ランクの範囲が不正です"
    );
    Ok(())
}

impl Growth {}

#[test]
fn suffix_encoding_does_not_change_the_next_field() {
    for (len, text) in [(2_i32, vec![66, 0]), (-2, vec![66, 0, 0, 0])] {
        let mut bytes = len.to_le_bytes().to_vec();
        bytes.extend(text);
        bytes.push(42);
        let mut pos = 0;
        assert_eq!(suffix(&bytes, &mut pos).unwrap(), "B");
        assert_eq!(bytes[pos], 42);
        assert!(suffix(&bytes[..pos - 1], &mut 0).is_err());
    }
}
