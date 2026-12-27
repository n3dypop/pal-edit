//! Player progression spans the world character, guild roster, host metadata
//! and a per-player save. Resolve all records from the validated profile.
#[path = "player_npc.rs"]
pub(super) mod npc;
#[path = "player_quests.rs"]
pub(super) mod quests;
pub(super) use quests::tower_in_use;
#[path = "player_tables.rs"]
pub(super) mod tables;

use super::{
    World,
    edit::{Patches, tag_bytes},
    files, food_buffs,
    gvas::{self, Fields, Tag},
    roster::Profile,
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use tables::Rules;

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const NAMES: &str = "ArrayProperty:NameProperty";
const ARRAY: &str = "ArrayProperty:StructProperty";
const INT: &str = "IntProperty";
const MAIN: &str = "プレイヤー";
const TECH: &str = "テクノロジー";
const QUEST: &str = "クエスト";
const LOOK: &str = "外見";
const BONUS_RANK: &str = "GotStatusPointList/経験値ボーナス";
/// The arena rank a point total reaches, and the points to the next.
fn arena_rank(ranks: &[(String, i64)], points: i64) -> String {
    let Some(at) = ranks.iter().rposition(|r| points >= r.1) else {
        return "ローカルの記録のみ".to_owned();
    };
    let (name, from) = &ranks[at];
    match ranks.get(at + 1) {
        Some((next, need)) => format!(
            "ランク {name}（{from} pt から）・{next} まで {} pt",
            need - points
        ),
        None => format!("ランク {name}（{from} pt から）・最高ランク"),
    }
}

/// The status entries the game keeps in every player's list.
const STATUS_SIX: [&str; 6] = [
    "最大HP",
    "最大SP",
    "攻撃力",
    "所持重量",
    "捕獲率",
    "作業速度",
];
/// Whether a player's experience counts by the current table (1).
const MIGRATED: &str = "ExpTableMigrationVersion";

/// A player's experience moved from the old table to the current one, as
/// the game does on load (0x14300C4E0): the same share of the way from
/// its level to the next, cut down, never below the level's start.
fn migrate_xp(new: &[i64], old: &[i64], level: i64, exp: i64) -> i64 {
    let top = crate::assets::baseline_int("CharacterMaxLevel");
    let l = level.clamp(1, top) as usize;
    let at = |t: &[i64], i: usize| t.get(i).or(t.last()).copied().unwrap_or(0);
    if level >= top {
        return at(new, l);
    }
    let (lo, hi) = (at(old, l), at(old, l + 1));
    let share = if hi > lo {
        (exp.saturating_sub(lo) as f64 / hi.abs_diff(lo) as f64).clamp(0., 0.999_999)
    } else {
        0.
    };
    let (nlo, nhi) = (at(new, l), at(new, l + 1));
    nlo.saturating_add((nhi.saturating_sub(nlo) as f64 * share) as i64)
        .max(nlo)
}

// Preserve finite saved colours outside the character creator's range.
// Reject values that cannot be represented by the editor in thousandths.
fn saved_color(value: f32) -> Result<i64> {
    let scaled = (value * 1000.).round();
    ensure!(
        scaled.is_finite() && (i64::MIN as f32..i64::MAX as f32).contains(&scaled),
        "外見の色が範囲外です"
    );
    Ok(scaled as i64)
}

fn yaw_degrees(z: f64, w: f64) -> i64 {
    let degrees = (2. * z * w).atan2(w * w - z * z).to_degrees().round() as i64;
    if degrees == 180 { -180 } else { degrees }
}

/// An effect rate without trailing zeros.
fn trim_rate(r: f32) -> String {
    let s = format!("{r:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
const EXTRA_BONUS_RANK: &str = "GotExStatusPointList/経験値ボーナス";

// The game combines both status-point lists before looking up the rank.
// Missing entries are zero. A negative value must not offset a valid rank.
pub(super) fn experience_rank(fields: &[Setting]) -> Result<i64> {
    let mut rank = 0;
    for field in fields {
        if matches!(field.key.as_str(), BONUS_RANK | EXTRA_BONUS_RANK) {
            let points = field.value.parse::<i64>()?;
            ensure!(points >= 0, "経験値ボーナスが負数です");
            rank += points;
        }
    }
    Ok(rank)
}

fn number(min: i64, max: i64, step: i64) -> Control {
    Control::Number { min, max, step }
}
fn string(s: &str) -> Vec<u8> {
    if s.is_ascii() {
        let mut out = ((s.len() + 1) as i32).to_le_bytes().to_vec();
        out.extend(s.as_bytes());
        out.push(0);
        out
    } else {
        let mut out = (-(s.encode_utf16().count() as i32 + 1))
            .to_le_bytes()
            .to_vec();
        out.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        out
    }
}

fn integer(d: &[u8], tag: &Tag) -> Result<i64> {
    Ok(match tag.body.len() {
        1 => i64::from(tag.value::<1>(d)?[0]),
        2 => i64::from(u16::from_le_bytes(tag.value(d)?)),
        4 => i64::from(i32::from_le_bytes(tag.value(d)?)),
        8 => i64::from_le_bytes(tag.value(d)?),
        _ => anyhow::bail!("整数型のサイズが不正です"),
    })
}
fn set_value(p: &mut Patches, f: &Fields, key: &str, ty: &str, payload: Vec<u8>) -> Result<()> {
    if let Some(tag) = f.optional(key, ty)? {
        p.resize(tag, payload.len() as isize - tag.body.len() as isize)?;
        p.replace(tag.body.clone(), payload);
    } else {
        p.replace(f.terminator..f.terminator, tag_bytes(key, ty, &payload));
    }
    Ok(())
}
fn set_number(p: &mut Patches, f: &Fields, key: &str, ty: &str, n: i64) -> Result<()> {
    let data = match ty {
        "ByteProperty:None" => vec![u8::try_from(n)?],
        "UInt16Property" => u16::try_from(n)?.to_le_bytes().to_vec(),
        INT => i32::try_from(n)?.to_le_bytes().to_vec(),
        "Int64Property" => n.to_le_bytes().to_vec(),
        _ => anyhow::bail!("未対応の整数型です"),
    };
    set_value(p, f, key, ty, data)
}
fn get_number(d: &[u8], f: &Fields, key: &str, ty: &str, default: i64) -> Result<i64> {
    Ok(f.optional(key, ty)?
        .map(|t| integer(d, t))
        .transpose()?
        .unwrap_or(default))
}

// Stat ranks are in Level.sav. The balances and their byte offsets
// belong exclusively to the selected player's SaveData.
fn remaining_relics(held: i32, cost: i64) -> Option<i32> {
    let cost = i32::try_from(cost).ok()?;
    (0..=held).contains(&cost).then(|| held - cost)
}

// Both the next price and a multi-rank purchase start after the
// combined rank. Only the ordinary rank is writable.
fn paid_steps(steps: &[tables::RankStep], extra: i64) -> &[tables::RankStep] {
    &steps[(extra.max(0) as usize).min(steps.len())..]
}

struct RelicAccount<'a> {
    data: &'a [u8],
    fields: &'a Fields,
    patch: &'a mut Patches,
}

struct Form<'a> {
    mode: Mode,
    rules: &'a Rules,
    changes: &'a Changes,
    fields: Vec<Setting>,
}

impl Form<'_> {
    fn input(
        &mut self,
        section: &str,
        key: &str,
        name: &str,
        detail: &str,
        value: impl ToString,
        control: Control,
    ) -> Result<String> {
        let mut field = Setting {
            category: None,
            section: section.into(),
            key: key.into(),
            name: name.into(),
            detail: detail.into(),
            value: value.to_string(),
            control,
        };
        let result = if let Some(v) = self.changes.get(key) {
            field.check(v)?;
            if matches!(field.control, Control::Number { .. }) {
                v.parse::<i64>()?.to_string()
            } else {
                v.clone()
            }
        } else {
            field.value.clone()
        };
        field.value.clone_from(&result);
        self.fields.push(field);
        Ok(result)
    }

    // Derived edits (XP, remaining points, bulk unlocks) must also round-trip.
    fn expect_value(&mut self, key: &str, value: impl ToString) -> Result<()> {
        let field = self
            .fields
            .iter_mut()
            .rev()
            .find(|s| s.key == key)
            .context("連動する項目を確認できません")?;
        field.value = value.to_string();
        Ok(())
    }
    fn n(
        &mut self,
        section: &str,
        key: &str,
        name: &str,
        detail: &str,
        old: i64,
        control: Control,
    ) -> Result<i64> {
        Ok(self
            .input(section, key, name, detail, old, control)?
            .parse()?)
    }
    fn flag(
        &mut self,
        section: &str,
        key: &str,
        name: &str,
        detail: &str,
        old: bool,
    ) -> Result<bool> {
        Ok(self.input(section, key, name, detail, u8::from(old), Control::Toggle)? == "1")
    }
    fn cheat(&self) -> bool {
        self.mode == Mode::Cheat
    }

    fn stats(
        &mut self,
        d: &[u8],
        f: &Fields,
        p: &mut Patches,
        level: i64,
        level_changed: bool,
        account: &mut RelicAccount<'_>,
    ) -> Result<()> {
        let mut allocated = 0;
        let mut negative = false;
        let mut extra_ranks = HashMap::new();
        if let Some(tag) = f.optional("GotExStatusPointList", ARRAY)? {
            let (count, mut entries) = tag
                .reader(d)
                .struct_array("GotExStatusPointList", "StructProperty:PalGotStatusPoint")?;
            for _ in 0..count {
                let item = entries.fields()?;
                let name = item.get("StatusName", "NameProperty")?.text(d)?;
                if tables::RELIC_SKILLS.contains(&name.as_str()) {
                    extra_ranks.insert(
                        name,
                        i64::from(item.integer(d, "StatusPoint")? as i32).max(0),
                    );
                }
            }
            entries.done()?;
        }
        let mut points = HashMap::<String, i64>::new();
        // The sums as loaded: a modded save past the limit may step back
        // towards it one point at a time.
        let mut loaded = HashMap::<String, i64>::new();
        let mut modified = false;
        let base = ["最大HP", "最大SP", "攻撃力", "所持重量", "作業速度"];
        // The statues the player holds, spent by raising a skill rank.
        let record = account
            .fields
            .optional(
                "RecordData",
                "StructProperty:PalLoggedinPlayerSaveDataRecordData",
            )?
            .map(|t| t.fields(account.data))
            .transpose()?;
        let relics = match &record {
            Some(r) => super::exploration::rows(
                account.data,
                r,
                "RelicPossessNumMap",
                super::exploration::Kind::EnumInt,
            )?,
            None => vec![],
        };
        for (list, extra) in [
            ("GotStatusPointList", false),
            ("GotExStatusPointList", true),
        ] {
            let Some(tag) = f.optional(list, ARRAY)? else {
                continue;
            };
            let (count, mut entries) = tag
                .reader(d)
                .struct_array(list, "StructProperty:PalGotStatusPoint")?;
            let mut seen = HashSet::new();
            for _ in 0..count {
                let item = entries.fields()?;
                let name = item.get("StatusName", "NameProperty")?.text(d)?;
                ensure!(seen.insert(name.clone()), "ステータス名が重複しています");
                let old = i64::from(item.integer(d, "StatusPoint")? as i32);
                let key = format!("{list}/{name}");
                let extra_rank = extra_ranks.get(&name).copied().unwrap_or(0);
                if key == EXTRA_BONUS_RANK {
                    self.n(
                        "スキル",
                        &key,
                        "経験値ボーナス　追加",
                        "通常分と合算して経験値倍率を確認",
                        old,
                        Control::ReadOnly,
                    )?;
                    continue;
                }
                let cap = crate::assets::baseline_int(
                    "MaxUseablePoint_SumStatusPointAndExStatusPoint_PerParameter",
                );
                let (section, label, max, detail) = if base.contains(&name.as_str()) {
                    if extra {
                        (
                            "能力値",
                            format!("{name}　追加"),
                            cap,
                            format!("追加分と通常分の合計は {cap} まで"),
                        )
                    } else {
                        (
                            "能力値",
                            name.clone(),
                            cap,
                            "割り振りに合わせて未使用ポイントを調整".to_owned(),
                        )
                    }
                } else if !extra
                    && let Some(kind) = tables::RELIC_SKILLS.iter().position(|s| *s == name)
                {
                    let steps = &self.rules.ranks[kind];
                    let relic = format!("EPalRelicType::{}", tables::RELICS[kind]);
                    let held = relics.iter().find(|e| e.id == relic);
                    let have = held.map_or(0, |e| i64::from(e.value.max(0)));
                    let purchasable = paid_steps(steps, extra_rank);
                    let top = purchasable.len() as i64;
                    let mut max = old.clamp(0, top);
                    let mut spent = 0;
                    for step in &purchasable[max as usize..] {
                        spent += i64::from(step.relics);
                        if spent > have {
                            break;
                        }
                        max += 1;
                    }
                    let rank = (old.max(0) + extra_rank).min(steps.len() as i64) as usize;
                    let effect = match rank.checked_sub(1).and_then(|i| steps[i].rate) {
                        Some(r) => format!("効果 +{}%", trim_rate(r)),
                        None if rank > 0 => format!("ランク {rank}"),
                        None => "未強化".to_owned(),
                    };
                    let next = steps.get(rank).map_or_else(
                        || "最大ランク".to_owned(),
                        |s| {
                            let gain = s
                                .rate
                                .map(|r| format!("（+{}%）", trim_rate(r)))
                                .unwrap_or_default();
                            format!("次のランクに像 {} 個{gain}", s.relics)
                        },
                    );
                    let detail = format!("{effect}。{next}・所持 {have}");
                    if self.cheat() {
                        ("スキル", name.clone(), top, detail)
                    } else {
                        ("スキル", name.clone(), max.min(top).max(old), detail)
                    }
                } else {
                    continue;
                };
                let min = if section == "スキル" && !self.cheat() {
                    old.max(0)
                } else {
                    0
                };
                let n = self.n(
                    section,
                    &key,
                    &label,
                    &format!("{detail}　上限 {max}"),
                    old,
                    if min == max && min == old {
                        Control::ReadOnly
                    } else {
                        number(min, max, 1)
                    },
                )?;
                if old != n {
                    set_number(p, &item, "StatusPoint", INT, n)?;
                }
                if !extra
                    && !self.cheat()
                    && n != old
                    && let Some(kind) = tables::RELIC_SKILLS.iter().position(|s| *s == name)
                {
                    ensure!(
                        n > old,
                        "{name} のランクは Standard mode では下げられません（ゲームではリセットで戻します）"
                    );
                    let steps = &self.rules.ranks[kind];
                    let cost: i64 = paid_steps(steps, extra_rank)
                        .get(old.max(0) as usize..n as usize)
                        .context("スキルのランクが表の範囲外です")?
                        .iter()
                        .map(|s| i64::from(s.relics))
                        .sum();
                    let relic = format!("EPalRelicType::{}", tables::RELICS[kind]);
                    let held = relics
                        .iter()
                        .find(|e| e.id == relic)
                        .with_context(|| format!("{name} を上げる像を持っていません"))?;
                    let left = remaining_relics(held.value, cost)
                        .with_context(|| format!("{name} を上げるには像が {cost} 個必要です"))?;
                    account
                        .patch
                        .replace(held.span.clone(), left.to_le_bytes().to_vec());
                    // The capture power keeps an older count beside the map.
                    if kind == 0
                        && let Some(mirror) = record
                            .as_ref()
                            .map(|r| r.optional("RelicPossessNum", INT))
                            .transpose()?
                            .flatten()
                    {
                        ensure!(
                            i32::from_le_bytes(mirror.value(account.data)?) == held.value,
                            "所持レリックの旧記録と一致しません"
                        );
                        account
                            .patch
                            .replace(mirror.body.clone(), left.to_le_bytes().to_vec());
                    }
                }
                if base.contains(&name.as_str()) {
                    let sum = points.entry(name.clone()).or_default();
                    negative |= old < 0 || n < 0;
                    *sum += n;
                    let was = loaded.entry(name.clone()).or_default();
                    *was += old;
                    let was = *was;
                    if !extra {
                        allocated += n;
                    }
                    modified |= old != n;
                    ensure!(
                        self.cheat()
                            || *sum <= cap
                            || *sum <= was
                            || !(self
                                .changes
                                .contains_key(&format!("GotStatusPointList/{name}"))
                                || self
                                    .changes
                                    .contains_key(&format!("GotExStatusPointList/{name}"))),
                        "{name} の通常分と追加分は合計{cap}までです"
                    );
                }
            }
            entries.done()?;
            // The game adds any of the six it lacks at 0 when it loads
            // the player (0x14300A470), so a missing one is no fault.
            if !extra {
                for name in STATUS_SIX.iter().filter(|n| !seen.contains(**n)) {
                    self.n(
                        "能力値",
                        &format!("{list}/{name}"),
                        name,
                        "セーブに項目がありません。ゲームが次の読み込みで 0 として補います",
                        0,
                        Control::ReadOnly,
                    )?;
                }
            }
        }
        if self.changes.contains_key(BONUS_RANK) {
            let cap = self.rules.ranks[10].len() as i64;
            ensure!(
                experience_rank(&self.fields)? <= cap,
                "経験値ボーナスの通常分と追加分は合計{cap}までです"
            );
        }
        let old = get_number(d, f, "UnusedStatusPoint", "UInt16Property", 0)?;
        let typed = self.n(
            "能力値",
            "UnusedStatusPoint",
            "未使用ポイント",
            "通常はレベル − 1 から割り振り分を差し引きます",
            old,
            number(0, 65535, 1),
        )?;
        if modified || level_changed || self.changes.contains_key("UnusedStatusPoint") {
            ensure!(
                !negative,
                "負の能力値ポイントがあるためレベルと割り振りを変更できません"
            );
            let left = level - 1 - allocated;
            let now = if !self.changes.contains_key("UnusedStatusPoint") {
                if self.cheat() { left.max(0) } else { left }
            } else {
                typed
            };
            ensure!(
                self.cheat() || now == left && now >= 0,
                "レベル {level} の割り振り可能数は {} です。通常分と未使用ポイントを確認してください",
                level - 1
            );
            if old != now {
                set_number(p, f, "UnusedStatusPoint", "UInt16Property", now)?;
            }
            self.expect_value("UnusedStatusPoint", now)?;
        }
        Ok(())
    }

    fn character(
        &mut self,
        d: &[u8],
        f: &Fields,
        p: &mut Patches,
        account: &mut RelicAccount<'_>,
    ) -> Result<Identity> {
        let name = f.get("NickName", "StrProperty")?.text(d)?;
        let new_name = self.input(
            MAIN,
            "NickName",
            "プレイヤー名",
            "ギルドに登録されたプレイヤー名とホストの表示名も更新",
            &name,
            Control::Text(24),
        )?;
        if new_name != name {
            ensure!(
                !new_name.trim().is_empty() && !new_name.contains(['<', '>']),
                "名前は空白やタグを避けてください"
            );
            for key in ["NickName", "FilteredNickName"] {
                set_value(p, f, key, "StrProperty", string(&new_name))?;
            }
        }
        let old = get_number(d, f, "Level", "ByteProperty:None", 1)?;
        let saved_xp = get_number(d, f, "Exp", "Int64Property", 0)?;
        let xp = &self.rules.xp;
        // A player saved before the experience table changed still counts
        // by the old one; the game moves it over on the next load, keeping
        // the share of the way to the next level, and marks it moved.
        let legacy = get_number(d, f, MIGRATED, "ByteProperty:None", 0)? < 1;
        let old_xp = if legacy {
            migrate_xp(xp, &self.rules.xp_v1, old, saved_xp)
        } else {
            saved_xp
        }
        // The level rules: experience short of it is raised on load
        // (0x14300DD90), and the level is never lowered.
        .max(xp.get(old.clamp(1, 80) as usize).copied().unwrap_or(0));
        let mut level = self.n(
            MAIN,
            "Level",
            "レベル",
            "必要経験値と未使用ポイントを自動調整。レベルや最大HPを下げても現在HPは変わりません",
            old,
            number(1, 80, 1),
        )?;
        let mut exp = self.n(
            MAIN,
            "Exp",
            "累計経験値",
            "経験値だけ変更すると対応レベルに同期",
            old_xp,
            number(0, xp[80], 1000),
        )?;
        if self.changes.contains_key("Exp") {
            let expected = xp[1..=80].partition_point(|&x| x <= exp) as i64;
            ensure!(
                !self.changes.contains_key("Level") || level == expected,
                "入力した経験値はレベル {expected} に対応します"
            );
            level = expected;
        } else if level != old {
            exp = xp[level as usize];
        }
        if level != old {
            set_number(p, f, "Level", "ByteProperty:None", level)?;
        }
        if exp != old_xp || (legacy && level != old) {
            set_number(p, f, "Exp", "Int64Property", exp)?;
            // What is written counts by the current table.
            if legacy {
                set_number(p, f, MIGRATED, "ByteProperty:None", 1)?;
            }
        }
        self.expect_value("Level", level)?;
        self.expect_value("Exp", exp)?;
        for (key, title) in [("Hp", "現在HP"), ("ShieldHP", "シールド耐久値")] {
            if let Some(tag) = f.optional(key, "StructProperty:FixedPoint64")? {
                let fixed = tag.fields(d)?;
                let old = integer(d, fixed.get("Value", "Int64Property")?)?;
                let n = self.n(
                    MAIN,
                    key,
                    title,
                    "保存単位は 1,000 で 1。通常は現在値まで",
                    old,
                    if !self.cheat() && old <= 0 {
                        Control::ReadOnly
                    } else {
                        number(
                            0,
                            if self.cheat() {
                                1_000_000_000
                            } else {
                                old.min(1_000_000_000)
                            },
                            1000,
                        )
                    },
                )?;
                if n != old {
                    ensure!(
                        self.cheat() || n <= old,
                        "最大値は装備や補正に依存します。現在値を超える指定は Extended mode 専用です"
                    );
                    set_number(p, &fixed, "Value", "Int64Property", n)?;
                }
            }
        }
        if let Some(t) = f.optional("FullStomach", "FloatProperty")? {
            let v = f32::from_le_bytes(t.value(d)?);
            ensure!(v.is_finite(), "満腹度が不正です");
            let old = v.round() as i64;
            let n = self.n(
                MAIN,
                "FullStomach",
                "満腹度",
                "0〜100・表示は四捨五入",
                old,
                number(0, 100, 1),
            )?;
            if old != n {
                p.replace(t.body.clone(), (n as f32).to_le_bytes().to_vec());
            }
        }
        for (key, title, ty, max) in [
            ("ArenaRankPoint", "アリーナポイント", INT, 1_000_000),
            ("VoiceID", "ボイス", "ByteProperty:None", 6),
        ] {
            let old = get_number(d, f, key, ty, 0)?;
            let detail = if key == "VoiceID" {
                "外見データにも反映".to_owned()
            } else {
                arena_rank(&self.rules.arena, old)
            };
            let n = self.n(
                MAIN,
                key,
                title,
                &detail,
                old,
                number(i64::from(key == "VoiceID"), max, 1),
            )?;
            if old != n {
                set_number(p, f, key, ty, n)?;
            }
        }
        self.stats(d, f, p, level, level != old, account)?;
        if let Some(location) = f.optional("LastJumpedLocation", "StructProperty:Vector")? {
            ensure!(location.body.len() == 24, "移動先の座標形式が不明です");
            for i in 0..3 {
                if let Some(v) = self.changes.get(&format!("position/{i}")) {
                    let pos = location.body.start + i * 8;
                    p.replace(
                        pos..pos + 8,
                        (v.parse::<i64>()? as f64).to_le_bytes().to_vec(),
                    );
                }
            }
        }
        self.food(d, f, p)?;
        Ok(Identity {
            old_level: old,
            level,
            name,
            new_name,
        })
    }
}

