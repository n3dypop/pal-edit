//! Decode only the supported cooked schema. The Pal and player XP columns
//! differ, and the technology row key is distinct from its recipe contents.
use crate::gate::Game;
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

pub(in crate::save) struct Table {
    names: Vec<String>,
    data: Vec<u8>,
    pos: usize,
    pub(in crate::save) count: u32,
}

impl Table {
    pub(in crate::save) fn open(
        game: &Game,
        stem: &str,
        kind: &str,
        composite: bool,
    ) -> Result<Self> {
        let (names, data) = game.assets.table(stem)?;
        let header: &[u8] = if composite {
            &[
                0, 2, 1, 3, 1, 0, 0, 0, 253, 255, 255, 255, 249, 255, 255, 255, 0, 0, 0, 0,
            ]
        } else {
            &[0, 3, 251, 255, 255, 255, 0, 0, 0, 0]
        };
        ensure!(
            names.iter().any(|s| s == kind) && data.starts_with(header),
            "{stem} の形式が異なります"
        );
        let mut result = Self {
            names,
            data,
            pos: header.len(),
            count: 0,
        };
        result.count = result.uint()?;
        ensure!(
            (1..=10_000).contains(&result.count),
            "{stem} の行数が不正です"
        );
        Ok(result)
    }

    pub(in crate::save) fn take(&mut self, n: usize) -> Result<&[u8]> {
        let start = self.pos;
        self.pos += n;
        self.data
            .get(start..self.pos)
            .context("データテーブルの行が不足しています")
    }
    pub(in crate::save) fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn word(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn uint(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    pub(in crate::save) fn name(&mut self) -> Result<String> {
        let i = self.uint()? as usize;
        let n = self.uint()?;
        let name = self.names.get(i).context("名前の参照先がありません")?;
        Ok(if n > 0 {
            format!("{name}_{}", n - 1)
        } else {
            name.clone()
        })
    }
    fn string(&mut self) -> Result<String> {
        let n = self.uint()? as i32;
        ensure!(n.unsigned_abs() <= 65536, "文字列が長すぎます");
        if n < 0 {
            let units = self
                .take((-n * 2) as usize)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>();
            ensure!(units.last() == Some(&0), "UTF-16 終端がありません");
            Ok(String::from_utf16(&units[..units.len() - 1])?)
        } else if n > 0 {
            let b = self.take(n as usize)?;
            ensure!(b.last() == Some(&0), "終端がありません");
            Ok(std::str::from_utf8(&b[..b.len() - 1])?.into())
        } else {
            Ok(String::new())
        }
    }
    pub(in crate::save) fn end(self) -> Result<()> {
        ensure!(
            self.pos + 4 == self.data.len(),
            "テーブルの末尾が一致しません"
        );
        Ok(())
    }
}

fn labels(game: &Game, stem: &str) -> Result<HashMap<String, String>> {
    let t = Table::open(game, stem, "PalLocalizedTextData", true)?;
    let mut out = read_labels(t, &format!("{stem}_Common"))?;
    translate(game, stem, &mut out);
    Ok(out)
}

/// The texts in the chosen language: the game's table above holds the
/// original, and its translated `_Common` table, when the game ships one,
/// replaces the texts it has.
pub(in crate::save) fn translate<M>(game: &Game, stem: &str, out: &mut M)
where
    M: Extend<(String, String)>,
    for<'a> &'a M: IntoIterator<Item = (&'a String, &'a String)>,
{
    if !crate::i18n::active() {
        return;
    }
    let Ok(translated) = game.assets.texts(stem) else {
        return;
    };
    let known: Vec<(String, String)> = (&*out)
        .into_iter()
        .filter_map(|(k, v)| {
            let to = translated.get(k)?;
            (to != v).then(|| (k.clone(), to.clone()))
        })
        .collect();
    out.extend(known);
}

fn read_labels(mut t: Table, namespace: &str) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for _ in 0..t.count {
        let name = t.name()?;
        ensure!(
            t.take(7)? == [0, 3, 0, 0, 0, 0, 0]
                && t.string()? == namespace
                && t.string()?
                    .eq_ignore_ascii_case(&format!("{name}_TextData")),
            "表示名の参照が不一致です"
        );
        let value = t.string()?;
        if !matches!(value.trim(), "" | "-") {
            out.insert(name.to_ascii_lowercase(), value);
        }
    }
    t.end()?;
    Ok(out)
}

fn tower_labels(game: &Game) -> Result<HashMap<String, String>> {
    let (names, data) = game
        .assets
        .quest_package("/Game/Pal/Blueprint/Quest/TowerBossBase/Data/DT_TowerBossBase_Text")?;
    ensure!(
        names.iter().any(|s| s == "PalLocalizedTextData")
            && data.starts_with(&[0, 3, 251, 255, 255, 255, 0, 0, 0, 0]),
        "塔のテキスト形式が未対応です"
    );
    let mut t = Table {
        names,
        data,
        pos: 10,
        count: 0,
    };
    t.count = t.uint()?;
    ensure!(
        (1..=10_000).contains(&t.count),
        "塔のテキスト件数が不正です"
    );
    read_labels(t, "DT_TowerBossBase_Text")
}

pub(in crate::save) fn boss_name(text: &HashMap<String, String>, id: &str) -> String {
    let key = id.to_ascii_lowercase();
    let name = |stem: &str| {
        text.get(&format!("boss_battle_name_{stem}"))
            .filter(|s| !s.is_empty() && !s.starts_with('？'))
    };
    name(&key)
        .or_else(|| {
            key.strip_suffix("boss")
                .and_then(|k| name(&format!("{k}room")))
        })
        .cloned()
        .unwrap_or_else(|| "塔のボス".to_owned())
}

pub(in crate::save) struct Technology {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub level: u32,
    pub cost: u32,
    pub ancient: bool,
    pub previous: Option<String>,
    pub boss: u8,
    pub ultra: bool,
    pub research: Option<String>,
}

fn title(game: &Game, text: &str, buildings: &HashMap<String, String>) -> Option<String> {
    if let Some((tag, key)) = text.split_once(" id=|") {
        let key = key.split('|').next()?;
        if tag.eq_ignore_ascii_case("<itemName") {
            return game.assets.item(key);
        }
        if tag.eq_ignore_ascii_case("<mapObjectName") {
            return buildings
                .get(&format!("mapobject_name_{}", key.to_ascii_lowercase()))
                .cloned();
        }
    }
    (!text.is_empty() && !text.starts_with('<')).then(|| text.to_string())
}

fn technologies(g: &Game) -> Result<Vec<Technology>> {
    let mut t = Table::open(
        g,
        "DT_TechnologyRecipeUnlock",
        "PalTechnologyRecipeUnlockDataTableRow",
        true,
    )?;
    let text = labels(g, "DT_TechnologyNameText")?;
    let buildings = labels(g, "DT_MapObjectNameText")?;
    let mut ids = HashSet::new();
    let mut all = vec![];
    for _ in 0..t.count {
        let id = t.name()?;
        ensure!(
            ids.insert(id.to_ascii_lowercase()) && t.take(2)? == [128, 27],
            "技術IDが重複または未対応です"
        );
        let mask = t.word()?;
        ensure!(
            mask & 0x1c1c == 0x0800 && mask & 3 != 3,
            "技術の項目が未対応です"
        );
        let mut item = None;
        for flag in [1, 2] {
            if mask & flag == 0 {
                let n = t.uint()?;
                ensure!((1..=256).contains(&n), "レシピ数が不正です");
                for _ in 0..n {
                    let name = t.name()?;
                    if flag == 2 && n == 1 {
                        item = Some(name);
                    }
                }
            }
        }
        let label = t.name()?;
        let _description = t.name()?;
        let icon = t.name()?;
        let name = text
            .get(&label.to_ascii_lowercase())
            .and_then(|v| title(g, v, &buildings))
            .or_else(|| item.as_ref().and_then(|s| g.assets.item(s)))
            .unwrap_or_else(|| id.clone());
        let tower = if mask & 32 == 0 { t.byte()? } else { 0 };
        let late = if mask & 64 == 0 { t.byte()? } else { 0 };
        let previous = (mask & 128 == 0).then(|| t.name()).transpose()?;
        let research = (mask & 256 == 0).then(|| t.name()).transpose()?;
        let ancient = mask & 512 == 0 && t.byte()? == 1;
        let level = t.uint()?;
        let cost = t.uint()?;
        ensure!(
            (1..=80).contains(&level) && cost <= 100 && (tower == 0 || late == 0),
            "技術の解放条件が不正です"
        );
        all.push(Technology {
            id,
            name,
            icon,
            level,
            cost,
            ancient,
            previous,
            boss: tower.max(late),
            ultra: late != 0,
            research,
        });
    }
    t.end()?;
    ensure!(
        all.iter().all(|t| t
            .previous
            .as_ref()
            .is_none_or(|s| ids.contains(&s.to_ascii_lowercase()))),
        "前提技術が不明です"
    );
    all.sort_by_key(|t| t.level);
    Ok(all)
}

pub(in crate::save) fn experience(game: &Game) -> Result<Vec<i64>> {
    experience_from(game, "DT_PalExpTable")
}

/// A player's total experience by level from `stem`: the current table, or
/// DT_PalExpTable_V1, which saves from before the table changed still use.
pub(in crate::save) fn experience_from(game: &Game, stem: &str) -> Result<Vec<i64>> {
    let mut t = Table::open(game, stem, "PalExpDatabaseRaw", false)?;
    let mut xp = vec![0];
    for _ in 0..t.count {
        let level = t.name()?.parse::<usize>()?;
        ensure!(level == xp.len(), "経験値テーブルのレベル順が不正です");
        let mask = match t.take(2)? {
            [0, 19] => 0,
            [128, 19] => t.word()?,
            _ => anyhow::bail!("プレイヤー経験値の形式が異なります"),
        };
        let mut total = 0;
        for i in 0..9 {
            if mask & (1 << i) == 0 {
                let n = i64::from_le_bytes(t.take(8)?.try_into()?);
                if i == 3 {
                    total = n;
                }
            }
        }
        xp.push(total);
    }
    t.end()?;
    ensure!(
        xp.len() >= 81 && xp[1] == 0 && xp[1..].windows(2).all(|pair| pair[0] < pair[1]),
        "プレイヤー経験値表が不正です"
    );
    Ok(xp)
}

/// One rank of a player skill: the statues it takes and the effect it
/// gives, in percent (none for the capture power, which is a level).
#[derive(Clone, Copy, Debug)]
pub(in crate::save) struct RankStep {
    pub relics: u32,
    pub rate: Option<f32>,
}

/// EPalRelicType, the order of the rank table's kinds.
pub(in crate::save) const RELICS: [&str; 13] = [
    "CapturePower",
    "HungerReduction",
    "SwimSpeed",
    "FoodDecayReduction",
    "JumpPower",
    "GliderSpeed",
    "ClimbSpeed",
    "StatusAilmentResist",
    "StaminaReduction",
    "SphereHoming",
    "ExpBonus",
    "RainbowPassiveRate",
    "MoveSpeed",
];

/// The skill each kind raises, as the save names it, in `RELICS` order.
pub(in crate::save) const RELIC_SKILLS: [&str; 13] = [
    "捕獲率",
    "空腹率低減",
    "泳ぎ速度",
    "食料腐敗低減",
    "ジャンプ力",
    "滑空速度",
    "崖登り速度",
    "状態異常耐性",
    "スタミナ消費軽減",
    "パルスフィアホーミング",
    "経験値ボーナス",
    "虹パッシブ率",
    "移動速度アップ",
];

/// The kind of statue a skill, as the save names it, is raised by: the
/// index into the game's order (DT_PlayerStatusRankMasterDataTable and
/// the T_icon_Buildup_Player_00 to _12 icons follow it), and its item.
pub fn relic_skill(name: &str) -> Option<(usize, String)> {
    let kind = RELIC_SKILLS.iter().position(|s| *s == name)?;
    Some((kind, relic_item(kind)))
}

/// The statue item a kind takes: Relic, then Relic_01 to Relic_12 by
/// kind (the switch at 0x14306E44B).
pub(in crate::save) fn relic_item(kind: usize) -> String {
    if kind == 0 {
        "Relic".to_owned()
    } else {
        format!("Relic_{kind:02}")
    }
}

/// Each kind's ranks from the first, by DT_PlayerStatusRankMasterDataTable:
/// RelicType, Rank, RequiredRelicNum, EffectRate, ResetRequiredMoney.
fn ranks(game: &Game) -> Result<[Vec<RankStep>; 13]> {
    let mut t = Table::open(
        game,
        "DT_PlayerStatusRankMasterDataTable",
        "PalPlayerStatusRankMasterData",
        false,
    )?;
    let mut steps: [Vec<RankStep>; 13] = Default::default();
    for _ in 0..t.count {
        t.name()?;
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap_or_default());
        let (kind, rank, relics, rate) = match t.take(2)? {
            [0, 11] => {
                let k = t.byte()?;
                let b = t.take(16)?;
                let rate = f32::from_le_bytes(b[8..12].try_into()?);
                (k, int(&b[0..4]), int(&b[4..8]), Some(rate))
            }
            [128, 11] => {
                ensure!(t.byte()? == 9, "スキル上限データが不正です");
                let b = t.take(12)?;
                (0, int(&b[0..4]), int(&b[4..8]), None)
            }
            _ => anyhow::bail!("プレイヤースキルの形式が未対応です"),
        };
        let list = steps
            .get_mut(kind as usize)
            .context("未対応のスキル種別です")?;
        ensure!(
            rank as usize == list.len() + 1 && (0..=10_000).contains(&relics),
            "スキルのランク表が不正です"
        );
        list.push(RankStep {
            relics: relics as u32,
            rate,
        });
    }
    t.end()?;
    Ok(steps)
}

