//! Every value Pal Edit takes from the game, where it comes from, and
//! what it was in the version it was read from ([`READ_FROM`]). After a
//! game update the guide compares the values it can read again (settings,
//! data assets and tables) with these and lists the ones that changed; the
//! ones held in the executable or in animations are listed for checking by
//! hand, with where to look.
//!
//! When the game updates: re-read what changed, update the code that uses
//! it and the baseline here, then raise [`READ_FROM`] (which is also the
//! version the save editor accepts).
use super::{DataTable, Value, field, num, text};
use crate::assets::GameSettings;
use std::collections::BTreeMap;

/// The game version every value below was read from or checked against.
pub const READ_FROM: &str = "1.1.1.106792";

/// `Combi_BossPalRate` as read, for when the settings cannot be.
pub const BOSS_PAL_RATE: f64 = 0.05;

/// Where a value lives in the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number on `BP_PalGameSetting`.
    Setting,
    /// A `UPalGameSetting` default in the executable, which the settings
    /// blueprint may set instead.
    Default,
    /// A data asset or data table, read again on every start.
    Data,
    /// Logic in the executable: re-check by hand.
    Code,
    /// Blueprint and animation timing in the PAK: re-measure by hand.
    Timing,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Setting => "ゲーム設定",
            Self::Default => "ゲーム設定の既定値",
            Self::Data => "データ",
            Self::Code => "実行ファイル",
            Self::Timing => "アニメーション",
        }
    }
}

/// What a value is read from.
pub struct Read<'a> {
    pub settings: &'a GameSettings,
    pub tables: &'a BTreeMap<String, DataTable>,
    /// The executable checks and animation timings, when made.
    pub measured: Option<&'a crate::prepare::Measured>,
}

pub struct Fact {
    pub label: &'static str,
    pub kind: Kind,
    /// Where it is: the setting, asset or table, or for code the function.
    pub source: &'static str,
    /// Its value in [`READ_FROM`], as [`Fact::read`] writes it.
    pub baseline: &'static str,
    /// What uses it.
    pub used_by: &'static str,
    /// The value now, when it can be read.
    pub read: Option<fn(&Read) -> Option<String>>,
}

/// A number the way the game stores it (single precision), shortest.
fn number(x: f64) -> String {
    format!("{}", x as f32)
}

fn setting(r: &Read, name: &str) -> Option<String> {
    r.settings.get(name).map(number)
}

fn rows<'a>(r: &'a Read, stem: &str) -> &'a [(String, Value)] {
    r.tables
        .get(&stem.to_ascii_lowercase())
        .map_or(&[], |t| t.rows.as_slice())
}

macro_rules! setting {
    ($label:expr, $name:literal, $base:literal, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Setting,
            source: $name,
            baseline: $base,
            used_by: $used,
            read: Some(|r| setting(r, $name)),
        }
    };
}

/// A `UPalGameSetting` field the blueprint leaves at its code default:
/// the baseline unless the blueprint now sets it.
macro_rules! default {
    ($label:expr, $name:literal, $base:literal, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Default,
            source: $name,
            baseline: $base,
            used_by: $used,
            read: Some(|r| setting(r, $name)),
        }
    };
}

/// Logic in the executable, re-checked by [`crate::assets::exe::checks`]
/// under `$key`; without a key, checked by hand.
macro_rules! code {
    ($key:literal, $label:expr, $source:expr, $base:expr, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Code,
            source: $source,
            baseline: $base,
            used_by: $used,
            read: Some(|r| code(r, $key, $base)),
        }
    };
    ($label:expr, $source:expr, $base:expr, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Code,
            source: $source,
            baseline: $base,
            used_by: $used,
            read: None,
        }
    };
}

/// An animation timing, measured by [`crate::prepare::timings`] under
/// `$key`; without a key, measured by hand.
macro_rules! timing {
    ($key:literal, $label:expr, $source:expr, $base:expr, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Timing,
            source: $source,
            baseline: $base,
            used_by: $used,
            read: Some(|r| timed(r, $key)),
        }
    };
    ($label:expr, $source:expr, $base:expr, $used:expr) => {
        Fact {
            label: $label,
            kind: Kind::Timing,
            source: $source,
            baseline: $base,
            used_by: $used,
            read: None,
        }
    };
}