struct Identity {
    old_level: i64,
    level: i64,
    name: String,
    new_name: String,
}

// Retain the order, spelling and FString encodings of unmodified rows,
// including historical IDs not present in this game's catalogue.
struct NameList {
    original: Vec<(String, std::ops::Range<usize>)>,
    keys: HashSet<String>,
}
impl NameList {
    fn read(d: &[u8], f: &Fields, key: &str) -> Result<Self> {
        let mut original = vec![];
        let mut keys = HashSet::new();
        if let Some(tag) = f.optional(key, NAMES)? {
            let mut r = tag.reader(d);
            for _ in 0..r.count(100_000)? {
                let start = r.offset();
                let name = r.string()?.to_ascii_lowercase();
                keys.insert(name.clone());
                original.push((name, start..r.offset()));
            }
            r.done()?;
        }
        Ok(Self { original, keys })
    }
    fn update(
        &self,
        d: &[u8],
        f: &Fields,
        key: &str,
        patch: &mut Patches,
        changes: Vec<(&str, bool)>,
    ) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let remove = changes
            .iter()
            .filter(|(_, state)| !*state)
            .map(|(k, _)| k.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let mut body = vec![0; 4];
        let mut count = 0u32;
        for (name, r) in &self.original {
            if !remove.contains(name) {
                body.extend(&d[r.clone()]);
                count += 1;
            }
        }
        for (k, on) in changes {
            if on {
                body.extend(string(k));
                count += 1;
            }
        }
        ensure!(count <= 100_000, "一覧の上限を超えました");
        body[..4].copy_from_slice(&count.to_le_bytes());
        set_value(patch, f, key, NAMES, body)
    }
}