// Capture and repeat quests both contain one companion and one unique NPC.
// Keep the cooked order separate from the (alphabetical) package name pool.
#[derive(Clone)]
pub(super) struct Pair {
    pub npc: String,
    pub companion: String,
    pub label: String,
    pub experience: Option<u32>,
}

fn pair(t: &mut Table, g: &Game, first: bool, zoe: bool) -> Result<Pair> {
    t.name()?; // Description
    let experience = if first {
        ensure!(t.take(2)? == [0, 3]);
        let xp = t.uint()?;
        ensure!(xp > 0 && xp <= i32::MAX as u32 && t.byte()? == 1);
        if !zoe {
            ensure!(t.byte()? == 1);
        }
        Some(xp)
    } else {
        None
    };
    ensure!(t.uint()? == 1 && t.take(2)? == [0, 3]);
    let companion = t.name()?;
    ensure!(companion.starts_with("GYM_") && companion.to_ascii_lowercase().ends_with("_otomo"));
    ensure!(t.uint()? == 1 && t.take(2)? == [0, 3]);
    let npc = t.name()?;
    ensure!(t.data[t.pos..] == [0, 0, 0, 0, 0xc1, 0x83, 0x2a, 0x9e]);
    let human = g
        .assets
        .character(&npc, Some(&npc))
        .context("固有NPC不明")?;
    let pal = g.assets.character(&companion, None).context("相棒不明")?;
    let label = if pal.starts_with(&format!("{human}＆")) {
        pal
    } else {
        format!("{human} と {pal}")
    };
    Ok(Pair {
        npc,
        companion,
        label,
        experience,
    })
}

