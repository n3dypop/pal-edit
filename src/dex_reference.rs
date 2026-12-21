//! Rules the game keeps in code and animations rather than in its tables,
//! read from version 1.1.0.106683 and held as the editor's own data: the
//! element chart, how fast each weapon attacks, and how breeding mutations
//! are drawn. Element numbers follow the game: 1 無, 2 火, 3 水, 4 草,
//! 5 雷, 6 氷, 7 地, 8 闇, 9 竜.
use crate::assets::GameSettings;

/// Attacker element, then the element it hits for extra damage, as the
/// game's element check has it.
const STRONG: [(u8, u8); 9] = [
    (2, 4), // 火 → 草
    (2, 6), // 火 → 氷
    (4, 7), // 草 → 地
    (7, 5), // 地 → 雷
    (5, 3), // 雷 → 水
    (3, 2), // 水 → 火
    (6, 9), // 氷 → 竜
    (9, 8), // 竜 → 闇
    (8, 1), // 闇 → 無
];

/// +1 when `attack` hits `defend` hard, -1 when `defend` resists it.
/// 無 attacks are never strong or resisted.
fn step(attack: u8, defend: u8) -> i32 {
    if STRONG.contains(&(attack, defend)) {
        1
    } else if attack != 1 && (attack == defend || STRONG.contains(&(defend, attack))) {
        -1
    } else {
        0
    }
}

/// The damage scale of a move of `attack` on a target of up to two
/// elements, from the five weakness scales smallest first (two
/// resistances, one, neutral, one weakness, two). A weakness and a
/// resistance cancel out.
pub fn matchup(attack: u8, defend: &[u8], scales: &[f64]) -> f64 {
    if defend.is_empty() || scales.len() != 5 {
        return 1.;
    }
    let mut seen = vec![];
    let net: i32 = defend
        .iter()
        .filter(|d| {
            let fresh = !seen.contains(*d);
            seen.push(**d);
            fresh
        })
        .map(|&d| step(attack, d))
        .sum();
    scales[(2 + net).clamp(0, 4) as usize]
}

/// How a weapon keeps attacking, from its blueprint and the player's
/// animations: the interval its `GetShootInterval` returns or its
/// `ShotInterval` holds, and the reload montage's length over its play
/// rate (to the moment the rounds go in, for weapons that load a few at a
/// time or overheat).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    /// Shots `interval` apart until the magazine is empty, then one
    /// reload of `reload` seconds.
    Magazine { interval: f64, reload: f64 },
    /// Shots `interval` apart, then `per` rounds loaded every `load`
    /// seconds until the magazine is full.
    Rounds { interval: f64, load: f64, per: u32 },
    /// Shots `interval` apart until `shots` overheat it, then `cool`
    /// seconds before the next.
    Heat {
        interval: f64,
        shots: u32,
        cool: f64,
    },
    /// One attack every this many seconds, without stopping.
    Steady(f64),
    /// Attacks per second with every hit landing, from the reference site:
    /// the game decides these weapons' pace in logic not read yet.
    Site(f64),
}

const AR_RELOAD: f64 = 2.533_333_3;
const HANDGUN_RELOAD: f64 = 1.833_333_4;
const GATLING_RELOAD: f64 = 3.8;
/// The bow's draw to full charge, then its release.
const BOW: f64 = 0.619_382_9 + 0.717_758_36;
/// Each swing of the shared melee combo: its loop of two swings, halved.
const SWING: f64 = (1.666_666_6 - 0.332_629_14) / 2.;
const SPEAR: f64 = 0.733_333_35;

/// Item ID or family, how it keeps attacking, and the projectiles in one
/// shot (shotgun pellets, arrows).
/// How many weapons and families [`PACES`] holds, for the ledger.
pub const PACE_COUNT: usize = PACES.len();

/// Each magazine weapon or family's whole reload in seconds, for checking
/// against its reload animation after an update. (A weapon loading round
/// by round takes its time from a notify inside the animation instead.)
pub fn reload_times() -> Vec<(&'static str, f64)> {
    PACES
        .iter()
        .filter_map(|&(id, pace, _)| match pace {
            Pace::Magazine { reload, .. } => Some((id, reload)),
            _ => None,
        })
        .collect()
}