pub(super) fn recorded(
    d: &[u8],
    record: &Fields,
    key: &str,
    boolean: bool,
) -> Result<HashSet<String>> {
    let mut names = HashSet::new();
    let mut seen = HashSet::new();
    let ty = if boolean {
        "MapProperty:NameProperty:BoolProperty"
    } else {
        "MapProperty:NameProperty:IntProperty"
    };
    if let Some(tag) = record.optional(key, ty)? {
        let (n, mut r) = tag.map(d)?;
        for _ in 0..n {
            let k = r.string()?.to_ascii_lowercase();
            ensure!(seen.insert(k.clone()), "{key} の記録が重複しています");
            let yes = if boolean {
                let flag = r.take(1)?[0];
                ensure!(flag <= 1, "{key} の達成記録が不正です");
                flag == 1
            } else {
                let count = i32::from_le_bytes(r.take(4)?.try_into()?);
                ensure!(count >= 0, "{key} の回数が負です");
                count > 0
            };
            if yes {
                names.insert(k);
            }
        }
        r.done()?;
    }
    Ok(names)
}

const TECH_LIST: &str = "UnlockedRecipeTechnologyNames";
// IsTowerBossUltraRequirementSatisfied queries TowerBossDefeatCount
// using the short names of EPalBossType and difficulty 3 (Ultra).
// recorded() already rejects negative counts and omits zero victories.
fn ultra_victory(boss: &str, wins: &HashSet<String>) -> bool {
    wins.contains(&format!("{boss}_Ultra").to_ascii_lowercase())
}

