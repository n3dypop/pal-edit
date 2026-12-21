//! Build a reverse recipe graph from the same installation as the moves.
//! The binary layout below is the cooked UE 5.1 unversioned row layout.
use crate::{
    assets::Assets,
    gate::Game,
    save::{FEMALE, Location, MALE, Stats, World},
};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, VecDeque};

fn u32_at(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(offset..)
            .and_then(|b| b.first_chunk().copied())
            .context("配合表の末尾が不正です")?,
    ))
}
fn name(names: &[String], row: &[u8]) -> Result<String> {
    let key = names
        .get(u32_at(row, 0)? as usize)
        .context("配合表の名前が不明です")?;
    let n = u32_at(row, 4)?;
    Ok(if n == 0 {
        key.to_owned()
    } else {
        format!("{key}_{}", n - 1)
    }
    .to_ascii_lowercase())
}

struct Species {
    key: String,
    tribe: u16,
    rank: u32,
    priority: i32,
    special: bool,
    male: u32,
}

fn species(game: &Assets) -> Result<Vec<Species>> {
    let (names, data) = game.table("DT_PalMonsterParameter")?;
    let mut offsets = Vec::new();
    for (i, p) in data.windows(2).enumerate() {
        if p == [0x80, 0xb7] {
            offsets.push(i.checked_sub(8).context("不明な種族ヘッダ")?);
        }
    }
    ensure!(
        offsets.first() == Some(&24) && u32_at(&data, 20)? as usize == offsets.len(),
        "種族表の形式が異なります"
    );
    offsets.push(data.len() - 4);
    let mut list = vec![];
    for bounds in offsets.windows(2) {
        let r = data
            .get(bounds[0]..bounds[1])
            .filter(|r| r.len() >= 22)
            .context("種族表の行が不正です")?;
        let present = |i: usize| r[10 + i / 8] & (1 << (i % 8)) == 0;
        if present(0) || !present(4) || present(44) || present(45) || present(46) || present(90) {
            continue;
        }
        ensure!(
            r.len() >= 37 && r[22] == 1 && (5..=7).all(present) && (64..=66).all(present),
            "種族定義に未対応です"
        );
        let key = name(&names, r)?;
        ensure!(key == name(&names, &r[25..])?, "種族参照が一致しません");
        // Walk back from the tail to MaleProbability, CombiRank,
        // CombiDuplicatePriority and IgnoreCombi. Zero fields occupy no bytes.
        let width = |i| match i {
            67 | 71 | 90 => 1,
            70 => 24,
            85..=89 => 8,
            _ => 4,
        };
        let tail: usize = (64..=90).filter(|&i| present(i)).map(width).sum();
        let start = r
            .len()
            .checked_sub(tail)
            .context("配合値が欠落しています")?;
        let male = u32_at(r, start)?;
        let rank = u32_at(r, start + 4)?;
        let priority = u32_at(r, start + 8)? as i32;
        let special = present(67);
        ensure!(
            male <= 100 && (1..=9999).contains(&rank) && (!special || r[start + 12] == 1),
            "配合値が不正です"
        );
        list.push(Species {
            key,
            tribe: u16::from_le_bytes([r[23], r[24]]),
            rank,
            priority,
            special,
            male,
        });
    }
    Ok(list)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Edge {
    a: usize,
    b: usize,
    gender: u8,
    special: bool,
}

/// Character IDs are lowercase like the acquisition graph. Gender is
/// 0 for either ordering, 1 for a male first parent, 2 for a female first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParentPair {
    pub a: String,
    pub b: String,
    pub gender: u8,
    pub special: bool,
}

#[path = "breed_route.rs"]
mod carry;
#[path = "breed_odds.rs"]
pub mod odds;
#[path = "breed_plan.rs"]
mod plan;
pub use carry::{RouteStep, SkillPlan, SkillRoute};
pub use plan::{Birth, InheritanceIndex, MatchingParents, Origin};

pub(crate) struct Breeding {
    keys: BTreeMap<String, usize>,
    ids: Vec<String>,
    labels: Vec<String>,
    parents: Vec<Vec<Edge>>,
    self_pair: Vec<bool>,
}

