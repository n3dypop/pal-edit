//! NPC item requests and record milestones share the world's bonus XP cursor.
//! A final milestone consumes two rows but is scaled as one reward.
use super::{
    super::{edit::tag_bytes, player, player::tables},
    *,
};
use std::path::Path;

const NPC: &str = "NpcBonusExpTableIndex";
const INDICES: [&str; 8] = [
    "PalCaptureBonusExpTableIndex",
    NPC,
    "AreaBonusExpTableIndex",
    "BossDefeatExpBonusTableIndex",
    "RelicBonusExpTableIndex",
    "NoteBonusExpTableIndex",
    "ItemPIckupBonusExpTableIndex",
    "FastTravelBonusExpTableIndex",
];

#[derive(Default)]
pub(super) struct Experience {
    pub received: usize,
    pub unknown: bool,
    pub missing: Vec<&'static str>,
    pub steps: Vec<usize>,
    // Entry position and row count for the first unclaimed stage in each series.
    pub next: Vec<(usize, usize)>,
    npc: usize,
    cursor: usize,
    awards: Vec<i64>,
}

fn bonus_table(g: &Game) -> Result<Vec<i64>> {
    let mut t = tables::Table::open(
        g,
        "DT_PalCaptureBonusExpTable",
        "PalCaptureBonusExpRaw",
        false,
    )?;
    ensure!(t.count == 4999, "ボーナス経験値表の件数が異なります");
    let mut rows = Vec::with_capacity(t.count as usize);
    for i in 0..t.count {
        ensure!(
            t.name()? == i.to_string() && t.take(2)? == [0, 3],
            "ボーナス経験値表の行順か形式が異なります"
        );
        let base = i64::from_le_bytes(t.take(8)?.try_into()?);
        ensure!(
            (1..=i64::from(i32::MAX)).contains(&base)
                && rows.last().is_none_or(|&previous| previous <= base),
            "ボーナス経験値が範囲外です"
        );
        rows.push(base);
    }
    t.end()?;
    Ok(rows)
}

fn rank_multiplier(g: &Game, rank: i64) -> Result<f32> {
    if rank == 0 {
        return Ok(1.0);
    }
    let mut t = tables::Table::open(
        g,
        "DT_PlayerStatusRankMasterDataTable",
        "PalPlayerStatusRankMasterData",
        false,
    )?;
    let mut found = None;
    for _ in 0..t.count {
        t.name()?;
        match t.take(2)? {
            [0, 11] => {
                let kind = t.byte()?;
                let fields = t.take(16)?;
                if kind == 10 && i64::from(i32::from_le_bytes(fields[..4].try_into()?)) == rank {
                    let percent = f32::from_le_bytes(fields[8..12].try_into()?);
                    ensure!(
                        found.is_none() && (0.0..=100.0).contains(&percent),
                        "経験値ボーナスの倍率が不正です"
                    );
                    found = Some(1.0 + percent * 0.01);
                }
            }
            [128, 11] => {
                ensure!(t.byte()? == 9, "スキル表の形式が異なります");
                t.take(12)?;
            }
            _ => anyhow::bail!("スキル表を照合できません"),
        }
    }
    t.end()?;
    found.context("経験値ボーナスのランクを照合できません")
}

pub(in crate::save) fn rate(w: &World, updates: &Updates) -> Result<f32> {
    // A dedicated server keeps its rates outside the save: nothing here
    // tells the rate, so the reward is left to the game.
    anyhow::ensure!(
        w.files
            .as_ref()
            .is_some_and(|f| f.contains(Path::new("WorldOption.sav"))),
        "このワールドには WorldOption.sav がないため、獲得経験値倍率を確認できません。経験値を伴う報酬はゲーム内で受け取ってください"
    );
    let d = w
        .setting_read(updates, Path::new("WorldOption.sav"))
        .context("ワールドの獲得経験値倍率を確認できません")?;
    let (_, class, version) = Source::Options.schema();
    let top = gvas::open(&d, class)?;
    ensure!(
        top.integer(&d, "Version")? == version,
        "ワールド設定の形式が異なります"
    );
    let settings = top
        .get("OptionWorldData", "StructProperty:PalOptionWorldSaveData")?
        .fields(&d)?
        .get("Settings", "StructProperty:PalOptionWorldSettings")?
        .fields(&d)?;
    let Some(t) = settings.optional("ExpRate", "FloatProperty")? else {
        return Ok(1.0);
    };
    let x = f32::from_le_bytes(t.value(&d)?);
    ensure!((0.1..=20.0).contains(&x), "獲得経験値倍率が範囲外です");
    Ok(x)
}