// EPalBossType numeric values, shared by technologies and expeditions.
pub(super) fn tower(id: u8) -> Option<&'static str> {
    match id {
        1 => Some("GrassBoss"),
        2 => Some("ElectricBoss"),
        3 => Some("ForestBoss"),
        4 => Some("SnowBoss"),
        5 => Some("DesertBoss"),
        6 => Some("SakurajimaBoss"),
        7 => Some("VikingBoss"),
        8 => Some("SorajimaBoss"),
        9 => Some("KingWhaleBoss"),
        13 => Some("WorldTreeBoss"),
        _ => None,
    }
}

/// Technologies the world settings turn off (DenyTechnologyList in
/// WorldOption.sav), lowercase. Empty when the world keeps no such file.
fn denied_technologies(w: &World, updates: &Updates) -> Result<HashSet<String>> {
    let read = || -> Result<HashSet<String>> {
        if !w
            .files
            .as_ref()
            .is_some_and(|f| f.contains(Path::new("WorldOption.sav")))
        {
            return Ok(HashSet::new());
        }
        let d = w.setting_read(updates, Path::new("WorldOption.sav"))?;
        let top = gvas::open(&d, "/Script/Pal.PalWorldOptionSaveGame")?;
        let settings = top
            .get("OptionWorldData", "StructProperty:PalOptionWorldSaveData")?
            .fields(&d)?
            .get("Settings", "StructProperty:PalOptionWorldSettings")?
            .fields(&d)?;
        Ok(NameList::read(&d, &settings, "DenyTechnologyList")?.keys)
    };
    read().context("WorldOption.sav の禁止テクノロジー一覧を確認できません")
}

