//! Portable training data, without instance, account, inventory or guild data.
use crate::{
    gate::{Game, Mode, SUPPORTED_GAME},
    save::{Stats, WORK_COUNT, World},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Level,
    Talent,
    Rank,
    Souls,
    Work,
    Friendship,
    Awakened,
    Gender,
    Passives,
    Moves,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    schema: u32,
    game: String,
    pub species: String,
    pub level: u8,
    pub iv: [u8; 3],
    pub rank: u8,
    pub progress: u16,
    pub souls: [u8; 4],
    pub work: [i32; WORK_COUNT],
    pub friendship: i32,
    pub awakened: bool,
    pub gender: String,
    pub passives: Vec<String>,
    pub learned: Vec<String>,
    pub equipped: Vec<String>,
    /// Conditions to give a pal made from this (see `Training::health`).
    /// Generation only: a captured preset leaves them healthy.
    #[serde(default)]
    pub health: u8,
    #[serde(default)]
    pub hunger: u8,
    #[serde(default)]
    pub sick: Option<u8>,
}

const LIMIT: u64 = 262144;
impl Preset {
    pub fn capture(id: &str, s: &Stats) -> Self {
        let t = &s.training;
        // Native skills can be equipped without an explicit MasteredWaza row.
        // A portable build must keep those moves when applied to another Pal.
        let mut learned = s.learned.clone();
        for id in &s.equipped {
            if !learned.iter().any(|v| v.eq_ignore_ascii_case(id)) {
                learned.push(id.clone());
            }
        }
        Self {
            schema: 1,
            game: SUPPORTED_GAME.to_string(),
            species: id.to_owned(),
            level: s.level.unwrap_or(1),
            iv: s.iv.map(|v| v.unwrap_or(0)),
            rank: t.rank,
            progress: t.progress,
            souls: t.souls,
            work: t.work,
            friendship: t.friendship,
            awakened: t.awakened,
            gender: t.gender.clone(),
            passives: s.passives.clone(),
            learned,
            equipped: s.equipped.clone(),
            health: 0,
            hunger: 0,
            sick: None,
        }
    }