const PACES: &[(&str, Pace, u32)] = &[
    (
        "AssaultRifle_Default",
        Pace::Magazine {
            interval: 0.09,
            reload: AR_RELOAD,
        },
        1,
    ),
    (
        "SkyAssaultRifle",
        Pace::Magazine {
            interval: 0.09,
            reload: 2.5,
        },
        1,
    ),
    (
        "ElectricArcAssaultRifle",
        Pace::Magazine {
            interval: 0.09,
            reload: 2.666_666_7,
        },
        1,
    ),
    (
        "SubmachineGun",
        Pace::Magazine {
            interval: 0.06,
            reload: 2.,
        },
        1,
    ),
    (
        "SkySubmachineGun",
        Pace::Magazine {
            interval: 0.06,
            reload: 2.833_333_3,
        },
        1,
    ),
    (
        "MakeshiftSubmachineGun",
        Pace::Magazine {
            interval: 0.07,
            reload: 4.033_333,
        },
        1,
    ),
    (
        "MakeshiftAssaultRifle",
        Pace::Magazine {
            interval: 0.13,
            reload: 3.566_666_6,
        },
        1,
    ),
    (
        "SemiAutoRifle",
        Pace::Magazine {
            interval: 0.2,
            reload: 3.566_666_6,
        },
        1,
    ),
    (
        "LaserRifle",
        Pace::Magazine {
            interval: 0.3,
            reload: HANDGUN_RELOAD,
        },
        1,
    ),
    (
        "HandGun_Default",
        Pace::Magazine {
            interval: 0.3,
            reload: HANDGUN_RELOAD,
        },
        1,
    ),
    (
        "MakeshiftHandgun",
        Pace::Magazine {
            interval: 0.6,
            reload: 2.433_333_4,
        },
        1,
    ),
    (
        "OldRevolver",
        Pace::Magazine {
            interval: 0.6,
            reload: 3.666_666_7,
        },
        1,
    ),
    (
        "GatlingGun",
        Pace::Magazine {
            interval: 0.1,
            reload: GATLING_RELOAD,
        },
        1,
    ),
    (
        "LaserGatlingGun",
        Pace::Magazine {
            interval: 0.1,
            reload: GATLING_RELOAD,
        },
        1,
    ),
    (
        "GrenadeLauncher",
        Pace::Magazine {
            interval: 0.5,
            reload: 2.5,
        },
        1,
    ),
    (
        "SkyGrenadeLauncher",
        Pace::Magazine {
            interval: 0.24,
            reload: 3.,
        },
        1,
    ),
    (
        "EnergyRocketLauncher",
        Pace::Magazine {
            interval: 2.,
            reload: 3.666_666_7,
        },
        1,
    ),
    // Its montage plays at 0.6 speed.
    (
        "MultiGuidedMissileLauncher",
        Pace::Magazine {
            interval: 2.,
            reload: 3.333_333_3 / 0.6,
        },
        1,
    ),
    (
        "GuidedMissileLauncher",
        Pace::Magazine {
            interval: 2.,
            reload: 3.333_333_3,
        },
        1,
    ),
    (
        "Launcher_Default",
        Pace::Magazine {
            interval: 2.,
            reload: 6.,
        },
        1,
    ),
    (
        "Launcher_Meteor",
        Pace::Magazine {
            interval: 2.,
            reload: 6.,
        },
        1,
    ),
    // Its montage plays at 1.1 speed.
    (
        "SingleShotRifle",
        Pace::Magazine {
            interval: 0.,
            reload: 2.5 / 1.1,
        },
        1,
    ),
    (
        "Musket",
        Pace::Magazine {
            interval: 0.,
            reload: 5.966_667,
        },
        1,
    ),
    (
        "BowGun",
        Pace::Magazine {
            interval: 0.,
            reload: 2.,
        },
        1,
    ),
    (
        "MakeshiftShotgun",
        Pace::Magazine {
            interval: 0.6,
            reload: 3.,
        },
        9,
    ),
    (
        "DoubleBarrelShotgun",
        Pace::Magazine {
            interval: 0.6,
            reload: 2.333_333_3,
        },
        9,
    ),
    (
        "SkyShotgun",
        Pace::Magazine {
            interval: 0.6,
            reload: 4.166_666_5,
        },
        9,
    ),
    (
        "WidePenetrateShotgun",
        Pace::Magazine {
            interval: 0.18,
            reload: 2.833_333_3,
        },
        6,
    ),
    (
        "EnergyShotgun",
        Pace::Magazine {
            interval: 0.25,
            reload: 3.666_666_7,
        },
        9,
    ),
    // One shell each time its montage reaches the load, at 0.9 speed.
    (
        "PumpActionShotgun",
        Pace::Rounds {
            interval: 0.6,
            load: 0.833_461_2 / 0.9,
            per: 1,
        },
        9,
    ),
    // Two shells each loop.
    (
        "SemiAutoShotgun",
        Pace::Rounds {
            interval: 0.25,
            load: 1.633_496,
            per: 2,
        },
        9,
    ),
    // Charges at 0.9 a second, then loads like the pump shotgun.
    (
        "ChargeLaserRifle",
        Pace::Rounds {
            interval: 1. / 0.9,
            load: 0.833_461_2,
            per: 1,
        },
        1,
    ),
    // Each shot adds 1/30 of the heat; 0.45 for the beam launcher.
    (
        "OverheatRifle",
        Pace::Heat {
            interval: 0.09,
            shots: 30,
            cool: 3.196_32,
        },
        1,
    ),
    (
        "BeamLauncher",
        Pace::Heat {
            interval: 0.8,
            shots: 3,
            cool: 2.570_14,
        },
        1,
    ),
    ("OctaviaRevolver", Pace::Steady(0.49), 1),
    ("SkyBow", Pace::Steady(BOW), 1),
    ("SFBow", Pace::Steady(BOW), 1),
    ("CompoundBow", Pace::Steady(BOW), 1),
    ("WeakerBow", Pace::Steady(BOW), 1),
    ("Bow_Fire", Pace::Steady(BOW), 1),
    ("Bow_Poison", Pace::Steady(BOW), 1),
    ("Bow_Triple", Pace::Steady(BOW), 3),
    ("Bow_Fifth", Pace::Steady(BOW), 5),
    ("Axe_Tier_00", Pace::Steady(SWING), 1),
    ("Axe_Tier_01", Pace::Steady(SWING), 1),
    ("Axe_Tier_02", Pace::Steady(SWING), 1),
    ("Axe_Steal", Pace::Steady(SWING), 1),
    ("Bat", Pace::Steady(SWING), 1),
    ("Bat2", Pace::Steady(SWING), 1),
    ("Bat3", Pace::Steady(SWING), 1),
    ("MeatCutterKnife", Pace::Steady(SWING), 1),
    ("ElecBaton", Pace::Steady(SWING), 1),
    ("Torch", Pace::Steady(SWING), 1),
    ("Spear", Pace::Steady(SPEAR), 1),
    ("Spear_QueenBee", Pace::Steady(SPEAR), 1),
    ("Spear_SoldierBee", Pace::Steady(SPEAR), 1),
    ("Spear_ForestBoss", Pace::Steady(SPEAR), 1),
    ("Spear_ForestBoss2", Pace::Steady(SPEAR), 1),
    ("OctaviaShotgun", Pace::Site(5.9603), 1),
    ("YakushimaGun001", Pace::Site(13.265), 1),
    ("Sword", Pace::Site(1.4528), 1),
    ("BronzeSword", Pace::Site(1.4528), 1),
    ("Katana", Pace::Site(2.2044), 1),
    ("BeamSword", Pace::Site(2.1484), 1),
    ("SkyBeamSword", Pace::Site(2.1484), 1),
    ("YakushimaBlade", Pace::Site(6.0883), 1),
    ("YakushimaBlade002", Pace::Site(6.006), 1),
    ("YakushimaBlade003", Pace::Site(21.7), 1),
    ("YakushimaBlade004", Pace::Site(5.9701), 1),
    ("YakushimaBlade005", Pace::Site(9.8485), 1),
    ("YakushimaLantern001", Pace::Site(21.8), 1),
    ("DroneLauncher", Pace::Site(18.6), 1),
];

