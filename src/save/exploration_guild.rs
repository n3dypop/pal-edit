//! Offline guild records. Validate both directions of the camp link and
//! match the selected player to the administrator before enabling changes.
use super::{
    gvas::Guid,
    records::{labels, name, word},
    *,
};
use std::collections::HashMap;

const CLUB: &str = "拠点・ギルド";
/// The guild lab's topics, drawn as the game's research tree.
const LAB: &str = "研究";
const PAIRS: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";

fn raid_workers(levels: impl Iterator<Item = Option<u8>>) -> Option<(usize, f64)> {
    // A level-one worker normally has no serialized Level property.
    let mut levels: Vec<_> = levels.map(|level| level.unwrap_or(1)).collect();
    let n = levels.len();
    levels.sort_unstable();
    Some((n, f64::from(*levels.get(n / 2)?)))
}

#[cfg(test)]
#[test]
fn raid_median_counts_workers_with_omitted_level() {
    assert_eq!(
        raid_workers([None, None, Some(50)].into_iter()),
        Some((3, 1.))
    );
    assert_eq!(raid_workers([None].into_iter()), Some((1, 1.)));
    assert_eq!(raid_workers([None, Some(20)].into_iter()), Some((2, 20.)));
    assert_eq!(raid_workers(std::iter::empty()), None);
}

fn ranks(game: &Game) -> Option<Vec<(u32, u32)>> {
    let (names, d) = game.assets.table("DT_BaseCampLevelData").ok()?;
    let n = word(&d, 10)? as usize;
    if n == 0 || n > 1000 || d.len() != 18 + n * 22 {
        return None;
    }
    let mut out = vec![(0, 0)];
    for i in (14..d.len() - 4).step_by(22) {
        if d[i + 8..i + 10] != [0, 7]
            || name(&names, &d, i)? != out.len().to_string()
            || word(&d, i + 10)? as usize != out.len()
        {
            return None;
        }
        let caps = (word(&d, i + 14)?, word(&d, i + 18)?);
        if caps.0 < out.last()?.0 || caps.1 < out.last()?.1 {
            return None;
        }
        out.push(caps);
    }
    Some(out)
}

/// The game's limit on working Pals at each base camp level, index 0
/// unused (DT_BaseCampLevelData), if the table reads.
pub fn camp_workers(game: &Game) -> Option<Vec<usize>> {
    Some(
        ranks(game)?
            .iter()
            .map(|&(workers, _)| workers as usize)
            .collect(),
    )
}

struct Topic {
    title: String,
    goal: u32,
    previous: Option<String>,
}

fn research(g: &Game) -> Option<HashMap<String, Topic>> {
    let table = g.assets.data_table("DT_LabResearchDataTable").ok()?;
    let titles = labels(g, "DT_LabResearchText", 10).unwrap_or_default();
    if !(1..=10_000).contains(&table.rows.len()) {
        return None;
    }
    let mut catalog = HashMap::new();
    for (id, row) in &table.rows {
        let title = row.get("TextId")?.text()?;
        let amount = row.get("RequiredWorkAmount")?.number()?;
        if !(100.0..=100_000_000.).contains(&amount) || amount % 100. != 0. {
            return None;
        }
        let previous = match row.get("RequiredResearchId") {
            None => None,
            Some(value) if value.number() == Some(0.) => None,
            Some(value) => value
                .text()
                .filter(|v| !matches!(*v, "None" | ""))
                .map(str::to_owned),
        };
        let topic = Topic {
            title: titles
                .get(&title.to_lowercase())
                .cloned()
                .unwrap_or_else(|| id.clone()),
            goal: amount as u32,
            previous,
        };
        if catalog.insert(id.clone(), topic).is_some() {
            return None;
        }
    }
    for t in catalog.values() {
        if let Some(k) = &t.previous
            && !catalog.contains_key(k)
        {
            return None;
        }
    }
    Some(catalog)
}

fn guild_lab(d: &[u8], world: &Fields, selected: Guid) -> Result<Option<Fields>> {
    let Some(extra) = world.optional("GuildExtraSaveDataMap", PAIRS)? else {
        return Ok(None);
    };
    let (n, mut r) = extra.map(d)?;
    let mut found = false;
    let mut result = None;
    for _ in 0..n {
        let gid = r.take(16)?;
        let data = r.fields()?;
        if gid != selected {
            continue;
        }
        ensure!(!found, "ギルドの追加データが重複しています");
        found = true;
        if let Some(lab) = data.optional("Lab", "StructProperty:PalGuildLabSaveData")? {
            result = Some(lab.fields(d)?);
        }
    }
    r.done()?;
    Ok(result)
}