impl Breeding {
    pub fn load(game: &Assets) -> Result<Self> {
        let pals = species(game)?;
        let count = pals.len();
        let keys: BTreeMap<_, _> = pals
            .iter()
            .enumerate()
            .map(|(i, p)| (p.key.clone(), i))
            .collect();
        let tribes: BTreeMap<_, _> = pals.iter().enumerate().map(|(i, p)| (p.tribe, i)).collect();
        ensure!(
            count == keys.len() && count == tribes.len() && (2..=512).contains(&count),
            "配合種族の重複または不足"
        );
        let (names, bytes) = game.table("DT_PalCombiUnique")?;
        let mut overrides = BTreeMap::<_, Vec<_>>::new();
        let mut unique_child = vec![false; count];
        let mut cursor = 14;
        let n = u32_at(&bytes, 10)?;
        ensure!((1..=4096).contains(&n), "特殊配合数が不正です");
        for _ in 0..n {
            let row = bytes
                .get(cursor..)
                .filter(|r| r.len() >= 23)
                .context("特殊配合表が途中で切れています")?;
            let (a, b, gender, size) = match row[8..] {
                [0x80, 0x0b, 0x0a, a, b, c, d, ..] => ([a, b], [c, d], 0, 23),
                [0, 0x0b, a, b, g @ (1 | 2), c, d, h, ..] if h == 3 - g => ([a, b], [c, d], g, 24),
                _ => anyhow::bail!("特殊配合表の性別指定が不明です"),
            };
            let parent = |v| {
                tribes
                    .get(&u16::from_le_bytes(v))
                    .copied()
                    .context("特殊配合の親が不明です")
            };
            let (a, b) = (parent(a)?, parent(b)?);
            let child = *keys
                .get(&name(&names, &row[size - 8..])?)
                .context("特殊配合の子が不明です")?;
            unique_child[child] = true;
            overrides.entry((a.min(b), a.max(b))).or_default().push((
                Edge {
                    a,
                    b,
                    gender,
                    special: true,
                },
                child,
            ));
            cursor += size;
        }
        ensure!(cursor + 4 == bytes.len(), "特殊配合表の長さが異なります");
        // Default breeding (no rank bonus) excludes every unique-table
        // child from rank matching, even if its IgnoreCombi flag is clear.
        let mut ranks = BTreeMap::new();
        for (i, p) in pals
            .iter()
            .enumerate()
            .filter(|(i, p)| !p.special && !unique_child[*i] && p.rank != 9999)
        {
            ensure!(
                ranks.insert(p.rank, i).is_none(),
                "重複する配合値に未対応です"
            );
        }
        let mut parents = vec![vec![]; count];
        let mut self_pair = vec![false; count];
        for (i, p) in pals.iter().enumerate() {
            self_pair[i] = p.rank != 9999
                && (1..100).contains(&p.male)
                && ((!p.special && !unique_child[i])
                    || overrides
                        .get(&(i, i))
                        .is_some_and(|e| e.iter().all(|(_, z)| *z == i)));
        }
        for (a, p) in pals.iter().enumerate() {
            if !self_pair[a] {
                continue;
            }
            for (b, q) in pals.iter().enumerate().skip(a) {
                if !self_pair[b] {
                    continue;
                }
                if let Some(recipes) = overrides.get(&(a, b)) {
                    for &(edge, z) in recipes {
                        // Some installations repeat an identical self-pair.
                        // Keep distinct sex-specific recipes for one pair.
                        if !parents[z].contains(&edge) {
                            parents[z].push(edge);
                        }
                    }
                    continue;
                }
                // The collaboration group is a separate recipe family.
                if p.rank == 3100 || q.rank == 3100 {
                    continue;
                }
                let edge = Edge {
                    a,
                    b,
                    gender: 0,
                    special: false,
                };
                if a == b {
                    parents[a].push(edge);
                    continue;
                }
                let target = (p.rank + q.rank).div_ceil(2);
                let low = ranks.range(..=target).next_back();
                let high = ranks.range(target..).next();
                let z = match (low, high) {
                    (Some((&l, &x)), Some((&h, &y))) if x != y => {
                        match (target - l).cmp(&(h - target)) {
                            std::cmp::Ordering::Less => x,
                            std::cmp::Ordering::Greater => y,
                            // For equal rank distances the game selects the
                            // highest CombiDuplicatePriority. Do not assume
                            // a row order for unresolved ties on other builds.
                            std::cmp::Ordering::Equal => {
                                match pals[x].priority.cmp(&pals[y].priority) {
                                    std::cmp::Ordering::Less => y,
                                    std::cmp::Ordering::Greater => x,
                                    std::cmp::Ordering::Equal => continue,
                                }
                            }
                        }
                    }
                    (Some((_, &x)), _) | (_, Some((_, &x))) => x,
                    _ => continue,
                };
                parents[z].push(edge);
            }
        }
        let labels = pals
            .iter()
            .map(|p| {
                game.character(&p.key, None)
                    .unwrap_or_else(|| p.key.clone())
            })
            .collect();
        let mut keys = keys;
        keys.retain(|_, i| pals[*i].rank != 9999);
        Ok(Self {
            parents,
            ids: pals.into_iter().map(|p| p.key).collect(),
            keys,
            labels,
            self_pair,
        })
    }