// In this build the class default overrides technologyPointPerLevel just
// before the default recipe array. Verify the complete surrounding array.
fn technology_per_level(g: &Game) -> Result<i64> {
    let (names, data) = g.assets.game_settings()?;
    let defaults = [
        "Workbench",
        "Product_Pickaxe_Grade_01",
        "Product_Axe_Grade_01",
        "HandTorch",
        "Battle_MeleeWeapon_Bat",
    ];
    ensure!(
        data.len() == 24_680
            && records::word(&data, 6834) == Some(defaults.len() as u32)
            && defaults.iter().enumerate().all(|(i, id)| {
                let start = 6838 + 10 * i;
                data[start..start + 2] == [0, 3]
                    && records::name(&names, &data, start + 2).as_deref() == Some(*id)
            })
            && records::word(&data, 6888) == Some(1),
        "レベルアップ時のテクノロジー設定を照合できません"
    );
    let points = records::word(&data, 6830).context("技術ポイントがありません")?;
    ensure!(points == 6, "レベルアップ時の技術ポイントが未対応です");
    Ok(i64::from(points))
}

impl Experience {
    pub(super) fn verify(&self, after: &Self) -> Result<()> {
        let steps: usize = self.steps.iter().sum();
        ensure!(
            steps > 0
                && !after.unknown
                && self.npc + steps == after.npc
                && self.cursor + steps == after.cursor
                && self.received + steps == after.received,
            "NPC報酬の受領履歴と経験値の進捗が一致しません"
        );
        Ok(())
    }

    pub(super) fn apply(
        self,
        w: &World,
        actor: usize,
        g: &Game,
        updates: &mut Updates,
    ) -> Result<()> {
        award_player(w, actor, g, self.awards, 1.0, updates).map(|_| ())
    }
}

// NPCs ignore food. Quests include its multiplier and use the player's
// level before the award for the party's level difference adjustment.
pub(in crate::save) fn award_player(
    w: &World,
    actor: usize,
    g: &Game,
    awards: impl IntoIterator<Item = i64>,
    food: f32,
    updates: &mut Updates,
) -> Result<i64> {
    let fields = player::inspect_pending(w, actor, g, updates)?;
    let read = |key: &str| -> Result<i64> {
        Ok(fields
            .iter()
            .find(|s| s.key == key)
            .with_context(|| format!("プレイヤーの {key} を確認できません"))?
            .value
            .parse()?)
    };
    let xp = tables::experience(g)?;
    let level = |n| xp[1..=80].partition_point(|&v| v <= n) as i64;
    let before = read("Level")?;
    // Experience short of the level is raised by the game on load.
    let old = read("Exp")?.max(xp.get(before.clamp(1, 80) as usize).copied().unwrap_or(0));
    ensure!(
        (0..=xp[80]).contains(&old) && level(old) == before,
        "プレイヤーのレベルと累計経験値が一致しません"
    );
    if old == xp[80] {
        // Even at the cap the NPC advances the bonus table.
        return Ok(before);
    }
    let rank = player::experience_rank(&fields)?;
    let multiplier = rate(w, updates)? * food * rank_multiplier(g, rank)?;
    let mut exp = old;
    for base in awards {
        // Match the game's f32 multiplier, f64 product and per-grant truncation.
        let reward = ((base as f64 * f64::from(multiplier)) as i64).max(1);
        exp = (exp + reward).min(xp[80]);
    }
    let mut changes = Changes::from([("Exp".to_owned(), exp.to_string())]);
    let gained = level(exp) - before;
    if gained > 0 {
        let tech = read("TechnologyPoint")?;
        ensure!((0..=1_000_000).contains(&tech), "技術ポイントが範囲外です");
        let tech = tech + gained * technology_per_level(g)?;
        changes.insert("TechnologyPoint".into(), tech.to_string());
        // Pass the increment explicitly to reject inconsistent allocations
        // instead of silently resetting the player's remaining points.
        changes.insert(
            "UnusedStatusPoint".into(),
            (read("UnusedStatusPoint")? + gained).to_string(),
        );
    }
    player::apply(w, actor, g, Mode::Normal, &changes, updates)?;
    Ok(before)
}