#[derive(Clone)]
pub(in crate::save) struct Quest {
    pub id: String,
    pub title: String,
    // Ordered list of blocks. Each item corresponds to one CanCompleteFlag.
    pub blocks: Vec<Vec<String>>,
    pub classes: Vec<Vec<String>>,
    pub successors: Vec<String>,
    pub(in crate::save) npc: super::npc::Npc,
    pub(super) pair: Option<Pair>,
    pub(in crate::save) fixed_xp: Option<i64>,
    pub(super) fixed_items: Vec<(String, u32)>,
    pub prerequisite: Option<(&'static str, &'static str)>,
}

fn objective(game: &Game, text: &str) -> String {
    let result = crate::assets::resolve_name(text, |kind, id| match kind {
        "characterName" => game.assets.character(id, None),
        "itemName" => game.assets.item(id),
        _ => None,
    });
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

// This build stores an ordered array of arrays of soft class references.
// The name pool by itself is sorted and does not preserve objective order.
fn blocks(
    game: &Game,
    path: &str,
    labels: &HashMap<String, String>,
    quest: &mut Quest,
) -> Result<()> {
    let (names, data) = game.assets.quest_package(path)?;
    let marker = b"BPTYPE_Normal\0";
    let pos = data
        .windows(marker.len())
        .position(|b| b == marker)
        .context("クエスト定義がありません")?
        + marker.len();
    let mut t = Table {
        names,
        data,
        pos,
        count: 0,
    };
    // Unversioned headers before the objective array differ for quests
    // with additional conditions, a successor list or a scripted reward.
    let (skip, has_title, has_next) = match &t.data[t.pos..] {
        [7, 11, ..] => (2, true, true),
        [7, 10, 133, 3, 1, ..] => (5, true, true),
        [0, 2, 7, 11, 0, 1, ..] => (6, true, true),
        [0, 2, 7, 6, 1, 3, 0, 5, ..] => (20, true, false),
        [7, 6, 1, 3 | 7 | 11, ..] | [7, 6, 4, 5, ..] => (4, true, false),
        [7, 6, 1, 2, 1, 3, ..] | [7, 6, 1, 4, 1, 5, ..] => (6, true, false),
        [7, 6, 1, 2, 132, 5, 3, ..] => (7, true, false),
        [7, 6, 134, 5, 3, ..] => (5, true, false),
        [7, 7, ..] => (2, true, false),
        [7, 3, ..] => (2, false, false),
        [0, 2, 7, 3, 0, 1, ..] => (6, false, false),
        _ => anyhow::bail!("クエストの定義形式が未対応です"),
    };
    t.take(skip)?;
    let count = t.uint()?;
    ensure!((1..=64).contains(&count), "クエストの段階数が不正です");
    let mut blocks = vec![];
    let mut classes = vec![];
    for _ in 0..count {
        ensure!(t.take(2)? == [0, 3], "段階の定義を確認できません");
        let n = t.uint()?;
        ensure!((1..=8).contains(&n), "クエストの条件数が不正です");
        let mut block = vec![];
        let mut paths = vec![];
        for _ in 0..n {
            let path = t.name()?;
            let id = path.rsplit('/').next().context("目的IDを取得できません")?;
            ensure!(
                id.contains("QuestBlock_") && t.name()? == format!("{id}_C") && t.uint()? == 0,
                "クエストの目的が不明です"
            );
            let (keys, data) = game.assets.quest_package(&path)?;
            let mut texts = keys
                .iter()
                .map(|k| k.to_ascii_lowercase())
                .filter(|k| {
                    k.contains("_objective_")
                        || k.contains("_questobject_")
                        || k.starts_with("quest_tutorial_")
                })
                .filter_map(|k| labels.get(&k));
            let mut title = match (texts.next(), texts.next()) {
                (Some(text), None) => objective(game, text),
                _ => String::new(),
            };
            // In short objectives the trailing number can be encoded in
            // the FName instead of the name pool (e.g. Bjorn's last talk).
            if let Some(pos) = data.windows(marker.len()).position(|w| w == marker) {
                let cdo = &data[pos + marker.len()..];
                if let Some(bytes) = cdo.strip_prefix(&[0, 2, 7, 3, 1, 3])
                    && let Some(key) = bytes.first_chunk::<8>()
                {
                    let index = u32::from_le_bytes(key[..4].try_into()?) as usize;
                    let suffix = u32::from_le_bytes(key[4..].try_into()?);
                    if suffix > 0
                        && let Some(base) = keys.get(index).filter(|s| s.contains("_OBJECTIVE_"))
                        && let Some(text) =
                            labels.get(&format!("{base}_{}", suffix - 1).to_ascii_lowercase())
                    {
                        title = objective(game, text);
                    }
                }
                if id == "BP_SubQuestBlock_Zoe04_KillFPA"
                    && let Some(bytes) = cdo.strip_prefix(&[0, 2, 1, 4, 1, 2, 1, 2, 4, 3])
                    && let Some(count) = bytes.first_chunk::<4>()
                {
                    title =
                        title.replace("{TargetNumber}", &u32::from_le_bytes(*count).to_string());
                }
            }
            block.push(if title.is_empty() {
                id.to_owned()
            } else {
                title
            });
            paths.push(path);
        }
        blocks.push(block);
        classes.push(paths);
    }
    let mut check_fixed_xp = false;
    if has_title {
        let title = t.name()?.to_ascii_lowercase();
        if let Some(text) = labels.get(&title) {
            quest.title = objective(game, text);
        }
        let first = quest.id.starts_with("Sub_BossCapture_") || quest.id == "Sub_Zoe03";
        if !has_next
            && (first || quest.id.starts_with("Sub_TowerBossRejoin_") || quest.id == "Sub_Zoe04")
        {
            quest.pair = pair(&mut t, game, first, quest.id == "Sub_Zoe03").ok();
        } else if !has_next {
            // Some classes omit the optional description. An unknown
            // reward must not hide the validated ordered objectives.
            check_fixed_xp = t.name().is_ok();
        }
    }
    if has_next {
        t.name()?; // Description
        let n = t.uint()?;
        ensure!(n <= 16, "後続クエスト数が不正です");
        let mut children = Vec::new();
        for _ in 0..n {
            let next = t.name()?;
            // Some quest chains use a null successor and a separate NPC
            // spawner to offer the next quest after a conversation.
            if next == "None" {
                continue;
            }
            ensure!(
                (next.starts_with("Sub_") || next.starts_with("Main_"))
                    && next != quest.id
                    && !children.contains(&next),
                "後続クエストの参照が不正です"
            );
            children.push(next);
        }
        quest.successors = children;
        check_fixed_xp = has_title;
    }
    // Report handlers must match both the item list and the XP amount.
    // Keep an unrecognized payout opaque without hiding valid stages.
    if check_fixed_xp && let Ok((xp, items)) = fixed_reward(t) {
        quest.fixed_xp = Some(xp);
        quest.fixed_items = items;
    }
    quest.blocks = blocks;
    quest.classes = classes;
    Ok(())
}

fn fixed_reward(mut t: Table) -> Result<(i64, Vec<(String, u32)>)> {
    let with_items = match t.take(2)? {
        [0, 3] => false,
        [0, 2] => {
            ensure!(t.take(2)? == [1, 3], "追加報酬の形式が未確認です");
            true
        }
        _ => anyhow::bail!("固定報酬以外の形式です"),
    };
    let xp = t.uint()?;
    ensure!((1..=i32::MAX as u32).contains(&xp), "報酬経験値が不正です");
    let mut items = Vec::new();
    if with_items {
        ensure!(t.uint()? == 0, "追加報酬の形式が未確認です");
        let n = t.uint()?;
        ensure!((1..=16).contains(&n), "報酬品数が不正です");
        for _ in 0..n {
            ensure!(t.take(2)? == [0, 3], "報酬品の形式が未確認です");
            let name = t.name()?;
            let qty = t.uint()?;
            ensure!((1..=i32::MAX as u32).contains(&qty), "報酬数量が不正です");
            items.push((name, qty));
        }
    }
    ensure!(
        t.data[t.pos..] == [0, 0, 0, 0, 0xc1, 0x83, 0x2a, 0x9e],
        "追加報酬が未確認です"
    );
    Ok((i64::from(xp), items))
}

// Only the definitions are shared. Never reuse a journal, eligibility result,
// or inventory across worlds or between the preview and the actual claim.
#[derive(Default)]
pub(crate) struct QuestCache(std::sync::OnceLock<Vec<Quest>>);

pub(crate) fn join_characters(game: &Game) -> Vec<(String, String)> {
    quest_keys(game)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|q| {
            q.pair
                .map(|p| (p.npc.to_ascii_lowercase(), p.companion.to_ascii_lowercase()))
        })
        .collect()
}