impl Form<'_> {
    #[allow(clippy::too_many_arguments)]
    fn technology(
        &mut self,
        game: &Game,
        d: &[u8],
        f: &Fields,
        p: &mut Patches,
        level: i64,
        research: &HashMap<String, (String, bool)>,
        denied: &HashSet<String>,
    ) -> Result<()> {
        let old = NameList::read(d, f, TECH_LIST)?;
        let mut points = [0; 2];
        let keys = ["TechnologyPoint", "bossTechnologyPoint"];
        for (i, key) in keys.into_iter().enumerate() {
            let current = get_number(d, f, key, INT, 0)?;
            points[i] = self.n(
                TECH,
                key,
                if i == 0 {
                    "テクノロジーポイント"
                } else {
                    "古代テクノロジーポイント"
                },
                "Standard mode では新規解放の費用をここから消費",
                current,
                number(0, 1_000_000, 10),
            )?;
        }
        let rules = self.rules;
        let technologies = &rules.technologies;
        let previous = |key: &str| {
            technologies
                .iter()
                .find(|t| t.id.eq_ignore_ascii_case(key))
                .map_or("前提技術", |t| t.name.as_str())
        };
        let boss_name = |id: &str| tables::boss_name(&rules.text, id);
        let complete = technologies
            .iter()
            .all(|t| old.keys.contains(&t.id.to_ascii_lowercase()));
        let all = self.input(
            TECH,
            "tech/all",
            "全テクノロジーを一括解放",
            "個別の指定とは併用不可。通常はすべての前提条件が必要",
            u8::from(complete),
            if complete {
                Control::ReadOnly
            } else {
                Control::Toggle
            },
        )? == "1"
            && !complete;
        let mut toggles = vec![];
        let mut desired = old.keys.clone();
        let mut spent = [0i64; 2];
        for t in technologies {
            let key = format!("tech/{}", t.id);
            let id = t.id.to_ascii_lowercase();
            let now = old.keys.contains(&id);
            let mut detail = format!(
                "Lv.{}　{} {} pt",
                t.level,
                if t.ancient { "古代" } else { "通常" },
                t.cost
            );
            if let Some(prev) = &t.previous {
                detail.push_str(&format!("　前提 {}", previous(prev)));
            }
            if let Some(k) = t.id.strip_prefix("SkillUnlock_") {
                detail.push_str(&format!(
                    "　{} の捕獲",
                    game.assets
                        .character(k, None)
                        .as_deref()
                        .unwrap_or("対象パル")
                ));
            }
            if let Some(b) = tower(t.boss) {
                let difficulty = if t.ultra { "【覇】" } else { "" };
                detail.push_str(&format!("　討伐 {}{difficulty}", boss_name(b)));
            }
            let mut blocked = false;
            if denied.contains(&id) {
                detail.push_str("　ワールド設定により無効");
                blocked = true;
            }
            if let Some(r) = &t.research {
                match research.get(r) {
                    Some((title, done)) => {
                        let status = if *done {
                            "完了"
                        } else {
                            "前提を含め未完了"
                        };
                        detail.push_str(&format!("　研究 {title}　{status}"));
                        blocked |= !*done;
                    }
                    None => {
                        detail.push_str("　前提研究を確認できません");
                        blocked = true;
                    }
                }
            }
            let selected = if !now && blocked && !self.cheat() {
                ensure!(
                    !all,
                    "{} は前提研究かワールド設定のため解放できません",
                    t.name
                );
                self.input(TECH, &key, &t.name, &detail, "0", Control::ReadOnly)?;
                false
            } else {
                self.flag(TECH, &key, &t.name, &detail, now)?
            };
            ensure!(
                !all || !self.changes.contains_key(&key),
                "一括解放と個別指定は同時に行えません"
            );
            let on = all || selected;
            if all {
                self.expect_value(&key, "1")?;
            }
            if on == now {
                continue;
            }
            if on {
                desired.insert(id);
                spent[usize::from(t.ancient)] += i64::from(t.cost);
            } else {
                desired.remove(&id);
            }
            toggles.push((t.id.as_str(), on));
        }
        if !toggles.is_empty() {
            self.expect_value(
                "tech/all",
                u8::from(
                    technologies
                        .iter()
                        .all(|t| desired.contains(&t.id.to_ascii_lowercase())),
                ),
            )?;
        }
        if !self.cheat() && !toggles.is_empty() {
            let rec = f
                .get(
                    "RecordData",
                    "StructProperty:PalLoggedinPlayerSaveDataRecordData",
                )?
                .fields(d)?;
            let captured = recorded(d, &rec, "PalCaptureCount", false)?;
            let cleared = recorded(d, &rec, "TowerBossDefeatFlag", true)?;
            let victories = recorded(d, &rec, "TowerBossDefeatCount", false)?;
            for t in technologies {
                let id = t.id.to_ascii_lowercase();
                if !desired.contains(&id) {
                    continue;
                }
                let added = !old.keys.contains(&id);
                if let Some(key) = &t.previous {
                    let prev = key.to_ascii_lowercase();
                    ensure!(
                        !added && !old.keys.contains(&prev) || desired.contains(&prev),
                        "{} の前提技術「{}」が必要です",
                        t.name,
                        previous(key)
                    );
                }
                if !added {
                    continue;
                }
                ensure!(
                    i64::from(t.level) <= level,
                    "{} はレベル {} 以上が必要です",
                    t.name,
                    t.level
                );
                if let Some(k) = id.strip_prefix("skillunlock_") {
                    ensure!(
                        captured.contains(k),
                        "{} は対象パルの捕獲記録が必要です",
                        t.name
                    );
                }
                if t.boss > 0 {
                    let boss = tower(t.boss).context("討伐条件が不明です")?;
                    if t.ultra {
                        ensure!(
                            ultra_victory(boss, &victories),
                            "{} は {}【覇】の討伐記録を確認できません",
                            t.name,
                            boss_name(boss)
                        );
                    }
                    ensure!(
                        cleared.contains(&format!("boss_battle_name_{boss}").to_ascii_lowercase()),
                        "{} は {} の討伐が必要です",
                        t.name,
                        boss_name(boss)
                    );
                }
            }
        }
        for (i, key) in keys.into_iter().enumerate() {
            let n = if self.cheat() {
                points[i]
            } else {
                points[i] - spent[i]
            };
            ensure!(
                n >= 0,
                "{}ポイントが不足しています。必要数 {}",
                if i == 0 {
                    "テクノロジー"
                } else {
                    "古代"
                },
                spent[i]
            );
            if get_number(d, f, key, INT, 0)? != n {
                set_number(p, f, key, INT, n)?;
            }
            self.expect_value(key, n)?;
        }
        old.update(d, f, TECH_LIST, p, toggles)
    }

    /// The food effect: what it is and how long it has left. Choosing a
    /// food starts it for its usual time unless a time is also given.
    /// Starting or lengthening one is for cheat mode; ending one is not.
    fn food(&mut self, d: &[u8], f: &Fields, p: &mut Patches) -> Result<()> {
        let (food, left) = food_buffs::current(d, f)?;
        let chosen = self.input(
            food_buffs::SECTION,
            "buff/food",
            "食事効果",
            "最後に食べた料理・薬の効果。ブーストガンなどの効果はゲーム中だけのもので保存されません",
            &food,
            self.rules.food.control(self.cheat(), &food),
        )?;
        let seconds = self.n(
            food_buffs::SECTION,
            "buff/time",
            "食事効果の残り時間",
            "秒。0 で終了",
            left,
            number(
                0,
                if self.cheat() {
                    food_buffs::LONGEST
                } else {
                    left
                },
                10,
            ),
        )?;
        if !self.changes.contains_key("buff/food") && !self.changes.contains_key("buff/time") {
            return Ok(());
        }
        food_buffs::time_without_food(&chosen, self.changes.get("buff/time"))?;
        let seconds = if chosen == food_buffs::NONE {
            0
        } else if chosen != food && !self.changes.contains_key("buff/time") {
            self.rules.food.seconds(&chosen)
        } else {
            seconds
        };
        if chosen == food && seconds == left {
            return Ok(());
        }
        ensure!(
            self.cheat() || (seconds <= left && (chosen == food || chosen == food_buffs::NONE)),
            "食事効果の追加・延長は Extended mode 専用です"
        );
        food_buffs::write(p, f, &chosen, seconds, |p, key, ty, payload| {
            set_value(p, f, key, ty, payload)
        })?;
        let shown = if seconds > 0 {
            chosen
        } else {
            food_buffs::NONE.into()
        };
        self.expect_value("buff/food", shown)?;
        self.expect_value("buff/time", seconds)?;
        Ok(())
    }
    fn position(&mut self, g: &Game, d: &[u8], f: &Fields, p: &mut Patches) -> Result<()> {
        let Some(t) = f.optional("LastTransform", "StructProperty:Transform")? else {
            return Ok(());
        };
        let transform = t.fields(d)?;
        if let Some(t) = transform.optional("Translation", "StructProperty:Vector")? {
            let raw = t.value::<24>(d)?;
            let xy = [0, 1]
                .map(|i| f64::from_le_bytes(raw[i * 8..i * 8 + 8].try_into().unwrap()).round());
            let bounds = g.assets.sheets().ok().and_then(|sheets| {
                sheets
                    .into_iter()
                    .find(|s| (0..2).all(|i| (s.min[i]..=s.max[i]).contains(&xy[i])))
            });
            for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                let old = f64::from_le_bytes(raw[i * 8..i * 8 + 8].try_into()?);
                ensure!(old.is_finite(), "座標が不正です");
                let n = self.n(
                    "位置",
                    &format!("position/{i}"),
                    &format!("プレイヤー座標 {axis}"),
                    "Extended mode 専用。内部座標・整数表示。地形や衝突は未検証",
                    old.round() as i64,
                    if self.cheat() {
                        if i == 2 {
                            number(-2_000_000, 2_000_000, 100)
                        } else if let Some(ref b) = bounds {
                            number(b.min[i].ceil() as i64, b.max[i].floor() as i64, 100)
                        } else {
                            Control::ReadOnly
                        }
                    } else {
                        Control::ReadOnly
                    },
                )?;
                if self.changes.contains_key(&format!("position/{i}")) {
                    ensure!(
                        self.cheat(),
                        "地形との衝突を検証できないため座標変更は Extended mode 専用です"
                    );
                    let pos = t.body.start + i * 8;
                    p.replace(pos..pos + 8, (n as f64).to_le_bytes().to_vec());
                }
            }
        }
        if let Some(t) = transform.optional("Rotation", "StructProperty:Quat")? {
            let raw = t.value::<32>(d)?;
            let [x, y, z, w] =
                (*raw.as_chunks::<8>().0.first_chunk::<4>().unwrap()).map(f64::from_le_bytes);
            if x == 0.0 && y == 0.0 && (z * z + w * w - 1.).abs() < 1e-5 {
                let angle = yaw_degrees(z, w);
                let n = self.n(
                    "位置",
                    "yaw",
                    "向き",
                    "水平方向の角度（度）",
                    angle,
                    number(-180, 179, 5),
                )?;
                if n != angle {
                    let (z, w) = ((n as f64).to_radians() / 2.).sin_cos();
                    p.replace(
                        t.body.clone(),
                        [0., 0., z, w]
                            .into_iter()
                            .flat_map(f64::to_le_bytes)
                            .collect(),
                    );
                }
            }
        }
        Ok(())
    }

    fn skin_counts(&mut self, w: &World, d: &[u8], f: &Fields, p: &mut Patches) -> Result<()> {
        let Some(t) = f.optional("SkinInventoryInfo", "StructProperty:PalSkinInventoryInfo")?
        else {
            return Ok(());
        };
        let info = t.fields(d)?;
        let Some(array) = info.optional("InGameData", ARRAY)? else {
            return Ok(());
        };
        let (count, mut r) = array
            .reader(d)
            .struct_array("InGameData", "StructProperty:PalSkinInGameItemData")?;
        let mut seen = HashSet::new();
        for _ in 0..count {
            let row = r.fields()?;
            let id = row.get("SkinName", "NameProperty")?.text(d)?;
            if !self.rules.skins.contains(&id) || !seen.insert(id.clone()) {
                continue;
            }
            let Some(t) = row.optional("Num", INT)? else {
                continue;
            };
            let old = integer(d, t)?;
            let n = self.n(
                "スキン",
                &format!("skin/{id}"),
                &self
                    .rules
                    .text
                    .get(&format!("skin_name_{id}").to_ascii_lowercase())
                    .filter(|v| !v.is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("スキン {}", seen.len())),
                "セーブ内の登録数のみ。Extended mode 専用",
                old,
                if self.cheat() {
                    number(0, 1, 1)
                } else {
                    Control::ReadOnly
                },
            )?;
            if n != old {
                ensure!(self.cheat(), "スキンの登録変更は Extended mode 専用です");
                ensure!(
                    n > 0
                        || !w.pals.iter().any(|pal| pal
                            .skin
                            .as_ref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(&id))),
                    "使用中のスキンです"
                );
                set_number(p, &row, "Num", INT, n)?;
            }
        }
        r.done()?;
        Ok(())
    }

    fn appearance(&mut self, d: &[u8], f: &Fields, p: &mut Patches) -> Result<()> {
        let Some(parent) = f.optional(
            "PlayerCharacterMakeData",
            "StructProperty:PalPlayerDataCharacterMakeInfo",
        )?
        else {
            return Ok(());
        };
        let fields = parent.fields(d)?;
        let delta = p.delta;
        if let Some(v) = self.changes.get("VoiceID") {
            set_number(p, &fields, "VoiceID", INT, v.parse()?)?;
        }
        const MESHES: [(&str, &str); 4] = [
            ("BodyMeshName", "体型"),
            ("HeadMeshName", "顔"),
            ("HairMeshName", "髪型"),
            ("EyeMaterialName", "瞳"),
        ];
        const VOLUMES: [(&str, &str); 3] = [
            ("ArmVolume", "腕の太さ"),
            ("TorsoVolume", "胴の太さ"),
            ("LegVolume", "脚の太さ"),
        ];
        const COLORS: [(&str, &str, &str); 5] = [
            ("HairColor", "髪", "Hair_Brow"),
            ("BrowColor", "眉", "Hair_Brow"),
            ("BodyColor", "肌", "Skin"),
            ("BodySubsurfaceColor", "肌の透過色", ""),
            ("EyeColor", "瞳", "Eye"),
        ];
        let name_of = |key: &str| -> Result<String> {
            Ok(fields
                .optional(key, "NameProperty")?
                .map(|t| t.text(d))
                .transpose()?
                .unwrap_or_default())
        };
        let volume_of = |key: &str| -> Result<Option<(&Tag, i64)>> {
            let Some(t) = fields.optional(key, "FloatProperty")? else {
                return Ok(None);
            };
            let v = (f32::from_le_bytes(t.value(d)?) * 100.).round() as i64;
            Ok(Some((t, v)))
        };
        let color_of = |key: &str| -> Result<Option<(&Tag, [i64; 3])>> {
            let Some(t) = fields.optional(key, "StructProperty:LinearColor")? else {
                return Ok(None);
            };
            ensure!(t.body.len() == 16, "カラーの形式が異なります");
            let mut c = [0; 3];
            for (i, v) in c.iter_mut().enumerate() {
                let pos = t.body.start + 4 * i;
                let value = f32::from_le_bytes(d[pos..pos + 4].try_into()?);
                *v = saved_color(value)?;
            }
            Ok(Some((t, c)))
        };
        let milli = |c: [f32; 3]| c.map(|x| (x * 1000.).round() as i64);
        // The whole look the character maker offers, matched on what the
        // save holds now.
        let look_rows = &self.rules.looks;
        let mut now_names = HashMap::new();
        for (key, _) in MESHES {
            now_names.insert(key, name_of(key)?);
        }
        let mut now_volumes = HashMap::new();
        for (key, _) in VOLUMES {
            now_volumes.insert(key, volume_of(key)?.map_or(0, |(_, v)| v));
        }
        let mut now_colors = HashMap::new();
        for (key, _, _) in COLORS {
            if let Some((_, c)) = color_of(key)? {
                now_colors.insert(key, c);
            }
        }
        let matches =
            |info: &crate::assets::datatable::Value,
             names: &HashMap<&str, String>,
             volumes: &HashMap<&str, i64>,
             colors: &HashMap<&str, [i64; 3]>| {
                MESHES.iter().all(|(k, _)| {
                    info.get(k).and_then(|v| v.text()).unwrap_or("") == names[k].as_str()
                }) && VOLUMES.iter().all(|(k, _)| {
                    (info.get(k).and_then(|v| v.number()).unwrap_or(0.) * 100.).round() as i64
                        == volumes[k]
                }) && COLORS.iter().all(|(k, _, _)| {
                    match (info.get(k).and_then(tables::linear), colors.get(k)) {
                        (Some(c), Some(now)) => {
                            milli(c).iter().zip(now).all(|(a, b)| a.abs_diff(*b) <= 1)
                        }
                        _ => true,
                    }
                })
            };
        let detect = |names: &HashMap<&str, String>,
                      volumes: &HashMap<&str, i64>,
                      colors: &HashMap<&str, [i64; 3]>| {
            look_rows
                .iter()
                .find(|(_, info)| matches(info, names, volumes, colors))
                .map(|(k, _)| k.clone())
                .unwrap_or_default()
        };
        let mut chosen = None;
        if !look_rows.is_empty() {
            let current = detect(&now_names, &now_volumes, &now_colors);
            let mut options = Vec::new();
            if current.is_empty() {
                options.push((String::new(), "プリセット以外".to_owned()));
            }
            for (n, (row, info)) in look_rows.iter().enumerate() {
                let part = |k: &str| info.get(k).and_then(|v| v.text()).unwrap_or("").to_owned();
                options.push((
                    row.clone(),
                    format!(
                        "プリセット {}（{}・{}・{}）",
                        n + 1,
                        part("BodyMeshName"),
                        part("HeadMeshName"),
                        part("HairMeshName")
                    ),
                ));
            }
            let v = self.input(
                LOOK,
                "look/preset",
                "キャラクターメイクのプリセット",
                "選ぶと体型・顔・髪型・瞳・太さ・色をまとめて設定。個別に変えた項目はそちらが優先",
                &current,
                Control::Choice(std::sync::Arc::new(options)),
            )?;
            if v != current {
                chosen = look_rows
                    .iter()
                    .find(|(k, _)| *k == v)
                    .map(|(_, i)| i.clone());
            }
        }
        let preset = chosen.as_ref();
        let mut final_names = now_names.clone();
        for ((key, title), presets) in MESHES.into_iter().zip(&self.rules.meshes) {
            let old = now_names[key].clone();
            let options = presets
                .iter()
                .map(|id| (id.clone(), format!("{title} {}", &id[4..])))
                .collect();
            let next = self.input(
                LOOK,
                key,
                title,
                "キャラクター作成本体プリセット",
                &old,
                Control::Choice(std::sync::Arc::new(options)),
            )?;
            let next = if next != old {
                next
            } else {
                preset
                    .and_then(|i| i.get(key))
                    .and_then(|v| v.text())
                    .filter(|v| presets.iter().any(|p| p == v))
                    .map_or(old.clone(), str::to_owned)
            };
            if next != old {
                self.expect_value(key, &next)?;
                set_value(p, &fields, key, "NameProperty", string(&next))?;
            }
            final_names.insert(key, next);
        }
        let mut final_volumes = now_volumes.clone();
        for (key, label) in VOLUMES {
            let Some((t, old)) = volume_of(key)? else {
                continue;
            };
            let value = self.n(
                LOOK,
                key,
                label,
                "−100〜100 で指定",
                old,
                number(-100, 100, 1),
            )?;
            let value = if value != old {
                value
            } else {
                preset.map_or(old, |i| {
                    (i.get(key).and_then(|v| v.number()).unwrap_or(0.) * 100.)
                        .round()
                        .clamp(-100., 100.) as i64
                })
            };
            if value != old {
                self.expect_value(key, value)?;
                p.replace(t.body.clone(), (value as f32 / 100.).to_le_bytes().to_vec());
            }
            final_volumes.insert(key, value);
        }
        let mut final_colors = now_colors.clone();
        for (key, label, sheet) in COLORS {
            let Some((tag, old)) = color_of(key)? else {
                continue;
            };
            let mut target = preset
                .and_then(|i| i.get(key))
                .and_then(tables::linear)
                .map(milli);
            // The character maker's swatches, each value carrying its
            // colour so the list can show it.
            let swatches: Vec<[i64; 3]> = self
                .rules
                .swatches
                .get(sheet)
                .map(|l| l.iter().copied().map(milli).collect())
                .unwrap_or_default();
            let swatch_of = |c: [i64; 3]| {
                swatches
                    .iter()
                    .position(|s| s.iter().zip(&c).all(|(a, b)| a.abs_diff(*b) <= 1))
                    .map(|i| swatch_value(i, swatches[i]))
                    .unwrap_or_default()
            };
            if !swatches.is_empty() {
                let current = swatch_of(old);
                let mut options = Vec::new();
                if current.is_empty() {
                    options.push((String::new(), "色見本以外".to_owned()));
                }
                for (i, c) in swatches.iter().enumerate() {
                    options.push((swatch_value(i, *c), format!("色見本 {}", i + 1)));
                }
                let v = self.input(
                    LOOK,
                    &format!("{key}/swatch"),
                    &format!("{label}の色見本"),
                    "キャラクターメイクの色見本",
                    &current,
                    Control::Choice(std::sync::Arc::new(options)),
                )?;
                if v != current
                    && let Some(i) = v.split(':').next().and_then(|n| n.parse::<usize>().ok())
                    && let Some(c) = swatches.get(i)
                {
                    target = Some(*c);
                }
            }
            // The character maker's colour wheel stops at this brightness
            // (CharacterMakeColorLimit_SV); Extended mode goes past it.
            let limit = (crate::assets::baseline("CharacterMakeColorLimit_SV") * 1000.) as i64;
            let mut finished = old;
            for (i, c) in ["赤", "緑", "青"].into_iter().enumerate() {
                let pos = tag.body.start + 4 * i;
                let max = if self.cheat() {
                    2000
                } else {
                    limit.max(old[i])
                };
                let ckey = format!("{key}/{i}");
                let v = self.n(
                    LOOK,
                    &ckey,
                    &format!("{label}　{c}"),
                    &format!(
                        "リニアカラー　1,000 で 1.0。ゲームのキャラクターメイクは {} まで",
                        limit
                    ),
                    old[i],
                    number(0, max, 10),
                )?;
                let v = if v != old[i] {
                    v
                } else {
                    target.map_or(old[i], |t| t[i].clamp(0, 2000))
                };
                if v != old[i] {
                    self.expect_value(&ckey, v)?;
                    p.replace(pos..pos + 4, (v as f32 / 1000.).to_le_bytes().to_vec());
                }
                finished[i] = v;
            }
            if !swatches.is_empty() && finished != old {
                self.expect_value(&format!("{key}/swatch"), swatch_of(finished))?;
            }
            final_colors.insert(key, finished);
        }
        self.outfit(d, &fields, p)?;
        if !look_rows.is_empty()
            && (final_names != now_names
                || final_volumes != now_volumes
                || final_colors != now_colors)
        {
            self.expect_value(
                "look/preset",
                detect(&final_names, &final_volumes, &final_colors),
            )?;
        }
        p.resize(parent, p.delta - delta)?;
        Ok(())
    }
}