    pub fn has(&self, key: &str) -> bool {
        self.keys.contains_key(key)
    }

    pub fn parents(&self, species: &str) -> Vec<ParentPair> {
        let Some(&i) = self.keys.get(&species.to_ascii_lowercase()) else {
            return vec![];
        };
        self.parents[i]
            .iter()
            .map(|e| ParentPair {
                a: self.ids[e.a].clone(),
                b: self.ids[e.b].clone(),
                gender: e.gender,
                special: e.special,
            })
            .collect()
    }

    /// Every recipe as (first parent, second parent, gender, special, child),
    /// with lowercase character IDs.
    pub(crate) fn recipes(&self) -> Vec<(String, String, u8, bool, String)> {
        let mut out = vec![];
        for (z, edges) in self.parents.iter().enumerate() {
            for e in edges {
                out.push((
                    self.ids[e.a].clone(),
                    self.ids[e.b].clone(),
                    e.gender,
                    e.special,
                    self.ids[z].clone(),
                ));
            }
        }
        out
    }

    /// The display name of a lowercase character ID.
    pub fn label<'a>(&'a self, id: &'a str) -> &'a str {
        self.keys.get(id).map_or(id, |&i| self.labels[i].as_str())
    }

    /// A route in words, for tooltips, warnings and exported reports.
    pub fn route_text(&self, steps: &[RouteStep]) -> String {
        steps
            .iter()
            .map(|s| {
                let sex = |male: Option<bool>| match male {
                    Some(true) => "（オス）",
                    Some(false) => "（メス）",
                    None => "",
                };
                format!(
                    "{}{} と {}{} で {}",
                    self.label(&s.carrier),
                    sex(s.carrier_male),
                    self.label(&s.partner),
                    sex(s.carrier_male.map(|m| !m)),
                    self.label(&s.child)
                )
            })
            .collect::<Vec<_>>()
            .join(" ／ ")
    }

    pub fn self_pair(&self, key: &str) -> bool {
        self.keys.get(key).is_some_and(|&i| self.self_pair[i])
    }

    /// Find concrete source -> target pedigrees, including all intermediate
    /// carriers. Require a genuine last birth even when the source is the
    /// adult of the target species. Never seed a skill from a cycle alone.
    pub fn route<'a>(
        &self,
        target: &str,
        sources: impl Iterator<Item = &'a str>,
    ) -> Option<Vec<RouteStep>> {
        let &goal = self.keys.get(target)?;
        if !self.self_pair[goal] {
            return None;
        }
        let mut seeds = vec![false; self.labels.len()];
        for source in sources {
            if let Some(&i) = self.keys.get(source) {
                seeds[i] = true;
            }
        }
        if !seeds.contains(&true) {
            return None;
        }
        let mut via = vec![None; seeds.len()];
        let mut work = VecDeque::from([goal]);
        while let Some(child) = work.pop_front() {
            for &e in &self.parents[child] {
                for carrier in [e.a, e.b] {
                    if via[carrier].is_some() {
                        continue;
                    }
                    via[carrier] = Some((e, child));
                    if seeds[carrier] {
                        let mut steps = vec![];
                        let mut i = carrier;
                        loop {
                            let (e, z) = via[i]?;
                            let first = i == e.a;
                            steps.push(RouteStep {
                                carrier: self.ids[i].clone(),
                                carrier_male: match e.gender {
                                    1 => Some(first),
                                    2 => Some(!first),
                                    _ => None,
                                },
                                partner: self.ids[if first { e.b } else { e.a }].clone(),
                                partner_owned: false,
                                special: e.special,
                                child: self.ids[z].clone(),
                            });
                            if z == goal {
                                break;
                            }
                            i = z;
                        }
                        return Some(steps);
                    }
                    if carrier != goal {
                        work.push_back(carrier);
                    }
                }
            }
        }
        None
    }
}