pub(in crate::save) fn quest_keys(game: &Game) -> Result<Vec<Quest>> {
    if let Some(quests) = game.quests.0.get() {
        return Ok(quests.clone());
    }
    let mut t = Table::open(game, "DT_PalQuestData", "PalQuestDataSetRow", false)?;
    let mut text = labels(game, "DT_UI_Common_Text").unwrap_or_default();
    text.extend(tower_labels(game).unwrap_or_default());
    let mut paths = HashMap::new();
    let mut ids = Vec::new();
    for _ in 0..t.count {
        let id = t.name()?;
        let width = match t.take(3)? {
            [128, 9, 12] => 21,
            [128, 9, 8] => 22,
            [128, 9, 4] => 28,
            _ => anyhow::bail!("クエストの形式が未対応です"),
        };
        t.byte()?;
        let path = t.name()?;
        t.take(width - 9)?;
        ensure!(
            paths.insert(id.clone(), path).is_none(),
            "クエストIDが重複しています"
        );
        ids.push(id);
    }
    t.end()?;
    let mut quests = Vec::new();
    for id in ids {
        let mut quest = Quest {
            title: text
                .get(&format!("quest_{}", id.replacen('_', "_Title_", 1)).to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| id.clone()),
            id,
            blocks: vec![],
            classes: vec![],
            successors: vec![],
            npc: super::npc::Npc::default(),
            pair: None,
            fixed_xp: None,
            fixed_items: Vec::new(),
            prerequisite: None,
        };
        // A single unsupported class stays opaque. Other quests and
        // unrelated player fields remain available.
        let _ = blocks(game, &paths[&quest.id], &text, &mut quest);
        quests.push(quest);
    }
    let links = quests
        .iter()
        .filter_map(|q| {
            let (parent, tower) = super::quests::tower_link(&q.id)?;
            quests
                .iter()
                .any(|p| p.id == parent && p.successors.contains(&q.id))
                .then(|| (q.id.clone(), (parent, tower)))
        })
        .collect::<HashMap<_, _>>();
    for q in &mut quests {
        q.prerequisite = links.get(&q.id).copied();
    }
    super::npc::load(game, &mut quests);
    for quest in &mut quests {
        match super::quests::fixed::order_dialogue(game, quest) {
            Ok(order) => quest.npc.order = order,
            Err(_) => quest.npc.protected = true,
        }
    }
    for (n, quest) in quests.iter_mut().enumerate() {
        if quest.title.is_empty() || quest.title == quest.id {
            quest.title = if let Some(code) = quest.id.strip_prefix("Sub_PalDisplay_") {
                format!("パルを見せる依頼 {}", code.replace('_', ""))
            } else if quest.id.starts_with("Hidden_") {
                format!("隠し依頼 {}", n + 1)
            } else {
                format!("依頼 {}", n + 1)
            };
        }
        for label in quest.blocks.iter_mut().flatten() {
            if label.starts_with("BP_") || label.is_empty() {
                "ゲーム内で確認".clone_into(label);
            }
        }
    }
    let _ = game.quests.0.set(quests.clone());
    Ok(quests)
}

