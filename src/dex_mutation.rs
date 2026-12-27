//! Which Pals a breeding mutation gives, as the game draws it. From the
//! parents' breeding ranks it aims at a rank (see
//! [`reference::mutation_target`]) plus a random step, and the child is the
//! species whose rank is nearest, among every species that is neither a
//! boss form nor kept out of rank breeding; at equal distance the higher
//! duplicate priority wins, then the earlier row. In the 古代文明の配合器 a
//! child of a low enough rank is, at the special rate, replaced by the boss
//! form of a species drawn from all of them.
use super::{Pairing, Traits, reference};
use reference::MutationRules;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A species a mutation can land on.
struct Rung {
    id: String,
    rank: i32,
    priority: f64,
}

#[derive(Default)]
pub struct Mutation {
    /// Species a mutation can land on, in the game's row order.
    ladder: Vec<Rung>,
    /// Pals that can be parents, lowercase, with their rank.
    parents: Vec<(String, i32)>,
    /// Every pair of parents that can breed, as indexes into `parents`.
    couples: Vec<(u16, u16)>,
    /// Species a special mutation draws from, lowercase, with their weight.
    special: Vec<(String, u32)>,
    /// The nearest species to each target rank from 0, worked out once.
    near: Vec<Option<u16>>,
    pub rules: MutationRules,
}

/// A Pal a pair can give by mutation, with its share of the mutations.
pub struct Outcome<'a> {
    pub id: &'a str,
    pub rank: f64,
    pub share: f64,
    /// Whether a special mutation can replace it.
    pub special: bool,
}

/// A pair of parents whose mutation can give a chosen Pal.
pub struct Couple<'a> {
    pub a: &'a str,
    pub b: &'a str,
    pub share: f64,
}

/// Both routes can yield the same species. Only replaceable outcomes
/// feed the second draw, whose weights are conditional on replacement.
fn combined_share(direct: f64, replaced: bool, pool: f64, rate: f64, weight: f64) -> f64 {
    let retained = if replaced { 1. - rate } else { 1. };
    direct * retained + pool * rate * weight
}

impl Mutation {
    /// From the breeding recipes and each species' parameters. Parents are
    /// the Pals in rank breeding; the collaboration group breeds apart and
    /// takes no part.
    pub fn new(pairs: &[Pairing], traits: &HashMap<String, Traits>) -> Self {
        Self::from_pairs(pairs.iter().map(|p| (p.a.as_str(), p.b.as_str())), traits)
    }

