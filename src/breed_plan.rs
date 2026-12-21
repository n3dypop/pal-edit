//! A witness for each final pair, starting with real owned individuals.
//! Each parent is used sequentially and may be reused in later steps.
use super::{Breeding, Edge, FEMALE, Game, Location, MALE, ParentPair, Stats, World};
use std::collections::{BTreeMap, BTreeSet};

#[path = "breed_inherit.rs"]
mod inherit;
pub use inherit::{InheritanceIndex, MatchingParents};

/// Both indices are zero based. Earlier births always precede their use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Owned(usize),
    Hatched(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Birth {
    pub father: Origin,
    pub mother: Origin,
    pub special: bool,
    pub child: String,
    /// For an intermediate child only, hatch until this sex is obtained.
    pub need_male: Option<bool>,
    first_male: bool,
}

impl Birth {
    /// The two existing parents in the recipe's original a,b order.
    pub fn owned_pair(&self) -> Option<(usize, usize)> {
        match (self.father, self.mother) {
            (Origin::Owned(f), Origin::Owned(m)) => {
                Some(if self.first_male { (f, m) } else { (m, f) })
            }
            _ => None,
        }
    }
}

/// One normal cake per egg. This is a budget for this particular plan,
/// with sequential breeding and no special cake or trait effects.
#[derive(Clone, Copy, Debug)]
pub struct BreedingEstimate {
    pub minimum: usize,
    pub planned: usize,
    pub minutes: Option<usize>,
    pub average_eggs: Option<f64>,
}

impl Game {
    /// Count each listed birth once, including parents reused later. An
    /// unspecified time stays unknown. Manual retries are extra eggs across
    /// the entire route, independent of the sex-only statistical estimate.
    pub fn breeding_estimate(
        &self,
        steps: &[Birth],
        minutes_per_egg: usize,
        extra: usize,
    ) -> Option<BreedingEstimate> {
        let minimum = steps.len();
        if minimum == 0 {
            return None;
        }
        let planned = minimum.checked_add(extra)?;
        let minutes = planned.checked_mul(minutes_per_egg)?;
        let average_eggs = steps.iter().try_fold(0., |total, step| {
            let Some(male) = step.need_male else {
                return Some(total + 1.);
            };
            let ratio = self.learn.growth.get(&step.child)?.male_percent;
            if !(0..=100).contains(&ratio) {
                return None;
            }
            let success = if male { ratio } else { 100 - ratio };
            if success == 0 {
                return None;
            }
            Some(total + 100. / f64::from(success))
        });
        Some(BreedingEstimate {
            minimum,
            planned,
            minutes: (minutes_per_egg != 0).then_some(minutes),
            average_eggs,
        })
    }
}

#[derive(Clone, Copy)]
struct Cross {
    father: usize,
    mother: usize,
    special: bool,
    first_male: bool,
}

#[derive(Clone, Copy)]
enum Source {
    Owned(usize),
    Hatch(Cross),
}
type Stock = Vec<[Option<Source>; 2]>;

impl Edge {
    fn cross(self, stock: &Stock) -> Option<Cross> {
        [(1, self.a, self.b), (2, self.b, self.a)]
            .into_iter()
            .filter(|(sex, _, _)| self.gender == 0 || self.gender == *sex)
            .filter_map(|(sex, father, mother)| {
                stock[father][0]?;
                stock[mother][1]?;
                Some(Cross {
                    father,
                    mother,
                    special: self.special,
                    first_male: sex == 1,
                })
            })
            .min_by_key(|c| c.new_parents(stock))
    }
}

impl Cross {
    fn new_parents(self, stock: &Stock) -> usize {
        [stock[self.father][0], stock[self.mother][1]]
            .into_iter()
            .filter(|p| matches!(p, Some(Source::Hatch(_))))
            .count()
    }
}

impl Breeding {
    pub(super) fn adults(
        &self,
        g: &Game,
        w: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Vec<[Vec<usize>; 2]> {
        let mut stock = vec![[vec![], vec![]]; self.ids.len()];
        if player >= w.players.len() && !(player == 0 && w.global_only()) {
            return stock;
        }
        // Prefer a world record to a storage copy of that same individual.
        // Never treat such a copy as a second parent, even after a sex edit.
        let mut seen = BTreeSet::new();
        let mut indices: Vec<_> = w.pals.iter().enumerate().collect();
        indices.sort_by_key(|(_, p)| match p.location {
            Location::Dimension => 1,
            Location::Global => 2,
            _ => 0,
        });
        for (i, p) in indices {
            let held = match p.location {
                Location::Box | Location::Party | Location::Dimension => p.player == Some(player),
                Location::Camp(n) => w.owned_camp_member(player, n, p),
                Location::Global => true,
                Location::Other => false,
            };
            if !held || !seen.insert(p.selection_id()) || !p.editable || p.npc.is_some() {
                continue;
            }
            let Some(&key) = self.keys.get(&g.breeding_id(&p.id)) else {
                continue;
            };
            let sex = edits.get(&i).unwrap_or(&p.stats).training.gender.as_str();
            let col = match sex {
                MALE => 0,
                FEMALE => 1,
                _ => continue,
            };
            if self.self_pair[key] && g.can_be(p, sex) {
                stock[key][col].push(i);
            }
        }
        stock
    }

    fn stock(&self, g: &Game, w: &World, player: usize, edits: &BTreeMap<usize, Stats>) -> Stock {
        self.adults(g, w, player, edits)
            .into_iter()
            .map(|sexes| sexes.map(|indices| indices.first().copied().map(Source::Owned)))
            .collect()
    }

    pub(crate) fn plans(
        &self,
        id: &str,
        g: &Game,
        w: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Vec<(ParentPair, Vec<Birth>)> {
        let Some(&goal) = self.keys.get(id) else {
            return Vec::new();
        };
        let mut stock = self.stock(g, w, player, edits);
        // Only use the preceding layers. A same-species loop cannot create its
        // own missing parent. Never require a prior birth of the target itself.
        loop {
            let mut next = vec![];
            for (child, recipes) in self.parents.iter().enumerate() {
                // self_pair checks both sexes are possible in the game data.
                if child == goal
                    || !self.self_pair[child]
                    || stock[child].iter().all(Option::is_some)
                {
                    continue;
                }
                if let Some(c) = recipes
                    .iter()
                    .filter_map(|e| e.cross(&stock))
                    .min_by_key(|c| c.new_parents(&stock))
                {
                    next.push((child, c));
                }
            }
            if next.is_empty() {
                break;
            }
            for (child, c) in next {
                for slot in &mut stock[child] {
                    slot.get_or_insert(Source::Hatch(c));
                }
            }
        }
        self.parents(id)
            .into_iter()
            .zip(&self.parents[goal])
            .map(|(pair, edge)| {
                let mut route = Route {
                    graph: self,
                    stock: &stock,
                    used: BTreeMap::new(),
                    steps: vec![],
                };
                if let Some(c) = edge.cross(&stock) {
                    route.birth(c, goal, None);
                }
                (pair, route.steps)
            })
            .collect()
    }
}

struct Route<'a> {
    graph: &'a Breeding,
    stock: &'a Stock,
    used: BTreeMap<(usize, usize), Origin>,
    steps: Vec<Birth>,
}

impl Route<'_> {
    fn parent(&mut self, key: usize, sex: usize) -> Origin {
        if let Some(&origin) = self.used.get(&(key, sex)) {
            return origin;
        }
        let origin = match self.stock[key][sex].expect("cross requires both parents") {
            Source::Owned(i) => Origin::Owned(i),
            Source::Hatch(c) => self.birth(c, key, Some(sex == 0)),
        };
        self.used.insert((key, sex), origin);
        origin
    }
    fn birth(&mut self, c: Cross, child: usize, need_male: Option<bool>) -> Origin {
        let father = self.parent(c.father, 0);
        let mother = self.parent(c.mother, 1);
        let index = self.steps.len();
        self.steps.push(Birth {
            father,
            mother,
            special: c.special,
            first_male: c.first_male,
            child: self.graph.ids[child].clone(),
            need_male,
        });
        Origin::Hatched(index)
    }
}

impl ParentPair {
    pub fn owned(
        &self,
        g: &Game,
        w: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Option<(usize, usize)> {
        g.owned_pair(self, w, player, edits)
    }
}

impl Breeding {
    pub(crate) fn owned_pair(
        &self,
        pair: &ParentPair,
        g: &Game,
        w: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Option<(usize, usize)> {
        let stock = self.stock(g, w, player, edits);
        let edge = Edge {
            a: *self.keys.get(&pair.a.to_ascii_lowercase())?,
            b: *self.keys.get(&pair.b.to_ascii_lowercase())?,
            gender: pair.gender,
            special: pair.special,
        };
        let c = edge.cross(&stock)?;
        let (Some(Source::Owned(f)), Some(Source::Owned(m))) =
            (stock[c.father][0], stock[c.mother][1])
        else {
            return None;
        };
        Some(if c.first_male { (f, m) } else { (m, f) })
    }
}