/// A weapon's entry by item ID: its own, else its family without the tier
/// suffix (`_2`…`_5`, or the digit of `AssaultRifle_Default1`).
fn pace(id: &str) -> Option<(Pace, u32)> {
    let find = |key: &str| {
        PACES
            .iter()
            .find(|(k, ..)| k.eq_ignore_ascii_case(key))
            .map(|&(_, pace, hits)| (pace, hits))
    };
    let tier = id
        .rsplit_once('_')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map(|(f, _)| f);
    find(id)
        .or_else(|| tier.and_then(find))
        .or_else(|| find(id.trim_end_matches(|c: char| c.is_ascii_digit())))
}

/// Hits per second for each point of one hit's attack, with every
/// projectile of a shot landing at close range, for a weapon by item ID
/// and its magazine.
pub fn rate(id: &str, magazine: u32) -> Option<f64> {
    let (pace, hits) = pace(id)?;
    let hits = f64::from(hits);
    let m = f64::from(magazine.max(1));
    Some(match pace {
        Pace::Magazine { interval, reload } => m * hits / ((m - 1.) * interval + reload),
        Pace::Rounds {
            interval,
            load,
            per,
        } => {
            let loads = f64::from(magazine.max(1).div_ceil(per.max(1)));
            m * hits / ((m - 1.) * interval + loads * load)
        }
        Pace::Heat {
            interval,
            shots,
            cool,
        } => {
            let n = f64::from(shots.max(1));
            n * hits / ((n - 1.) * interval + cool)
        }
        Pace::Steady(interval) => hits / interval,
        Pace::Site(rate) => rate,
    })
}