fn mesh_keys(game: &Game, stem: &str, eye: bool) -> Result<Vec<String>> {
    let kind = if eye {
        "PalCharacterCreationEyeMaterialDataRow"
    } else {
        "PalCharacterCreationMeshPresetDataRow"
    };
    let mut t = Table::open(game, stem, kind, false)?;
    let mut names = Vec::new();
    for _ in 0..t.count {
        let key = t.name()?;
        if eye {
            ensure!(t.take(2)? == [0, 7], "瞳の形式が不正です");
            t.take(56)?;
        } else {
            ensure!(t.take(2)? == [128, 17], "外見の形式が不正です");
            let size = match t.byte()? {
                250 => 40,
                122 | 218 | 234 => 56,
                242 => 60,
                114 | 232 => 76,
                50 => 92,
                _ => anyhow::bail!("外見プリセットのサイズが不明です"),
            };
            t.take(size)?;
        }
        if key.starts_with("Type") {
            names.push(key);
        }
    }
    t.end()?;
    ensure!(!names.is_empty(), "外見プリセットがありません");
    names.sort_by_key(|s| s[4..].parse::<u32>().unwrap_or_default());
    Ok(names)
}

fn skins(game: &Game) -> Result<HashSet<String>> {
    let mut t = Table::open(game, "DT_SkinDataTable", "PalSkinInfo", true)?;
    let mut keys = HashSet::new();
    for _ in 0..t.count {
        let id = t.name()?;
        let n = match t.take(3)? {
            [128, 17, 24] => 30,
            [128, 17, 88] => 29,
            _ => anyhow::bail!("スキンの形式が未対応です"),
        };
        t.take(n)?;
        ensure!(keys.insert(id), "スキン名が重複しています");
    }
    t.end()?;
    Ok(keys)
}

