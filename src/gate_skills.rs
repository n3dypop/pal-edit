//! Picker and write-side rules share the same skill transitions.
use super::{Acquisition, Game, Mode, Pal, RouteStep, Stats, includes};
use crate::gate::limits;
use anyhow::{Result, ensure};
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillSlot {
    Passive,
    Equipped,
    Learned,
}

impl SkillSlot {
    fn values(self, stats: &Stats) -> &[String] {
        match self {
            Self::Passive => &stats.passives,
            Self::Equipped => &stats.equipped,
            Self::Learned => &stats.learned,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SkillChoice {
    pub id: String,
    pub name: String,
    /// An available path, or why the proposed change is unavailable.
    pub source: String,
    /// The breeding steps when the path is inheritance.
    pub route: Vec<RouteStep>,
    pub known: bool,
    /// A source exists, but adding would exceed the slot limit.
    pub full: bool,
    pub valid: bool,
}

// A route depends on installed definitions, not the save or the selected
// parent's current moves. Never cache per-individual or combined eligibility.
type RouteMap = HashMap<(String, String, bool), Option<(String, Vec<RouteStep>)>>;
#[derive(Default)]
pub(super) struct Routes(Mutex<RouteMap>);

fn at_capacity(slot: SkillSlot, len: usize, at: Option<usize>) -> bool {
    at.is_none()
        && len
            >= match slot {
                SkillSlot::Passive => limits::PASSIVES,
                SkillSlot::Equipped => limits::EQUIPPED,
                SkillSlot::Learned => limits::LEARNED,
            }
}

impl Game {
    /// Known by level or equipment, without a saved learned row.
    pub fn implicit_moves(&self, p: &Pal, st: &Stats) -> Vec<(String, Option<u8>)> {
        let level = st.level.unwrap_or(1);
        let known = |id: &str, out: &[(String, Option<u8>)]| {
            st.learned.iter().any(|v| v.eq_ignore_ascii_case(id))
                || out.iter().any(|(v, _)| v.eq_ignore_ascii_case(id))
        };
        let mut out: Vec<(String, Option<u8>)> = vec![];
        for (lv, id) in self.native(p) {
            if *lv <= level && self.learn.actions.contains(id) && !known(id, &out) {
                out.push((id.clone(), Some(*lv)));
            }
        }
        for id in &st.equipped {
            if !known(id, &out) {
                out.push((id.clone(), None));
            }
        }
        out
    }

    pub fn skill_group(&self, id: &str, passive: bool) -> Option<i16> {
        Some(if passive {
            i16::from(*self.learn.passive_ranks.get(id)?)
        } else {
            i16::from(self.learn.action_info.get(id)?.element)
        })
    }

    /// The move glyph of an element, by the game's element number.
    pub fn element_art(&self, element: u8) -> Option<&crate::assets::SkillArt> {
        self.assets.skill_palette.active.get(&element)
    }
    /// The art of a passive rank, for passives outside the pals' tables.
    pub fn rank_art(&self, rank: i8) -> Option<&crate::assets::SkillArt> {
        self.assets.skill_palette.passive.get(&rank)
    }
    pub fn skill_art(&self, id: &str, passive: bool) -> Option<&crate::assets::SkillArt> {
        let art = &self.assets.skill_palette;
        if passive {
            art.passive.get(self.learn.passive_ranks.get(id)?)
        } else {
            art.active.get(&self.learn.action_info.get(id)?.element)
        }
    }
    /// The rising light the game draws behind a world-tree passive (rank 5),
    /// such as ホメオスタシス. None for every other skill.
    pub fn world_tree_art(&self, id: &str) -> Option<&std::sync::Arc<crate::assets::WorldTreeArt>> {
        (self.learn.passive_ranks.get(id) == Some(&5))
            .then_some(self.assets.skill_palette.world_tree.as_ref())
            .flatten()
    }
    /// A passive's rank, as the game's skill table gives it.
    pub fn passive_rank(&self, id: &str) -> Option<i8> {
        self.learn.passive_ranks.get(id).copied()
    }
    /// What the passive widget adds to the rows of rare passives.
    pub fn prism_art(&self) -> Option<&std::sync::Arc<crate::assets::PrismArt>> {
        self.assets.skill_palette.prism.as_ref()
    }
    /// The flame the game lights beside the plate of a move of no element.
    pub fn none_flame_art(&self) -> Option<&std::sync::Arc<crate::assets::NoneFlameArt>> {
        self.assets.skill_palette.none_flame.as_ref()
    }
    /// Some ranks are described entirely by their typed effect slots.
    /// Do not show a partial stat line if one of the slots is unknown.
    fn passive_stats(&self, id: &str) -> Option<String> {
        let slots = self.learn.passive_values.get(id)?;
        let mut stats = Vec::new();
        for slot in slots.iter().flatten() {
            let (label, unit) = match (slot.target, slot.kind) {
                (1, 3) => ("攻撃", "%"),
                (1, 4) => ("防御", "%"),
                (1, 6) => ("作業速度", "%"),
                (1, 7) => ("移動速度", "%"),
                (1, 30..=38) => (
                    [
                        "無属性攻撃ダメージ",
                        "炎属性攻撃ダメージ",
                        "水属性攻撃ダメージ",
                        "草属性攻撃ダメージ",
                        "雷属性攻撃ダメージ",
                        "氷属性攻撃ダメージ",
                        "地属性攻撃ダメージ",
                        "闇属性攻撃ダメージ",
                        "竜属性攻撃ダメージ",
                    ][usize::from(slot.kind - 30)],
                    "%",
                ),
                (1, 108) => ("水泳速度", "%"),
                (1, 140 | 141) => {
                    stats.push(
                        if slot.kind == 140 {
                            "ひるみ無効"
                        } else {
                            "吹き飛び無効"
                        }
                        .to_owned(),
                    );
                    continue;
                }
                (1, 181) => ("自身の死亡時の追加ドロップ", "%"),
                (1, 194) => ("作業適性・牧場 Lv.", ""),
                (2, 120) => ("プレイヤーのリロード速度", "%"),
                (2, 157) => ("プレイヤーのHP自然回復量", "%"),
                (2, 224) => ("プレイヤーのスタミナ消費", "%"),
                _ => return None,
            };
            let amount = slot.amount?;
            if crate::i18n::active() {
                stats.push(format!("{} {amount:+}{unit}", crate::i18n::text(label)));
            } else {
                stats.push(format!("{label}{amount:+}{unit}"));
            }
        }
        (!stats.is_empty()).then(|| stats.join("　"))
    }

    // The companion shares the NPC tooltip, but its own table row
    // supplies only the first effect. Use the same template in both views.
    fn effect_template(&self, id: &str, passive: bool) -> Option<std::borrow::Cow<'_, str>> {
        let text = self.assets.skill_template(id, passive)?;
        if passive
            && id == "GYM_LilyQueen_otomo"
            && let Some([Some(effect), None, None, None]) = self.learn.passive_values.get(id)
            && effect.kind == 272
        {
            let first = text.lines().next()?;
            if !first.contains("{EffectValue1}") {
                return None;
            }
            return Some(crate::i18n::text(&format!("{first}（他の効果は未確認）")).into());
        }
        Some(text.into())
    }

    /// The effect text as the game lays it out: one line per effect, with
    /// each figure marked as good or bad for the pal. The game's own blue
    /// and red marks decide where it has them; otherwise a figure that
    /// lowers something or a worsening wording is bad.
    pub fn skill_effects(&self, id: &str, passive: bool) -> Option<Vec<Vec<(String, Tone)>>> {
        if passive && !self.learn.passives.contains(id) {
            return None;
        }
        let Some(template) = self.effect_template(id, passive) else {
            if !passive {
                return None;
            }
            return self.passive_lines(id);
        };
        let mut lines = vec![];
        for raw in template.split('\n') {
            let raw = raw.trim_end_matches('\r');
            let mut segs: Vec<(String, Tone)> = vec![];
            let mut tone = Tone::Plain;
            let mut rest = raw;
            let push = |segs: &mut Vec<(String, Tone)>, s: &str, tone: Tone| {
                if s.is_empty() {
                    return;
                }
                match segs.last_mut() {
                    Some((last, t)) if *t == tone => last.push_str(s),
                    _ => segs.push((s.to_owned(), tone)),
                }
            };
            loop {
                let next = rest.find(['<', '{']);
                let Some(at) = next else {
                    push(&mut segs, rest, tone);
                    break;
                };
                push(&mut segs, &rest[..at], tone);
                let after = &rest[at + 1..];
                if rest.as_bytes()[at] == b'<' {
                    let (tag, tail) = after.split_once('>')?;
                    rest = tail;
                    match tag {
                        "/" => tone = Tone::Plain,
                        "NumBlue_13" | "Status_Up" => tone = Tone::Good,
                        "NumRed_13" => tone = Tone::Bad,
                        "uiCommon id=|COMMON_WORK_SUITABILITY_MonsterFarm|/" => {
                            push(&mut segs, "牧場", tone)
                        }
                        "uiCommon id=|COMMON_WORK_SUITABILITY_PALDEX|/" => {
                            push(&mut segs, "作業適性", tone)
                        }
                        _ => {
                            let key = tag.strip_prefix("characterName id=|")?.strip_suffix("|/")?;
                            push(&mut segs, &self.assets.character(key, None)?, tone);
                        }
                    }
                } else {
                    let (token, tail) = after.split_once('}')?;
                    rest = tail;
                    let (row, number) = if let Some(group) = token.strip_prefix("Group_") {
                        group.rsplit_once("_EffectValue")?
                    } else {
                        (id, token.strip_prefix("EffectValue")?)
                    };
                    let index = number.parse::<usize>().ok()?.checked_sub(1)?;
                    let v = self
                        .learn
                        .passive_values
                        .get(row)?
                        .get(index)?
                        .as_ref()?
                        .amount?;
                    let signed = segs
                        .last()
                        .is_some_and(|(s, _)| s.ends_with(['+', '-']) || s.ends_with("延長"));
                    let n = if signed { v.abs() } else { v };
                    // A figure between the game's marks takes their colour.
                    let mark = match segs.last() {
                        Some((s, t)) if *t != Tone::Plain && s.ends_with(['+', '-']) => *t,
                        _ if tone != Tone::Plain => tone,
                        _ if worse(raw, v) => Tone::Bad,
                        _ => Tone::Good,
                    };
                    push(&mut segs, &n.to_string(), mark);
                }
            }
            // The game's "%" after a marked figure joins that figure.
            let mut merged: Vec<(String, Tone)> = vec![];
            for (s, t) in segs {
                match merged.last_mut() {
                    Some((last, lt)) if *lt == t => last.push_str(&s),
                    _ => merged.push((s, t)),
                }
            }
            let text: String = merged.iter().map(|(s, _)| s.as_str()).collect();
            if text.contains(['{', '}', '<', '>']) {
                return None;
            }
            if !text.trim().is_empty() {
                lines.push(merged);
            }
        }
        (!lines.is_empty()).then_some(lines)
    }

    fn passive_lines(&self, id: &str) -> Option<Vec<Vec<(String, Tone)>>> {
        let text = self.passive_stats(id)?;
        Some(
            text.split('　')
                .map(|part| {
                    let at = part
                        .find(|c: char| c == '+' || c == '-' || c.is_ascii_digit())
                        .unwrap_or(part.len());
                    let (label, figure) = part.split_at(at);
                    let v: f32 = figure
                        .trim_start_matches('+')
                        .trim_end_matches('%')
                        .parse()
                        .unwrap_or(0.);
                    let tone = if figure.is_empty() {
                        Tone::Good
                    } else if worse(label, v) {
                        Tone::Bad
                    } else {
                        Tone::Good
                    };
                    let mut line = vec![(label.to_owned(), Tone::Plain)];
                    if figure.is_empty() {
                        line[0].1 = tone;
                    } else {
                        line.push((figure.to_owned(), tone));
                    }
                    line
                })
                .collect(),
        )
    }

    /// A template may point to a different, non-selectable group effect.
    /// Resolve the exact row and slot, never the nearest matching value.
    pub fn skill_description(&self, id: &str, passive: bool) -> Option<String> {
        if passive && !self.learn.passives.contains(id) {
            return None;
        }
        let Some(template) = self.effect_template(id, passive) else {
            return if passive {
                self.passive_stats(id)
            } else {
                None
            };
        };
        let mut rest = template.as_ref();
        let mut text = String::with_capacity(rest.len());
        while let Some((plain, tag)) = rest.split_once('<') {
            text.push_str(plain);
            let (tag, after) = tag.split_once('>')?;
            rest = after;
            match tag {
                "/" | "Status_Up" | "NumBlue_13" | "NumRed_13" => (),
                "uiCommon id=|COMMON_WORK_SUITABILITY_MonsterFarm|/" => text.push_str("牧場"),
                "uiCommon id=|COMMON_WORK_SUITABILITY_PALDEX|/" => text.push_str("作業適性"),
                _ => {
                    let key = tag.strip_prefix("characterName id=|")?.strip_suffix("|/")?;
                    text.push_str(&self.assets.character(key, None)?);
                }
            }
        }
        text.push_str(rest);
        if passive && text.contains('{') {
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some((prefix, after)) = rest.split_once('{') {
                out.push_str(prefix);
                let (token, tail) = after.split_once('}')?;
                rest = tail;
                let (row, number) = if let Some(group) = token.strip_prefix("Group_") {
                    group.rsplit_once("_EffectValue")?
                } else {
                    (id, token.strip_prefix("EffectValue")?)
                };
                let index = number.parse::<usize>().ok()?.checked_sub(1)?;
                let v = self
                    .learn
                    .passive_values
                    .get(row)?
                    .get(index)?
                    .as_ref()?
                    .amount?;
                let n = if out.ends_with(['+', '-']) || out.ends_with("延長") {
                    v.abs()
                } else {
                    v
                };
                out.push_str(&n.to_string());
            }
            out.push_str(rest);
            text = out;
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty() && !text.contains(['{', '}', '<', '>'])).then_some(text)
    }

    /// The power the game shows for a move.
    pub fn skill_power(&self, id: &str) -> Option<i64> {
        self.learn.action_info.get(id)?.display_power.map(i64::from)
    }

    /// DisplayPower, element and CoolTime from the enabled cooked row.
    pub fn skill_info(&self, id: &str) -> Option<String> {
        let info = self.learn.action_info.get(id)?;
        let element = [
            "属性なし",
            "無",
            "炎",
            "水",
            "草",
            "雷",
            "氷",
            "地",
            "闇",
            "竜",
        ]
        .get(info.element as usize)?;
        let power = info
            .display_power
            .map_or_else(|| "—".to_owned(), |v| v.to_string());
        let cooldown = info
            .cooldown
            .map_or_else(|| "—".to_owned(), |v| format!("{v} 秒"));
        Some(format!("{element}　威力 {power}　CT {cooldown}"))
    }

    /// Wild species whose lucky form may appear with move `id`.
    pub(crate) fn lucky_move_species(&self, id: &str) -> Vec<&str> {
        let l = &self.learn;
        l.eggs
            .iter()
            .filter(|(_, v)| v.contains(id))
            .filter_map(|(k, _)| k.strip_prefix("boss_"))
            .filter(|k| l.wild.contains(*k))
            .collect()
    }

    pub(super) fn inheritance(
        &self,
        key: &str,
        id: &str,
        passive: bool,
    ) -> Option<(String, Vec<RouteStep>)> {
        if !self.recipes.self_pair(key) {
            return None;
        }
        let entry = (key.to_owned(), id.to_owned(), passive);
        let mut cache = self.routes.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(route) = cache.get(&entry) {
            return route.clone();
        }
        let l = &self.learn;
        let route = if passive {
            let lucky = if l.rare_passives.contains(id) {
                self.recipes
                    .route(key, l.wild.iter().map(String::as_str))
                    .map(|v| (format!("希少個体から {}", self.recipes.route_text(&v)), v))
            } else {
                None
            };
            // Passives only a mutation gives start on a mutation-born Pal.
            let mutant = if l.mutation_passives.contains(id) {
                self.recipes
                    .route(key, self.hatch.mutation_species().into_iter())
                    .map(|v| {
                        (
                            format!("突然変異の個体から {}", self.recipes.route_text(&v)),
                            v,
                        )
                    })
            } else {
                None
            };
            lucky.or(mutant).or_else(|| {
                self.recipes
                    .route(
                        key,
                        l.fixed
                            .iter()
                            .filter(|(_, v)| includes(v, id))
                            .map(|(k, _)| k.as_str()),
                    )
                    .map(|v| (self.recipes.route_text(&v), v))
            })
        } else {
            self.recipes
                .route(
                    key,
                    l.levels
                        .iter()
                        .filter(|(_, v)| v.iter().any(|(lv, s)| *lv <= limits::LEVEL && s == id))
                        .map(|(k, _)| k.as_str()),
                )
                .map(|v| (self.recipes.route_text(&v), v))
                .or_else(|| {
                    // A lucky pal's extra move is inherited like any other.
                    self.recipes
                        .route(key, self.lucky_move_species(id).into_iter())
                        .map(|v| {
                            (
                                format!("ラッキー個体から {}", self.recipes.route_text(&v)),
                                v,
                            )
                        })
                })
        };
        cache.insert(entry, route.clone());
        route
    }

    pub(super) fn high_source(
        &self,
        raw: &str,
        level: u8,
        id: &str,
    ) -> Result<Acquisition, String> {
        let Some(required) = self.learn.high_level else {
            return Err(self.learn.high_error.as_ref().map_or_else(
                || "ハイ技の捕獲条件を本体から照合できません".into(),
                |why| format!("ハイ技の捕獲条件を本体から照合できません　{why}"),
            ));
        };
        if !includes(&self.learn.high_moves, id) {
            return Err("捕獲時に追加されるハイ技の対象外です".into());
        }
        if raw != "boss_kingwhale_otomo" || level < required {
            return Err(format!(
                "ハイ技　グランジーラ【覇】捕獲後の仲間専用（Lv.{required}）。継承・技の実不可"
            ));
        }
        Ok(Acquisition::Fixed(
            "ハイ技　グランジーラ【覇】Lv.80 捕獲時に 7 技を一括習得",
        ))
    }

    pub(super) fn high_set(&self, stats: &Stats) -> Result<(), &'static str> {
        let high = &self.learn.high_moves;
        let count = high
            .iter()
            .filter(|id| includes(&stats.learned, id) || includes(&stats.equipped, id))
            .count();
        if count > 0 && count != high.len() {
            Err("グランジーラ【覇】のハイ技は 7 技まとめて習得します")
        } else {
            Ok(())
        }
    }

    /// Apply the structural part of a skill edit to a draft. Validate the
    /// whole draft against its owner before committing. Removing an equipped
    /// slot alone never erases a learned move.
    pub fn apply_skill(
        &self,
        stats: &mut Stats,
        slot: SkillSlot,
        at: Option<usize>,
        id: Option<&str>,
    ) -> Result<()> {
        let current = slot.values(stats);
        if let Some(i) = at {
            ensure!(i < current.len(), "交換する枠を再選択してください");
        }
        let high = &self.learn.high_moves;
        let mut next = stats.clone();
        let mut pos = at.unwrap_or(current.len());
        if let Some(i) = at {
            let old = &current[i];
            if id == Some(old) {
                return Ok(());
            }
            match slot {
                SkillSlot::Passive => {
                    next.passives.remove(i);
                }
                SkillSlot::Equipped => {
                    next.equipped.remove(i);
                }
                SkillSlot::Learned => {
                    let group = includes(high, old);
                    let keep = |v: &String| {
                        if group {
                            !includes(high, v)
                        } else {
                            !v.eq_ignore_ascii_case(old)
                        }
                    };
                    pos = current[..i].iter().filter(|v| keep(v)).count();
                    next.learned.retain(keep);
                    next.equipped.retain(keep);
                }
            }
        }
        if let Some(id) = id {
            let valid = if slot == SkillSlot::Passive {
                &self.learn.passives
            } else {
                &self.learn.actions
            };
            ensure!(valid.contains(id), "本体の有効なスキルではありません");
            ensure!(!includes(slot.values(&next), id), "すでに選択済みです");
            let group = slot != SkillSlot::Passive && includes(high, id);
            match slot {
                SkillSlot::Passive => next.passives.insert(pos, id.to_owned()),
                SkillSlot::Equipped => {
                    next.equipped.insert(pos, id.to_owned());
                    if !group && !includes(&next.learned, id) {
                        next.learned.push(id.to_owned());
                    }
                }
                SkillSlot::Learned if !group => next.learned.insert(pos, id.to_owned()),
                SkillSlot::Learned => {}
            }
            if group {
                for value in high {
                    if !includes(&next.learned, value) {
                        next.learned.push(value.clone());
                    }
                }
            }
            ensure!(
                next.passives.len() <= limits::PASSIVES
                    && next.equipped.len() <= limits::EQUIPPED
                    && next.learned.len() <= limits::LEARNED,
                "空き枠がありません。先に外すか交換してください"
            );
        }
        *stats = next;
        Ok(())
    }

    /// For the existing row at its own index, show the actual source.
    /// For a new choice, simulate the exact post-edit set including any
    /// newly learned moves and the removal of the replaced slot.
    pub fn skill_choice(
        &self,
        pal: &Pal,
        stats: &Stats,
        slot: SkillSlot,
        at: Option<usize>,
        id: &str,
        mode: Mode,
    ) -> SkillChoice {
        let passive = slot == SkillSlot::Passive;
        let known = !passive
            && (includes(&stats.learned, id)
                || includes(&stats.equipped, id)
                || self.native(pal).iter().any(|(lv, v)| {
                    *lv <= stats.level.unwrap_or(1)
                        && v.eq_ignore_ascii_case(id)
                        && self.learn.actions.contains(v)
                }));
        let current = at
            .and_then(|i| slot.values(stats).get(i))
            .is_some_and(|v| v == id);
        let level = stats.level.unwrap_or(1);
        let mut result = self.source(pal, level, id, passive);
        if !passive {
            let native = self
                .native(pal)
                .iter()
                .find(|(_, skill)| skill == id)
                .map(|(n, _)| *n);
            if let Some(lv) = native {
                match &mut result {
                    Ok(text) if level < lv => text.push_str(&format!(" ／ Lv.{lv} で習得")),
                    Ok(text) if self.learn.obtainable_fruits.contains(id) => {
                        text.push_str(if self.learn.boss_fruits.contains(id) {
                            " ／ 技の実（世界樹の塔）"
                        } else {
                            " ／ 技の実"
                        });
                    }
                    Err(text) if level < lv && !text.starts_with("Lv.") => {
                        *text = format!("Lv.{lv} が必要　{text}")
                    }
                    _ => {}
                }
            }
        }
        let full = !current && result.is_ok() && at_capacity(slot, slot.values(stats).len(), at);
        if !current && slot == SkillSlot::Learned && known {
            result = Err("習得済み".to_string());
        } else if full {
            result = Err(format!(
                "{}　空き枠がありません。先に外すか交換してください",
                result.unwrap_or_default()
            ));
        } else if !current && let Ok(path) = &result {
            let mut proposed = stats.clone();
            if let Err(reason) = self
                .apply_skill(&mut proposed, slot, at, Some(id))
                .and_then(|()| self.validate(pal, &proposed, mode))
            {
                result = Err(format!("{reason}　取得経路　{path}"));
            }
        }
        let route = match self.acquire(pal, level, id, passive) {
            Ok(Acquisition::Inherited(_, steps)) if result.is_ok() => steps,
            _ => vec![],
        };
        SkillChoice {
            name: self.name(id, passive),
            id: id.to_owned(),
            route,
            full,
            valid: result.is_ok(),
            known,
            source: result.unwrap_or_else(|reason| reason),
        }
    }

    pub fn skill_choices(
        &self,
        pal: &Pal,
        stats: &Stats,
        slot: SkillSlot,
        at: Option<usize>,
        mode: Mode,
    ) -> Vec<SkillChoice> {
        let ids = if slot == SkillSlot::Passive {
            &self.learn.passives
        } else {
            &self.learn.actions
        };
        let implicit = if slot == SkillSlot::Learned {
            self.implicit_moves(pal, stats)
        } else {
            vec![]
        };
        let mut choices = ids
            .iter()
            .filter(|id| {
                !includes(slot.values(stats), id)
                    && !implicit.iter().any(|(v, _)| v.eq_ignore_ascii_case(id))
            })
            .map(|id| self.skill_choice(pal, stats, slot, at, id, mode))
            .collect::<Vec<_>>();
        let passive = slot == SkillSlot::Passive;
        choices.sort_by_cached_key(|c| {
            (
                c.name.is_empty()
                    || c.name
                        .eq_ignore_ascii_case(c.id.trim_start_matches("EPalWazaID::")),
                !c.valid,
                !c.known,
                self.skill_order(&c.id, passive),
                c.name.clone(),
            )
        });
        choices
    }

    /// The game's way of grouping skills: passives from the highest rank
    /// down, moves by element in the game's order and then by power.
    pub fn skill_order(&self, id: &str, passive: bool) -> (i32, u32) {
        if passive {
            let rank = self.learn.passive_ranks.get(id).copied().unwrap_or(0);
            (-i32::from(rank), 0)
        } else {
            self.learn.action_info.get(id).map_or((99, 0), |a| {
                (i32::from(a.element), a.display_power.unwrap_or(0))
            })
        }
    }

    /// Paldeck order: the number, then its letter (No.012, No.012B). Forms
    /// without a number of their own sit with their base species; humans
    /// and others come last.
    pub fn dex_order(&self, id: &str) -> (u32, String) {
        let find = |key: &str| {
            self.learn
                .growth
                .get(&key.to_ascii_lowercase())
                .filter(|g| g.zukan > 0)
                .map(|g| (g.zukan, g.zukan_suffix.clone()))
        };
        find(id)
            .or_else(|| self.assets.species_id(id).and_then(|s| find(&s)))
            .unwrap_or((u32::MAX, String::new()))
    }
}

/// How an effect figure reads for the pal that has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Bad,
}

/// A wording that worsens, or a figure that lowers something whose
/// lowering is not a benefit (consumption and cooldowns are).
fn worse(line: &str, value: f32) -> bool {
    ["悪化", "延長", "減りやすい", "増えやすい"]
        .iter()
        .any(|w| line.contains(w))
        || (value < 0.
            && !["消費", "短縮", "クールタイム"]
                .iter()
                .any(|w| line.contains(w)))
}

#[cfg(test)]
#[test]
fn replacing_a_full_slot_does_not_add_one() {
    for (slot, limit) in [
        (SkillSlot::Passive, 4),
        (SkillSlot::Equipped, 3),
        (SkillSlot::Learned, 4096),
    ] {
        assert!(!at_capacity(slot, limit - 1, None));
        assert!(at_capacity(slot, limit, None));
        assert!(!at_capacity(slot, limit, Some(0)));
    }
}