type LabProgress = BTreeMap<String, (usize, f32)>;

fn lab_progress(d: &[u8], lab: &Fields) -> Result<(LabProgress, String)> {
    let mut r = lab.raw(d)?;
    let n = r.count(10000)?;
    let mut progress = LabProgress::new();
    for _ in 0..n {
        let id = r.string()?;
        let off = r.offset();
        let old = f32::from_le_bytes(r.take(4)?.try_into()?);
        ensure!(
            progress.insert(id, (off, old)).is_none(),
            "研究IDが重複しています"
        );
    }
    let active = r.string()?;
    r.take(4)?;
    r.done()?;
    Ok((progress, active))
}

// Only a finished, undamaged-enough stand attached to the same base
// and guild enables the in-game work setting.
fn monitoring_stands(d: &[u8], world: &Fields, guild: Guid) -> Result<HashSet<Guid>> {
    let name = "MapObjectSaveData";
    let (n, mut rows) = world
        .get(name, "ArrayProperty:StructProperty")?
        .reader(d)
        .struct_array(name, "StructProperty:PalMapObjectSaveData")?;
    let mut sites = HashSet::new();
    for _ in 0..n {
        let row = rows.fields()?;
        if !matches!(
            row.get("MapObjectId", "NameProperty")?.text(d)?.as_str(),
            "BaseCampWorkHard" | "BaseCampWorkHard02" | "BaseCampWorkHard03"
        ) {
            continue;
        }
        let model = row
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?
            .fields(d)?;
        let mut raw = model.raw(d)?;
        let bytes = raw.take(261)?;
        raw.done()?;
        if bytes[48..64] == guild
            && i32::from_le_bytes(bytes[64..68].try_into()?) > 0
            && model
                .get(
                    "BuildProcess",
                    "StructProperty:PalMapObjectBuildProcessSaveData",
                )?
                .fields(d)?
                .raw(d)?
                .take(1)?
                == [1]
        {
            sites.insert(bytes[32..48].try_into()?);
        }
    }
    rows.done()?;
    Ok(sites)
}

impl World {
    // Read the pending Level image, including guild edits in this transaction.
    pub(in crate::save) fn technology_research(
        &self,
        g: &Game,
        player: usize,
        d: &[u8],
        world: &Fields,
    ) -> Result<HashMap<String, (String, bool)>> {
        let lab =
            guild_lab(d, world, self.guild(player)?)?.context("ギルドの研究記録がありません")?;
        let (progress, active) = lab_progress(d, &lab)?;
        let topics = research(g).context("研究表が不明です")?;
        let mut states = HashMap::new();
        for (id, topic) in &topics {
            let mut next = Some(id);
            let mut seen = HashSet::new();
            let mut complete = true;
            while let Some(key) = next {
                ensure!(seen.insert(key), "前提研究が循環しています");
                let item = &topics[key];
                complete &= *key != active
                    && progress.get(key).is_some_and(|(_, v)| {
                        v.is_finite() && f64::from(*v) >= f64::from(item.goal)
                    });
                next = item.previous.as_ref();
            }
            states.insert(id.clone(), (topic.title.clone(), complete));
        }
        Ok(states)
    }
}