/// The equipment looks of the character maker's mesh tables, by the item
/// each belongs to: its own id, or the item whose actor it is.
/// Each outfit row of the character maker and the glider table by the
/// item it shows (a skin's row may be named by the item's actor), for the
/// item's picture.
pub fn outfit_items(game: &Game) -> HashMap<String, String> {
    let kinds = outfit_kinds(game);
    let mut out = HashMap::new();
    for stem in [
        "DT_CharacterCreationMeshPresetTable_Equipments",
        "DT_GliderMeshDataTble",
    ] {
        for (row, _) in game
            .assets
            .data_table(stem)
            .map(|t| t.rows)
            .unwrap_or_default()
        {
            if let Some((_, item, _)) = kinds.get(&row) {
                out.insert(row, item.clone());
            }
        }
    }
    out
}

/// Head and body armour and gliders, by item id and by actor class:
/// their kind, item id and rarity.
fn outfit_kinds(game: &Game) -> HashMap<String, (String, String, i64)> {
    let a = &game.assets;
    let mut kinds: HashMap<String, (String, String, i64)> = HashMap::new();
    for stem in ["DT_ItemDataTable", "DT_ItemDataTable_Common"] {
        for (id, row) in a.data_table(stem).map(|t| t.rows).unwrap_or_default() {
            let kind = row
                .get("TypeB")
                .and_then(|v| v.text())
                .unwrap_or("")
                .to_owned();
            let kind = kind.rsplit("::").next().unwrap_or(&kind).to_owned();
            if !matches!(kind.as_str(), "ArmorHead" | "ArmorBody" | "Glider") {
                continue;
            }
            let rarity = row.get("Rarity").and_then(|v| v.number()).unwrap_or(0.) as i64;
            if let Some(actor) = row.get("ItemActorClass").and_then(|v| v.text()) {
                kinds
                    .entry(actor.to_owned())
                    .or_insert_with(|| (kind.clone(), id.clone(), rarity));
            }
            kinds.insert(id.clone(), (kind, id, rarity));
        }
    }
    kinds
}

