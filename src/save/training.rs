//! Defaults omitted by the game are materialized only when explicitly edited.
use super::gvas::Fields;
use crate::gate::limits;
use anyhow::{Result, ensure};

/// The longest nickname, in UTF-16 units: the game cuts a longer one on
/// load (NickNameMaxLength; see `crate::assets::BASELINE`).
pub const MAX_NAME: usize = 24;

/// The pals of its kind a condensation from ★0 to ★3 takes
/// (CharacterRankUpRequiredNumMap). On load the game raises the rank while
/// the saved progress reaches the next step, and clears it at the top.
pub const RANK_UP: [u16; 4] = [4, 8, 12, 24];

/// The trust points a pal may hold (FriendshipPoint_Min to _Max).
pub fn friendship_range() -> std::ops::RangeInclusive<i32> {
    use crate::assets::baseline_int;
    baseline_int("FriendshipPoint_Min") as i32..=baseline_int("FriendshipPoint_Max") as i32
}
pub const MALE: &str = "EPalGenderType::Male";
pub const FEMALE: &str = "EPalGenderType::Female";
pub const WORK_COUNT: usize = 13;
pub const WORK_IDS: [&str; WORK_COUNT] = [
    "EmitFlame",
    "Watering",
    "Seeding",
    "GenerateElectricity",
    "Handcraft",
    "Collection",
    "Deforest",
    "Mining",
    "OilExtraction",
    "ProductMedicine",
    "Cool",
    "Transport",
    "MonsterFarm",
];
pub(super) const SOULS: [&str; 4] = ["Rank_HP", "Rank_Attack", "Rank_Defence", "Rank_CraftSpeed"];
pub(super) const WORK: &str = "GotWorkSuitabilityAddRankList";
pub(super) const ARRAY: &str = "ArrayProperty:StructProperty";
pub(super) const ENTRY: &str = "StructProperty:PalWorkSuitabilityInfo";
pub(super) const KIND: &str = "EnumProperty:EPalWorkSuitability";
pub(super) const GENDER: &str = "EnumProperty:EPalGenderType";
pub(super) const HEALTH: &str = "EnumProperty:EPalStatusPhysicalHealthType";
pub(super) const HUNGER: &str = "EnumProperty:EPalStatusHungerType";
pub(super) const SICK: &str = "EnumProperty:EPalBaseCampWorkerSickType";
/// EPalStatusPhysicalHealthType by `Training::health`: healthy, minor
/// injury, severe injury, dying.
pub const HEALTHS: [&str; 4] = ["Healthful", "MinorInjury", "Severe", "Dying"];
/// EPalStatusHungerType by `Training::hunger`.
pub const HUNGERS: [&str; 3] = ["Default", "Hunger", "Starvation"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Training {
    pub nickname: String,
    /// Empty means the property is absent (no gender).
    pub gender: String,
    /// Stored as 1..=5. The game displays zero to four stars.
    pub rank: u8,
    pub progress: u16,
    pub souls: [u8; 4],
    pub awakened: bool,
    /// The partner skill turned off (bIsPartnerSkillSealed), which the game
    /// offers for a few species only.
    pub sealed: bool,
    pub work: [i32; WORK_COUNT],
    pub friendship: i32,
    pub favorite: u8,
    /// The conditions the status screen tags: injury (an index into
    /// `HEALTHS`), hunger (into `HUNGERS`) and the camp sickness (into
    /// `SICKNESSES`).
    pub health: u8,
    pub hunger: u8,
    pub sick: Option<u8>,
}

pub(super) fn work_index(d: &[u8], f: &Fields) -> Result<Option<usize>> {
    let name = f.get("WorkSuitability", KIND)?.text(d)?;
    Ok(name
        .strip_prefix("EPalWorkSuitability::")
        .and_then(|id| WORK_IDS.iter().position(|s| s.eq_ignore_ascii_case(id))))
}

impl Training {
    pub(super) fn read(d: &[u8], f: &Fields) -> Result<Self> {
        let byte = |key, default| -> Result<u8> {
            Ok(f.optional(key, "ByteProperty:None")?
                .map(|t| t.value::<1>(d))
                .transpose()?
                .map_or(default, |v| v[0]))
        };
        let text = |key, ty| -> Result<String> {
            Ok(f.optional(key, ty)?
                .map(|t| t.text(d))
                .transpose()?
                .unwrap_or_default())
        };
        let mut nickname = text("NickName", "StrProperty")?;
        if nickname.is_empty() {
            nickname = text("FilteredNickName", "StrProperty")?;
        }
        let mut gender = text("Gender", GENDER)?;
        if gender == "EPalGenderType::None" {
            gender.clear();
        }
        let mut work = [0; WORK_COUNT];
        if let Some(list) = f.optional(WORK, ARRAY)? {
            let (n, mut r) = list.reader(d).struct_array(WORK, ENTRY)?;
            let mut seen = [false; WORK_COUNT];
            for _ in 0..n {
                let item = r.fields()?;
                if let Some(i) = work_index(d, &item)? {
                    ensure!(!seen[i], "作業適性が重複しています");
                    seen[i] = true;
                    work[i] = item
                        .optional("Rank", "IntProperty")?
                        .map(|v| v.value(d).map(i32::from_le_bytes))
                        .transpose()?
                        .unwrap_or_default();
                }
            }
            r.done()?;
        }
        let mut souls = [0; 4];
        for (i, key) in SOULS.into_iter().enumerate() {
            souls[i] = byte(key, 0)?;
        }
        let tail = |key, ty| -> Result<String> {
            let v = text(key, ty)?;
            Ok(v.rsplit("::").next().unwrap_or_default().to_owned())
        };
        let at = |list: &[&str], v: &str| list.iter().position(|s| *s == v).map(|i| i as u8);
        // A missing enum is the game default. Preserve unrecognised
        // values as read-only so unrelated changes can still round-trip.
        let health = if f.map.contains_key("PhysicalHealth") {
            at(&HEALTHS, &tail("PhysicalHealth", HEALTH)?).unwrap_or(u8::MAX)
        } else {
            0
        };
        let hunger = if f.map.contains_key("HungerType") {
            at(&HUNGERS, &tail("HungerType", HUNGER)?).unwrap_or(u8::MAX)
        } else {
            0
        };
        let sick = if f.map.contains_key("WorkerSick") {
            let key = tail("WorkerSick", SICK)?;
            (!matches!(key.as_str(), "NoneSick" | "None"))
                .then(|| at(&super::SICKNESSES, &key).unwrap_or(u8::MAX))
        } else {
            None
        };
        Ok(Self {
            nickname,
            gender,
            work,
            souls,
            rank: byte("Rank", 1)?,
            progress: f
                .optional("RankUpExp", "UInt16Property")?
                .map(|t| t.value(d).map(u16::from_le_bytes))
                .transpose()?
                .unwrap_or(0),
            awakened: f.flag("bIsAwakening")?,
            sealed: f.flag("bIsPartnerSkillSealed")?,
            friendship: f
                .optional("FriendshipPoint", "IntProperty")?
                .map(|t| t.value(d).map(i32::from_le_bytes))
                .transpose()?
                .unwrap_or(0),
            favorite: byte("FavoriteIndex", 0)?,
            health,
            hunger,
            sick,
        })
    }

    pub fn next_rank(&self) -> u16 {
        RANK_UP
            .get(usize::from(self.rank).wrapping_sub(1))
            .copied()
            .unwrap_or(0)
    }

    /// Shared by the inline preview and the save gate. An empty name
    /// restores the species name. Count UTF-16 units as the game does.
    pub fn validate_nickname(name: &str) -> Result<()> {
        ensure!(
            name.encode_utf16().count() <= MAX_NAME
                && !name.chars().any(char::is_control)
                && (name.is_empty() || !name.trim().is_empty()),
            "ニックネームは空白のみを避け、24 文字以内で指定してください"
        );
        Ok(())
    }

    /// The same basic invariants apply on both sides of the acquisition gate.
    /// Preserve unknown source values on unrelated edits.
    pub(crate) fn validate(&self, old: &Self) -> Result<()> {
        if self.nickname != old.nickname {
            Self::validate_nickname(&self.nickname)?;
        }
        ensure!(
            self.gender == old.gender || matches!(self.gender.as_str(), "" | MALE | FEMALE),
            "性別の値が不正です"
        );
        if self.rank != old.rank || self.progress != old.progress {
            ensure!((1..=limits::RANK).contains(&self.rank), "濃縮は★0〜4 です");
            ensure!(
                self.progress == 0 || self.progress < self.next_rank(),
                "次の濃縮に必要な数未満にしてください。★4 では進捗は 0 です"
            );
        }
        for (v, prev) in self.souls.iter().zip(old.souls) {
            ensure!(
                *v == prev || *v <= limits::SOUL,
                "パルソウル強化は各 0〜20 です"
            );
        }
        ensure!(
            self.friendship == old.friendship || friendship_range().contains(&self.friendship),
            "信頼度ポイントが範囲外です"
        );
        ensure!(
            self.favorite == old.favorite || self.favorite <= 3,
            "お気に入りは 0〜3 です"
        );
        ensure!(
            (old.health != u8::MAX || self.health == old.health)
                && (old.hunger != u8::MAX || self.hunger == old.hunger)
                && (old.sick != Some(u8::MAX) || self.sick == old.sick),
            "不明な状態は変更できません"
        );
        if self.health != old.health {
            ensure!(
                old.health != 3 && (self.health as usize) < HEALTHS.len() - 1,
                "戦闘不能の状態は変更・付与できません"
            );
        }
        ensure!(
            self.hunger == old.hunger || (self.hunger as usize) < HUNGERS.len(),
            "空腹の状態が不正です"
        );
        ensure!(
            self.sick == old.sick
                || self
                    .sick
                    .is_none_or(|i| usize::from(i) < super::SICKNESSES.len()),
            "病気の種類が不正です"
        );
        for (&v, prev) in self.work.iter().zip(old.work) {
            ensure!(
                v == prev || (0..=10).contains(&v),
                "作業適性の追加値が範囲外です"
            );
        }
        Ok(())
    }
}

#[test]
fn nickname_budget_matches_game_utf16_length() {
    assert!(Training::validate_nickname("").is_ok());
    assert!(Training::validate_nickname(&"あ".repeat(MAX_NAME)).is_ok());
    assert!(Training::validate_nickname(&"🐾".repeat(MAX_NAME / 2)).is_ok());
    assert!(Training::validate_nickname(&format!("{}あ", "🐾".repeat(MAX_NAME / 2))).is_err());
    assert!(Training::validate_nickname("A\nB").is_err());
}