impl Document<'_> {
    fn rename(&mut self, tag: &Tag, span: Range<usize>, text: &str) -> Result<()> {
        ensure!(!text.trim().is_empty(), "名前には空白以外の文字が必要です");
        let data = encoded(text);
        let delta = data.len() as isize - span.len() as isize;
        self.patch.resize(tag, delta)?;
        self.patch
            .length(tag.body.start, tag.body.len() - 4, delta)?;
        self.patch.replace(span, data);
        Ok(())
    }

    pub(super) fn guilds(&mut self, world: &Fields, actor: Guid) -> Result<()> {
        let d = self.data;
        let Some(map) = world.optional("GroupSaveDataMap", PAIRS)? else {
            return Ok(());
        };
        let mut selected = None;
        let before = self.patch.delta;
        let levels = ranks(self.game);
        for group in super::super::guild_transfer::Guild::groups(d, world)? {
            if group.admin != actor {
                continue;
            }
            let tag = &group.raw;
            ensure!(
                selected.is_none(),
                "同じプレイヤーが複数のギルドを管理しています"
            );
            if let Some(v) = self.add(
                CLUB,
                "guild/title",
                "ギルド名",
                "選択中のプレイヤーが管理するギルド",
                &group.title,
                Control::Text(32),
            )? {
                self.rename(tag, group.title_span.clone(), &v)?;
            }
            let level = group.level;
            let mission = self.mission(world, &group).unwrap_or(None);
            if let Some((done, lines)) = &mission {
                self.add(
                    CLUB,
                    "guild/mission",
                    format!("拠点ミッション（Lv.{level}）"),
                    format!(
                        "{}　建物はギルドの全拠点、作業パルは最も多い拠点で数えた目安",
                        lines.join("・")
                    ),
                    if *done { "達成" } else { "未達成" },
                    Control::ReadOnly,
                )?;
            }
            let done = mission.as_ref().is_some_and(|(d, _)| *d);
            if let Some(table) = levels.as_ref().filter(|t| level > 0 && level < t.len()) {
                // Never lower the effective slot limits when reducing level.
                let min = table
                    .iter()
                    .position(|&cap| cap == table[level])
                    .unwrap_or(level);
                let detail = format!(
                    "全 {} 拠点に共通。枠数を減らす変更は不可。Standard mode ではミッション達成時に 1 レベルだけ上げられます",
                    group.camps.len()
                );
                // Normal mode follows the game: one level up, and only once
                // the level's mission is met.
                let control = if self.mode == Mode::Normal {
                    if done && level + 1 < table.len() {
                        number(level as i64, level as i64 + 1)
                    } else {
                        Control::ReadOnly
                    }
                } else {
                    number(min as i64, table.len() as i64 - 1)
                };
                if let Some(v) =
                    self.add(CLUB, "guild/level", "拠点レベル", detail, level, control)?
                {
                    let requested = v.parse::<usize>()?;
                    ensure!(
                        table[requested].0 >= table[level].0
                            && table[requested].1 >= table[level].1,
                        "拠点の枠数が減るため変更できません"
                    );
                    let offset = group.level_offset;
                    self.patch.replace(
                        offset..offset + 4,
                        (requested as u32).to_le_bytes().to_vec(),
                    );
                }
            } else {
                self.add(
                    CLUB,
                    "guild/level",
                    "拠点レベル",
                    "本体の拠点上限表と照合できません",
                    level,
                    Control::ReadOnly,
                )?;
            }
            selected = Some(group);
        }
        self.patch.resize(map, self.patch.delta - before)?;
        let Some(mut selected) = selected else {
            return Ok(());
        };
        if let Some(camps) = world.optional("BaseCampSaveData", PAIRS)? {
            let ui = self
                .game
                .assets
                .texts("DT_UI_Common_Text")
                .unwrap_or_default();
            let invaders = self
                .game
                .assets
                .data_table("DT_PalInvader")
                .ok()
                .map(|t| t.rows);
            let stands = monitoring_stands(d, world, selected.id).ok();
            let (n, mut r) = camps.map(d)?;
            let before = self.patch.delta;
            let mut seen = HashSet::new();
            for i in 1..=n {
                let key: Guid = r.take(16)?.try_into()?;
                let f = r.fields()?;
                if !selected.camps.contains(&key) {
                    continue;
                }
                ensure!(seen.insert(key), "拠点IDが重複しています");
                let tag = f.get("RawData", RAW)?;
                let mut data = tag.raw(d)?;
                ensure!(data.take(16)? == key, "拠点IDが一致しません");
                let offset = data.offset();
                let title = data.string()?;
                let span = offset..data.offset();
                let tail = data.take(201)?;
                data.done()?;
                ensure!(
                    tail[85..101] == selected.id && selected.boxes.remove(&tail[181..197]),
                    "拠点とギルドの照合に失敗しました"
                );
                if let Some(text) = self.add(
                    CLUB,
                    &format!("camp/{i}/title"),
                    format!("拠点 {i} の名前"),
                    "所属ギルド・パルボックス照合済み",
                    title,
                    Control::Text(32),
                )? {
                    self.rename(tag, span, &text)?;
                }
                self.camp_modes(
                    &f,
                    &key,
                    i,
                    &ui,
                    stands.as_ref().is_some_and(|s| s.contains(&key)),
                )?;
                self.raid_forecast(i, invaders.as_deref())?;
            }
            ensure!(
                seen.len() == selected.camps.len(),
                "所属する拠点の記録が不足しています"
            );
            r.done()?;
            self.patch.resize(camps, self.patch.delta - before)?;
        }
        if let Some(lab) = guild_lab(d, world, selected.id)? {
            self.lab(&lab)?;
        }
        Ok(())
    }

    /// The base mission of the guild's level (DT_BaseCampTask): whether it
    /// is met and each part with its count, from the built structures of
    /// the guild's camps and the most Pals working in one of them.
    fn mission(
        &self,
        world: &Fields,
        group: &super::super::guild_transfer::Guild,
    ) -> Result<Option<(bool, Vec<String>)>> {
        let d = self.data;
        let Ok(table) = self.game.assets.data_table("DT_BaseCampTask") else {
            return Ok(None);
        };
        let row = table
            .rows
            .iter()
            .map(|(_, r)| r)
            .find(|r| r.get("Level").and_then(|v| v.number()) == Some(group.level as f64));
        let Some(row) = row else { return Ok(None) };
        let mut built: HashMap<String, usize> = HashMap::new();
        let (n, mut r) = world
            .get("MapObjectSaveData", "ArrayProperty:StructProperty")?
            .reader(d)
            .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
        for _ in 0..n {
            let object = r.fields()?;
            let model = object
                .get("Model", "StructProperty:PalMapObjectModelSaveData")?
                .fields(d)?;
            if model.get("RawData", RAW)?.body.len() != 265 {
                continue;
            }
            let m = model.raw(d)?.take(261)?;
            if !group.camps.contains(&<Guid>::try_from(&m[32..48])?) {
                continue;
            }
            let build = model
                .get(
                    "BuildProcess",
                    "StructProperty:PalMapObjectBuildProcessSaveData",
                )?
                .fields(d)?;
            if build.get("RawData", RAW)?.body.len() != 25 || build.raw(d)?.take(1)? != [1] {
                continue;
            }
            let name = object.get("MapObjectId", "NameProperty")?.text(d)?;
            *built.entry(name.to_ascii_lowercase()).or_default() += 1;
        }
        let numbers: HashSet<usize> = self
            .world
            .index
            .bases
            .iter()
            .filter(|(_, g)| **g == group.id)
            .map(|(n, _)| *n)
            .collect();
        let mut per_camp: HashMap<usize, usize> = HashMap::new();
        for p in &self.world.pals {
            if let super::super::Location::Camp(n) = p.location
                && numbers.contains(&n)
            {
                *per_camp.entry(n).or_default() += 1;
            }
        }
        let workers = per_camp.values().copied().max().unwrap_or(0);
        let labels = super::super::structures::text_rows(self.game).unwrap_or_default();
        let mut done = true;
        let mut lines = vec![];
        let need = row.get("WorkerNum").and_then(|v| v.number()).unwrap_or(0.) as usize;
        if need > 0 {
            done &= workers >= need;
            lines.push(format!("作業パル {}/{need}", workers.min(need)));
        }
        for k in 1..=3 {
            let ids: Vec<String> = row
                .get(&format!("BuildObject{k}"))
                .map(|v| {
                    v.list()
                        .iter()
                        .filter_map(|x| x.text().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if ids.is_empty() {
                continue;
            }
            let need = row
                .get(&format!("BuildObjectNum{k}"))
                .and_then(|v| v.number())
                .unwrap_or(1.) as usize;
            let have: usize = ids
                .iter()
                .map(|i| built.get(&i.to_ascii_lowercase()).copied().unwrap_or(0))
                .sum();
            done &= have >= need;
            let name = labels
                .get(&ids[0].to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| ids[0].clone());
            lines.push(format!("{name} {}/{need}", have.min(need)));
        }
        if lines.is_empty() {
            return Ok(None);
        }
        Ok(Some((done, lines)))
    }

    /// Camp `i`'s raid grade as the game works it out (the median level of
    /// its working Pals plus InvadeGradeOffset, at least 1) and the raiding
    /// parties of that grade. Which of them comes also depends on the
    /// region, which the save does not say.
    fn raid_forecast(
        &mut self,
        i: usize,
        invaders: Option<&[(String, crate::assets::datatable::Value)]>,
    ) -> Result<()> {
        let levels = self
            .world
            .pals
            .iter()
            .filter(|p| p.location == super::super::Location::Camp(i))
            .map(|p| p.stats.level);
        let Some((workers, median)) = raid_workers(levels) else {
            return Ok(());
        };
        let (Some(invaders), Some(offset)) = (
            invaders,
            self.game
                .settings
                .get("InvadeGradeOffset")
                .filter(|n| n.is_finite()),
        ) else {
            self.add(
                CLUB,
                &format!("camp/{i}/raid"),
                format!("拠点 {i} の襲撃グレード"),
                "本体の襲撃候補または補正を確認できません",
                "不明",
                Control::ReadOnly,
            )?;
            return Ok(());
        };
        let grade = (median + offset).max(1.);
        let num = |r: &crate::assets::datatable::Value, f: &str| {
            r.get(f).and_then(|v| v.number()).unwrap_or(0.)
        };
        let mut names: Vec<String> = vec![];
        for (_, r) in invaders {
            if num(r, "Wave") != 1.
                || grade < num(r, "InvadeGradeMin")
                || grade > num(r, "InvadeGradeMax")
            {
                continue;
            }
            for k in ["A", "B", "C", "D", "E"] {
                let Some(c) = r
                    .get(&format!("CharactorID_{k}"))
                    .and_then(|v| v.text())
                    .filter(|c| !c.is_empty() && *c != "no" && *c != "None")
                else {
                    continue;
                };
                let name = self
                    .game
                    .assets
                    .character(c, None)
                    .unwrap_or_else(|| c.to_owned());
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let shown = names.len().min(8);
        let more = if names.len() > shown {
            format!(" ほか {} 種", names.len() - shown)
        } else {
            String::new()
        };
        self.add(
            CLUB,
            &format!("camp/{i}/raid"),
            format!("拠点 {i} の襲撃グレード"),
            format!(
                "作業パル {} 体の Lv 中央値 {}、補正 {:+}。この段階で来うる相手：{}{more}（地域で変わる）",
                workers,
                median,
                offset,
                if names.is_empty() {
                    "なし".to_owned()
                } else {
                    names[..shown].join("・")
                }
            ),
            grade,
            Control::ReadOnly,
        )?;
        Ok(())
    }

    /// A camp's way of working (set at the watchtower) and whether its Pals
    /// fight raiders. Each is one byte of a record whose layout is checked
    /// first; a camp with another layout shows nothing.
    fn camp_modes(
        &mut self,
        f: &Fields,
        key: &Guid,
        i: usize,
        ui: &HashMap<String, String>,
        stand: bool,
    ) -> Result<()> {
        let d = self.data;
        let text = |k: &str, or: &str| {
            ui.get(&k.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| or.to_owned())
        };
        // ModuleMap → PassiveEffect → a map of one WorkHard effect, whose
        // first byte is the way of working.
        if let Some(modules) = f.optional("ModuleMap", "MapProperty:EnumProperty:StructProperty")? {
            let (count, mut mm) = modules.map(d)?;
            for _ in 0..count {
                let kind = mm.string()?;
                let module = mm.fields()?;
                if kind != "EPalBaseCampModuleType::PassiveEffect" {
                    continue;
                }
                let Some(raw) = module.optional("RawData", RAW)? else {
                    continue;
                };
                let mut b = raw.raw(d)?;
                let start = b.offset();
                let head = b.take(10)?;
                if head[..4] != [1, 0, 0, 0]
                    || head[4] != 2
                    || head[5..9] != [5, 0, 0, 0]
                    || head[9] > 3
                {
                    continue;
                }
                let choices: Vec<(String, String)> = (0..4)
                    .map(|n| {
                        let or = ["リラックス", "ノーマル", "ハードワーク", "超ハードワーク"][n];
                        (
                            n.to_string(),
                            text(&format!("MONITORING_WORKHARD_LEVEL_{n}"), or),
                        )
                    })
                    .collect();
                // Read only (Normal mode) shows the level's name, not its number.
                let control = self.gated(
                    !stand,
                    Control::Choice(std::sync::Arc::new(choices.clone())),
                );
                let shown = if matches!(control, Control::ReadOnly) {
                    choices[usize::from(head[9])].1.clone()
                } else {
                    head[9].to_string()
                };
                if let Some(v) = self.add(
                    CLUB,
                    &format!("camp/{i}/workhard"),
                    format!("拠点 {i} の働き方"),
                    if stand {
                        "この拠点の監視台で変更できます"
                    } else {
                        "使用できる監視台を確認できません。変更は Extended mode 専用です"
                    },
                    shown,
                    control,
                )? {
                    let v: u8 = v.parse()?;
                    ensure!(v <= 3, "働き方の値が範囲外です");
                    self.patch.replace(start + 9..start + 10, vec![v]);
                }
            }
        }
        // WorkerDirector: camp ID, spawn transform, order, battle type.
        if let Some(director) = f.optional(
            "WorkerDirector",
            "StructProperty:PalBaseCampSaveData_WorkerDirector",
        )? {
            let director = director.fields(d)?;
            let raw = director.get("RawData", RAW)?;
            if raw.body.len() == 122 {
                let mut b = raw.raw(d)?;
                let start = b.offset();
                if b.take(16)? == key.as_slice() {
                    let now = b.take(82)?[81];
                    if now <= 1 {
                        let choices = vec![
                            (
                                "0".to_owned(),
                                text(
                                    "BASECAMP_INFO_WORKER_BATTLE_MODE_AttackToEnemyInBaseCamp",
                                    "外敵を迎撃します",
                                ),
                            ),
                            (
                                "1".to_owned(),
                                text(
                                    "BASECAMP_INFO_WORKER_BATTLE_MODE_NoBattle",
                                    "作業に専念します",
                                ),
                            ),
                        ];
                        if let Some(v) = self.add(
                            CLUB,
                            &format!("camp/{i}/battle"),
                            format!(
                                "拠点 {i} の{}",
                                text("BASECAMP_INFO_WORKER_BATTLE_MODE", "パルの警戒態勢")
                            ),
                            "襲撃のときに拠点のパルが戦うかどうか",
                            now,
                            Control::Choice(std::sync::Arc::new(choices)),
                        )? {
                            let v: u8 = v.parse()?;
                            ensure!(v <= 1, "警戒態勢の値が範囲外です");
                            self.patch.replace(start + 97..start + 98, vec![v]);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn lab(&mut self, lab: &Fields) -> Result<()> {
        let Some(topics) = research(self.game) else {
            self.add(
                LAB,
                "lab/unavailable",
                "研究",
                "本体の研究条件が読み取れません",
                "",
                Control::ReadOnly,
            )?;
            return Ok(());
        };
        let (progress, active) = lab_progress(self.data, lab)?;
        let locked = active != "None" && !active.is_empty();
        let running = if locked {
            topics
                .get(&active)
                .map_or_else(|| format!("未確認の研究（{active}）"), |t| t.title.clone())
        } else {
            "なし".to_owned()
        };
        self.add(
            LAB,
            "lab/active",
            "進行中の研究",
            "ゲーム内で研究中のあいだは進捗を変更できません",
            running,
            Control::ReadOnly,
        )?;
        let mut values = BTreeMap::new();
        let mut changes = HashSet::new();
        for (id, (off, old)) in progress {
            let Some(topic) = topics.get(&id) else {
                continue;
            };
            if !old.is_finite() || old < 0. {
                continue;
            }
            let prev = topic
                .previous
                .as_ref()
                .and_then(|k| topics.get(k))
                .map(|t| t.title.as_str())
                .unwrap_or("なし");
            let detail = format!("{id}　必要作業量 {}　前提 {prev}", topic.goal);
            let pct = ((old as f64 * 100. / topic.goal as f64).floor() as i64).min(100);
            let mut work = old;
            if let Some(s) = self.add(
                LAB,
                &format!("lab/{id}"),
                format!("{}（%）", topic.title),
                detail,
                pct,
                if locked {
                    Control::ReadOnly
                } else {
                    Control::Number {
                        min: 0,
                        max: 100,
                        step: 10,
                    }
                },
            )? {
                let next = s.parse::<i64>()?;
                let value = (topic.goal as i64 / 100 * next) as f32;
                work = value;
                self.patch
                    .replace(off..off + 4, value.to_le_bytes().to_vec());
                changes.insert(id.clone());
            }
            values.insert(id, work);
        }
        if changes.is_empty() {
            return Ok(());
        }
        ensure!(
            active == "None" || active.is_empty(),
            "研究が進行中です。ゲーム内で完了してから変更してください"
        );
        for (id, &progress) in &values {
            let topic = &topics[id];
            if progress > 0.
                && let Some(previous) = topic.previous.as_ref()
                && (changes.contains(id) || changes.contains(previous))
            {
                ensure!(
                    values
                        .get(previous)
                        .is_some_and(|&v| f64::from(v) >= f64::from(topics[previous].goal)),
                    "{} の前提研究「{}」が完了していません",
                    topic.title,
                    topics[previous].title
                );
            }
        }
        Ok(())
    }
}