fn outfits(game: &Game) -> [Vec<(String, String)>; 3] {
    let a = &game.assets;
    let kinds = outfit_kinds(game);
    let mut out: [Vec<(String, String, i64)>; 3] = Default::default();
    for (stem, glider) in [
        ("DT_CharacterCreationMeshPresetTable_Equipments", false),
        ("DT_GliderMeshDataTble", true),
    ] {
        for (row, _) in a.data_table(stem).map(|t| t.rows).unwrap_or_default() {
            let Some((kind, item, rarity)) = kinds.get(&row) else {
                continue;
            };
            let slot = match (kind.as_str(), glider) {
                ("ArmorHead", false) => 0,
                ("ArmorBody", false) => 1,
                ("Glider", true) => 2,
                _ => continue,
            };
            let name = a.item(item).unwrap_or_else(|| row.clone());
            out[slot].push((row, name, *rarity));
        }
    }
    // The same armour comes in several rarities under one name.
    out.map(|list| {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (_, name, _) in &list {
            *seen.entry(name.clone()).or_default() += 1;
        }
        list.into_iter()
            .map(|(row, name, rarity)| {
                let label = if seen[&name] > 1 {
                    format!("{name}（レア度 {}）", rarity + 1)
                } else {
                    name
                };
                (row, label)
            })
            .collect()
    })
}

