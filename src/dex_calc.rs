//! What the damage calculators need, read from the game's tables and its
//! balance settings: species attack, moves, combat passives, dishes and
//! weapons. The calculators give an index for comparing choices, not the
//! exact damage, which the game works out natively.
use super::{Ctx, Entry, element_index, field, low, num, text};
use crate::assets::GameSettings;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct Data {
    /// Species in guide order.
    pub pals: Vec<Species>,
    /// Moves by their ID without the enum prefix, lowercase.
    pub moves: BTreeMap<String, Move>,
    /// Passives that change attack or element damage, by name.
    pub passives: Vec<Passive>,
    /// Dishes that raise attack.
    pub foods: Vec<Food>,
    pub weapons: Vec<Weapon>,
    /// Passives only a mutation gives: (ID, name).
    pub mutation_passives: Vec<(String, String)>,
    /// Passives that raise a base's mutation chance: (name, percentage
    /// points), one entry per name.
    pub mutation_boosts: Vec<(String, f64)>,
    /// Element names by the game's number, 1 (無) to 9 (竜).
    pub elements: BTreeMap<u8, String>,
    pub settings: GameSettings,
}

#[derive(Clone, Debug)]
pub struct Species {
    pub id: String,
    pub name: String,
    pub elements: Vec<u8>,
    pub attack: f64,
    /// Attack added per trust rank.
    pub friend: f64,
    /// Moves learned by level: (level, move key).
    pub learn: Vec<(u32, String)>,
}

#[derive(Clone, Debug)]
pub struct Move {
    pub key: String,
    pub name: String,
    pub element: u8,
    pub power: f64,
    pub cool: f64,
}

#[derive(Clone, Debug)]
pub struct Passive {
    pub id: String,
    pub name: String,
    pub rank: i64,
    /// Percent added to the Pal's attack.
    pub attack: f64,
    /// Percent added to damage of each element's moves.
    pub boosts: Vec<(u8, f64)>,
}

#[derive(Clone, Debug)]
pub struct Food {
    pub id: String,
    pub name: String,
    /// Percent added to the player's attack, and for how long.
    pub attack: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug)]
pub struct Weapon {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub attack: f64,
    pub magazine: u32,
    pub element: Option<u8>,
    pub rank: i64,
    /// Damage per second per point of one hit, where it is known.
    pub rate: Option<f64>,
    /// Pellets or arrows in one shot.
    pub hits: u32,
}

