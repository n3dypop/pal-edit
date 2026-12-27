use super::{Game, Mode, Report};
use crate::gate::limits;
use crate::{
    learn::Growth,
    save::{FEMALE, MALE, Pal, Training, WORK_COUNT, WORK_IDS},
};
use anyhow::{Result, ensure};
use std::ops::RangeInclusive;

pub const WORK_LABELS: [&str; WORK_COUNT] = [
    "火おこし",
    "水やり",
    "種まき",
    "発電",
    "手作業",
    "採集",
    "伐採",
    "採掘",
    "採油",
    "製薬",
    "冷却",
    "運搬",
    "牧場",
];

pub fn gender_name(value: &str) -> &'static str {
    match value {
        MALE => "オス",
        FEMALE => "メス",
        "" => "性別なし",
        _ => "不明",
    }
}

/// Validated range for saves understood by the editor.
pub const PAL_LEVEL_LIMIT: u8 = crate::gate::limits::LEVEL;
impl Game {
    pub fn pal_level_limit(&self) -> u8 {
        let n = self.settings.number("CharacterMaxLevel");
        if n.is_finite() && n >= 1. && n.fract() == 0. {
            (n as u8).min(PAL_LEVEL_LIMIT)
        } else {
            PAL_LEVEL_LIMIT
        }
    }

    pub fn gender_percentages(&self, id: &str) -> Option<(i32, i32)> {
        match self
            .learn
            .growth
            .get(&id.to_ascii_lowercase())?
            .male_percent
        {
            -1 => Some((0, 0)),
            n @ 0..=100 => Some((n, 100 - n)),
            _ => None,
        }
    }

    pub fn growth(&self, p: &Pal) -> Option<&Growth> {
        self.learn.growth.get(&p.id.to_ascii_lowercase())
    }

    pub fn can_be(&self, p: &Pal, gender: &str) -> bool {
        self.growth(p).is_some_and(|spec| match gender {
            MALE => spec.male_percent > 0,
            FEMALE => (0..100).contains(&spec.male_percent),
            "" => spec.male_percent == -1,
            _ => false,
        })
    }