impl Form<'_> {
    /// The look worn over the equipment (OverrideEquipmentInfo): a head,
    /// body or glider of another item, or none to show what is equipped.
    fn outfit(&mut self, d: &[u8], fields: &Fields, p: &mut Patches) -> Result<()> {
        let Some(tag) = fields.map.get("OverrideEquipmentInfo") else {
            return Ok(());
        };
        let inner = tag.fields(d)?;
        let before = p.delta;
        for (i, (key, title)) in [("Head", "頭"), ("Body", "体"), ("Glider", "グライダー")]
            .into_iter()
            .enumerate()
        {
            let old = inner
                .optional(key, "NameProperty")?
                .map(|t| t.text(d))
                .transpose()?
                .filter(|v| v != "None")
                .unwrap_or_default();
            let list = &self.rules.outfits[i];
            let mut options = vec![(String::new(), "上書きなし（装備のまま）".to_owned())];
            options.extend(list.iter().cloned());
            if !old.is_empty() && !list.iter().any(|(k, _)| *k == old) {
                options.push((old.clone(), old.clone()));
            }
            let next = self.input(
                LOOK,
                &format!("outfit/{key}"),
                &format!("見た目の{title}"),
                "装備の上に重ねて見せる外見（OverrideEquipmentInfo）",
                &old,
                Control::Choice(std::sync::Arc::new(options)),
            )?;
            if next == old {
                continue;
            }
            if next.is_empty() {
                if let Some(t) = inner.optional(key, "NameProperty")? {
                    p.replace(t.start_offset..t.body.end, Vec::new());
                }
            } else {
                set_value(p, &inner, key, "NameProperty", string(&next))?;
            }
        }
        p.resize(tag, p.delta - before)
    }
}

