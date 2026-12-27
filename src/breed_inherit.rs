//! Direct, owned parents only. A species route does not prove that a concrete
//! pair can supply all requested skills together.
use super::{Birth, Breeding, Game, Origin, ParentPair, Stats, World};
use std::collections::{BTreeMap, BTreeSet};

pub struct DonorSkill {
    pub id: String,
    pub passive: bool,
    pub holders: usize,
    pub unavailable: Option<&'static str>,
    donors: BTreeSet<usize>,
}

impl DonorSkill {
    pub fn carried_by(&self, index: usize) -> bool {
        self.donors.contains(&index)
    }
}

struct Group {
    fathers: Vec<usize>,
    mothers: Vec<usize>,
    first_male: bool,
}

#[derive(Default)]
pub struct InheritanceIndex {
    pub skills: Vec<DonorSkill>,
    child: String,
    groups: BTreeMap<ParentPair, Vec<Group>>,
}

impl Breeding {
    pub(crate) fn inheritance_index(
        &self,
        game: &Game,
        child: &str,
        world: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> InheritanceIndex {
        let Some(&goal) = self.keys.get(child) else {
            return InheritanceIndex::default();
        };
        let mut index = InheritanceIndex {
            child: child.to_owned(),
            ..Default::default()
        };
        let adults = self.adults(game, world, player, edits);
        let mut held = BTreeSet::new();
        let mut checked = BTreeMap::new();
        let stats = |i: usize| edits.get(&i).unwrap_or(&world.pals[i].stats);
        let mut candidates = |group: &[usize]| {
            held.extend(group.iter().copied());
            group
                .iter()
                .copied()
                .filter(|&i| {
                    *checked.entry(i).or_insert_with(|| {
                        let s = stats(i);
                        game.audit(&world.pals[i], s).issues.is_empty()
                            && s.equipped
                                .iter()
                                .all(|id| s.permits_equipped(&world.pals[i].stats, id))
                    })
                })
                .collect::<Vec<_>>()
        };
        for (pair, edge) in self.parents(child).into_iter().zip(&self.parents[goal]) {
            for (gender, fa, mo) in [(1, edge.a, edge.b), (2, edge.b, edge.a)] {
                if (edge.gender != 0 && edge.gender != gender)
                    || (edge.gender == 0 && fa == mo && gender == 2)
                    || adults[fa][0].is_empty()
                    || adults[mo][1].is_empty()
                {
                    continue;
                }
                let fathers = candidates(&adults[fa][0]);
                let mothers = candidates(&adults[mo][1]);
                if !fathers.is_empty() && !mothers.is_empty() {
                    index.groups.entry(pair.clone()).or_default().push(Group {
                        fathers,
                        mothers,
                        first_male: gender == 1,
                    });
                }
            }
        }
        // Evaluate the ordinary offspring, never the boss/lucky row on screen.
        let Some(&any) = held.first() else {
            return index;
        };
        let mut offspring = world.pals[any].clone();
        offspring.id = child.to_owned();
        offspring.npc = None;
        offspring.rare = false;
        let available: BTreeSet<_> = index
            .groups
            .values()
            .flatten()
            .flat_map(|g| g.fathers.iter().chain(&g.mothers).copied())
            .collect();
        let mut known: BTreeMap<(bool, &String), BTreeSet<usize>> = BTreeMap::new();
        for i in held {
            let s = stats(i);
            for (passive, ids) in [
                (true, &s.passives),
                (false, &s.learned),
                (false, &s.equipped),
            ] {
                for id in ids {
                    known.entry((passive, id)).or_default().insert(i);
                }
            }
        }
        for ((passive, id), mut donors) in known {
            let holders = donors.len();
            donors.retain(|i| available.contains(i));
            let rules = &game.learn;
            let unavailable = if (passive && rules.blocked_passives.contains(id))
                || (!passive
                    && (id.ends_with("_Ultra")
                        || id == "EPalWazaID::Human_Punch"
                        || rules.blocked.contains(id)))
            {
                Some("継承不可")
            } else if game.source(&offspring, 1, id, passive).is_err() {
                Some("子の取得経路が未確認")
            } else if donors.is_empty() {
                Some("親の組に要確認項目あり")
            } else {
                None
            };
            if unavailable.is_some() {
                donors.clear();
            }
            index.skills.push(DonorSkill {
                id: id.clone(),
                passive,
                holders,
                donors,
                unavailable,
            });
        }
        index
    }
}

/// Store products of compatible subsets instead of a quadratic list of pairs.
pub struct MatchingParents {
    groups: Vec<Group>,
    child: String,
    special: bool,
    count: usize,
}

impl MatchingParents {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn birth(&self, mut n: usize) -> Option<Birth> {
        for g in &self.groups {
            let size = g.fathers.len() * g.mothers.len();
            if n < size {
                return Some(Birth {
                    father: Origin::Owned(g.fathers[n / g.mothers.len()]),
                    mother: Origin::Owned(g.mothers[n % g.mothers.len()]),
                    special: self.special,
                    first_male: g.first_male,
                    child: self.child.clone(),
                    need_male: None,
                });
            }
            n -= size;
        }
        None
    }
}

impl InheritanceIndex {
    /// Ordinary cake, up to one move and four distinct passives. The move may
    /// be learned but unequipped. The caller shows when it must be equipped.
    pub fn matching(&self, pair: &ParentPair, selected: &[usize]) -> Option<MatchingParents> {
        self.matching_iv(pair, selected, &[], 0)
    }
    /// A stat must be present on one of this exact pair. This filters prospective
    /// donors, not hatch results. The IV roll is not part of skill odds.
    pub fn matching_iv(
        &self,
        pair: &ParentPair,
        selected: &[usize],
        ivs: &[[Option<u8>; 3]],
        goal: u8,
    ) -> Option<MatchingParents> {
        let source = self.groups.get(pair)?;
        if selected.len() > 5 || (selected.is_empty() && goal == 0) || goal > 100 {
            return None;
        }
        let mut moves = 0;
        for (pos, &i) in selected.iter().enumerate() {
            let skill = self.skills.get(i)?;
            if skill.unavailable.is_some() || selected[..pos].contains(&i) {
                return None;
            }
            moves += usize::from(!skill.passive);
        }
        if moves > 1 || selected.len() - moves > 4 {
            return None;
        }
        let all = (1u16 << (selected.len() + if goal > 0 { 3 } else { 0 })) - 1;
        let mask = |i: usize| {
            let stats = if goal == 0 {
                0
            } else {
                ivs.get(i).map_or(0, |a| {
                    a.iter().enumerate().fold(0u16, |n, (bit, v)| {
                        n | (u16::from(v.is_some_and(|q| q >= goal)) << (selected.len() + bit))
                    })
                })
            };
            selected.iter().enumerate().fold(stats, |n, (bit, &key)| {
                n | (u16::from(self.skills[key].carried_by(i)) << bit)
            })
        };
        let mut groups = vec![];
        let mut count = 0;
        for src in source {
            let mut subsets = BTreeMap::<u16, Vec<usize>>::new();
            for &i in &src.fathers {
                subsets.entry(mask(i)).or_default().push(i);
            }
            let moms: Vec<_> = src.mothers.iter().map(|&i| (i, mask(i))).collect();
            for (bits, fathers) in subsets {
                let mothers: Vec<_> = moms
                    .iter()
                    .filter_map(|&(i, m)| (bits | m == all).then_some(i))
                    .collect();
                if !mothers.is_empty() {
                    count += fathers.len() * mothers.len();
                    groups.push(Group {
                        fathers,
                        mothers,
                        first_male: src.first_male,
                    });
                }
            }
        }
        (count > 0).then(|| MatchingParents {
            groups,
            child: self.child.clone(),
            special: pair.special,
            count,
        })
    }
}

#[cfg(test)]
mod iv_tests {
    use super::*;
    #[test]
    fn stats_and_skills_must_come_from_the_same_two_parents() {
        let key = ParentPair {
            a: "A".into(),
            b: "B".into(),
            gender: 1,
            special: false,
        };
        let mut index = InheritanceIndex::default();
        index.groups.insert(
            key.clone(),
            vec![Group {
                fathers: vec![0, 1],
                mothers: vec![2],
                first_male: true,
            }],
        );
        index.skills.push(DonorSkill {
            id: "s".into(),
            passive: true,
            holders: 1,
            unavailable: None,
            donors: BTreeSet::from([0]),
        });
        let ivs = [
            [Some(91), None, None],
            [Some(100), None, None],
            [None, Some(100), Some(100)],
        ];
        assert_eq!(index.matching_iv(&key, &[], &ivs, 100).unwrap().count(), 1);
        assert!(index.matching_iv(&key, &[0], &ivs, 100).is_none());
        assert_eq!(index.matching_iv(&key, &[0], &ivs, 90).unwrap().count(), 1);
        assert!(index.matching_iv(&key, &[], &[], 100).is_none());
    }
}