    fn from_pairs<'a>(
        pairs: impl Iterator<Item = (&'a str, &'a str)>,
        traits: &HashMap<String, Traits>,
    ) -> Self {
        let rank = |id: &str| {
            traits
                .get(id)
                .map(|t| t.rank)
                .filter(|&r| r > 0. && r != 9999. && r != 3100.)
        };
        let mut index = BTreeMap::new();
        let mut couples = BTreeSet::new();
        for (pa, pb) in pairs {
            let (Some(_), Some(_)) = (rank(pa), rank(pb)) else {
                continue;
            };
            let mut at = |id: &str| {
                let n = index.len();
                *index.entry(id.to_owned()).or_insert(n) as u16
            };
            let (a, b) = (at(pa), at(pb));
            couples.insert((a.min(b), a.max(b)));
        }
        let mut parents = vec![(String::new(), 0); index.len()];
        for (id, i) in index {
            let r = rank(&id).unwrap_or_default() as i32;
            parents[i] = (id, r);
        }
        let mut rows: Vec<(&String, &Traits)> = traits
            .iter()
            .filter(|(_, t)| !t.boss && !t.ignore)
            .collect();
        rows.sort_by_key(|(_, t)| t.order);
        let ladder = rows
            .iter()
            .map(|(id, t)| Rung {
                id: (*id).clone(),
                rank: t.rank as i32,
                priority: t.priority,
            })
            .collect();
        let mut m = Self {
            ladder,
            parents,
            couples: couples.into_iter().collect(),
            special: vec![],
            near: vec![],
            rules: MutationRules::default(),
        };
        m.set_rules(MutationRules::default());
        m
    }

    /// Use the rules the game's settings give, and draw special mutations
    /// as they say: weight 1 for every species of rank above 0, raised to
    /// an extra candidate's weight.
    pub fn set_rules(&mut self, rules: MutationRules) {
        let mut special: Vec<(String, u32)> = self
            .ladder
            .iter()
            .filter(|r| r.rank > 0)
            .map(|r| (r.id.clone(), 1))
            .collect();
        for (id, w) in &rules.extra {
            let id = id.to_ascii_lowercase();
            match special.iter_mut().find(|(s, _)| *s == id) {
                Some(s) => s.1 = s.1.max(*w),
                None => special.push((id, *w)),
            }
        }
        self.special = special;
        self.rules = rules;
        // Above the highest species rank the nearest species stays the same.
        // Saturate all three lookups at this endpoint, including the reverse
        // lookup when the settings raise the target above both parents.
        let top = self.ladder.iter().map(|r| r.rank).max().unwrap_or(1).max(1);
        let limit = self
            .couples
            .iter()
            .map(|&(x, y)| {
                let (base, span) = reference::mutation_target(
                    &self.rules,
                    self.parents[x as usize].1,
                    self.parents[y as usize].1,
                );
                base.saturating_add_unsigned(span - 1)
            })
            .max()
            .unwrap_or(1)
            .clamp(1, top);
        self.near = (0..=limit)
            .map(|t| self.search(t).map(|i| i as u16))
            .collect();
    }

    fn rank_of(&self, id: &str) -> Option<i32> {
        self.parents.iter().find(|(p, _)| p == id).map(|p| p.1)
    }

    /// The species nearest a target rank.
    fn nearest(&self, target: i32) -> Option<usize> {
        match usize::try_from(target).ok().and_then(|t| self.near.get(t)) {
            Some(&hit) => hit.map(usize::from),
            None => self.search(target),
        }
    }

    /// The species nearest a target rank, looked for one by one.
    fn search(&self, target: i32) -> Option<usize> {
        let mut best: Option<(usize, i32, f64)> = None;
        for (i, r) in self.ladder.iter().enumerate() {
            let d = (r.rank - target).abs();
            if best.is_none_or(|(_, bd, bp)| d < bd || (d == bd && r.priority > bp)) {
                best = Some((i, d, r.priority));
            }
        }
        best.map(|b| b.0)
    }

    /// Each species a mutation of ranks `a` and `b` gives, by ladder index,
    /// with its share of the mutations.
    fn draw(&self, a: i32, b: i32, steps: &mut HashMap<u32, Vec<u32>>) -> Vec<(usize, f64)> {
        let (base, span) = reference::mutation_target(&self.rules, a, b);
        let counts = steps
            .entry(span)
            .or_insert_with(|| reference::mutation_steps(span));
        let mut out: Vec<(usize, f64)> = vec![];
        for (r, &c) in counts.iter().enumerate() {
            let Some(i) = self.nearest((base + r as i32).max(1)) else {
                continue;
            };
            let share = f64::from(c) / 32768.;
            match out.iter_mut().find(|o| o.0 == i) {
                Some(o) => o.1 += share,
                None => out.push((i, share)),
            }
        }
        out
    }

    /// Whether a special mutation can take the place of `id`.
    pub fn replaceable(&self, id: &str) -> bool {
        self.ladder
            .iter()
            .any(|r| r.id == id && r.rank <= self.rules.special_threshold)
    }

    /// Eligibility for the rank draw alone. Use couples_at for reachability.
    pub fn eligible_for_rank(&self, id: &str) -> bool {
        self.ladder.iter().any(|r| r.id == id)
    }

    /// Every species some pair's mutation lands on, with its rank: each
    /// pair covers one run of target ranks, and every step of a run has
    /// some of the 32768 draws.
    pub fn reachable(&self) -> Vec<(&str, i32)> {
        let mut cover = vec![0i32; self.near.len() + 1];
        for &(a, b) in &self.couples {
            let (a, b) = (self.parents[a as usize].1, self.parents[b as usize].1);
            let (base, span) = reference::mutation_target(&self.rules, a, b);
            let from = (base.max(1) as usize).min(self.near.len() - 1);
            let to = (base.saturating_add_unsigned(span).max(2) as usize).min(self.near.len());
            let last = cover.len() - 1;
            if from < last {
                cover[from] += 1;
                cover[to.min(last)] -= 1;
            }
        }
        let mut hit = BTreeSet::new();
        let mut on = 0;
        for (t, c) in cover.iter().enumerate().take(self.near.len()) {
            on += c;
            if on > 0
                && let Some(Some(i)) = self.near.get(t)
            {
                hit.insert(*i as usize);
            }
        }
        hit.into_iter()
            .map(|i| (self.ladder[i].id.as_str(), self.ladder[i].rank))
            .collect()
    }

    /// What a mutation of parents `a` and `b` can give, most likely first.
    pub fn outcomes(&self, a: &str, b: &str) -> Vec<Outcome<'_>> {
        self.outcomes_at(a, b, false)
    }

    pub fn outcomes_at(&self, a: &str, b: &str, ancient: bool) -> Vec<Outcome<'_>> {
        let (Some(x), Some(y)) = (self.rank_of(a), self.rank_of(b)) else {
            return vec![];
        };
        let mut out: Vec<Outcome> = self
            .draw(x, y, &mut HashMap::new())
            .into_iter()
            .map(|(i, share)| {
                let r = &self.ladder[i];
                Outcome {
                    id: &r.id,
                    rank: f64::from(r.rank),
                    share,
                    special: r.rank <= self.rules.special_threshold,
                }
            })
            .collect();
        if ancient && out.iter().any(|o| o.special) {
            let pool = out.iter().filter(|o| o.special).map(|o| o.share).sum();
            let weights: HashMap<_, _> = self.special_draw().into_iter().collect();
            let direct: BTreeSet<_> = out.iter().map(|o| o.id).collect();
            for r in &self.ladder {
                if !direct.contains(r.id.as_str()) && weights.contains_key(r.id.as_str()) {
                    out.push(Outcome {
                        id: &r.id,
                        rank: r.rank.into(),
                        share: 0.,
                        special: r.rank <= self.rules.special_threshold,
                    });
                }
            }
            for (id, _) in &self.special {
                if !self.eligible_for_rank(id) {
                    out.push(Outcome {
                        id,
                        rank: 0.,
                        share: 0.,
                        special: false,
                    });
                }
            }
            for o in &mut out {
                o.share = combined_share(
                    o.share,
                    o.special,
                    pool,
                    self.rules.special_rate,
                    weights.get(o.id).copied().unwrap_or_default(),
                );
            }
            out.retain(|o| o.share > 0.);
        }
        out.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.rank.total_cmp(&b.rank)));
        out
    }

    /// Every pair of parents whose mutation can give `child`, most likely
    /// first.
    pub fn couples(&self, child: &str) -> Vec<Couple<'_>> {
        self.couples_at(child, false)
    }

    pub fn couples_at(&self, child: &str, ancient: bool) -> Vec<Couple<'_>> {
        let rate = if ancient { self.rules.special_rate } else { 0. };
        let weight = if ancient {
            self.special_draw()
                .into_iter()
                .find(|(id, _)| *id == child)
                .map_or(0., |(_, w)| w)
        } else {
            0.
        };
        // Nearest rank is monotone. The direct draw and the entire
        // replaceable pool each cover one interval of targets.
        let interval = |matches: &dyn Fn(&Rung) -> bool| {
            let mut hits = self
                .near
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, i)| i.is_some_and(|i| matches(&self.ladder[i as usize])))
                .map(|(t, _)| t as i32);
            let lo = hits.next()?;
            Some((lo, hits.next_back().unwrap_or(lo)))
        };
        let direct = interval(&|r| r.id == child);
        let pool = interval(&|r| r.rank <= self.rules.special_threshold);
        if direct.is_none() && (pool.is_none() || weight == 0.) {
            return vec![];
        }
        let replaced = self.replaceable(child);
        let mut sums: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut out: Vec<Couple> = self
            .couples
            .iter()
            .filter_map(|&(a, b)| {
                let (a, b) = (&self.parents[a as usize], &self.parents[b as usize]);
                let (base, span) = reference::mutation_target(&self.rules, a.1, b.1);
                let sum = sums.entry(span).or_insert_with(|| {
                    let mut acc = vec![0];
                    for c in reference::mutation_steps(span) {
                        acc.push(acc.last().unwrap_or(&0) + c);
                    }
                    acc
                });
                let fraction = |range: Option<(i32, i32)>| {
                    let Some((lo, hi)) = range else { return 0. };
                    let from = if lo == 1 {
                        0
                    } else {
                        (lo - base).clamp(0, span as i32) as usize
                    };
                    let end = if hi as usize + 1 == self.near.len() {
                        span as usize
                    } else {
                        (hi - base + 1).clamp(0, span as i32) as usize
                    };
                    f64::from(sum[end] - sum[from]) / 32768.
                };
                let share =
                    combined_share(fraction(direct), replaced, fraction(pool), rate, weight);
                (share > 0.).then_some(Couple {
                    a: &a.0,
                    b: &b.0,
                    share,
                })
            })
            .collect();
        out.sort_by(|x, y| y.share.total_cmp(&x.share));
        out
    }

    /// The species a special mutation draws from, with each one's chance
    /// of being drawn, most likely first.
    pub fn special_draw(&self) -> Vec<(&str, f64)> {
        let total: u32 = self.special.iter().map(|s| s.1).sum();
        let mut out: Vec<(&str, f64)> = self
            .special
            .iter()
            .map(|(id, w)| (id.as_str(), f64::from(*w) / f64::from(total.max(1))))
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pal(rank: f64, priority: f64, ignore: bool, order: usize) -> Traits {
        Traits {
            rarity: 1.,
            raid: false,
            boss: false,
            rank,
            priority,
            ignore,
            order,
        }
    }
    #[test]
    fn nearest_rank() {
        let traits: HashMap<String, Traits> = [
            ("a", pal(1000., 100000., false, 0)),
            ("b", pal(2000., 200000., false, 1)),
            ("c", pal(400., 40000., false, 2)),
            ("d", pal(500., 50000., false, 3)),
            ("e", pal(1300., 130000., false, 4)),
            ("f", pal(450., 45000., true, 5)),
            ("g", pal(950., 95000., false, 6)),
            ("h", pal(130., 13000., false, 7)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let ids = ["a", "b", "c", "d", "e", "f", "h"];
        let mut pairs = vec![];
        for x in ids {
            for y in ids {
                pairs.push(Pairing {
                    a: x.into(),
                    b: y.into(),
                    gender: 0,
                    special: false,
                    child: x.into(),
                });
            }
        }
        let m = Mutation::new(&pairs, &traits);
        // Ranks 1000 and 2000 aim at 901..1000: a owns 975 and up (975 is
        // as near g, whose priority is lower), g the rest.
        let o = m.outcomes("a", "b");
        let share = |id: &str| o.iter().find(|x| x.id == id).map_or(0., |x| x.share);
        assert_eq!(o.len(), 2);
        assert!((share("a") + share("g") - 1.).abs() < 1e-9);
        assert!((share("a") - 0.26).abs() < 0.001, "{}", share("a"));
        // 1000 and 1000 aim at 501..600: all d.
        assert_eq!(m.outcomes("a", "a")[0].id, "d");
        // f is kept out of rank breeding; g is never a parent but can be born.
        assert!(!m.eligible_for_rank("f"));
        assert!(m.eligible_for_rank("g"));
        assert!(m.couples("g").iter().any(|x| (x.a, x.b) == ("a", "b")));
        // A child of rank 140 or less can be replaced by a special mutation.
        assert!(m.outcomes("h", "h").iter().all(|x| x.special));
        for ancient in [false, true] {
            for &(i, j) in &m.couples {
                let (x, y) = (&m.parents[i as usize].0, &m.parents[j as usize].0);
                let all = m.outcomes_at(x, y, ancient);
                assert!((all.iter().map(|o| o.share).sum::<f64>() - 1.).abs() < 1e-12);
                for (id, _) in &m.special {
                    let forward = all.iter().find(|o| o.id == id).map_or(0., |o| o.share);
                    let reverse = m
                        .couples_at(id, ancient)
                        .into_iter()
                        .find(|c| c.a == x && c.b == y)
                        .map_or(0., |c| c.share);
                    assert!((forward - reverse).abs() < 1e-12, "{x} {y} {id}");
                }
            }
        }
        let hh = m.outcomes_at("h", "h", true);
        let share = |id: &str| hh.iter().find(|o| o.id == id).unwrap().share;
        assert!((share("h") - 0.45).abs() < 1e-12);
        assert!((share("a") - 0.05).abs() < 1e-12);
        assert!((share("chickenpal_gold") - 0.25).abs() < 1e-12);
        let draw = m.special_draw();
        assert_eq!(draw.len(), 8);
        assert!((draw.iter().map(|d| d.1).sum::<f64>() - 1.).abs() < 1e-9);
        let mut m = m;
        for scale in [0.05, 2.75] {
            let mut rules = m.rules.clone();
            rules.rank_coefficient = scale;
            m.set_rules(rules);
            let possible = m.reachable();
            for entry in m.outcomes("a", "b") {
                assert!(possible.iter().any(|(id, _)| *id == entry.id));
                let reverse = m
                    .couples(entry.id)
                    .into_iter()
                    .find(|p| p.a == "a" && p.b == "b")
                    .unwrap();
                assert!((entry.share - reverse.share).abs() < 1e-12);
            }
            assert!(
                m.outcomes_at("h", "h", true)
                    .windows(2)
                    .all(|p| p[0].share >= p[1].share)
            );
        }
    }
}
