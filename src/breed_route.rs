//! Carry one passive or move from where it first appears to a target
//! species. Each step is a birth with a carrier of the skill as one parent;
//! whether the egg actually inherits it is a lottery, so a step may need
//! several eggs. Species with a fixed passive pass it to every child of
//! their own species, which is how a passive found only on a raid or
//! legendary Pal reaches others.
use super::{Breeding, Edge};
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
    pub route: Option<SkillRoute>,
    pub problem: Option<String>,
}

impl Breeding {
    /// Shortest chain from a seed species to `target`. Among equally short
    /// chains an owned carrier wins. Partners prefer owned species, then
    /// species that spawn in the wild.
    fn carry(
        &self,
        target: &str,
        seeds: &[(usize, Option<usize>)],
        owned: &[[bool; 2]],
        wild: &[bool],
    ) -> Option<SkillRoute> {
        let &goal = self.keys.get(target)?;
        if let Some(&(_, pal)) = seeds
            .iter()
            .filter(|(k, _)| *k == goal)
            .min_by_key(|(_, p)| p.is_none())
        {
            return Some(SkillRoute {
                start: self.ids[goal].clone(),
                owned: pal,
                steps: vec![],
            });
        }
        let mut via: Vec<Option<usize>> = vec![None; self.ids.len()];
        let mut depth = vec![usize::MAX; self.ids.len()];
        depth[goal] = 0;
        let mut work = VecDeque::from([goal]);
        while let Some(child) = work.pop_front() {
            for e in &self.parents[child] {
                for carrier in [e.a, e.b] {
                    if depth[carrier] != usize::MAX {
                        continue;
                    }
                    depth[carrier] = depth[child] + 1;
                    via[carrier] = Some(child);
                    work.push_back(carrier);
                }
            }
        }
        let &(start, pal) = seeds
            .iter()
            .filter(|(k, _)| depth[*k] != usize::MAX)
            .min_by_key(|(k, p)| (depth[*k], p.is_none()))?;
        let mut steps = vec![];
        let mut carrier = start;
        while let Some(child) = via[carrier] {
            let edge = self.parents[child]
                .iter()
                .filter(|e| e.a == carrier || e.b == carrier)
                .max_by_key(|e| {
                    let partner = if e.a == carrier { e.b } else { e.a };
                    (self.partner_owned(e, carrier, owned), wild[partner])
                })?;
            let partner = if edge.a == carrier { edge.b } else { edge.a };
            let carrier_male = match (edge.gender, edge.a == carrier) {
                (0, _) => None,
                (g, first) => Some((g == 1) == first),
            };
            steps.push(RouteStep {
                carrier: self.ids[carrier].clone(),
                carrier_male,
                partner: self.ids[partner].clone(),
                partner_owned: self.partner_owned(edge, carrier, owned),
                special: edge.special,
                child: self.ids[child].clone(),
            });
            if child == goal {
                break;
            }
            carrier = child;
        }
        Some(SkillRoute {
            start: self.ids[start].clone(),
            owned: pal,
            steps,
        })
    }

    fn partner_owned(&self, e: &Edge, carrier: usize, owned: &[[bool; 2]]) -> bool {
        let partner = if e.a == carrier { e.b } else { e.a };
        let Some(sexes) = owned.get(partner) else {
            return false;
        };
        match (e.gender, e.a == carrier) {
            // The partner is the second parent: its sex is the opposite of
            // the first parent's required sex.
            (1, true) | (2, false) => sexes[1],
            (2, true) | (1, false) => sexes[0],
            _ => sexes[0] || sexes[1],
        }
    }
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
                let mut plan = self.skill_origin(&key, id, *passive);
                if plan.problem.is_some() {
                    return plan;
                }
                let mut seeds: Vec<(usize, Option<usize>)> = plan
                    .sources
                    .iter()
                    .filter_map(|s| r.keys.get(s).map(|&k| (k, None)))
                    .collect();
                // Owned carriers, using unsaved edits.
                if let Some((w, _, edits)) = world {
                    for (k, sexes) in adults.iter().enumerate() {
                        for &i in sexes.iter().flatten() {
                            let s = edits.get(&i).unwrap_or(&w.pals[i].stats);
                            let has = if *passive {
                                s.passives.contains(id)
                            } else {
                                s.learned.contains(id) || s.equipped.contains(id)
                            };
                            if has {
                                seeds.push((k, Some(i)));
                            }
                        }
                    }
                }
                plan.route = r.carry(&key, &seeds, &owned, &wild);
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

    fn skill_origin(&self, key: &str, id: &str, passive: bool) -> SkillPlan {
        let l = &self.learn;
        let r = &self.recipes;
        let mut plan = SkillPlan {
            id: id.to_owned(),
            passive,
            direct: None,
            origin: None,
            sources: vec![],
            route: None,
            problem: None,
        };
        let breedable = |k: &String| r.keys.get(k).is_some_and(|&i| r.self_pair[i]);
        if passive {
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
                .map(|(k, _)| self.breeding_id(k))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if fixed.iter().any(|k| k == key) {
                plan.direct = Some("この種族の固定パッシブ（生まれつき）".into());
            } else if l.surgery.contains(id) {
                plan.direct = Some("手術台で付与できます".into());
            } else if l.random_passives.contains(id) {
                plan.direct = Some("通常の抽選で付くことがあります（捕獲・孵化）".into());
            }
            if l.rare_passives.contains(id) {
                plan.origin = Some("野生の希少個体（ラッキー）だけに付く".into());
                plan.sources = l.wild.iter().filter(|k| breedable(k)).cloned().collect();
            } else if !fixed.is_empty() {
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
        if id.ends_with("_Ultra") || id == "EPalWazaID::Human_Punch" || l.blocked.contains(id) {
            plan.problem = Some("継承できない技です（固有技・ハイ技など）".into());
            return plan;
        }
        if let Some(lv) = l
            .levels
            .get(key)
            .and_then(|v| v.iter().find(|(_, s)| s == id))
            .map(|(lv, _)| *lv)
        {
            plan.direct = Some(format!("この種族が Lv.{lv} で習得"));
        } else if l.obtainable_fruits.contains(id) {
            plan.direct = Some(if l.boss_fruits.contains(id) {
                "技の実（世界樹の塔のクリア報酬）で覚えられます".into()
            } else if l.farm_fruits.contains(id) {
                "技の実（同じ属性の実を植えたスキルの実農園）で覚えられます".into()
            } else {
                "技の実で覚えられます".into()
            });
        }
        let mut learners: Vec<(u8, String)> = l
            .levels
            .iter()
            .filter(|(k, _)| breedable(k))
            .filter_map(|(k, v)| {
                v.iter()
                    .find(|(lv, s)| *lv <= 80 && s == id)
                    .map(|(lv, _)| (*lv, k.clone()))
            })
            .collect();
        learners.sort();
        if !learners.is_empty() {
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