/// Pellets or arrows in one shot; 1 for single-projectile weapons.
pub fn hits(id: &str) -> u32 {
    pace(id).map_or(1, |p| p.1)
}

/// Whether a weapon's pace still comes from the reference site rather
/// than the game's own data.
pub fn rate_from_site(id: &str) -> bool {
    matches!(pace(id), Some((Pace::Site(_), _)))
}

/// The game's mutation rules: the values `UPalGameSetting` sets in code,
/// with those the settings blueprint changes (`special_rate`, `max_rank`
/// and `extra`) read again from the game when it loads.
#[derive(Clone, Debug, PartialEq)]
pub struct MutationRules {
    /// The chance of a mutation with no bonus (`Combi_MutationRate`).
    pub rate: f64,
    /// Share of the lower parent rank the target starts from.
    pub rank_coefficient: f32,
    /// Share of the rank gap between the parents added to the target.
    pub rank_diff_penalty: f32,
    /// Share of the lower rank the random part spans.
    pub random_coefficient: f32,
    /// The lowest individual value a mutated Pal is born with; the
    /// highest is 100.
    pub min_talent: u8,
    /// The condensation rank a mutated Pal is born with (1 is ★0).
    pub initial_rank: u8,
    /// The chance a special mutation takes over in the 古代文明の配合器.
    pub special_rate: f64,
    /// The highest child rank a special mutation can replace.
    pub special_threshold: i32,
    /// The condensation rank of a special mutation (`CharacterMaxRank`).
    pub max_rank: u8,
    /// Species a special mutation draws more often, with their weight.
    pub extra: Vec<(String, u32)>,
}

impl Default for MutationRules {
    fn default() -> Self {
        Self {
            rate: 0.01,
            rank_coefficient: 0.5,
            rank_diff_penalty: 0.4,
            random_coefficient: 0.1,
            min_talent: 90,
            initial_rank: 3,
            special_rate: 0.6,
            special_threshold: 140,
            max_rank: 5,
            extra: vec![("ChickenPal_Gold".into(), 5)],
        }
    }
}

impl MutationRules {
    /// The defaults, with whatever the loaded settings set.
    pub fn from_settings(s: &GameSettings) -> Self {
        let d = Self::default();
        let f = |k: &str, v: f32| s.get(k).map_or(v, |x| x as f32);
        Self {
            rate: s.get("Combi_MutationRate").unwrap_or(d.rate),
            rank_coefficient: f("Combi_MutationRankCoefficient", d.rank_coefficient),
            rank_diff_penalty: f("Combi_MutationRankDiffPenalty", d.rank_diff_penalty),
            random_coefficient: f("Combi_MutationRandomCoefficient", d.random_coefficient),
            min_talent: s
                .get("Combi_MutationMinTalent")
                .map_or(d.min_talent, |x| x as u8),
            initial_rank: s
                .get("Combi_MutationInitialRank")
                .map_or(d.initial_rank, |x| x as u8),
            special_rate: s.get("Combi_SpecialMutationRate").unwrap_or(d.special_rate),
            special_threshold: s
                .get("Combi_SpecialMutationCombiRankThreshold")
                .map_or(d.special_threshold, |x| x as i32),
            max_rank: s.get("CharacterMaxRank").map_or(d.max_rank, |x| x as u8),
            extra: if s.values.is_empty() {
                d.extra
            } else {
                s.extra_candidates.clone()
            },
        }
    }

