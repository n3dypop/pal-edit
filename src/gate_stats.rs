//! The four values of the game's status screen and what makes them up, in
//! the order the game applies them. The level-scaled value takes the talent
//! and the condensed stars; trust and awakening raise the species value
//! before that scaling; Pal Souls and passive skills multiply the result.
//! A temporary meal effect is not in the save and is left out.
use super::Game;
use crate::save::{Pal, Stats};

/// One step from the species value to the shown value.
#[derive(Clone, Debug, PartialEq)]
pub struct StatPart {
    pub label: String,
    /// The rate the game names (for example `+60%` for Pal Souls), if the
    /// step is a percentage rather than a flat amount.
    pub percent: Option<f32>,
    /// What the step adds to the shown value (negative when it lowers it).
    pub change: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatSheet {
    pub name: &'static str,
    /// The species value at this level, with the talent and stars, as the
    /// game's tooltip opens with.
    pub base: i64,
    pub total: i64,
    pub parts: Vec<StatPart>,
}

/// HP, attack, defense and work speed.
pub const STAT_NAMES: [&str; 4] = ["HP", "攻撃", "防御", "作業速度"];

/// Passive effect kinds (EPalPassiveSkillEffectType) on the pal itself.
const KINDS: [u16; 4] = [1, 3, 4, 6];

/// What each condensed star adds to the work speed, a constant in the
/// game's code (CalcCraftSpeed; see `dex::facts`).
pub const CRAFT_STAR: f32 = 0.1;

impl Game {
    /// The work suitability ranks the pal's passives add, in the order of
    /// `WORK_IDS` (effect kinds 182 to 194 on the pal itself). The game adds
    /// none to a kind of work the species has not.
    pub fn passive_work(&self, p: &Pal, passives: &[String]) -> [i32; crate::save::WORK_COUNT] {
        let mut out = [0; crate::save::WORK_COUNT];
        let Some(growth) = self.growth(p) else {
            return out;
        };
        for (i, id) in passives.iter().enumerate() {
            if passives[..i].contains(id) {
                continue;
            }
            for e in self
                .learn
                .passive_values
                .get(id)
                .into_iter()
                .flatten()
                .flatten()
            {
                let Some(k) = e.kind.checked_sub(182).map(usize::from) else {
                    continue;
                };
                if e.target == 1 && k < out.len() && growth.base[k] > 0 {
                    out[k] += e.amount.unwrap_or_default() as i32;
                }
            }
        }
        out
    }

    /// What the pal's Pal Souls and passives multiply every kind of work
    /// by (GetCraftSpeedBuffRate 0x1430021C0), leaving out food, hunger,
    /// sickness and camp effects, which the save does not settle.
    pub fn work_rate(&self, s: &Stats) -> f32 {
        let soul = 1.
            + f32::from(s.training.souls[3])
                * self.settings.number("AddWorkSpeedPerWorkSpeedRank") as f32;
        let mut pct = 0.;
        for (i, id) in s.passives.iter().enumerate() {
            if s.passives[..i].contains(id) {
                continue;
            }
            pct += self
                .learn
                .passive_values
                .get(id)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.target == 1 && e.kind == KINDS[3])
                .filter_map(|e| e.amount)
                .sum::<f32>();
        }
        (soul * (1. + pct * 0.01)).max(0.)
    }