/// A swatch's choice value: its number, then its colour as sRGB hex, which
/// the settings list draws as a chip.
fn swatch_value(i: usize, c: [i64; 3]) -> String {
    let srgb = c.map(|x| {
        let l = (x as f32 / 1000.).clamp(0., 1.);
        let s = if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * l.powf(1. / 2.4) - 0.055
        };
        (s * 255.).round() as u8
    });
    format!("{i}:{:02x}{:02x}{:02x}", srgb[0], srgb[1], srgb[2])
}

fn rename_member(
    d: &[u8],
    world: &Fields,
    profile: &Profile,
    names: &Identity,
    p: &mut Patches,
) -> Result<()> {
    let tag = world.get("GroupSaveDataMap", MAP)?;
    let prior = p.delta;
    let (raw, span) =
        super::guild_transfer::member_name(d, world, profile.user, profile.instance, &names.name)?;
    let payload = string(&names.new_name);
    let delta = payload.len() as isize - span.len() as isize;
    p.replace(span, payload);
    p.length(raw.body.start, raw.body.len() - 4, delta)?;
    p.resize(&raw, delta)?;
    p.resize(tag, p.delta - prior)?;
    Ok(())
}

impl Form<'_> {
    fn level(
        &mut self,
        d: &[u8],
        profile: &Profile,
        p: &mut Patches,
        account: &mut RelicAccount<'_>,
    ) -> Result<(Identity, Fields)> {
        let root = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
        let top = root.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
        let world = top.fields(d)?;
        let map = world.get("CharacterSaveParameterMap", MAP)?;
        let (n, mut rows) = map.map(d)?;
        let mut identity = None;
        for _ in 0..n {
            let key = rows.fields()?;
            let value = rows.fields()?;
            if key.guid(d, "InstanceId")? != profile.instance {
                continue;
            }
            ensure!(
                identity.is_none() && key.guid(d, "PlayerUId")? == profile.user,
                "プレイヤーのIDが一致しません"
            );
            let raw = value.get("RawData", "ArrayProperty:ByteProperty")?;
            let inner = raw.raw(d)?.fields()?;
            let param = inner.get(
                "SaveParameter",
                "StructProperty:PalIndividualCharacterSaveParameter",
            )?;
            let fields = param.fields(d)?;
            ensure!(fields.flag("IsPlayer")?, "プレイヤーの情報ではありません");
            identity = Some(self.character(d, &fields, p, account)?);
            p.resize(param, p.delta)?;
            p.resize(raw, p.delta)?;
            p.length(raw.body.start, raw.body.len() - 4, p.delta)?;
        }
        rows.done()?;
        let names = identity.context("ワールド内のプレイヤーが不明です")?;
        p.resize(map, p.delta)?;
        if names.name != names.new_name {
            rename_member(d, &world, profile, &names, p)?;
        }
        p.resize(top, p.delta)?;
        Ok((names, world))
    }

    fn run(&mut self, w: &World, player: usize, updates: &mut Updates, g: &Game) -> Result<()> {
        let profile = w.profiles.get(player).context("プレイヤーが不明です")?;
        let path = w
            .files
            .as_ref()
            .context("ワールドが必要です")?
            .players()
            .nth(player)
            .context("プレイヤーのファイルがありません")?;
        let player_bytes = w.setting_read(updates, path)?;
        let verified = Profile::read(&player_bytes)?;
        ensure!(
            profile.user == verified.user && profile.instance == verified.instance,
            "プレイヤーの照合に失敗しました"
        );
        let top = gvas::open(&player_bytes, "/Script/Pal.PalWorldPlayerSaveGame")?;
        let save = top.get("SaveData", "StructProperty:PalWorldPlayerSaveData")?;
        let fields = save.fields(&player_bytes)?;
        let mut patch = Patches::default();
        let level = Path::new(files::LEVEL);
        let d = w.setting_read(updates, level)?;
        let mut edits = Patches::default();
        let (identity, world) = self.level(
            &d,
            profile,
            &mut edits,
            &mut RelicAccount {
                data: &player_bytes,
                fields: &fields,
                patch: &mut patch,
            },
        )?;
        let research = w
            .technology_research(g, player, &d, &world)
            .unwrap_or_default();
        if !self.changes.is_empty() {
            let new = edits.finish(&d)?;
            if d != new {
                w.setting_write(updates, level, &new)?;
            }
            // A single-player host has the well-known UID {0,0,0,1}.
            if super::host_uid(&profile.user)
                && (identity.name != identity.new_name || identity.level != identity.old_level)
            {
                sync_host(w, updates, &identity)?;
            }
        }
        drop(d);
        let d = player_bytes;
        match denied_technologies(w, updates) {
            Ok(denied) => self.technology(
                g,
                &d,
                &fields,
                &mut patch,
                identity.level,
                &research,
                &denied,
            )?,
            Err(error) => {
                if self.changes.keys().any(|k| {
                    k.starts_with("tech/")
                        || matches!(k.as_str(), "TechnologyPoint" | "bossTechnologyPoint")
                }) {
                    return Err(error);
                }
                self.input(
                    TECH,
                    "tech/error",
                    "テクノロジー",
                    &format!("{error:#}"),
                    "保護",
                    Control::ReadOnly,
                )?;
            }
        }
        self.quests(&d, &fields, &mut patch, w, player)?;
        self.appearance(&d, &fields, &mut patch)?;
        self.skin_counts(w, &d, &fields, &mut patch)?;
        self.position(g, &d, &fields, &mut patch)?;
        if !self.changes.is_empty() {
            patch.resize(save, patch.delta)?;
            let after = patch.finish(&d)?;
            if d != after {
                w.setting_write(updates, path, &after)?;
            }
        }
        Ok(())
    }
}