    /// The chance that one egg mutates, from the cake's bonus and a base
    /// passive's, both in percentage points.
    pub fn chance(&self, cake: f64, passive: f64) -> f64 {
        (self.rate + (cake + passive) / 100.).clamp(0., 1.)
    }
}

/// The engine's round to nearest: halves go up.
fn round(x: f32) -> i32 {
    (x + 0.5).floor() as i32
}

/// The breeding rank a mutation aims at, before its random part, and how
/// many values the random part spans: from the lower parent rank `low`
/// and the gap `gap` between the parents.
pub fn mutation_target(rules: &MutationRules, a: i32, b: i32) -> (i32, u32) {
    let (low, gap) = (a.min(b) as f32, (a - b).abs() as f32);
    let span = round(low * rules.random_coefficient).max(1) as u32;
    let base = round(low * rules.rank_coefficient) + 1 + round(gap * rules.rank_diff_penalty);
    (base, span)
}

/// How many of the C runtime's 32768 `rand()` values give each step of a
/// random part spanning `span`: the game scales the value in single
/// precision and keeps the top step in range.
pub fn mutation_steps(span: u32) -> Vec<u32> {
    let n = span.max(1);
    let mut counts = vec![0; n as usize];
    for k in 0..=0x7fffu32 {
        let v = (k as f32 * n as f32) * (1. / 32767f32);
        counts[(v as u32).min(n - 1) as usize] += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: [f64; 5] = [0.43, 0.66, 1., 1.5, 2.25];
    #[test]
    fn chart() {
        assert_eq!(matchup(2, &[4], &S), 1.5);
        assert_eq!(matchup(2, &[4, 6], &S), 2.25);
        assert_eq!(matchup(2, &[3], &S), 0.66);
        assert_eq!(matchup(2, &[2], &S), 0.66);
        assert_eq!(matchup(2, &[4, 3], &S), 1.);
        assert_eq!(matchup(1, &[8], &S), 1.);
        assert_eq!(matchup(8, &[1], &S), 1.5);
        assert_eq!(matchup(8, &[9], &S), 0.66);
        assert_eq!(matchup(3, &[5, 3], &S), 0.43);
    }
    #[test]
    fn rates() {
        let near = |id: &str, mag: u32, want: f64| {
            let got = rate(id, mag).unwrap();
            assert!((got - want).abs() < want * 5e-4, "{id}: {got} vs {want}");
        };
        // What the reference site measured (it rounded the seconds to
        // three places), now from the game's data.
        near("AssaultRifle_Default3", 26, 5.4359);
        near("SkyShotgun_2", 14, 10.529);
        near("PumpActionShotgun_2", 9, 6.1672);
        near("SemiAutoShotgun_2", 11, 8.0501);
        near("ChargeLaserRifle", 6, 0.5686);
        near("OverheatRifle", 0, 5.1671);
        near("BeamLauncher", 0, 0.7194);
        near("MultiGuidedMissileLauncher", 4, 0.3461);
        near("SingleShotRifle", 1, 0.4399);
        near("Bow_Triple", 1, 2.2438);
        near("Spear_2", 1, 1.3643);
        near("Bat3_2", 1, 1.4993);
        assert!(rate("FragGrenade", 1).is_none());
        assert!(rate("YakushimaBlade002_3", 1).is_some());
        assert!(rate_from_site("Katana_2"));
        assert!(!rate_from_site("AssaultRifle_Default3"));
        assert_eq!(hits("PumpActionShotgun_3"), 9);
        assert_eq!(hits("SkyBow_2"), 1);
    }
    #[test]
    fn mutation_rules() {
        let r = MutationRules::default();
        // Ranks 1000 and 2000: 500 + 1 + 400, then one of 100 steps.
        assert_eq!(mutation_target(&r, 1000, 2000), (901, 100));
        assert_eq!(mutation_target(&r, 15, 15), (9, 2));
        let steps = mutation_steps(100);
        assert_eq!(steps.iter().sum::<u32>(), 32768);
        assert!(steps.iter().all(|&c| (327..=329).contains(&c)));
        assert_eq!(mutation_steps(1), vec![32768]);
        assert!((r.chance(2., 2.) - 0.05).abs() < 1e-12);
    }
}