/// A passing check stands for its baseline; a failing one says why.
fn code(r: &Read, key: &str, base: &str) -> Option<String> {
    match r.measured?.exe.get(key)? {
        Ok(_) => Some(base.to_owned()),
        Err(why) => Some(format!("確かめられません（{why}）")),
    }
}

fn timed(r: &Read, key: &str) -> Option<String> {
    match r.measured?.timing.get(key)? {
        Ok(v) => Some(v.clone()),
        Err(why) => Some(format!("測れません（{why}）")),
    }
}

const BREED: &str = "配合シミュレーター・安全ゲート";
const MUTATE: &str = "突然変異・安全ゲート";
const BOTH: &str = "突然変異・配合・安全ゲート";
const CALC: &str = "火力計算機";
const CAUGHT: &str = "パルの入手方法";
const STATUS: &str = "ステータス・図鑑・安全ゲート";
const SAVE: &str = "セーブの読み書き";
const PRICE: &str = "図鑑の売値";
const LOOKS: &str = "プレイヤーの外見";

// Sources and baselines stay in the game's own terms (field names,
// function names and addresses in READ_FROM), the way a re-check finds
// them; only the labels are the editor's words.
pub const FACTS: &[Fact] = &[
    // Breeding and mutation.
    setting!(
        "配合の子がアルファパルになる確率",
        "Combi_BossPalRate",
        "0.05",
        BREED
    ),
    setting!(
        "特別な突然変異になる確率",
        "Combi_SpecialMutationRate",
        "0.6",
        MUTATE
    ),
    setting!("特別な突然変異の濃縮", "CharacterMaxRank", "5", MUTATE),
    Fact {
        label: "特別な突然変異で出やすいパル",
        kind: Kind::Setting,
        source: "Combi_SpecialMutationExtraCandidates",
        baseline: "ChickenPal_Gold×5",
        used_by: MUTATE,
        read: Some(|r| {
            let s = &r.settings;
            (!s.values.is_empty()).then(|| {
                s.extra_candidates
                    .iter()
                    .map(|(id, w)| format!("{id}×{w}"))
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
        }),
    },
    default!("突然変異の基本確率", "Combi_MutationRate", "0.01", MUTATE),
    default!(
        "突然変異の目標の係数（低い方のランク）",
        "Combi_MutationRankCoefficient",
        "0.5",
        MUTATE
    ),
    default!(
        "突然変異の目標の係数（ランク差）",
        "Combi_MutationRankDiffPenalty",
        "0.4",
        MUTATE
    ),
    default!(
        "突然変異の抽選の幅の係数",
        "Combi_MutationRandomCoefficient",
        "0.1",
        MUTATE
    ),
    default!(
        "突然変異の個体値の下限",
        "Combi_MutationMinTalent",
        "90",
        MUTATE
    ),
    default!("突然変異の濃縮", "Combi_MutationInitialRank", "3", MUTATE),
    default!(
        "ボスとラッキー個体の個体値の下限",
        "BossOrRarePal_TalentMin",
        "50",
        CAUGHT
    ),
    default!(
        "特別な突然変異になれる子の配合ランク",
        "Combi_SpecialMutationCombiRankThreshold",
        "140",
        MUTATE
    ),
    Fact {
        label: "ケーキの効果",
        kind: Kind::Data,
        source: "DA_BreedingItemEffectData.ItemEffectMap",
        baseline: "Cake02 Talent+1–5 / Cake03 Egg×2 / Cake04 Talent+1–5 Mutation+2 / Cake05 AllActives Passive×4",
        used_by: MUTATE,
        read: Some(|r| {
            let items = &r.settings.breeding_items;
            (!items.is_empty()).then(|| {
                items
                    .iter()
                    .map(|b| {
                        let mut parts = vec![b.item.clone()];
                        if let Some((lo, hi)) = b.talent {
                            parts.push(format!("Talent+{lo}–{hi}"));
                        }
                        if b.eggs > 1 {
                            parts.push(format!("Egg×{}", b.eggs));
                        }
                        if b.mutation != 0. {
                            parts.push(format!("Mutation+{}", number(b.mutation)));
                        }
                        if b.all_actives {
                            parts.push("AllActives".into());
                        }
                        if let Some(n) = b.passives {
                            parts.push(format!("Passive×{n}"));
                        }
                        parts.join(" ")
                    })
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
        }),
    },
    Fact {
        label: "突然変異の確率を上げるパッシブ",
        kind: Kind::Data,
        source: "DT_PassiveSkill_Main: EffectType = MutationRate",
        baseline: "SnowBoss 2",
        used_by: MUTATE,
        read: Some(|r| {
            let list: Vec<String> = rows(r, "DT_PassiveSkill_Main")
                .iter()
                .flat_map(|(id, row)| {
                    (1..=4)
                        .filter(|n| text(row, &format!("EffectType{n}")) == Some("MutationRate"))
                        .map(move |n| {
                            format!("{id} {}", number(num(row, &format!("EffectValue{n}"))))
                        })
                })
                .collect();
            (!list.is_empty()).then(|| list.join(" / "))
        }),
    },
    Fact {
        label: "突然変異でだけ付くパッシブ",
        kind: Kind::Data,
        source: "DT_PassiveSkill_Main: AddMutationPal",
        baseline: "MutationPal_Babysitter / MutationPal_Mutant / MutationPal_Immortal / MutationPal_ExplosionResist / RideJumpCount_Increase2",
        used_by: MUTATE,
        read: Some(|r| {
            let list: Vec<&str> = rows(r, "DT_PassiveSkill_Main")
                .iter()
                .filter(|(_, row)| field(row, "AddMutationPal") == &Value::Bool(true))
                .map(|(id, _)| id.as_str())
                .collect();
            (!list.is_empty()).then(|| list.join(" / "))
        }),
    },
    Fact {
        label: "突然変異で付くランク 4 以上のパッシブ",
        kind: Kind::Data,
        source: "DT_PassiveSkill_Main: AddPal ∧ Rank ≥ 4 ∧ LotteryWeight > 0",
        baseline: "12",
        used_by: MUTATE,
        read: Some(|r| {
            let rows = rows(r, "DT_PassiveSkill_Main");
            (!rows.is_empty()).then(|| {
                rows.iter()
                    .filter(|(_, v)| {
                        field(v, "AddPal") == &Value::Bool(true)
                            && num(v, "Rank") >= 4.
                            && num(v, "LotteryWeight") > 0.
                    })
                    .count()
                    .to_string()
            })
        }),
    },
    Fact {
        label: "突然変異の子になれるパル",
        kind: Kind::Data,
        source: "DT_PalMonsterParameter: ¬IsBoss ∧ ¬IgnoreCombi",
        baseline: "260",
        used_by: MUTATE,
        read: Some(|r| {
            let rows = rows(r, "DT_PalMonsterParameter");
            (!rows.is_empty()).then(|| {
                rows.iter()
                    .filter(|(_, v)| {
                        field(v, "IsBoss") != &Value::Bool(true)
                            && field(v, "IgnoreCombi") != &Value::Bool(true)
                    })
                    .count()
                    .to_string()
            })
        }),
    },
    code!(
        "mutation-target",
        "突然変異の目標ランク",
        "0x142EF3770 (Combi_Mutation*)",
        "t = max(1, round(L·RankCoefficient) + 1 + r + round(D·RankDiffPenalty)), r ∈ [0, n), n = max(1, round(L·RandomCoefficient)), round(x) = ⌊x + 0.5⌋ (f32); L = min CombiRank, D = |ΔCombiRank|",
        MUTATE
    ),
    code!(
        "mutation-draw",
        "突然変異の抽選",
        "0x142EF3770",
        "k = rand() & 0x7FFF, r = min(⌊k·n / 32767⌋ (f32), n − 1)",
        MUTATE
    ),
    code!(
        "nearest-rank",
        "最も近い配合ランクの子",
        "0x142EF3770",
        "min |CombiRank − t| → max CombiDuplicatePriority → min i · ¬IsBoss ∧ ¬IgnoreCombi",
        MUTATE
    ),
    code!(
        "mutation-alpha",
        "突然変異の子はアルファパル",
        "FindRarePalNameByNomalName (0x142EF42D0), 0x142EF5250",
        "min i (Tribe[i] = Tribe ∧ IsBoss ∧ ¬IsTowerBoss ∧ ¬IsRaidBoss ∧ BattleBGM ≠ Predator) · ∅ → ID",
        BOTH
    ),
    code!(
        "breed-alpha",
        "配合の子がアルファパルになる",
        "0x142EF5EE0",
        "¬Mutation ∧ rand < Combi_BossPalRate → FindRarePalNameByNomalName",
        BREED
    ),
    code!(
        "special",
        "特別な突然変異の候補と形態",
        "0x142EF5250, 0x142EEB460, FindBossPalNameByCharacterID (0x142EF2720)",
        "w = 1 (¬IsBoss ∧ ¬IgnoreCombi ∧ CombiRank > 0) + ExtraCandidates · IsBoss ? ID : BOSS_id ?? FindRarePalNameByNomalName ?? ID",
        MUTATE
    ),
    code!(
        "mutation-talent",
        "突然変異の個体値と濃縮",
        "0x142EF5250 (egg +0x80…0x83)",
        "Talent ∈ [MinTalent, 100] ×3 · Rank = InitialRank · Special → (100 ×3, CharacterMaxRank)",
        MUTATE
    ),
    code!(
        "mutation-passives",
        "突然変異のパッシブ",
        "0x142EF5250 → 0x1431FCE10 (AddPal ∧ Rank ≥ 4), 0x1431FCDD0 (AddMutationPal) · 0x143200290",
        "min(4, n + 1[AddPal] + 1[AddMutationPal])",
        MUTATE
    ),
    code!(
        "mutation-rate",
        "突然変異の確率",
        "0x142EF5EE0",
        "clamp(Combi_MutationRate + Cake + Passive (%), 0, 1)",
        MUTATE
    ),
    code!(
        "捕獲のレベル差と残り HP",
        "捕獲の確率",
        "-50 / 50 / 99 / 1.3",
        CAUGHT
    ),
    code!(
        "捕獲の基本確率と揺れ",
        "捕獲判定",
        "0.5 / 9 / 256 / 3 / 1.25",
        CAUGHT
    ),
    code!(
        "孵化器の速度",
        "HatchingPalEgg / Electric / Multi / MultiElectric / WithBreed",
        "1 / 1.5 / 1 / 2 / 1200",
        "タマゴの孵化"
    ),
    code!("ベビーシッター", "孵化速度ボーナス", "30%", "タマゴの孵化"),
    code!(
        "博士の手術の成功率と個体値の増減",
        "手術",
        "50% / +15 / -30",
        "手術"
    ),
    // Damage.
    default!(
        "技のレベル補正の指数",
        "WazaAttackerLevelDamage_Power",
        "0.5",
        CALC
    ),
    default!("技の最終倍率", "FinalDamageRate_Waza", "0.8", CALC),
    default!("ダメージ乱数の下限", "DamageRandomRate_Min", "0.9", CALC),
    default!("ダメージ乱数の上限", "DamageRandomRate_Max", "1.1", CALC),
    default!(
        "手持ちの技のクールタイム倍率",
        "OtomoWazaCoolDownSpeedRate",
        "1",
        CALC
    ),
    setting!(
        "自分の属性の技の倍率",
        "DamageElementMatchRate",
        "1.2",
        CALC
    ),
    setting!("弱点部位の倍率", "DamageRate_WealPoint", "1.5", CALC),
    setting!("ポイントあたりの攻撃", "AddPowerPerStatusPoint", "2", CALC),
    setting!("覚醒の倍率", "AwakeningStatusMultiply", "1.1", CALC),
    setting!(
        "攻撃の定数",
        "StatusCalculate_ConstPlus_Attack",
        "100",
        CALC
    ),
    setting!(
        "攻撃のレベル係数",
        "StatusCalculate_LevelMultiply_Attack",
        "0.075",
        CALC
    ),
    setting!(
        "濃縮 1 段あたりの上昇",
        "StatusCalculate_GenkaiToppa_PerAdd",
        "0.05",
        CALC
    ),
    Fact {
        label: "属性の倍率",
        kind: Kind::Setting,
        source: "GetWeakScale",
        baseline: "0.43 / 0.66 / 1 / 1.5 / 2.25",
        used_by: CALC,
        read: Some(|r| {
            let w = &r.settings.weak;
            (w.len() == 5).then(|| w.iter().map(|x| number(*x)).collect::<Vec<_>>().join(" / "))
        }),
    },
    code!(
        "属性の強弱",
        "IsElementStrong (0x1433E8410)",
        "炎 > 草, 氷 · 草 > 地 > 雷 > 水 > 炎 · 氷 > 竜 > 闇 > 無 · 同属性は軽減、無属性は軽減なし",
        CALC
    ),
    timing!(
        "reload-ar",
        "アサルトライフル系のリロード",
        "AM_Player_Male_Reload_AssaultRifle: SequenceLength ÷ RateScale",
        "2.5333333 s",
        CALC
    ),
    timing!(
        "reload-handgun",
        "ハンドガン系のリロード",
        "AM_Player_Male_Reload_Handgun: SequenceLength ÷ RateScale",
        "1.8333334 s",
        CALC
    ),
    timing!(
        "reload-gatling",
        "ガトリング系のリロード",
        "AM_Player_Female_Reload_LaserGatlingGun: SequenceLength ÷ RateScale",
        "3.8 s",
        CALC
    ),
    timing!(
        "bow",
        "弓の溜めと発射",
        "AM_Player_Female_FireCharge_Bow: PalWeaponNotify[-1] + AM_Player_Female_Fire_Bow: PalWeaponNotify",
        "0.6193829 + 0.71775836 s",
        CALC
    ),
    timing!(
        "melee",
        "近接武器の 1 振り",
        "AM_Player_Female_Attack_Melee_Combo: (SequenceLength − Loop) ÷ 2",
        "(1.6666666 − 0.33262914) ÷ 2 s",
        CALC
    ),
    timing!(
        "spear",
        "槍の 1 突き",
        "AM_Player_Female_Attack_Spear: SequenceLength ÷ RateScale",
        "0.73333335 s",
        CALC
    ),
    timing!(
        "reloads",
        "武器ごとの装填時間",
        "AM_Player_{Male,Female}_Reload_{weapon}: SequenceLength ÷ RateScale (dex_reference.rs::PACES)",
        "22 / 22",
        CALC
    ),
    timing!(
        "武器ごとの射撃間隔・装填・オーバーヒート",
        "BP · GetShootInterval, ShotInterval · Montage (dex_reference.rs::PACES)",
        "58",
        CALC
    ),
    // Where Pals are caught.
    Fact {
        label: "檻の中のパル",
        kind: Kind::Data,
        source: "DT_CapturedCagePal",
        baseline: "139",
        used_by: CAUGHT,
        read: Some(|r| count(r, "DT_CapturedCagePal")),
    },
    Fact {
        label: "生け簀で釣れるパル",
        kind: Kind::Data,
        source: "DT_PalFishPondLotteryDataTable",
        baseline: "78",
        used_by: CAUGHT,
        read: Some(|r| count(r, "DT_PalFishPondLotteryDataTable")),
    },
    Fact {
        label: "釣り場に出るパル",
        kind: Kind::Data,
        source: "DT_PalFishingSpotPalSpawnerDataTable",
        baseline: "3",
        used_by: CAUGHT,
        read: Some(|r| count(r, "DT_PalFishingSpotPalSpawnerDataTable")),
    },
    // Status. Every number in `crate::assets::BASELINE` is listed here.
    setting!("最大レベル", "CharacterMaxLevel", "80", STATUS),
    setting!(
        "HP のレベル係数",
        "StatusCalculate_LevelMultiply_HP",
        "0.5",
        STATUS
    ),
    default!(
        "HP の種族加算",
        "StatusCalculate_TribePlus_HP",
        "10",
        STATUS
    ),
    setting!("HP の定数", "StatusCalculate_ConstPlus_HP", "500", STATUS),
    setting!(
        "防御のレベル係数",
        "StatusCalculate_LevelMultiply_Defense",
        "0.075",
        STATUS
    ),
    default!(
        "防御の定数",
        "StatusCalculate_ConstPlus_Defense",
        "50",
        STATUS
    ),
    setting!(
        "作業速度の種族係数",
        "StatusCalculate_TribeMultiply_CraftSpeed",
        "0.7",
        STATUS
    ),
    default!(
        "個体値 1 あたり",
        "StatusCalculate_Talent_PerAdd",
        "0.003",
        STATUS
    ),
    default!("パルソウル HP", "AddMaxHPPerHPRank", "0.03", STATUS),
    default!("パルソウル 攻撃", "AddAttackPerAttackRank", "0.03", STATUS),
    default!(
        "パルソウル 防御",
        "AddDefencePerDefenceRank",
        "0.03",
        STATUS
    ),
    default!(
        "パルソウル 作業速度",
        "AddWorkSpeedPerWorkSpeedRank",
        "0.03",
        STATUS
    ),
    setting!("信頼度の下限", "FriendshipPoint_Min", "0", STATUS),
    default!("信頼度の上限", "FriendshipPoint_Max", "250000", STATUS),
    default!("ニックネームの長さ", "NickNameMaxLength", "24", SAVE),
    default!(
        "能力の振り分けの上限",
        "MaxUseablePoint_SumStatusPointAndExStatusPoint_PerParameter",
        "50",
        SAVE
    ),
    setting!("アイテムの売値の倍率", "SellItemRate", "0.1", PRICE),
    setting!("パルの売値 A", "PalPriceConstantValueA", "0.038", PRICE),
    setting!("外見の色の上限", "CharacterMakeColorLimit_SV", "1.7", LOOKS),
    setting!("作業適性の上限", "WorkSuitabilityMaxRank", "10", STATUS),
    code!(
        "パッシブによる作業適性の加算",
        "0x1430087C0, 0x1431FEC00",
        "Base = 0 → 0 · Base > 0 → min(MaxRank, Base + Saved + ★ + Σ ToSelf[182 + i] (WorkSuitabilityAddRank_*))",
        STATUS
    ),
    code!(
        "攻撃・防御・HP の切り捨て",
        "CalcShotAttack 0x142FCF300, DEF 0x142FD03E0, HP 0x142FD09B0",
        "a = trunc(Lv·LevelMultiply·(1 + IV·Talent_PerAdd)·X + ConstPlus); b = trunc(a·(1 + (Rank − 1)·GenkaiToppa_PerAdd)); c = trunc(b·(1 + Souls·AddXPerXRank))",
        STATUS
    ),
    code!(
        "作業速度の式",
        "0x142FCFB60 (constant 0x146843930), → 0x142EF8960",
        "b = trunc(trunc((CraftSpeed + trust) · TribeMultiply_CraftSpeed) · (1 + 0.1·(Rank − 1))); shown = RoundToInt(b · (1 + Souls·AddWorkSpeedPerWorkSpeedRank) · (1 + Σ passives %)) (0x1430027D0)",
        STATUS
    ),
    setting!(
        "連れ歩きのレベル差の上限",
        "OtomoLevelSyncAddMaxLevel",
        "0",
        STATUS
    ),
    code!(
        "連れ歩きのレベル補正",
        "CalcCorrectedLevel 0x142F032D0, UI 0x142EE99A0",
        "OverrideLevel > 0 → OverrideLevel · Otomo → ATK, DEF = f(min(Level, TrainerLevel + OtomoLevelSyncAddMaxLevel)), HP = f(Level)",
        STATUS
    ),
    code!(
        "拠点での作業量",
        "WorkAmountBySec 0x14342D190, 0x143002810, GetCraftSpeedBuffRate 0x1430021C0",
        "RoundToInt(CraftSpeeds[kind][rank] · M) · (Anyone ∨ Player) → RoundToInt(CraftSpeed · M) · M = Souls × Sickness × Food × Hunger% × Passives × Camp · × WorkSpeedRate",
        STATUS
    ),
    code!(
        "スキルの実農園",
        "0x1430BC290, DT_MapObjectFarmSkillFruitsLottery, FarmSkillFruitsLotteryExcludeItemIds",
        "植えた実 15、同属性のレア度 1 / 2 / 3 → 15 / 7 / 3、∅ 60、SkillCard_Psychokinesis 0",
        CAUGHT
    ),
    code!(
        "アイテムの売値",
        "CalcItemSellPrice 0x1432F5CA0, ← 0x142CE7EF1, 0x1431731C9",
        "⌊n · Price · round₆(buff · SellItemRate) + 0.0001⌋",
        PRICE
    ),
    code!(
        "パルの売値",
        "CalcPalSellPrice 0x1432F6180",
        "Imported ? ImportedPalSellPrice : max(1, ⌊trunc((1 + (Lv − 1)·PalPriceConstantValueA) · Price) · round₆(buff)⌋)",
        PRICE
    ),
    Fact {
        label: "濃縮に必要な数（★0 から）",
        kind: Kind::Setting,
        source: "CharacterRankUpRequiredNumMap · 0x14300A470 · RankUpExp ≥ CharacterRankUpRequiredNumMap[Rank] → Rank++",
        baseline: "4 / 8 / 12 / 24",
        used_by: SAVE,
        read: Some(|r| {
            let s = &r.settings.rank_up;
            (!s.is_empty()).then(|| s.iter().map(u16::to_string).collect::<Vec<_>>().join(" / "))
        }),
    },
    code!(
        "プレイヤー経験値の表の移行",
        "0x14300C4E0 (pal.ExpTableMigration), DT_PalExpTable_V1, ExpTableMigrationVersion",
        "flag < 1: Exp = max(New(L), New(L) + trunc((New(L+1) − New(L)) · clamp((E − Old(L)) / (Old(L+1) − Old(L)), 0, 0.999999))); flag = 1",
        SAVE
    ),
    code!(
        "経験値不足の補正",
        "0x14300DD90",
        "Exp < Total(Level) → Exp = Total(Level), ΔLevel = 0",
        SAVE
    ),
    code!(
        "個別アイテムの ID 検査",
        "InvalidDynamicItemStaticId 0x1432D1A80 → 0x1432EDD70",
        "DynamicItemSaveData.ID ∉ DT_ItemDataTable → ワールドを読み込めません",
        SAVE
    ),
    code!(
        "プレイヤーの収納先の作り直し",
        "RepairSaveData 0x142FDE070",
        "手持ち・ボックス・持ち物の欠けた入れ物を空で再作成",
        SAVE
    ),
    code!(
        "読み込み時の整え",
        "0x14300A470, 0x143017A30",
        "len(NickName) ≤ NickNameMaxLength · trim(NickName) = ∅ → ∅ · StatusPoint[i] ?? 0 (i = 1…6) · RankUpExp ≥ CharacterRankUpRequiredNumMap[Rank] → Rank++",
        SAVE
    ),
    code!(
        "旧アイテム ID の置き換え",
        "DT_PalStaticItemIdRedirectData",
        "SourceItemIds → DestinationItemId",
        "アイテムの追加"
    ),
    code!(
        "ラッキー個体の出現率",
        "0x1433D3760, RarePal_AppearanceProbability",
        "rand < 0.1 × 0.01 (0.1 %)",
        CAUGHT
    ),
    code!(
        "野生のパッシブの個数",
        "PassiveSkillAppendNumWeights (0x142FBE0F0)",
        "min(n, 4 − n_fixed) · n = 0 / 1 / 2 / 3 / 4 → 10 / 76 / 10 / 3 / 1 %",
        CAUGHT
    ),
    Fact {
        label: "最初から解放されている技術",
        kind: Kind::Setting,
        source: "DefaultUnlockTechnology",
        baseline: "Workbench / Product_Pickaxe_Grade_01 / Product_Axe_Grade_01 / HandTorch / Battle_MeleeWeapon_Bat",
        used_by: "図鑑のテクノロジー",
        read: Some(|r| {
            let s = &r.settings.default_techs;
            (!s.is_empty()).then(|| s.join(" / "))
        }),
    },
];

fn count(r: &Read, stem: &str) -> Option<String> {
    let rows = rows(r, stem);
    (!rows.is_empty()).then(|| rows.len().to_string())
}

/// How a value stands against its baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Same,
    Changed(String),
    /// Could not be read this time.
    Missing,
    /// Held in code or animations: checked in [`READ_FROM`] only.
    ByHand,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub fact: usize,
    pub state: State,
    pub reason: Option<String>,
}

/// Every fact against its baseline.
pub fn check(r: &Read) -> Vec<Status> {
    FACTS
        .iter()
        .enumerate()
        .map(|(fact, f)| {
            let mut reason = None;
            let state = match f.read {
                None => State::ByHand,
                Some(read) => match read(r) {
                    None if f.kind == Kind::Default => State::ByHand,
                    None => State::Missing,
                    Some(v)
                        if matches!(f.kind, Kind::Code | Kind::Timing)
                            && (v.starts_with("確かめられません（")
                                || v.starts_with("測れません（")) =>
                    {
                        reason = Some(v);
                        State::Missing
                    }
                    Some(v) if v == f.baseline => State::Same,
                    Some(v) => State::Changed(v),
                },
            };
            Status {
                fact,
                state,
                reason,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_settings() {
        let mut settings = GameSettings::default();
        let tables = BTreeMap::new();
        let r = Read {
            settings: &settings,
            tables: &tables,
            measured: None,
        };
        let at = |label: &str| FACTS.iter().position(|f| f.label == label).unwrap();
        let s = check(&r);
        // A code default stands until the blueprint sets it.
        assert_eq!(s[at("突然変異の基本確率")].state, State::ByHand);
        assert_eq!(
            s[at("配合の子がアルファパルになる確率")].state,
            State::Missing
        );
        assert_eq!(s[at("属性の強弱")].state, State::ByHand);
        settings.values.insert("Combi_MutationRate".into(), 0.02);
        settings
            .values
            .insert("Combi_BossPalRate".into(), 0.05000000074505806);
        let r = Read {
            settings: &settings,
            tables: &tables,
            measured: None,
        };
        let s = check(&r);
        assert_eq!(
            s[at("突然変異の基本確率")].state,
            State::Changed("0.02".into())
        );
        assert_eq!(s[at("配合の子がアルファパルになる確率")].state, State::Same);
    }

    /// The ledger keeps step with the values the editor holds itself.
    #[test]
    fn held_values() {
        let at = |label: &str| FACTS.iter().find(|f| f.label == label).unwrap();
        assert_eq!(
            at("武器ごとの射撃間隔・装填・オーバーヒート").baseline,
            super::super::reference::PACE_COUNT.to_string()
        );
        assert_eq!(
            at("配合の子がアルファパルになる確率").baseline,
            BOSS_PAL_RATE.to_string()
        );
        let rules = super::super::reference::MutationRules::default();
        assert_eq!(at("突然変異の基本確率").baseline, rules.rate.to_string());
        assert_eq!(
            at("特別な突然変異になる確率").baseline,
            rules.special_rate.to_string()
        );
        assert_eq!(
            at("特別な突然変異になれる子の配合ランク").baseline,
            rules.special_threshold.to_string()
        );
        assert_eq!(
            at("突然変異の個体値の下限").baseline,
            rules.min_talent.to_string()
        );
    }
}

#[cfg(test)]
mod baseline_tests {
    use super::*;

    /// Every number the editor computes with is a fact with the same
    /// baseline, so a game update that changes one is listed.
    #[test]
    fn baselines_are_facts() {
        for (name, value) in crate::assets::BASELINE {
            let fact = FACTS
                .iter()
                .find(|f| f.source == *name)
                .unwrap_or_else(|| panic!("{name} is not a fact"));
            let listed: f64 = fact.baseline.parse().expect("number");
            assert!((listed - value).abs() < 1e-9, "{name}: {listed} ≠ {value}");
        }
        assert_eq!(
            crate::save::MAX_NAME as i64,
            crate::assets::baseline_int("NickNameMaxLength")
        );
    }
}