/// A LinearColor of a data table as RGB: a list of four numbers, or R, G
/// and B fields.
pub(in crate::save) fn linear(v: &crate::assets::datatable::Value) -> Option<[f32; 3]> {
    use crate::assets::datatable::Value;
    match v {
        Value::List(l) => Some([
            l.first()?.number()? as f32,
            l.get(1)?.number()? as f32,
            l.get(2)?.number()? as f32,
        ]),
        Value::Fields(_) => Some([
            v.get("R")?.number()? as f32,
            v.get("G")?.number()? as f32,
            v.get("B")?.number()? as f32,
        ]),
        _ => None,
    }
}

pub(in crate::save) struct Rules {
    pub technologies: Vec<Technology>,
    pub xp: Vec<i64>,
    /// The table before the change, for players the game has not moved
    /// to the current one yet.
    pub xp_v1: Vec<i64>,
    pub text: HashMap<String, String>,
    pub ranks: [Vec<RankStep>; 13],
    pub quests: Vec<Quest>,
    pub meshes: [Vec<String>; 4],
    /// The character maker's colour swatches (Skin, Hair_Brow, Eye), as
    /// linear RGB.
    pub swatches: HashMap<String, Vec<[f32; 3]>>,
    /// The character maker's whole-look presets: row and its MakeInfo.
    pub looks: Vec<(String, crate::assets::datatable::Value)>,
    /// Looks the character can wear over its equipment (Head, Body,
    /// Glider): the mesh row and the name of the item it belongs to.
    pub outfits: [Vec<(String, String)>; 3],
    pub skins: HashSet<String>,
    pub food: crate::save::food_buffs::Menu,
    /// Arena ranks by the game's name and the points each starts at.
    pub arena: Vec<(String, i64)>,
}
impl Rules {
    pub fn load(game: &Game) -> Result<Self> {
        Ok(Self {
            technologies: technologies(game)?,
            xp: experience(game)?,
            xp_v1: experience_from(game, "DT_PalExpTable_V1")
                .context("旧経験値表 DT_PalExpTable_V1 を確認できません")?,
            text: game.assets.texts("DT_UI_Common_Text").unwrap_or_default(),
            ranks: ranks(game)?,
            quests: quest_keys(game)?,
            meshes: [
                mesh_keys(game, "DT_CharacterCreationMeshPresetTable_Body", false)?,
                mesh_keys(game, "DT_CharacterCreationMeshPresetTable_Head", false)?,
                mesh_keys(game, "DT_CharacterCreationMeshPresetTable_Hair", false)?,
                mesh_keys(game, "DT_CharacterCreationEyeMaterialPresetTable", true)?,
            ],
            swatches: game
                .assets
                .data_table("DT_CharacterCreationColorPresetTable")
                .map(|t| {
                    t.rows
                        .into_iter()
                        .map(|(k, r)| {
                            let colors = r
                                .get("Colors")
                                .map(|v| v.list().iter().filter_map(linear).collect())
                                .unwrap_or_default();
                            (k, colors)
                        })
                        .collect()
                })
                .unwrap_or_default(),
            looks: game
                .assets
                .data_table("DT_CharacterCreationMakeInfoPreset")
                .map(|t| {
                    t.rows
                        .into_iter()
                        .filter_map(|(k, r)| Some((k, r.get("MakeInfo")?.clone())))
                        .collect()
                })
                .unwrap_or_default(),
            outfits: outfits(game),
            skins: skins(game)?,
            food: crate::save::food_buffs::Menu::load(game)?,
            arena: {
                let texts = game.assets.texts("DT_UI_Common_Text").unwrap_or_default();
                game.settings
                    .arena_ranks
                    .iter()
                    .enumerate()
                    .map(|(i, (k, n))| {
                        let name = texts
                            .get(&format!("arena_rank_{:02}", i + 1))
                            .cloned()
                            .unwrap_or_else(|| match k.as_str() {
                                "Legend" => "レジェンド".to_owned(),
                                _ => k.clone(),
                            });
                        (name, *n)
                    })
                    .collect()
            },
        })
    }
}
