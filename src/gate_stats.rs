//! The four values of the game's status screen and what makes them up, in
//! the order the game applies them. The level-scaled value takes the talent
//! and the condensed stars; trust and awakening raise the species value
//! before that scaling; Pal Souls and passive skills multiply the result.
//! A temporary meal effect is not in the save and is left out.
use super::Game;
use crate::gate::limits;
use crate::save::{Pal, Stats};

/// CalcShotAttack and its HP and defense counterparts. Preserve the
/// game's single-precision intermediates and the cut before condensation.
pub(crate) fn scaled_stat(
    index: usize,
    species: f32,
    iv: u8,
    level: u8,
    n: impl Fn(&str) -> f32,
) -> f32 {
    let talent = 1. + f32::from(iv) * n("StatusCalculate_Talent_PerAdd");
    let (base, factor, offset) = match index {
        0 => (
            talent * species + n("StatusCalculate_TribePlus_HP"),
            n("StatusCalculate_LevelMultiply_HP"),
            n("StatusCalculate_ConstPlus_HP"),
        ),
        1 => (
            talent * species,
            n("StatusCalculate_LevelMultiply_Attack"),
            n("StatusCalculate_ConstPlus_Attack"),
        ),
        2 => (
            talent * species,
            n("StatusCalculate_LevelMultiply_Defense"),
            n("StatusCalculate_ConstPlus_Defense"),
        ),
        _ => unreachable!(),
    };
    (base * (f32::from(level) * factor) + offset).trunc()
}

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

// Assign each passive its effect on the unmodified base, even when
// positive and negative rates cancel. Only the last absorbs rounding.
fn append_effects(parts: &mut Vec<StatPart>, now: f32, total: f32, list: Vec<(String, f32)>) {
    let mut remaining = total.round() as i64 - now.round() as i64;
    let count = list.len();
    for (i, (label, rate)) in list.into_iter().enumerate() {
        let change = if i + 1 == count {
            remaining
        } else {
            (now * rate * 0.01).round() as i64
        };
        remaining -= change;
        parts.push(StatPart {
            label,
            percent: Some(rate),
            change,
        });
    }
}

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
        if !(1..=limits::LEVEL).contains(&level) || !(1..=limits::RANK).contains(&t.rank) {
            return None;
        }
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
                        change: (next.round() - now.round()) as i64,
                    });
                    now = next;
                }
                let list = passives(kind);
                let pct: f32 = list.iter().map(|(_, v)| v).sum();
                let next = cut(now * (1. + pct * 0.01)).max(0.);
                append_effects(parts, now, next, list);
                next
            };
        let per_soul = [
            n("AddMaxHPPerHPRank"),
            n("AddAttackPerAttackRank"),
            n("AddDefencePerDefenceRank"),
            n("AddWorkSpeedPerWorkSpeedRank"),
        ];
        let mut out: Vec<StatSheet> = Vec::with_capacity(4);
        for (i, name) in STAT_NAMES.iter().copied().enumerate().take(3) {
            // Growth stats: HP, melee, ranged (the shown attack), defense.
            let species = growth.stats[[0, 2, 3][i]] as f32;
            if species <= 0. || s.iv[i].is_some_and(|v| v > limits::IV) || t.souls[i] > limits::SOUL
            {
                return None;
            }
            let iv = s.iv[i].unwrap_or(0);
            let bonus = growth.friend[i] * trust;
            let awake = if t.awakened {
                n("AwakeningStatusMultiply")
            } else {
                1.
            };
            // The level-scaled value is cut to whole points first, then the
            // stars multiply it and are cut again (the game's
            // CalcShotAttack and its HP and defense twins).
            let scaled = |v: f32, iv| scaled_stat(i, v, iv, level, n);
            let starred = |v: f32| (v * stars).trunc();
            let a0 = scaled(species, 0);
            let a1 = scaled(species, iv);
            let a2 = starred(a1);
            let a3 = starred(scaled(species + bonus, iv));
            let a4 = starred(scaled(species * awake + bonus, iv));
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
        if t.souls[3] > limits::SOUL {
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

#[cfg(test)]
mod scaling_tests {
    use super::scaled_stat;

    #[test]
    fn single_precision_truncates_below_the_integer_boundary() {
        let n = |k: &str| crate::assets::baseline(k) as f32;
        // The level-scaled product is just below 702 in binary32.
        assert_eq!(scaled_stat(1, 90., 100, 80, n), 801.);
        assert_eq!(scaled_stat(2, 90., 100, 80, n), 751.);
    }

    #[test]
    fn level_factor_is_rounded_before_scaling_the_species() {
        let n = |k: &str| crate::assets::baseline(k) as f32;
        for level in [1u8, 7, 25, 40, 77, 80] {
            for iv in [0, 10, 65, 100] {
                for v in 1..=300 {
                    let coeff = 1.0_f32 + f32::from(iv) * 0.003;
                    let scaled = (coeff * v as f32) * (f32::from(level) * 0.075);
                    assert_eq!(
                        scaled_stat(1, v as f32, iv, level, n),
                        (scaled + 100.).trunc()
                    );
                    assert_eq!(
                        scaled_stat(2, v as f32, iv, level, n),
                        (scaled + 50.).trunc()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;
    #[test]
    fn opposing_rates_keep_their_signs_and_the_displayed_total() {
        for rates in [vec![20., -20.], vec![20., -10., -10.], vec![20., -19.9999]] {
            let mut parts = vec![];
            append_effects(
                &mut parts,
                100.,
                100.,
                rates.iter().map(|v| (String::new(), *v)).collect(),
            );
            assert_eq!(parts[0].change, 20);
            assert!(parts[1..].iter().all(|p| p.change < 0));
            assert_eq!(parts.iter().map(|p| p.change).sum::<i64>(), 0);
        }
        for (total, delta) in [(120.4, 20), (120.5, 21), (120.6, 21)] {
            let mut parts = vec![];
            append_effects(&mut parts, 100., total, vec![(String::new(), 20.)]);
            assert_eq!(parts[0].change, delta);
        }
    }
}