impl Data {
    pub(super) fn build(cx: &Ctx, pals: &[Entry]) -> Self {
        let x = &cx.x;
        let mut elements = BTreeMap::new();
        for (i, e) in super::ELEMENTS.iter().enumerate().skip(1) {
            elements.insert(i as u8, x.element(e));
        }
        let mut moves = BTreeMap::new();
        for (_, r) in cx.rows("DT_WazaDataTable") {
            let Some(id) = text(r, "WazaType") else {
                continue;
            };
            if !field(r, "DisabledData").is_default() {
                continue;
            }
            let Some(name) = x.skill(id) else { continue };
            let power = num(r, "Power");
            if power <= 0. {
                continue;
            }
            moves.insert(
                low(id),
                Move {
                    key: low(id),
                    name,
                    element: text(r, "Element").and_then(element_index).unwrap_or(1),
                    power,
                    cool: num(r, "CoolTime"),
                },
            );
        }
        let mut learn: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        for (_, r) in cx.rows("DT_WazaMasterLevel") {
            if let (Some(p), Some(w)) = (text(r, "PalID"), text(r, "WazaID")) {
                let w = low(super::bare(w));
                if moves.contains_key(&w) {
                    learn
                        .entry(low(p))
                        .or_default()
                        .push((num(r, "Level") as u32, w));
                }
            }
        }
        let monsters: HashMap<String, &super::Value> = cx
            .rows("DT_PalMonsterParameter")
            .iter()
            .map(|(k, r)| (low(k), r))
            .collect();
        let mut species = vec![];
        let mut seen = HashSet::new();
        for e in pals {
            let id = low(&e.id);
            let Some(r) = monsters.get(&id) else { continue };
            if num(r, "ShotAttack") <= 0. || !seen.insert(id.clone()) {
                continue;
            }
            let mut list = learn.remove(&id).unwrap_or_default();
            list.sort();
            list.dedup_by(|a, b| a.1 == b.1);
            species.push(Species {
                id,
                name: e.name.clone(),
                elements: ["ElementType1", "ElementType2"]
                    .iter()
                    .filter_map(|f| text(r, f).and_then(element_index))
                    .collect(),
                attack: num(r, "ShotAttack"),
                friend: num(r, "Friendship_ShotAttack"),
                learn: list,
            });
        }
        // Passives a Pal can carry: those its lotteries add, and those
        // fixed on a species (legendary ones carry no lottery mark).
        let fixed: HashSet<String> = species
            .iter()
            .filter_map(|s| monsters.get(&s.id))
            .flat_map(|r| (1..=4).filter_map(|n| text(r, &format!("PassiveSkill{n}")).map(low)))
            .collect();
        let mut passives = vec![];
        let mut mutation_passives = vec![];
        let mut mutation_boosts: Vec<(String, f64)> = vec![];
        for (id, r) in cx.rows("DT_PassiveSkill_Main") {
            let Some(name) = x.passive(id) else { continue };
            if field(r, "AddMutationPal") == &super::Value::Bool(true) {
                mutation_passives.push((id.clone(), name.clone()));
            }
            for n in 1..=4 {
                if text(r, &format!("EffectType{n}")) == Some("MutationRate") {
                    let v = num(r, &format!("EffectValue{n}"));
                    match mutation_boosts.iter_mut().find(|b| b.0 == name) {
                        Some(b) => b.1 = b.1.max(v),
                        None => mutation_boosts.push((name.clone(), v)),
                    }
                }
            }
            let drawn = ["AddPal", "AddRarePal", "AddWorldTreePal", "AddMutationPal"]
                .iter()
                .any(|f| field(r, f) == &super::Value::Bool(true));
            if !drawn && !fixed.contains(&low(id)) {
                continue;
            }
            let mut attack = 0.;
            let mut boosts = vec![];
            for n in 1..=4 {
                let (Some(kind), value) = (
                    text(r, &format!("EffectType{n}")),
                    num(r, &format!("EffectValue{n}")),
                ) else {
                    continue;
                };
                if text(r, &format!("TargetType{n}")).is_some_and(|t| !t.ends_with("ToSelf")) {
                    continue;
                }
                if kind == "ShotAttack" {
                    attack += value;
                } else if let Some(e) = kind.strip_prefix("ElementBoost_") {
                    let e = match e {
                        "Thunder" => "Electricity",
                        "Ground" => "Earth",
                        "Grass" => "Leaf",
                        "Aqua" => "Water",
                        o => o,
                    };
                    if let Some(i) = element_index(e) {
                        boosts.push((i, value));
                    }
                }
            }
            if attack != 0. || !boosts.is_empty() {
                passives.push(Passive {
                    id: id.clone(),
                    name,
                    rank: num(r, "Rank") as i64,
                    attack,
                    boosts,
                });
            }
        }
        passives.sort_by(|a, b| b.rank.cmp(&a.rank).then_with(|| a.name.cmp(&b.name)));
        let effects: HashMap<String, &super::Value> = cx
            .rows("DT_StatusEffectFood")
            .iter()
            .map(|(k, r)| (low(k), r))
            .collect();
        let mut foods = vec![];
        let mut weapons = vec![];
        for (id, r) in cx.rows("DT_ItemDataTable") {
            // As the guide's item list: only what the game marks legal.
            if field(r, "bLegalInGame") != &super::Value::Bool(true) {
                continue;
            }
            let Some(name) = x.item(id) else { continue };
            if let Some(e) = effects.get(&low(id)) {
                let attack: f64 = (1..=2)
                    .filter(|n| text(e, &format!("EffectType{n}")) == Some("Attack"))
                    .map(|n| num(e, &format!("EffectValue{n}")))
                    .sum();
                if attack > 0. {
                    foods.push(Food {
                        id: id.clone(),
                        name: name.clone(),
                        attack,
                        seconds: num(e, "EffectTime"),
                    });
                }
            }
            let attack = num(r, "PhysicalAttackValue");
            if text(r, "TypeA") == Some("Weapon") && attack > 0. {
                weapons.push(Weapon {
                    id: id.clone(),
                    name,
                    kind: text(r, "TypeB").unwrap_or("").to_owned(),
                    attack,
                    magazine: num(r, "MagazineSize").max(0.) as u32,
                    element: text(r, "ElementType").and_then(element_index),
                    rank: num(r, "Rank") as i64,
                    rate: super::reference::rate(id, num(r, "MagazineSize").max(0.) as u32),
                    hits: super::reference::hits(id),
                });
            }
        }
        foods.sort_by(|a, b| {
            b.attack
                .total_cmp(&a.attack)
                .then_with(|| a.name.cmp(&b.name))
        });
        weapons.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then(a.attack.total_cmp(&b.attack))
                .then_with(|| a.name.cmp(&b.name))
        });
        Self {
            pals: species,
            moves,
            passives,
            foods,
            weapons,
            mutation_passives,
            mutation_boosts,
            elements,
            settings: GameSettings::default(),
        }
    }

    fn setting(&self, field: &str, fallback: f64) -> f64 {
        self.settings.get(field).unwrap_or(fallback)
    }

    /// The bonus for a move of the Pal's own element.
    pub fn same_element(&self) -> f64 {
        self.setting("DamageElementMatchRate", 1.)
    }

    /// The bonus for hitting a weak point.
    pub fn weak_point(&self) -> f64 {
        self.setting("DamageRate_WealPoint", 1.)
    }

    /// The game's five weakness scales, smallest first.
    pub fn scales(&self) -> Vec<f64> {
        if self.settings.weak.len() == 5 {
            self.settings.weak.clone()
        } else {
            vec![0.43, 0.66, 1., 1.5, 2.25]
        }
    }

    /// The damage scale of an element's attack on a target's elements.
    pub fn matchup(&self, attack: u8, target: &[u8]) -> f64 {
        super::reference::matchup(attack, target, &self.scales())
    }

    /// Attack gained per status point.
    pub fn power_per_point(&self) -> f64 {
        self.setting("AddPowerPerStatusPoint", 0.)
    }

    /// The Pal's attack as its status screen shows it: the level-scaled
    /// value cut to whole points, then the stars, Pal Souls and passives,
    /// each cut again (the game's CalcShotAttack).
    pub fn pal_attack(&self, s: &Species, b: &Build) -> f64 {
        let n = |field: &str| self.settings.number(field);
        let lv = f64::from(b.level.clamp(1, n("CharacterMaxLevel") as u8));
        let awake = if b.awakened {
            n("AwakeningStatusMultiply")
        } else {
            1.
        };
        let talent = 1. + f64::from(b.iv.min(100)) * n("StatusCalculate_Talent_PerAdd");
        let stars = 1. + f64::from(b.stars.min(4)) * n("StatusCalculate_GenkaiToppa_PerAdd");
        let raw = (s.attack * awake + s.friend * f64::from(b.trust)) * talent;
        let scaled = (raw * n("StatusCalculate_LevelMultiply_Attack") * lv
            + n("StatusCalculate_ConstPlus_Attack"))
        .trunc();
        let mut v = (scaled * stars).trunc();
        if b.souls > 0 {
            v = (v * (1. + f64::from(b.souls.min(20)) * n("AddAttackPerAttackRank"))).trunc();
        }
        let pct: f64 = self.chosen(b).map(|p| p.attack).sum();
        (v * (1. + pct * 0.01)).trunc().max(0.)
    }

    fn chosen<'a>(&'a self, b: &'a Build) -> impl Iterator<Item = &'a Passive> {
        b.passives
            .iter()
            .enumerate()
            .filter(|(i, id)| !b.passives[..*i].contains(id))
            .filter_map(|(_, id)| self.passives.iter().find(|p| &p.id == id))
    }

    /// Each move the Pal can use, with its index for one use and per
    /// second, best first.
    pub fn pal_moves(&self, s: &Species, b: &Build, all: bool) -> Vec<MoveScore> {
        let attack = self.pal_attack(s, b);
        // The game keeps damage whole and cuts it after each scale; a move
        // also grows with the user's level, then takes the final rate.
        let level =
            (f64::from(b.level) + 1.).powf(self.setting("WazaAttackerLevelDamage_Power", 0.5));
        let finish = self.setting("FinalDamageRate_Waza", 0.8);
        let keys: Vec<&String> = if all {
            self.moves.keys().collect()
        } else {
            s.learn.iter().map(|(_, k)| k).collect()
        };
        let mut out: Vec<MoveScore> = keys
            .into_iter()
            .filter_map(|k| self.moves.get(k))
            .map(|m| {
                let same = s.elements.contains(&m.element);
                let boost: f64 = self
                    .chosen(b)
                    .flat_map(|p| p.boosts.iter())
                    .filter(|(e, _)| *e == m.element)
                    .map(|(_, v)| v)
                    .sum();
                let mut scale = if same { self.same_element() } else { 1. };
                scale *= 1. + boost * 0.01;
                let matchup = if b.target.is_empty() {
                    b.matchup
                } else {
                    self.matchup(m.element, &b.target)
                };
                scale *= matchup;
                let hit = ((m.power * attack / 100. * scale).trunc() * level).trunc();
                let hit = (hit * finish).trunc().max(1.);
                let wait = if b.riding { 0. } else { b.lag.max(0.) };
                let cycle = (m.cool / self.setting("OtomoWazaCoolDownSpeedRate", 1.).max(0.01)
                    + wait)
                    .max(0.5);
                MoveScore {
                    key: m.key.clone(),
                    level: s.learn.iter().find(|l| l.1 == m.key).map(|l| l.0),
                    same,
                    boost,
                    matchup,
                    hit,
                    low: (hit * self.setting("DamageRandomRate_Min", 0.9)).trunc(),
                    high: (hit * self.setting("DamageRandomRate_Max", 1.1)).trunc(),
                    per_second: hit / cycle,
                    cycle,
                }
            })
            .collect();
        out.sort_by(|a, b| b.per_second.total_cmp(&a.per_second));
        out
    }

    /// The player's attack with status points and a dish.
    pub fn player_attack(&self, points: u32, food: Option<&Food>) -> f64 {
        let base = 100. + self.power_per_point() * f64::from(points);
        base * (1. + food.map_or(0., |f| f.attack) * 0.01)
    }
}

/// The calculator's inputs for one Pal.
#[derive(Clone, Debug)]
pub struct Build {
    pub level: u8,
    /// Condensation stars, 0 to 4.
    pub stars: u8,
    pub iv: u8,
    pub souls: u8,
    pub trust: u8,
    pub awakened: bool,
    pub passives: Vec<String>,
    /// The damage scale of the matchup, from the game's weakness scales,
    /// used when no target element is chosen.
    pub matchup: f64,
    /// The target's elements; each move then takes its own matchup.
    pub target: Vec<u8>,
    /// Seconds before a Pal uses a move again once it is ready.
    pub lag: f64,
    pub riding: bool,
}

impl Default for Build {
    fn default() -> Self {
        Self {
            level: 50,
            stars: 0,
            iv: 50,
            souls: 0,
            trust: 0,
            awakened: false,
            passives: vec![],
            matchup: 1.,
            target: vec![],
            lag: 2.5,
            riding: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MoveScore {
    pub key: String,
    pub level: Option<u32>,
    pub same: bool,
    pub boost: f64,
    pub matchup: f64,
    pub hit: f64,
    /// The hit at the smallest and largest random scale.
    pub low: f64,
    pub high: f64,
    pub per_second: f64,
    pub cycle: f64,
}