    fn check(&self, g: &Game) -> Result<()> {
        ensure!(
            self.schema == 1 && self.game == SUPPORTED_GAME,
            "対応するプリセット形式とゲーム版を確認してください"
        );
        ensure!(
            g.assets.characters().iter().any(|c| c.id == self.species),
            "保存元の種別をゲーム本体で確認できません"
        );
        ensure!(
            (1..=80).contains(&self.level)
                && self.iv.iter().all(|&n| n <= 100)
                && self.souls.iter().all(|&n| n <= 20)
                && (1..=5).contains(&self.rank)
                && self.work.iter().all(|n| (0..=10).contains(n)),
            "プリセットの育成値が範囲外です"
        );
        ensure!(
            matches!(
                self.gender.as_str(),
                "" | crate::save::MALE | crate::save::FEMALE
            ),
            "性別が不正です"
        );
        ensure!(
            crate::save::friendship_range().contains(&self.friendship)
                && (self.progress == 0
                    || self.progress
                        < crate::save::RANK_UP
                            .get(usize::from(self.rank).wrapping_sub(1))
                            .copied()
                            .unwrap_or(0)),
            "信頼度または濃縮進捗が範囲外です"
        );
        for (v, limit, known) in [
            (&self.passives, 4, &g.learn.passives),
            (&self.learned, 4096, &g.learn.actions),
            (&self.equipped, 3, &g.learn.actions),
        ] {
            let mut seen = BTreeSet::new();
            ensure!(
                v.len() <= limit
                    && v.iter()
                        .all(|s| known.contains(s) && seen.insert(s.to_ascii_lowercase())),
                "未知の技・パッシブ、重複または上限超過があります"
            );
        }
        ensure!(
            self.equipped.iter().all(|s| self.learned.contains(s)),
            "装備技が習得技にありません"
        );
        Ok(())
    }
    pub fn load(path: &Path, g: &Game) -> Result<Self> {
        let mut bytes = vec![];
        let f = std::fs::File::open(path)?;
        ensure!(
            f.metadata()?.is_file(),
            "プリセットファイルを指定してください"
        );
        f.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= LIMIT,
            "プリセットのサイズが大きすぎます"
        );
        let result: Self =
            serde_json::from_slice(&bytes).context("プリセットの読み込みに失敗しました")?;
        result.check(g)?;
        Ok(result)
    }
    pub fn save(&self, path: &Path, g: &Game) -> Result<()> {
        self.check(g)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() as u64 <= LIMIT,
            "プリセットのサイズが大きすぎます"
        );
        crate::write_json(path, &bytes)
    }
    /// Start from a fresh game row. A template never supplies identity, rare
    /// flags, skin, owner, inventory, or merchant/quest data.
    pub fn generation_preview(&self, g: &Game, mode: Mode) -> Result<crate::save::Pal> {
        self.check(g)?;
        ensure!(
            !g.learn.is_human(&self.species),
            "テンプレートから生成できるのはパルだけです"
        );
        let mut pal = g.generation_preview(&self.species, None, self.level, mode)?;
        let mut stats = pal.stats.clone();
        stats.iv = self.iv.map(Some);
        stats.passives.clone_from(&self.passives);
        stats.learned.clone_from(&self.learned);
        stats.equipped.clone_from(&self.equipped);
        let t = &mut stats.training;
        t.rank = self.rank;
        t.progress = self.progress;
        t.souls = self.souls;
        t.work = self.work;
        t.friendship = self.friendship;
        t.awakened = self.awakened;
        t.gender.clone_from(&self.gender);
        t.health = self.health;
        t.hunger = self.hunger;
        t.sick = self.sick;
        ensure!(
            g.can_be(&pal, &t.gender),
            "テンプレートの性別が種族と一致しません"
        );
        g.validate(&pal, &stats, mode)?;
        pal.stats = stats;
        g.validate_import(&pal, mode)?;
        g.estimated_hp(&pal).context("初期HPを算出できません")?;
        Ok(pal)
    }

    /// Resolve this against every target before modifying a single record.
    pub fn prepare(
        &self,
        game: &Game,
        world: &World,
        current: &BTreeMap<usize, Stats>,
        ids: &[usize],
        parts: &BTreeSet<Part>,
        mode: Mode,
    ) -> Result<BTreeMap<usize, Stats>> {
        ensure!(
            !ids.is_empty() && !parts.is_empty(),
            "個体と反映する項目を選択してください"
        );
        let mut edits = current.clone();
        let mut changed = false;
        let mut seen = BTreeSet::new();
        for &i in ids {
            let p = world.pals.get(i).context("対象の個体がありません")?;
            ensure!(
                p.editable && seen.insert(i),
                "読み取り専用または重複した対象があります"
            );
            let original = current.get(&i).unwrap_or(&p.stats);
            let mut s = original.clone();
            for part in parts {
                let t = &mut s.training;
                match part {
                    Part::Level => {
                        let lv = original.level.unwrap_or(1);
                        if self.level != lv {
                            s.level = Some(self.level);
                            s.exp = Some(
                                *game
                                    .learn
                                    .exp
                                    .get(&self.level)
                                    .context("レベルが範囲外です")?,
                            );
                            for (n, id) in game.native(p) {
                                if *n > lv && *n <= self.level && !s.learned.contains(id) {
                                    s.learned.push(id.clone());
                                }
                            }
                        }
                    }
                    Part::Talent => s.iv = self.iv.map(Some),
                    Part::Rank => {
                        t.rank = self.rank;
                        t.progress = self.progress;
                    }
                    Part::Souls => t.souls = self.souls,
                    Part::Work => t.work = self.work,
                    Part::Friendship => t.friendship = self.friendship,
                    Part::Awakened => t.awakened = self.awakened,
                    Part::Gender => t.gender.clone_from(&self.gender),
                    Part::Passives => s.passives.clone_from(&self.passives),
                    Part::Moves => {
                        s.learned.clone_from(&self.learned);
                        s.equipped.clone_from(&self.equipped);
                    }
                }
            }
            if &s == original {
                continue;
            }
            game.validate_change(world, i, &s, mode)
                .with_context(|| format!("{}　枠 {} の育成条件を確認してください", p.id, p.slot))?;
            changed = true;
            if s == p.stats && i < world.original_count() {
                edits.remove(&i);
            } else {
                edits.insert(i, s);
            }
        }
        ensure!(changed, "対象はすでに指定した値です");
        Ok(edits)
    }
}