fn sync_host(w: &World, updates: &mut Updates, names: &Identity) -> Result<()> {
    let path = Path::new("LevelMeta.sav");
    ensure!(
        w.files.as_ref().is_some_and(|f| f.contains(path)),
        "LevelMeta.sav を Level.sav と同じフォルダに置いてください"
    );
    let d = w.setting_read(updates, path)?;
    let top = gvas::open(&d, "/Script/Pal.PalWorldBaseInfoSaveGame")?;
    let tag = top.get("SaveData", "StructProperty:PalWorldBaseInfoSaveData")?;
    let fields = tag.fields(&d)?;
    let mut patch = Patches::default();
    if names.name != names.new_name {
        ensure!(
            fields.get("HostPlayerName", "StrProperty")?.text(&d)? == names.name,
            "ホスト名が一致しません"
        );
        set_value(
            &mut patch,
            &fields,
            "HostPlayerName",
            "StrProperty",
            string(&names.new_name),
        )?;
    }
    if names.level != names.old_level {
        set_number(&mut patch, &fields, "HostPlayerLevel", INT, names.level)?;
    }
    patch.resize(tag, patch.delta)?;
    let after = patch.finish(&d)?;
    let top = gvas::open(&after, "/Script/Pal.PalWorldBaseInfoSaveGame")?;
    let info = top
        .get("SaveData", "StructProperty:PalWorldBaseInfoSaveData")?
        .fields(&after)?;
    ensure!(
        (names.level == names.old_level
            || i64::from(info.integer(&after, "HostPlayerLevel")?) == names.level)
            && (names.name == names.new_name
                || info.get("HostPlayerName", "StrProperty")?.text(&after)? == names.new_name),
        "ホスト情報を検証できません"
    );
    w.setting_write(updates, path, &after)
}

pub(super) fn inspect(w: &World, player: usize, g: &Game) -> Result<Vec<Setting>> {
    inspect_mode(w, player, g, Mode::Normal)
}
pub(super) fn inspect_mode(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    inspect_form(w, player, g, mode, &mut Updates::new())
}

pub(super) fn inspect_pending(
    w: &World,
    player: usize,
    g: &Game,
    updates: &mut Updates,
) -> Result<Vec<Setting>> {
    inspect_form(w, player, g, Mode::Normal, updates)
}

fn inspect_form(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    updates: &mut Updates,
) -> Result<Vec<Setting>> {
    let rules = Rules::load(g)?;
    let mut form = Form {
        rules: &rules,
        mode,
        changes: &Changes::new(),
        fields: vec![],
    };
    form.run(w, player, updates, g)?;
    let lost: Vec<&str> = w
        .index
        .missing
        .iter()
        .filter(|(p, _)| *p == player)
        .map(|(_, l)| l.as_str())
        .collect();
    if !lost.is_empty() {
        form.fields.push(Setting {
            category: None,
            section: "診断".into(),
            key: "diagnosis/containers".into(),
            name: "Level.sav にない収納先".into(),
            detail: format!(
                "{}。ゲームは次の読み込みで空の収納先を作り直し、中身は戻りません",
                lost.join("・")
            ),
            value: lost.len().to_string(),
            control: Control::ReadOnly,
        });
    }
    Ok(form.fields)
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let rules = Rules::load(g)?;
    let mut form = Form {
        rules: &rules,
        mode,
        changes,
        fields: vec![],
    };
    form.run(w, player, updates, g)?;
    ensure!(
        form.fields
            .iter()
            .filter(|s| changes.contains_key(&s.key))
            .count()
            == changes.len(),
        "プレイヤーの編集対象が不明です"
    );
    let mut verify = Form {
        rules: &rules,
        mode,
        changes: &Changes::new(),
        fields: vec![],
    };
    verify.run(w, player, updates, g)?;
    ensure!(
        verify.fields.len() == form.fields.len(),
        "プレイヤー項目数が変更されました"
    );
    for (field, expected) in verify.fields.iter().zip(form.fields) {
        ensure!(
            field.key == expected.key && field.value == expected.value,
            "{} の保存結果が一致しません",
            field.name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tower_tests {
    #[test]
    fn yaw_and_experience_boundaries() {
        assert_eq!(yaw_degrees(1., 0.), -180);
        for angle in [179.4_f64, 179.5, 180., -180.] {
            let (z, w) = (angle.to_radians() / 2.).sin_cos();
            assert!((-180..180).contains(&yaw_degrees(z, w)));
        }
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
            assert!(saved_color(invalid).is_err());
        }
        assert_eq!(saved_color(2.5).unwrap(), 2500);
        assert_eq!(
            migrate_xp(&[0, 0, 50, 200], &[0, 0, 100, 400], 2, i64::MIN),
            50
        );
        assert_eq!(yaw_degrees(-1., 0.), -180);
        assert_eq!(yaw_degrees(0., 1.), 0);
        assert_eq!(migrate_xp(&[0, 10, 20], &[0, 10, 40], 1, i64::MIN), 10);
    }
    use super::*;
    #[test]
    fn extra_ranks_skip_paid_steps_for_both_limits_and_costs() {
        let steps = [1, 3, 5, 8].map(|relics| tables::RankStep { relics, rate: None });
        let prices = paid_steps(&steps, 1);
        assert_eq!(prices.len(), 3);
        assert_eq!(prices[0].relics, 3);
        assert_eq!(prices[..2].iter().map(|s| s.relics).sum::<u32>(), 8);
        assert!(paid_steps(&steps, 4).is_empty());
        assert!(paid_steps(&steps, 100).is_empty());
        assert_eq!(paid_steps(&steps, 0)[0].relics, 1);
    }

    #[test]
    fn relic_balance_does_not_wrap_or_create_items() {
        assert_eq!(remaining_relics(200, 9), Some(191));
        assert_eq!(remaining_relics(9, 9), Some(0));
        for cost in [-1, 10, i64::MAX] {
            assert_eq!(remaining_relics(9, cost), None);
        }
    }
    #[test]
    fn tower_numbers_follow_the_game_enum() {
        assert_eq!(
            [2, 3, 4, 5].map(tower),
            [
                Some("ElectricBoss"),
                Some("ForestBoss"),
                Some("SnowBoss"),
                Some("DesertBoss")
            ]
        );
        assert_eq!(tower(0), None);
        assert_eq!(tower(255), None);
    }
    #[test]
    fn ultra_requires_a_win_for_this_tower_and_difficulty() {
        let mut wins = HashSet::from([
            "kingwhaleboss_normal".into(),
            "kingwhaleboss_hard".into(),
            "worldtreeboss_ultra".into(),
        ]);
        assert!(!ultra_victory("KingWhaleBoss", &wins));
        assert!(ultra_victory("WorldTreeBoss", &wins));
        assert!(!ultra_victory("WorldTree", &wins));
        wins.insert("kingwhaleboss_ultra".into());
        assert!(ultra_victory("KingWhaleBoss", &wins));
    }
}
