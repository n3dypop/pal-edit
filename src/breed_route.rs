//! Carry one passive or move from where it first appears to a target
//! species. Each step is a birth with a carrier of the skill as one parent;
//! whether the egg actually inherits it is a lottery, so a step may need
//! several eggs. Species with a fixed passive pass it to every child of
//! their own species, which is how a passive found only on a raid or
//! legendary Pal reaches others.
use super::{Breeding, Edge};
use crate::gate::limits;
use crate::{
    gate::Game,
    save::{Stats, World},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One birth. Sex is given only for a sex-specific recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteStep {
    pub carrier: String,
    pub carrier_male: Option<bool>,
    pub partner: String,
    /// The partner species is among the owned adults of the needed sex.
    pub partner_owned: bool,
    pub special: bool,
    pub child: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRoute {
    /// Species that first carries the skill (lowercase ID).
    pub start: String,
    /// Owned individual (world index) that already carries it.
    pub owned: Option<usize>,
    pub steps: Vec<RouteStep>,
}

#[derive(Clone, Debug)]
pub struct SkillPlan {
    pub id: String,
    pub passive: bool,
    /// The target can get it without a breeding route.
    pub direct: Option<String>,
    /// Where it first appears, when a route is needed or possible.
    pub origin: Option<String>,
    /// Species where it first appears (lowercase IDs), for display.
    pub sources: Vec<String>,
    /// How the first carrier gets the skill, independently of how a
    /// player meets the species itself.
    pub carrier: Option<&'static str>,
    pub route: Option<SkillRoute>,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Default)]
struct Start {
    source: bool,
    // First owned carrier of the skill per sex, indexed as in adults().
    adults: [Option<usize>; 2],
}

impl Edge {
    fn other(self, carrier: usize) -> usize {
        if self.a == carrier { self.b } else { self.a }
    }

    fn required_male(self, carrier: usize) -> Option<bool> {
        (self.gender != 0).then_some((self.gender == 1) == (self.a == carrier))
    }

    fn partner_owned(self, carrier: usize, male: Option<bool>, owned: &[[bool; 2]]) -> bool {
        let Some(sexes) = owned.get(self.other(carrier)) else {
            return false;
        };
        match male.or_else(|| self.required_male(carrier)) {
            Some(m) => sexes[usize::from(m)],
            None => sexes[0] || sexes[1],
        }
    }

    fn parents_for(
        self,
        carrier: usize,
        seed: Start,
        owned: &[[bool; 2]],
    ) -> Option<(Option<usize>, Option<bool>)> {
        let required = self.required_male(carrier);
        if seed.adults == [None, None] {
            return seed.source.then_some((None, required));
        }
        let adult = seed
            .adults
            .into_iter()
            .enumerate()
            .filter_map(|(sex, index)| {
                let male = sex == 0;
                Some((index?, male))
            })
            .filter(|(_, male)| required.is_none_or(|m| m == *male))
            .max_by_key(|(_, male)| self.partner_owned(carrier, Some(*male), owned));
        if let Some((index, male)) = adult {
            Some((Some(index), Some(male)))
        } else {
            seed.source.then_some((None, required))
        }
    }
}

impl Breeding {
    /// Shortest chain from a seed species to `target`. Among equally short
    /// chains an owned carrier wins. Partners prefer owned species, then
    /// species that spawn in the wild.
    fn carry(
        &self,
        target: &str,
        seeds: &[Start],
        owned: &[[bool; 2]],
        wild: &[bool],
    ) -> Option<SkillRoute> {
        let &goal = self.keys.get(target)?;
        let pal = seeds[goal].adults.into_iter().flatten().next();
        if pal.is_some() || seeds[goal].source {
            return Some(SkillRoute {
                start: self.ids[goal].clone(),
                owned: pal,
                steps: vec![],
            });
        }
        // Walk backward through possible births. Only the first pair
        // uses a concrete carrier. Evaluate its sex before collapsing all
        // routes through a species, including equal-length alternatives.
        let mut first = None;
        let mut best = None;
        let mut via: Vec<Option<usize>> = vec![None; self.ids.len()];
        let mut depth = vec![usize::MAX; self.ids.len()];
        depth[goal] = 0;
        let mut work = VecDeque::from([goal]);
        while let Some(child) = work.pop_front() {
            if best.is_some_and(|(distance, _, _, _)| distance < depth[child]) {
                break;
            }
            for e in &self.parents[child] {
                for carrier in [e.a, e.b] {
                    if let Some((pal, male)) = e.parents_for(carrier, seeds[carrier], owned) {
                        let score = (
                            depth[child],
                            pal.is_none(),
                            !e.partner_owned(carrier, male, owned),
                            !wild[e.other(carrier)],
                        );
                        if best.is_none_or(|b| score < b) {
                            best = Some(score);
                            first = Some((carrier, pal, male, child, *e));
                        }
                    }
                    if depth[carrier] != usize::MAX {
                        continue;
                    }
                    depth[carrier] = depth[child] + 1;
                    via[carrier] = Some(child);
                    work.push_back(carrier);
                }
            }
        }
        let (start, pal, mut carrier_male, mut child, mut edge) = first?;
        let mut steps = vec![];
        let mut carrier = start;
        loop {
            steps.push(RouteStep {
                carrier: self.ids[carrier].clone(),
                carrier_male: edge.required_male(carrier),
                partner: self.ids[edge.other(carrier)].clone(),
                partner_owned: edge.partner_owned(carrier, carrier_male, owned),
                special: edge.special,
                child: self.ids[child].clone(),
            });
            if child == goal {
                break;
            }
            carrier = child;
            child = via[carrier]?;
            edge = *self.parents[child]
                .iter()
                .filter(|e| e.a == carrier || e.b == carrier)
                .max_by_key(|e| {
                    (
                        e.partner_owned(carrier, None, owned),
                        wild[e.other(carrier)],
                    )
                })?;
            carrier_male = edge.required_male(carrier);
        }
        Some(SkillRoute {
            start: self.ids[start].clone(),
            owned: pal,
            steps,
        })
    }
}

fn lacks_inheritance(id: &str) -> bool {
    id.ends_with("_Ultra") || id == "EPalWazaID::Human_Punch"
}

impl Game {
    /// Plans for carrying each skill to `target`. Skill IDs are passive IDs
    /// or `EPalWazaID::` move IDs.
    pub fn skill_plans(
        &self,
        target: &str,
        skills: &[(String, bool)],
        world: Option<(&World, usize, &BTreeMap<usize, Stats>)>,
    ) -> Vec<SkillPlan> {
        let r = &self.recipes;
        let raw = target.to_ascii_lowercase();
        let key = self.breeding_id(target);
        let adults = world
            .map(|(w, player, edits)| r.adults(self, w, player, edits))
            .unwrap_or_default();
        let wild: Vec<bool> = r.ids.iter().map(|k| self.learn.wild.contains(k)).collect();
        let owned: Vec<[bool; 2]> = adults
            .iter()
            .map(|s| [!s[0].is_empty(), !s[1].is_empty()])
            .collect();
        skills
            .iter()
            .map(|(id, passive)| {
                let mut plan = self.skill_origin(&raw, &key, id, *passive);
                if plan.problem.is_some()
                    || (*passive && self.story_passive(&raw, id).is_some())
                    || (!*passive && (lacks_inheritance(id) || self.learn.blocked.contains(id)))
                {
                    return plan;
                }
                let mut seeds = vec![Start::default(); r.ids.len()];
                for species in &plan.sources {
                    if let Some(&k) = r.keys.get(species) {
                        seeds[k].source = true;
                    }
                }
                // Owned carriers, using unsaved edits.
                if let Some((w, _, edits)) = world {
                    for (k, sexes) in adults.iter().enumerate() {
                        for (sex, indices) in sexes.iter().enumerate() {
                            for &i in indices {
                                let s = edits.get(&i).unwrap_or(&w.pals[i].stats);
                                let has = if *passive {
                                    s.passives.contains(id)
                                } else {
                                    s.learned.contains(id) || s.equipped.contains(id)
                                };
                                if has {
                                    seeds[k].adults[sex] = Some(i);
                                    break;
                                }
                            }
                        }
                    }
                }
                if seeds.iter().any(|s| s.source || s.adults != [None, None]) {
                    plan.route = r.carry(&key, &seeds, &owned, &wild);
                }
                if plan.route.is_none() && plan.direct.is_none() {
                    plan.problem = Some(if r.has(&key) {
                        "出現元から目的の種族へ配合でつながりません".into()
                    } else {
                        "目的の種族は配合で生まれません".into()
                    });
                }
                plan
            })
            .collect()
    }

    fn skill_origin(&self, raw: &str, key: &str, id: &str, passive: bool) -> SkillPlan {
        let l = &self.learn;
        let r = &self.recipes;
        let mut plan = SkillPlan {
            id: id.to_owned(),
            passive,
            direct: None,
            origin: None,
            sources: vec![],
            carrier: None,
            route: None,
            problem: None,
        };
        let breedable = |k: &String| r.keys.get(k).is_some_and(|&i| r.self_pair[i]);
        let obtainable = self.acquisition().available(raw, None);
        if passive {
            if let Some(reason) = self.story_passive(raw, id) {
                plan.direct = Some(reason.into());
                return plan;
            }
            if !l.passives.contains(id) {
                plan.problem = Some("本体のパッシブ表にありません".into());
                return plan;
            }
            if l.blocked_passives.contains(id) {
                plan.problem = Some("継承できません".into());
                return plan;
            }
            let fixed: Vec<String> = l
                .fixed
                .iter()
                .filter(|(_, v)| v.iter().any(|p| p == id))
                .map(|(k, _)| k.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if fixed.iter().any(|k| k == raw) {
                plan.direct = Some("この種族の固定パッシブ（生まれつき）".into());
            } else if obtainable && l.surgery.contains(id) {
                plan.direct = Some("手術台で付与できます".into());
            } else if obtainable
                && !crate::gate::acquire::STORY_FORMS.contains(&raw)
                && l.random_passives.contains(id)
            {
                plan.direct = Some("通常の抽選で付くことがあります（捕獲・孵化）".into());
            }
            if l.mutation_passives.contains(id) {
                plan.carrier = Some("突然変異");
                plan.origin = Some("突然変異で生まれた個体".into());
                plan.sources = self
                    .hatch
                    .mutation_species()
                    .into_iter()
                    .map(str::to_owned)
                    .filter(breedable)
                    .collect();
            } else if l.rare_passives.contains(id) {
                plan.carrier = Some("ラッキー個体");
                plan.origin = Some("野生の希少個体（ラッキー）だけに付く".into());
                plan.sources = l.wild.iter().filter(|k| breedable(k)).cloned().collect();
            } else if !fixed.is_empty() {
                plan.carrier = Some("固定パッシブ");
                let usable: Vec<String> = fixed.iter().filter(|k| breedable(k)).cloned().collect();
                plan.origin = Some(if usable.is_empty() {
                    "配合できない特定の個体（ジム・クエストの仲間など）だけの固定パッシブ".into()
                } else {
                    "特定の種族だけの固定パッシブ".into()
                });
                plan.sources = usable;
            }
            if plan.direct.is_none() && plan.sources.is_empty() {
                plan.problem = Some(
                    plan.origin
                        .clone()
                        .map(|o| format!("{o}。継承できる出現元がありません"))
                        .unwrap_or_else(|| {
                            "プレイヤーが入手できる経路がありません（ボス専用など）".into()
                        }),
                );
            }
            return plan;
        }
        if !l.actions.contains(id) {
            plan.problem = Some("本体の有効な技にありません".into());
            return plan;
        }
        if id.ends_with("_Ultra") {
            match self.high_origin(raw, id) {
                Ok(how) => plan.direct = Some(how),
                Err(why) => plan.problem = Some(why),
            }
            return plan;
        }
        if let Some(lv) = l
            .levels
            .get(raw)
            .or_else(|| l.levels.get(key))
            .and_then(|v| v.iter().find(|(_, s)| s == id))
            .map(|(lv, _)| *lv)
        {
            plan.direct = Some(format!("この種族が Lv.{lv} で習得"));
        } else if obtainable && l.obtainable_fruits.contains(id) {
            plan.direct = Some(if l.boss_fruits.contains(id) {
                "技の実（世界樹の塔のクリア報酬）で覚えられます".into()
            } else if l.farm_fruits.contains(id) {
                "技の実（同じ属性の実を植えたスキルの実農園）で覚えられます".into()
            } else {
                "技の実で覚えられます".into()
            });
        }
        if lacks_inheritance(id) || l.blocked.contains(id) {
            if plan.direct.is_none() {
                plan.problem = Some("継承できない技です（固有技・ハイ技など）".into());
            }
            return plan;
        }
        let mut learners: Vec<(u8, String)> = l
            .levels
            .iter()
            .filter(|(k, _)| breedable(k))
            .filter_map(|(k, v)| {
                v.iter()
                    .find(|(lv, s)| *lv <= limits::LEVEL && s == id)
                    .map(|(lv, _)| (*lv, k.clone()))
            })
            .collect();
        learners.sort();
        if !learners.is_empty() {
            plan.carrier = Some("レベル習得");
            plan.origin = Some("レベルで覚える種族から引き継ぐ".into());
            plan.sources = learners.into_iter().map(|(_, k)| k).collect();
        } else {
            // A lucky wild pal may appear with it; equipped, it passes on.
            let mut lucky: Vec<String> = self
                .lucky_move_species(id)
                .into_iter()
                .map(str::to_owned)
                .filter(|k| breedable(k))
                .collect();
            lucky.sort();
            if !lucky.is_empty() {
                plan.origin = Some(
                    "ラッキー個体（出現時に 1 つ付く追加技）を捕まえ、装備させて引き継ぐ".into(),
                );
                plan.carrier = Some("ラッキー個体の追加技");
                plan.sources = lucky;
            }
        }
        if plan.direct.is_none() && plan.sources.is_empty() {
            plan.problem = Some(if l.eggs.values().any(|v| v.contains(id)) {
                "ラッキー個体の追加技ですが、配合できる野生の種族にありません".into()
            } else {
                "覚える種族がなく、継承できません".into()
            });
        }
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_pair_needs_opposite_sexes_and_must_match_the_recipe() {
        let mut edge = Edge {
            a: 0,
            b: 1,
            gender: 0,
            special: false,
        };
        for male in [true, false] {
            let mut stock = [[male, !male]; 2];
            let mut seed = Start::default();
            seed.adults[usize::from(!male)] = Some(10);
            assert_eq!(
                edge.parents_for(0, seed, &stock),
                Some((Some(10), Some(male)))
            );
            assert!(!edge.partner_owned(0, Some(male), &stock));
            stock[1] = [!male, male];
            assert!(edge.partner_owned(0, Some(male), &stock));
            edge.gender = if male { 2 } else { 1 };
            assert_eq!(edge.parents_for(0, seed, &stock), None);
            assert_eq!(
                edge.parents_for(1, seed, &stock),
                Some((Some(10), Some(male)))
            );
            edge.gender = 0;
        }
        let seed = Start {
            source: true,
            adults: [Some(1), Some(2)],
        };
        assert_eq!(
            edge.parents_for(0, seed, &[[true, true], [true, false]]),
            Some((Some(2), Some(false)))
        );
    }
}