    /// A row of the game's common UI text, such as a condition's name.
    pub fn ui_text(&self, key: &str) -> Option<&str> {
        self.ui_texts
            .get_or_init(|| self.assets.texts("DT_UI_Common_Text").unwrap_or_default())
            .get(&key.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// Whether the game's status screen offers to turn this Pal's partner
    /// skill off: its own partner skill row is marked bIsFunnelPal_ForUI.
    pub fn can_seal(&self, p: &Pal) -> bool {
        let funnels = self.funnels.get_or_init(|| {
            self.assets
                .data_table("DT_PartnerSkillParameter")
                .map(|t| {
                    t.rows
                        .iter()
                        .filter(|(_, r)| {
                            matches!(
                                r.get("bIsFunnelPal_ForUI"),
                                Some(crate::assets::datatable::Value::Bool(true))
                            )
                        })
                        .map(|(k, _)| k.to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default()
        });
        funnels.contains(&p.id.to_ascii_lowercase())
    }

    pub fn crystals(&self, p: &Pal) -> Vec<&'static str> {
        self.growth(p)
            .into_iter()
            .flat_map(|spec| spec.elements)
            .filter_map(|id| match self.learn.crystals.get(&id)?.as_str() {
                "Neutral" => Some("無"),
                "Fire" => Some("炎"),
                "Water" => Some("水"),
                "Grass" => Some("草"),
                "Electric" => Some("雷"),
                "Ice" => Some("氷"),
                "Ground" => Some("地"),
                "Dark" => Some("闇"),
                "Dragon" => Some("竜"),
                _ => None,
            })
            .collect()
    }

    pub fn book(&self, i: usize) -> bool {
        WORK_IDS.get(i).is_some_and(|id| {
            self.learn
                .books
                .get(&(i as u8 + 1))
                .is_some_and(|key| key == id)
        })
    }

    /// Displayed levels include the form's base and the current condensation
    /// bonus. A single-value range permits clearing a stored bonus only.
    pub fn work_levels(
        &self,
        p: &Pal,
        rank: u8,
        mode: Mode,
    ) -> Option<[RangeInclusive<u8>; WORK_COUNT]> {
        if !(1..=limits::RANK).contains(&rank) {
            return None;
        }
        let spec = self.growth(p)?;
        let floor = spec.minimum(rank);
        Some(std::array::from_fn(|i| {
            let allowed = self.book(i) && (spec.base[i] > 0 || mode == Mode::Cheat);
            floor[i]..=if allowed { 10 } else { floor[i] }
        }))
    }

    /// A single click must not assign new jobs or clear unrelated bonuses,
    /// including when cheat mode is enabled.
    pub fn max_native_work(&self, p: &Pal, t: &Training) -> Option<[i32; WORK_COUNT]> {
        let ranges = self.work_levels(p, t.rank, Mode::Normal)?;
        Some(std::array::from_fn(|i| {
            let range = &ranges[i];
            if *range.start() > 0 && self.book(i) {
                i32::from(range.end() - range.start())
            } else {
                t.work[i]
            }
        }))
    }

    pub fn trust_rank(&self, points: i32) -> i32 {
        self.learn
            .trust
            .iter()
            .rev()
            .find_map(|(&rank, &min)| (points >= min).then_some(rank))
            .unwrap_or(-3)
    }

    fn growth_issues(&self, p: &Pal, t: &Training, prior: Option<&Training>) -> Vec<String> {
        let mut errors = vec![];
        let Some(profile) = self.growth(p) else {
            if prior.is_none_or(|old| {
                old.gender != t.gender
                    || old.work != t.work
                    || old.rank != t.rank
                    || old.awakened != t.awakened
            }) {
                errors.push("育成条件　種別が本体のパラメータ表にありません".into());
            }
            return errors;
        };
        if prior.is_none_or(|old| old.gender != t.gender) && !self.can_be(p, &t.gender) {
            errors.push(format!(
                "性別　この種別では「{}」を確認できません",
                gender_name(&t.gender)
            ));
        }
        if t.sealed && prior.is_none_or(|old| !old.sealed) && !self.can_seal(p) {
            errors.push("パートナースキル　この種別はパートナースキルをオフにできません".into());
        }
        if t.awakened && prior.is_none_or(|old| !old.awakened) && self.crystals(p).is_empty() {
            errors.push("覚醒　この種別に対応する覚醒晶がありません".into());
        }
        let floor = profile.minimum(t.rank);
        for (i, &extra) in t.work.iter().enumerate() {
            if extra == 0 || prior.is_some_and(|old| old.work[i] == extra && old.rank == t.rank) {
                continue;
            }
            if profile.base[i] == 0 || !self.book(i) {
                errors.push(format!(
                    "{}　元の適性または対応する専門書がありません",
                    WORK_LABELS[i]
                ));
            } else if !(0..=10 - i32::from(floor[i])).contains(&extra) {
                errors.push(format!(
                    "{}　基礎値と濃縮を含む上限は Lv.10 です",
                    WORK_LABELS[i]
                ));
            }
        }
        errors
    }

    pub(super) fn audit_training(&self, p: &Pal, t: &Training, report: &mut Report) {
        report.issues.extend(self.growth_issues(p, t, None));
        if !(1..=limits::RANK).contains(&t.rank) {
            report.issues.push("濃縮　ランクが範囲外です".into());
        }
        if t.souls.iter().any(|&n| n > limits::SOUL) {
            report
                .issues
                .push("パルソウル　強化段階の上限は 20 です".into());
        }
        if t.favorite > 3 {
            report.issues.push("お気に入り　未対応の分類です".into());
        }
    }

    pub(super) fn validate_training(&self, p: &Pal, t: &Training, mode: Mode) -> Result<()> {
        let original = &p.stats.training;
        if t == original {
            return Ok(());
        }
        t.validate(original)?;
        if mode == Mode::Normal {
            let issues = self.growth_issues(p, t, Some(original));
            ensure!(issues.is_empty(), "{}", issues.join(" ／ "));
            // A condition can be given in Standard mode, as the game gives
            // it; easing or curing one takes medicine or rest in the game.
            ensure!(
                t.health >= original.health
                    && t.hunger >= original.hunger
                    && (t.sick == original.sick || original.sick.is_none()),
                "セーブにある状態を軽くする・治すには Extended mode が必要です"
            );
        }
        if original.work == t.work && original.rank == t.rank {
            return Ok(());
        }
        let levels = self.work_levels(p, t.rank, mode);
        ensure!(
            original.work == t.work || levels.is_some(),
            "種別と濃縮ランクを確認できないため作業適性を変更できません"
        );
        for (i, &n) in t.work.iter().enumerate() {
            if (original.work[i] != n || original.rank != t.rank) && n != 0 {
                ensure!(
                    levels.as_ref().is_some_and(|ranges| {
                        let range = &ranges[i];
                        (1..=i32::from(range.end() - range.start())).contains(&n)
                    }),
                    "{}　専門書が無効、または合計が Lv.10 を超えています",
                    WORK_LABELS[i]
                );
            }
        }
        Ok(())
    }
}

impl Report {
    /// Retained progress is independent of acquisition. Training::validate
    /// checks any change to the rank or its progress against the current table.
    pub(super) fn with_progress(mut self, t: &Training) -> Self {
        if (1..=limits::RANK).contains(&t.rank) && t.progress > 0 && t.progress >= t.next_rank() {
            self.issues.push(if t.rank == 5 {
                format!("濃縮　★4 に進捗 {} が残っています。ランクを維持して 0 に戻せます",t.progress)
            } else {
                format!("濃縮　★{}の進捗 {} は現行の必要数 {} 以上です。旧版からの持ち越しの可能性があります",t.rank - 1,t.progress,t.next_rank())
            });
        }
        self
    }
}
