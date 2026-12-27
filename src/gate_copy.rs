use super::{Game, Mode, Report};
use crate::gate::limits;
use crate::save::{FEMALE, MALE, Pal, Stats, World};
use anyhow::{Context, Result, ensure};
use rand::{Rng, seq::SliceRandom};
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub struct Variation {
    pub passives: bool,
    pub gender: bool,
    pub iv: bool,
}
impl Variation {
    pub fn any(self) -> bool {
        self.passives || self.gender || self.iv
    }
    pub fn available(self, g: &Game, p: &Pal, s: &Stats) -> Self {
        Self {
            passives: self.passives && s.passives.windows(2).any(|a| a[0] != a[1]),
            gender: self.gender
                && matches!(s.training.gender.as_str(), MALE | FEMALE)
                && g.can_be(p, MALE)
                && g.can_be(p, FEMALE),
            iv: self.iv && s.iv.iter().flatten().any(|&n| n < 100),
        }
    }

    fn sample(self, s: &Stats, male: i32, rng: &mut impl Rng) -> Stats {
        let mut next = s.clone();
        if self.passives {
            // Only enabled for at least two distinct entries. Rejection keeps
            // the remaining permutations equally likely, including with two skills.
            while next.passives == s.passives {
                next.passives.shuffle(rng);
            }
        }
        if self.gender {
            next.training.gender = if rng.random_range(0..100) < male {
                MALE
            } else {
                FEMALE
            }
            .into();
        }
        if self.iv {
            for n in next.iv.iter_mut().flatten().filter(|n| **n < limits::IV) {
                *n = (*n + rng.random_range(1..limits::IV)) % limits::IV;
            }
        }
        next
    }
}

pub struct CopyRequest<'a> {
    pub source: usize,
    pub player: usize,
    pub stats: &'a Stats,
    pub count: usize,
    /// None is an exact copy. A random copy requires a usable selected field.
    pub variation: Option<Variation>,
}

impl Game {
    fn validate_copy(&self, base: &Pal, stats: &Stats, mode: Mode) -> Result<Report> {
        let mut report = self.validate(base, stats, mode)?;
        ensure!(
            ![&stats.passives, &stats.learned, &stats.equipped]
                .iter()
                .any(|ids| super::duplicates(ids)),
            "同じスキルを重複して指定できません"
        );
        ensure!(
            stats.iv.iter().flatten().all(|&n| n <= limits::IV)
                && stats.level.is_none_or(|n| (1..=limits::LEVEL).contains(&n))
                && stats.passives.len() <= limits::PASSIVES
                && stats.equipped.len() <= limits::EQUIPPED,
            "複製元の個体値・レベル・スキル数を確認してください"
        );
        ensure!(
            mode == Mode::Cheat || report.issues.is_empty(),
            "Standard mode では複製できません　{}",
            report.issues.join(" ／ ")
        );
        self.note_experience(stats, &mut report);
        Ok(report)
    }
    pub(crate) fn validate_import(&self, p: &Pal, mode: Mode) -> Result<()> {
        self.validate_copy(p, &p.stats, mode).map(|_| ())
    }
    pub fn validate_change(
        &self,
        w: &World,
        i: usize,
        stats: &Stats,
        mode: Mode,
    ) -> Result<Report> {
        let base = w.pals.get(w.origin(i)).context("個体が見つかりません")?;
        if i >= w.original_count() {
            self.validate_copy(base, stats, mode)
        } else {
            self.validate(base, stats, mode)
        }
    }
    pub fn duplicate(
        &self,
        w: &mut World,
        request: CopyRequest<'_>,
        mode: Mode,
    ) -> Result<Range<usize>> {
        let CopyRequest {
            source,
            player,
            stats,
            count,
            variation,
        } = request;
        let (_, slots) = w.copy_slots(source, player)?;
        ensure!(
            count > 0 && count <= slots.len(),
            "複製数は 1〜{} 体の範囲で指定してください",
            slots.len()
        );
        let base = &w.pals[w.origin(source)];
        let generated = self.generate(base, stats, mode, count, variation)?;
        let range = w.stage_copies(source, player, generated)?;
        let (originals, added) = w.pals.split_at_mut(range.start);
        for copy in added {
            self.limit_copy_hp(&originals[source], copy);
        }
        Ok(range)
    }
    pub(crate) fn generate(
        &self,
        base: &Pal,
        stats: &Stats,
        mode: Mode,
        count: usize,
        variation: Option<Variation>,
    ) -> Result<Vec<([u8; 16], Stats)>> {
        self.validate_copy(base, stats, mode)?;
        let fields = variation.unwrap_or_default().available(self, base, stats);
        ensure!(
            variation.is_none() || fields.any(),
            "ランダムに変更できる項目を選択してください"
        );
        let male = self.growth(base).map_or(-1, |v| v.male_percent);
        let mut rng = rand::rng();
        let mut generated = Vec::with_capacity(count);
        for _ in 0..count {
            let next = fields.sample(stats, male, &mut rng);
            if fields.any() {
                self.validate_copy(base, &next, mode)?;
            }
            let id: [u8; 16] = rng.random();
            generated.push((id, next));
        }
        Ok(generated)
    }
}