impl Document<'_> {
    pub(super) fn reward_experience(&mut self, f: &Fields) -> Result<()> {
        let mut valid = true;
        for key in INDICES {
            let value = if let Some(t) = f.optional(key, "IntProperty")? {
                i32::from_le_bytes(t.value(self.data)?)
            } else {
                0
            };
            valid &= value >= 0;
            let index = value.max(0) as usize;
            self.experience.cursor += index;
            if key == NPC {
                self.experience.npc = index;
            }
            self.add(
                STATS,
                key,
                key,
                "ボーナス経験値表の参照位置。個別の変更は不可",
                value,
                Control::ReadOnly,
            )?;
        }
        let xp = &mut self.experience;
        let mut grants = || -> Result<String> {
            ensure!(
                xp.missing.is_empty(),
                "本体の表を確認できません　{}",
                xp.missing.join("、")
            );
            ensure!(!xp.unknown, "本体の報酬表にないNPC受領履歴があります");
            ensure!(valid, "ボーナス経験値表の参照位置が負数です");
            ensure!(
                xp.npc == xp.received,
                "NPC報酬の受領履歴 {} と経験値表の参照位置 {} が一致しません",
                xp.received,
                xp.npc
            );
            let rows = bonus_table(self.game)?;
            let mut cursor = xp.cursor;
            for steps in &xp.steps {
                let part = rows
                    .get(cursor..cursor + steps)
                    .context("ボーナス経験値表の上限を超えます")?;
                xp.awards.push(part.iter().sum());
                cursor += steps;
            }
            ensure!(
                xp.cursor < rows.len(),
                "ボーナス経験値表の末尾に達しています"
            );
            for &(position, steps) in &xp.next {
                let entry = &mut self.entries[position];
                if let Some(part) = rows.get(xp.cursor..xp.cursor + steps) {
                    let base: i64 = part.iter().sum();
                    entry.detail = format!(
                        "次に受取時の基本経験値 {base}（上限あり）　{}",
                        entry.detail
                    );
                } else {
                    display::restrict(entry, "経験値表の残りが不足");
                }
            }
            Ok(format!(
                "全 8 種の合計 {} / {}　次の 1 行 {}　最高レベルでは履歴のみ更新",
                xp.cursor,
                rows.len(),
                rows[xp.cursor]
            ))
        };
        let detail = match grants() {
            Ok(detail) => detail,
            Err(e) if self.exchanges.is_empty() => {
                for s in &mut self.entries {
                    if matches!(s.section.as_str(), reward::SECTION | display::SECTION)
                        && !matches!(s.control, Control::ReadOnly)
                    {
                        display::restrict(s, &format!("{e:#}"));
                    }
                }
                format!("受け取り不可　{e:#}")
            }
            Err(e) => return Err(e),
        };
        if let Some(field) = self
            .entries
            .iter_mut()
            .find(|s| s.key.strip_prefix("record/") == Some(NPC))
        {
            field.name = "NPC報酬の経験値表".into();
            field.detail = detail;
        }
        if !xp.steps.is_empty() {
            let next = (xp.npc + xp.steps.iter().sum::<usize>()) as i32;
            let value = next.to_le_bytes();
            if let Some(t) = f.optional(NPC, "IntProperty")? {
                self.patch.replace(t.body.clone(), value.to_vec());
            } else {
                self.patch.replace(
                    f.terminator..f.terminator,
                    tag_bytes(NPC, "IntProperty", &value),
                );
            }
        }
        Ok(())
    }
}