    /// The pal's HP, attack, defense and work speed as the status screen
    /// shows them, with each step. None when the species or a value is
    /// outside what the game allows.
    pub fn pal_stats(&self, p: &Pal, s: &Stats) -> Option<[StatSheet; 4]> {
        let growth = self.growth(p)?;
        let t = &s.training;
        let level = s.level.unwrap_or(1);
        if !(1..=80).contains(&level) || !(1..=5).contains(&t.rank) {
            return None;
        }
        let lv = f32::from(level);
        let rank = self.trust_rank(t.friendship).max(0);
        let trust = rank as f32;
        let n = |field: &str| self.settings.number(field) as f32;
        let stars = 1. + f32::from(t.rank - 1) * n("StatusCalculate_GenkaiToppa_PerAdd");
        let passives = |kind: u16| -> Vec<(String, f32)> {
            let mut out = vec![];
            for (i, id) in s.passives.iter().enumerate() {
                if s.passives[..i].contains(id) {
                    continue;
                }
                let Some(slots) = self.learn.passive_values.get(id) else {
                    continue;
                };
                let sum: f32 = slots
                    .iter()
                    .flatten()
                    .filter(|e| e.target == 1 && e.kind == kind)
                    .filter_map(|e| e.amount)
                    .sum();
                if sum != 0. {
                    out.push((self.name(id, true), sum));
                }
            }
            out
        };
        // Pal Souls, then passives, each cut to whole points, except that
        // HP keeps its fraction after the passives (the saved full HP does)
        // and work speed is cut only once, after both (the game multiplies
        // them together).
        let percent_steps =
            |parts: &mut Vec<StatPart>, value: f32, souls: u8, per_soul: f32, kind: u16| {
                let once = kind == KINDS[3];
                // The status screen rounds work speed (RoundToInt in
                // GetCraftSpeed_withBuff 0x1430027D0).
                let cut = |v: f32| match kind {
                    1 => v,
                    _ if once => v.round(),
                    _ => v.trunc(),
                };
                let mut now = value;
                if souls > 0 {
                    let next = now * (1. + f32::from(souls) * per_soul);
                    let next = if once { next } else { next.trunc() };
                    parts.push(StatPart {
                        label: "パルソウル強化".into(),
                        percent: Some(f32::from(souls) * per_soul * 100.),
                        change: (next.trunc() - now.trunc()) as i64,
                    });
                    now = next;
                }
                let list = passives(kind);
                let pct: f32 = list.iter().map(|(_, v)| v).sum();
                let next = cut(now * (1. + pct * 0.01)).max(0.);
                // Each passive's share of the combined change, by its rate;
                // the last takes what rounding leaves, so the parts add up.
                let whole = next.trunc() - now.trunc();
                let mut given = 0.;
                for (i, (name, v)) in list.iter().enumerate() {
                    let share = if i + 1 == list.len() {
                        whole - given
                    } else {
                        (whole * v / pct).round()
                    };
                    given += share;
                    parts.push(StatPart {
                        label: name.clone(),
                        percent: Some(*v),
                        change: share.round() as i64,
                    });
                }
                next
            };
        let per_soul = [
            n("AddMaxHPPerHPRank"),
            n("AddAttackPerAttackRank"),
            n("AddDefencePerDefenceRank"),
            n("AddWorkSpeedPerWorkSpeedRank"),
        ];
        let talent_per = n("StatusCalculate_Talent_PerAdd");
        let mut out: Vec<StatSheet> = Vec::with_capacity(4);
        for (i, name) in STAT_NAMES.iter().copied().enumerate().take(3) {
            // Growth stats: HP, melee, ranged (the shown attack), defense.
            let species = growth.stats[[0, 2, 3][i]] as f32;
            if species <= 0. || s.iv[i].is_some_and(|v| v > 100) || t.souls[i] > 20 {
                return None;
            }
            let talent = 1. + f32::from(s.iv[i].unwrap_or(0)) * talent_per;
            let bonus = growth.friend[i] * trust;
            let awake = if t.awakened {
                n("AwakeningStatusMultiply")
            } else {
                1.
            };
            // The level-scaled value is cut to whole points first, then the
            // stars multiply it and are cut again (the game's
            // CalcShotAttack and its HP and defense twins).
            let scaled = |v: f32| match i {
                0 => ((v + n("StatusCalculate_TribePlus_HP"))
                    * n("StatusCalculate_LevelMultiply_HP")
                    * lv
                    + n("StatusCalculate_ConstPlus_HP"))
                .trunc(),
                1 => (v * n("StatusCalculate_LevelMultiply_Attack") * lv
                    + n("StatusCalculate_ConstPlus_Attack"))
                .trunc(),
                _ => (v * n("StatusCalculate_LevelMultiply_Defense") * lv
                    + n("StatusCalculate_ConstPlus_Defense"))
                .trunc(),
            };
            let starred = |v: f32| (v * stars).trunc();
            let a0 = scaled(species);
            let a1 = scaled(species * talent);
            let a2 = starred(a1);
            let a3 = starred(scaled((species + bonus) * talent));
            let a4 = starred(scaled((species * awake + bonus) * talent));
            let mut parts = vec![];
            for (label, change) in [
                (format!("Lv.{level} の種族値"), a0),
                ("個体値".to_owned(), a1 - a0),
                (format!("濃縮 ★{}", t.rank - 1), a2 - a1),
                (format!("信頼度 Lv.{rank}"), a3 - a2),
                ("覚醒".to_owned(), a4 - a3),
            ] {
                if change != 0. || parts.is_empty() {
                    parts.push(StatPart {
                        label,
                        percent: None,
                        change: change as i64,
                    });
                }
            }
            let total = percent_steps(&mut parts, a4, t.souls[i], per_soul[i], KINDS[i]);
            out.push(StatSheet {
                name,
                base: a2 as i64,
                total: total.round() as i64,
                parts,
            });
        }
        // Work speed: the species value with the trust bonus, scaled by the
        // species multiplier and cut, then raised 10 % a star and cut
        // (CalcCraftSpeed); Pal Souls and passives multiply that and are cut
        // once. Level does not change it.
        let craft = growth.stats[5] as f32;
        if t.souls[3] > 20 {
            return None;
        }
        let bonus = (growth.friend[3] * trust).trunc();
        let tribe = ((craft + bonus) * n("StatusCalculate_TribeMultiply_CraftSpeed")).trunc();
        let base = (tribe * (1. + CRAFT_STAR * f32::from(t.rank - 1))).trunc();
        let species = (craft * n("StatusCalculate_TribeMultiply_CraftSpeed")).trunc();
        let mut parts = vec![StatPart {
            label: "種族値".into(),
            percent: None,
            change: species as i64,
        }];
        if tribe != species {
            parts.push(StatPart {
                label: format!("信頼度 Lv.{rank}"),
                percent: None,
                change: (tribe - species) as i64,
            });
        }
        if base != tribe {
            parts.push(StatPart {
                label: format!("濃縮 ★{}", t.rank - 1),
                percent: Some(CRAFT_STAR * 100. * f32::from(t.rank - 1)),
                change: (base - tribe) as i64,
            });
        }
        let total = percent_steps(&mut parts, base, t.souls[3], per_soul[3], KINDS[3]).trunc();
        out.push(StatSheet {
            name: STAT_NAMES[3],
            base: base as i64,
            total: total as i64,
            parts,
        });
        out.try_into().ok()
    }

    /// Trust rank and the fraction of the way to the next one.
    pub fn trust_progress(&self, points: i32) -> (i32, f32) {
        let rank = self.trust_rank(points);
        let floor = self.learn.trust.get(&rank).copied().unwrap_or(points);
        match self.learn.trust.get(&(rank + 1)) {
            Some(&next) if next > floor => (
                rank,
                ((points - floor) as f32 / (next - floor) as f32).clamp(0., 1.),
            ),
            _ => (rank, 1.),
        }
    }

    /// Full stomach limit and the food icons the status screen fills.
    pub fn food(&self, p: &Pal) -> (Option<u32>, Option<u32>) {
        self.growth(p)
            .map_or((None, None), |g| (g.max_food, g.food_amount))
    }
}
