//! Expedition facility state, its reverse links and the already rolled loot.
//! Only the native game rolls a return. No loot is inferred from a timer.
use super::{
    Location, World,
    edit::Patches,
    files,
    gvas::{self, Fields, Guid, Tag},
    roster::{self, Parsed},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

const ZERO: Guid = [0; 16];
const ASSIGN: &str = "MapObjectConcreteInstanceIdAssignedToExpedition";
const GUID: &str = "StructProperty:Guid";

const PAIRS: &str = "MapProperty:StructProperty:StructProperty";
const OBJECTS: &str = "MapObjectSaveData";
const NONE: &str = "None";
pub(super) fn assigned(d: &[u8], fields: &Fields) -> bool {
    fields.map.contains_key(ASSIGN) && fields.guid(d, ASSIGN).ok() != Some(ZERO)
}

struct Mission {
    id: String,
    label: String,
    element: u8,
    minimum: usize,
    cap: usize,
    unlocked: bool,
    detail: String,
}
struct Table {
    names: Vec<String>,
    body: Vec<u8>,
    pos: usize,
}
impl Table {
    fn load(game: &Game, stem: &str, rows: u32) -> Result<Self> {
        let (names, body) = game.assets.table(stem)?;
        ensure!(
            body.starts_with(&[0, 3]) && body.ends_with(&[193, 131, 42, 158]),
            "遠征表の形式が異なります"
        );
        let mut t = Self {
            names,
            body,
            pos: 10,
        };
        ensure!(t.num()? == rows, "遠征表の件数が異なります");
        Ok(t)
    }
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let a = self
            .body
            .get(self.pos..self.pos + N)
            .context("遠征表が途中で切れています")?
            .try_into()?;
        self.pos += N;
        Ok(a)
    }
    fn num(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn name(&mut self) -> Result<String> {
        let n = self.num()? as usize;
        ensure!(self.num()? == 0, "遠征名の番号が異なります");
        Ok(self.names.get(n).context("遠征名の参照が不正です")?.clone())
    }
    fn stage(&mut self) -> Result<(String, u16)> {
        let id = self.name()?;
        let mask = match self.bytes()? {
            [0, 23] => 0,
            [128, 23] => u16::from_le_bytes(self.bytes()?),
            _ => bail!("遠征の列数が異なります"),
        };
        ensure!(
            mask & !0x264 == 0 && id.starts_with("Dungeon_"),
            "遠征表の必須値がありません"
        );
        Ok((id, mask))
    }
    fn done(self) -> Result<()> {
        ensure!(
            self.pos + 4 == self.body.len(),
            "遠征表に未解析のデータがあります"
        );
        Ok(())
    }
}

fn missions(w: &World, player: usize, g: &Game) -> Result<Vec<Mission>> {
    let path = w
        .files
        .as_ref()
        .context("ワールドがありません")?
        .players()
        .nth(player)
        .context("プレイヤーがありません")?;
    let d = w.setting_read(&Updates::new(), path)?;
    let f = gvas::open(&d, "/Script/Pal.PalWorldPlayerSaveGame")?
        .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
        .fields(&d)?;
    let rec = f
        .get(
            "RecordData",
            "StructProperty:PalLoggedinPlayerSaveDataRecordData",
        )?
        .fields(&d)?;
    let flags = super::player::recorded(&d, &rec, "TowerBossDefeatFlag", true)?;
    let wins = super::player::recorded(&d, &rec, "TowerBossDefeatCount", false)?;
    let mut table = Table::load(g, "DT_CharacterTeamMissionChallengeConditionDataTable", 18)?;
    let mut conditions = HashMap::new();
    for _ in 0..18 {
        let key = table.name()?;
        let hard = match table.bytes()? {
            [128, 7] => {
                ensure!(
                    table.bytes::<1>()? == [4],
                    "遠征の解放条件の形式が異なります"
                );
                false
            }
            [0, 7] => true,
            _ => bail!("遠征の解放条件が不明です"),
        };
        let [boss, kind] = table.bytes()?;
        let name = super::player::tower(boss)
            .context("塔の種別が不明です")?
            .to_ascii_lowercase();
        ensure!(
            if hard {
                kind == 2 && table.num()? == 1
            } else {
                kind == 1
            },
            "討伐条件が異なります"
        );
        let open = flags.contains(&format!("boss_battle_name_{name}"))
            && wins.contains(&format!("{name}_normal"))
            && (!hard || wins.contains(&format!("{name}_hard")));
        ensure!(
            conditions.insert(key, open).is_none(),
            "討伐条件が重複しています"
        );
    }
    table.done()?;
    let titles = super::exploration::mission_titles(g);
    let mut result = Vec::new();
    for row in stages(g)? {
        let Stage {
            id,
            title,
            difficulty,
            seconds,
            power,
            element,
            minimum,
            cap,
            pool,
            required,
            ..
        } = row;
        let unlocked = required.iter().all(|s| conditions.get(s) == Some(&true));
        let items = g
            .learn
            .expedition_loot
            .get(&pool)
            .context("遠征の抽選表を確認できません")?;
        let list = items
            .iter()
            .map(|i| g.assets.item(i).unwrap_or_else(|| i.clone()))
            .collect::<Vec<_>>()
            .join("、");
        let mut label = titles.get(&title).cloned().unwrap_or_else(|| id.clone());
        if difficulty == 3 {
            label.push_str("（高難度）");
        }
        let element_name =
            ["", "無", "炎", "水", "草", "雷", "氷", "地", "闇", "竜"][element as usize];
        let req = if minimum == 0 {
            "属性不問".to_string()
        } else {
            format!("{element_name} {minimum} 体以上")
        };
        let detail = format!(
            "基準 {} 分　推奨戦力 {power}　{req}　上限 {cap} 体\n抽選候補　{list}",
            seconds / 60
        );
        result.push(Mission {
            id,
            label,
            element,
            minimum,
            cap,
            unlocked,
            detail,
        });
    }
    Ok(result)
}

/// One row of the expedition table, as the game defines it.
struct Stage {
    id: String,
    title: String,
    /// The banner the stage list draws (BP_PalUIFunctionLibrary's
    /// GetTeamMissionDungeonTexture), 1 to 10.
    icon: u8,
    difficulty: u8,
    seconds: u32,
    power: u32,
    element: u8,
    minimum: usize,
    cap: usize,
    pool: String,
    required: Vec<String>,
}

fn stages(g: &Game) -> Result<Vec<Stage>> {
    let mut table = Table::load(g, "DT_CharacterTeamMissionDataTable", 19)?;
    let mut out = Vec::new();
    for _ in 0..19 {
        let (id, mask) = table.stage()?;
        let title = table.name()?.to_ascii_lowercase();
        let [icon] = table.bytes()?;
        let difficulty = if mask & 4 == 0 {
            table.bytes::<1>()?[0]
        } else {
            0
        };
        let seconds = table.num()?;
        let power = table.num()?;
        let element = if mask & 32 == 0 {
            table.bytes::<1>()?[0]
        } else {
            0
        };
        let minimum = if mask & 64 == 0 {
            table.num()? as usize
        } else {
            0
        };
        let cap = table.num()? as usize;
        let pool = table.name()?;
        let mut required = vec![];
        if mask & 512 == 0 {
            required.push(table.name()?);
        }
        required.push(table.name()?);
        ensure!(
            (1..=10).contains(&icon)
                && difficulty <= 3
                && seconds > 0
                && power > 0
                && element <= 9
                && (minimum == 0) == (element == 0)
                && minimum <= cap
                && (1..=100).contains(&cap),
            "遠征データが範囲外です"
        );
        out.push(Stage {
            id,
            title,
            icon,
            difficulty,
            seconds,
            power,
            element,
            minimum,
            cap,
            pool,
            required,
        });
    }
    table.done()?;
    Ok(out)
}

pub(crate) fn stage_art(g: &Game) -> std::collections::HashMap<String, &'static str> {
    let paths = g.assets.expedition_stages();
    stages(g)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Some((s.id, *paths.get(&s.icon)?)))
        .collect()
}

/// Each expedition stage's banner number, in the order the stages are
/// listed (the settings key `expedition/route/<n>`).
pub fn stage_banners(g: &Game) -> Vec<u8> {
    stages(g)
        .map(|v| v.into_iter().map(|s| s.icon).collect())
        .unwrap_or_default()
}

// Native serializer order: model keys, mission name, (player, instance)
// pairs, state byte, real-world game clock at departure. Preserve wrappers.
struct Facility {
    no: usize,
    camp: usize,
    id: Guid,
    concrete: Tag,
    raw: Tag,
    container: Guid,
    container_at: usize,
    mission: String,
    members: Vec<(Guid, Guid)>,
    state: u8,
    start: i64,
}
impl Facility {
    fn read(d: &[u8], mut row: Fields, model: &[u8], no: usize, camp: usize) -> Result<Self> {
        let concrete = row
            .map
            .remove("ConcreteModel")
            .context("遠征設備の参照がありません")?;
        let mut value = concrete.fields(d)?;
        let (count, mut mm) = value
            .get("ModuleMap", "MapProperty:EnumProperty:StructProperty")?
            .map(d)?;
        ensure!(
            count == 1 && mm.string()? == "EPalMapObjectConcreteModelModuleType::ItemContainer",
            "遠征のモジュールが異なります"
        );
        let mf = mm.fields()?;
        mm.done()?;
        let mut payload = mf.raw(d)?;
        let container_at = payload.offset();
        let container = payload.take(16)?.try_into()?;
        let tail = payload.take(17)?;
        ensure!(
            tail[..8] == [0; 8] && tail[8] == 1 && tail[9..] == [0; 8],
            "報酬容器の付帯情報が不明です"
        );
        payload.done()?;
        let raw = value
            .map
            .remove("RawData")
            .context("遠征データがありません")?;
        let mut r = raw.raw(d)?;
        let id: Guid = r.take(16)?.try_into()?;
        ensure!(
            id != ZERO
                && model[16..32] == id
                && r.take(16)? == &model[..16]
                && r.take(4)? == [0; 4],
            "遠征の設備IDが一致しません"
        );
        let mission = r.string()?;
        let count = r.count(100)?;
        let mut members = Vec::new();
        for _ in 0..count {
            members.push((r.take(16)?.try_into()?, r.take(16)?.try_into()?));
        }
        let state = r.take(1)?[0];
        let start = i64::from_le_bytes(r.take(8)?.try_into()?);
        ensure!(r.take(4)? == [0; 4], "遠征形式を確認できません");
        r.done()?;
        Ok(Self {
            no,
            camp,
            id,
            concrete,
            raw,
            container,
            container_at,
            mission,
            members,
            state,
            start,
        })
    }
    fn key(&self) -> String {
        format!(
            "site/{:032x}/{}/{}",
            u128::from_be_bytes(self.id),
            self.state,
            self.start
        )
    }
    fn write(&self, patch: &mut Patches, next: &Action, parsed: &Parsed) -> Result<()> {
        let mut data = vec![];
        let (name, state, start) = match next {
            Action::Send(mission, _, time) => (mission.as_str(), 2, *time),
            Action::Hasten => (self.mission.as_str(), 2, 1),
            Action::Cancel | Action::Claim => (NONE, 1, 0),
        };
        data.extend(((name.len() + 1) as u32).to_le_bytes());
        data.extend(name.as_bytes());
        data.push(0);
        let members = match next {
            Action::Send(_, indices, _) => indices
                .iter()
                .map(|&i| (parsed.layouts[i].uid, parsed.pals[i].instance))
                .collect(),
            Action::Hasten => self.members.clone(),
            _ => vec![],
        };
        data.extend((members.len() as u32).to_le_bytes());
        for (uid, id) in members {
            data.extend(uid);
            data.extend(id);
        }
        data.push(state);
        data.extend(start.to_le_bytes());
        let range = self.raw.body.start + 40..self.raw.body.end - 4;
        let delta = data.len() as isize - range.len() as isize;
        patch.replace(range, data);
        patch.resize(&self.raw, delta)?;
        patch.length(self.raw.body.start, self.raw.body.len() - 4, delta)?;
        patch.resize(&self.concrete, delta)?;
        if matches!(next, Action::Claim) {
            patch.replace(self.container_at..self.container_at + 16, ZERO.to_vec());
        }
        Ok(())
    }
}
enum Action {
    Send(String, Vec<usize>, i64),
    Cancel,
    Hasten,
    Claim,
}

struct Survey {
    box_cap: u32,
    visiting: Vec<usize>,
    roster: Parsed,
    objects: Tag,
    inner: Tag,
    sites: Vec<Facility>,
    available: Vec<usize>,
    clock: i64,
    missions: Vec<Mission>,
}
fn base_ids(w: &World, d: &[u8], f: &Fields, guild: Guid) -> Result<HashMap<Guid, usize>> {
    let (n, mut r) = f.get("BaseCampSaveData", PAIRS)?.map(d)?;
    let mut camps = HashMap::new();
    for number in 1..=n {
        let id: Guid = r.take(16)?.try_into()?;
        let b = r.fields()?;
        if w.index.bases.get(&number) == Some(&guild) {
            ensure!(
                id != ZERO && b.raw(d)?.take(16)? == id && camps.insert(id, number).is_none(),
                "拠点が重複しています"
            );
        }
    }
    r.done()?;
    Ok(camps)
}
fn check_guild(d: &[u8], f: &Fields, guild: Guid) -> Result<()> {
    let (n, mut r) = f.get("GuildExtraSaveDataMap", PAIRS)?.map(d)?;
    let mut found = false;
    for _ in 0..n {
        let id: Guid = r.take(16)?.try_into()?;
        let fields = r.fields()?;
        if guild != id {
            continue;
        }
        ensure!(!found, "遠征ギルドが重複しています");
        let e = fields
            .get("Expedition", "StructProperty:PalGuildExpeditionSaveData")?
            .fields(d)?;
        let mut data = e.raw(d)?;
        data.take(4)?;
        ensure!(
            data.take(4)? == [0; 4],
            "共有の遠征情報に未処理の参照があります"
        );
        data.done()?;
        found = true;
    }
    ensure!(found, "ギルドの遠征情報がありません");
    r.done()
}

fn eligible(parsed: &Parsed, actor: usize, g: &Game, guild: Guid, d: &[u8], i: usize) -> bool {
    let p = &parsed.pals[i];
    let l = &parsed.layouts[i];
    let f = &l.fields;
    p.location == Location::Box
        && p.player == Some(actor)
        && p.npc.is_none()
        && p.editable
        && !assigned(d, f)
        && parsed.routes.members.get(&p.instance) == Some(&(guild, l.uid))
        && f.flag("bIsExcludedFromTeamMission").ok() == Some(false)
        && !f.map.contains_key("WorkerSick")
        && !f.map.contains_key("ArenaRestoreParameter")
        && f.get("Hp", "StructProperty:FixedPoint64")
            .and_then(|t| t.fields(d)?.get("Value", "Int64Property")?.value(d))
            .is_ok_and(|v| i64::from_le_bytes(v) > 0)
        && g.learn
            .growth
            .get(&p.id.to_ascii_lowercase())
            .is_some_and(|v| v.capturable)
        && g.validate(p, &p.stats, Mode::Normal).is_ok()
}
fn manual_selection(input: &str) -> Result<(usize, &str)> {
    let (number, slots) = input
        .trim()
        .split_once(char::is_whitespace)
        .context("遠征先番号と個体番号を入力してください")?;
    let i = number
        .parse()
        .map_err(|_| anyhow::anyhow!("遠征先番号は半角の数字で入力してください"))?;
    Ok((i, slots))
}

impl Survey {
    fn read(w: &World, player: usize, g: &Game, d: &[u8]) -> Result<Self> {
        let guild = w.guild(player)?;
        let user = w.profiles[player].user;
        let roster = roster::parse(d, &w.profiles, true)?;
        ensure!(
            roster.writable && guild != ZERO,
            "この保存形式では遠征の整合性を確認できません"
        );
        let mut wd = roster.world.fields(d)?;
        let time = wd
            .get("GameTimeSaveData", "StructProperty:PalGameTimeSaveData")?
            .fields(d)?;
        let clock = i64::from_le_bytes(time.get("RealDateTimeTicks", "Int64Property")?.value(d)?);
        ensure!(clock > 1, "遠征の時間基準が不明です");
        let camps = base_ids(w, d, &wd, guild)?;
        let objects = wd.map.remove(OBJECTS).context("建築データがありません")?;
        let (n, inner) = objects
            .reader(d)
            .array_tag(OBJECTS, "StructProperty:PalMapObjectSaveData")?;
        let mut r = inner.reader(d);
        let mut sites = Vec::new();
        let mut mine = HashSet::new();
        let mut visiting = Vec::new();
        let mut ids = HashSet::new();
        for no in 1..=n {
            let f = r.fields()?;
            let name = f.get("MapObjectId", "NameProperty")?.text(d)?;
            if !matches!(name.as_str(), "Expedition" | "ExpeditionAncient") {
                continue;
            }
            let model = f
                .get("Model", "StructProperty:PalMapObjectModelSaveData")?
                .fields(d)?;
            let mut data = model.raw(d)?;
            let m = data.take(261)?;
            data.done()?;
            let base: Guid = m[32..48].try_into()?;
            let Some(&camp) = camps.get(&base) else {
                continue;
            };
            if m[48..64] != guild {
                continue;
            }
            let build = model
                .get(
                    "BuildProcess",
                    "StructProperty:PalMapObjectBuildProcessSaveData",
                )?
                .fields(d)?;
            if build.raw(d)?.take(1)? != [1] || i32::from_le_bytes(m[64..68].try_into()?) <= 0 {
                continue;
            }
            let site = Facility::read(d, f, m, no, camp)?;
            ensure!(ids.insert(site.id), "遠征施設IDが重複しています");
            if m[200..216] == user {
                mine.insert(site.id);
            }
            sites.push(site);
        }
        r.done()?;
        if !sites.is_empty() {
            check_guild(d, &wd, guild)?;
        }
        let missions = missions(w, player, g)?;
        let mut pending = HashSet::new();
        for s in &sites {
            ensure!(s.start >= 0 && s.start <= clock, "遠征の時刻が範囲外です");
            let mission = missions.iter().find(|m| m.id == s.mission);
            let valid = match s.state {
                1 => {
                    s.members.is_empty()
                        && s.container == ZERO
                        && (s.mission == NONE || mission.is_some())
                }
                2 => {
                    s.container == ZERO
                        && s.start > 0
                        && mission
                            .is_some_and(|m| !s.members.is_empty() && s.members.len() <= m.cap)
                }
                3 => s.container != ZERO && s.members.is_empty() && s.mission == NONE,
                _ => false,
            };
            ensure!(
                valid,
                "施設 #{} の遠征先・派遣数・報酬が状態と一致しません",
                s.no
            );
            let mut actual = HashSet::new();
            let mut own = Vec::new();
            for (uid, id) in &s.members {
                let j = roster
                    .pals
                    .iter()
                    .position(|p| p.instance == *id)
                    .context("派遣個体が見つかりません")?;
                let p = &roster.pals[j];
                ensure!(
                    pending.insert(*id)
                        && actual.insert(*id)
                        && p.location == Location::Box
                        && roster.layouts[j].uid == *uid
                        && roster.routes.members.get(id) == Some(&(guild, *uid))
                        && roster.layouts[j].fields.guid(d, ASSIGN)? == s.id,
                    "派遣個体の重複・所属・施設の逆参照を確認できません"
                );
                if p.player == Some(player) {
                    own.push(j);
                } else {
                    // A cancellation would also release another player's Pals.
                    mine.remove(&s.id);
                }
            }
            if !mine.contains(&s.id) {
                visiting.extend(own);
            }
            for (p, l) in roster.pals.iter().zip(&roster.layouts) {
                if assigned(d, &l.fields) && l.fields.guid(d, ASSIGN)? == s.id {
                    ensure!(
                        actual.contains(&p.instance),
                        "遠征施設に登録されていない個体が派遣中です"
                    );
                }
            }
        }
        for (p, l) in roster.pals.iter().zip(&roster.layouts) {
            if p.player == Some(player) && assigned(d, &l.fields) {
                ensure!(
                    pending.contains(&p.instance),
                    "派遣先の施設が見つかりません"
                );
            }
        }
        sites.retain(|s| mine.contains(&s.id));
        let available = (0..roster.pals.len())
            .filter(|&i| eligible(&roster, player, g, guild, d, i))
            .collect();
        Ok(Self {
            box_cap: super::condition::box_cap(w, player, &roster),
            visiting,
            roster,
            objects,
            inner,
            sites,
            available,
            clock,
            missions,
        })
    }

    fn team(&self, g: &Game, m: &Mission, manual: Option<&str>) -> Result<Vec<usize>> {
        ensure!(m.unlocked, "対応する塔の討伐記録が不足しています");
        let matches = |&i: &usize| {
            g.learn
                .growth
                .get(&self.roster.pals[i].id.to_ascii_lowercase())
                .is_some_and(|spec| spec.elements.contains(&m.element))
        };
        let mut chosen = Vec::new();
        if let Some(input) = manual {
            for token in input.split_whitespace() {
                let slot: u32 = token.parse().map_err(|_| {
                    anyhow::anyhow!("パルボックスの通し番号を空白で区切ってください")
                })?;
                let i = *self
                    .available
                    .iter()
                    .find(|&&i| self.roster.pals[i].slot == slot)
                    .with_context(|| {
                        format!(
                            "パルボックスの {slot:0width$} 番の個体は派遣できません",
                            width = super::condition::box_width(self.box_cap)
                        )
                    })?;
                ensure!(!chosen.contains(&i), "同じ個体は 2 回指定できません");
                chosen.push(i);
            }
        } else {
            chosen = self.available.clone();
            chosen.sort_by_key(|&i| {
                (
                    !matches(&i),
                    std::cmp::Reverse(self.roster.pals[i].stats.level),
                    self.roster.pals[i].slot,
                )
            });
            chosen.truncate(m.cap);
        }
        ensure!(
            !chosen.is_empty() && chosen.len() <= m.cap,
            "1〜{} 体のボックス個体を指定してください",
            m.cap
        );
        ensure!(
            chosen.iter().filter(|&&i| matches(&i)).count() >= m.minimum,
            "指定属性の個体が不足しています"
        );
        Ok(chosen)
    }
    fn settings(&self, g: &Game, extended: bool, manage: bool) -> Vec<Setting> {
        let edit = extended && manage;
        let width = super::condition::box_width(self.box_cap);
        let mut out = vec![];
        let mut options = vec![("keep".to_string(), "変更なし".to_owned())];
        let mut catalog = vec![];
        for (i, m) in self.missions.iter().enumerate() {
            let status = match self.team(g, m, None) {
                Ok(team) => {
                    options.push((m.id.clone(), format!("{}　{} 体", m.label, team.len())));
                    format!("自動編成 {} 体", team.len())
                }
                Err(e) => e.to_string(),
            };
            catalog.push(Setting {
                category: None,
                section: "遠征先".into(),
                key: format!("route/{i}"),
                name: format!("{:02}　{}", i + 1, m.label),
                value: status,
                detail: m.detail.clone(),
                control: Control::ReadOnly,
            });
        }
        let options = Arc::new(options);
        for site in &self.sites {
            let prefix = format!("拠点{}　遠征所 #{}", site.camp, site.no);
            let state = match site.state {
                1 => "待機中",
                2 => "派遣中",
                _ => "報酬あり",
            };
            let (control,desc)=match site.state{
            1=>(Control::Choice(options.clone()),format!("自動編成は派遣可能なボックスの全個体から属性・レベル順で選びます。候補 {} 体。",self.available.len())),
            2=>{
                let label=self.missions.iter().find(|m|m.id==site.mission).map_or("",|m|m.label.as_str());
                let mut actions=vec![("keep".into(),"変更なし".into()),("cancel".into(),"派遣を取り消す（報酬なし）".into())];
                if site.start>1 {actions.push(("hasten".into(),"帰還を早める（ゲームで完了）".into()));}
                let slots=site.members.iter().filter_map(|(_,id)|self.roster.pals.iter().find(|p|p.instance==*id).map(|p|format!("{:0width$}",p.slot))).collect::<Vec<_>>().join(" ");
                (Control::Choice(Arc::new(actions)),format!("{label}　{} 体　経過 {} 分。帰還判定と抽選はゲーム内です。\nパルボックス　{slots}",site.members.len(),(self.clock-site.start)/600_000_000))
            }
            _=>(Control::Choice(Arc::new(vec![("keep".into(),"変更なし".into()),("claim".into(),"報酬をバッグへ移す".into())])),"抽選済みの通常品だけを受け取ります。空き不足や非対応品があれば全体を中止します。".into()),
        };
            out.push(Setting {
                category: None,
                section: "遠征".into(),
                key: site.key(),
                name: format!("{prefix}　{state}"),
                detail: if edit {
                    desc
                } else if manage {
                    format!("検証中・Extended mode 専用　{desc}")
                } else {
                    format!("拠点のパルを扱う権限がありません。　{desc}")
                },
                value: if edit { "keep" } else { state }.into(),
                control: if edit { control } else { Control::ReadOnly },
            });
            if edit && site.state == 1 && options.len() > 1 {
                out.push(Setting{ category: None,section:"遠征".into(),key:format!("{}/manual",site.key()),name:format!("{prefix}　個別に派遣"),detail:"遠征先の番号に続けて、パルボックス内の個体の通し番号を空白区切りで入力。例　1 3 8（遠征先 1 に 3 番と 8 番を派遣）".into(),value:String::new(),control:Control::Text(1024)});
            }
        }
        if out.is_empty() {
            out.push(Setting {
                category: None,
                section: "遠征".into(),
                key: "empty".into(),
                value: String::new(),
                name: "操作できる遠征所がありません".into(),
                detail: "本人の拠点にある本人が建築した完成済みの施設が対象です。".into(),
                control: Control::ReadOnly,
            });
        }
        for &i in &self.visiting {
            let p = &self.roster.pals[i];
            out.push(Setting{
                category:None,section:"遠征".into(),key:format!("visiting/{}",p.slot),
                name:super::condition::display(g,p,self.box_cap),value:"派遣中".into(),
                detail:"ほかのメンバーの施設または合同の遠征に派遣中です。ゲーム内で帰還させてください。".into(),
                control:Control::ReadOnly,
            });
        }
        out.extend(catalog);
        for &i in &self.available {
            let p = &self.roster.pals[i];
            out.push(Setting {
                category: None,
                section: "遠征候補".into(),
                key: format!("box/{}", p.slot),
                name:super::condition::display(g,p,self.box_cap),
                value: format!("Lv.{}", p.stats.level.unwrap_or(1)),
                detail:
                    "個別派遣にはこの通し番号を使います。「パルの個性」の「遠征候補から除外」で変更できます。"
                        .into(),
                control: Control::ReadOnly,
            });
        }
        out
    }
    fn act(&self, g: &Game, s: &Facility, input: &str, manual: bool) -> Result<Action> {
        match s.state {
            1 => {
                let (m, list) = if manual {
                    let (i, slots) = manual_selection(input)?;
                    (
                        self.missions
                            .get(i.checked_sub(1).context("遠征先番号は 1 からです")?)
                            .context("遠征先が不明です")?,
                        Some(slots),
                    )
                } else {
                    (
                        self.missions
                            .iter()
                            .find(|m| m.id == input)
                            .context("遠征先を選択してください")?,
                        None,
                    )
                };
                Ok(Action::Send(
                    m.id.clone(),
                    self.team(g, m, list)?,
                    self.clock,
                ))
            }
            2 if !manual && input == "cancel" => Ok(Action::Cancel),
            2 if !manual && input == "hasten" && s.start > 1 => Ok(Action::Hasten),
            3 if !manual && input == "claim" => Ok(Action::Claim),
            _ => bail!("遠征状態と操作が一致しません"),
        }
    }
    fn patch(&self, d: &[u8], s: &Facility, action: &Action) -> Result<Vec<u8>> {
        let mut patch = Patches::default();
        s.write(&mut patch, action, &self.roster)?;
        let delta = patch.delta;
        patch.resize(&self.inner, delta)?;
        patch.resize(&self.objects, delta)?;
        for (i, p) in self.roster.pals.iter().enumerate() {
            let l = &self.roster.layouts[i];
            let before = patch.delta;
            match action {
                Action::Send(_, team, _) if team.contains(&i) => {
                    patch.field(l, ASSIGN, GUID, s.id.to_vec())?
                }
                Action::Cancel if s.members.iter().any(|(_, id)| *id == p.instance) => {
                    let old = l.fields.get(ASSIGN, GUID)?;
                    patch.replace(old.start_offset..old.body.end, vec![]);
                }
                _ => continue,
            }
            patch.resize_pal(l, patch.delta - before)?;
        }
        patch.resize(&self.roster.characters, patch.delta - delta)?;
        patch.resize(&self.roster.world, patch.delta)?;
        patch.finish(d)
    }
}

pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let d = w.setting_read(&Updates::new(), Path::new(files::LEVEL))?;
    let survey = Survey::read(w, player, g, &d)?;
    Ok(survey.settings(g, mode == Mode::Cheat, w.can_manage_base_pals(player)))
}
pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(
        w.can_manage_base_pals(player) && mode == Mode::Cheat && changes.len() == 1,
        "遠征は Extended mode で 1 件ずつ反映してください"
    );
    let level = Path::new(files::LEVEL);
    let d = w.setting_read(updates, level)?;
    let survey = Survey::read(w, player, g, &d)?;
    let (key, input) = changes.iter().next().context("変更がありません")?;
    let site = survey
        .sites
        .iter()
        .find(|s| s.key() == key.trim_end_matches("/manual"))
        .context("施設の状態が変化しました")?;
    let action = survey.act(g, site, input, key.ends_with("/manual"))?;
    let after = survey.patch(&d, site, &action)?;
    drop(d);
    w.setting_write(updates, level, &after)?;
    drop(after);
    if matches!(action, Action::Claim) {
        let allowed = g
            .learn
            .expedition_loot
            .values()
            .flatten()
            .map(|v| v.to_ascii_lowercase())
            .collect();
        super::inventory::collect_rewards(w, player, g, site.container, &allowed, updates)?;
    }
    let updated = w.setting_read(updates, level)?;
    let checked = Survey::read(w, player, g, &updated)?;
    let next = checked
        .sites
        .iter()
        .find(|s| s.id == site.id)
        .context("遠征施設が失われました")?;
    let valid = match action {
        Action::Send(id, team, start) => {
            next.state == 2
                && next.mission == id
                && next.start == start
                && next.members.len() == team.len()
                && next
                    .members
                    .iter()
                    .zip(team)
                    .all(|((_, key), i)| *key == survey.roster.pals[i].instance)
        }
        Action::Hasten => {
            next.start == 1
                && next.state == 2
                && next.mission == site.mission
                && next.members == site.members
        }
        Action::Cancel | Action::Claim => {
            next.state == 1
                && next.members.is_empty()
                && next.container == ZERO
                && next.mission == NONE
                && next.start == 0
        }
    };
    ensure!(
        valid
            && checked.roster.pals.len() == survey.roster.pals.len()
            && checked
                .roster
                .pals
                .iter()
                .zip(&survey.roster.pals)
                .all(|(a, b)| a.instance == b.instance
                    && a.stats == b.stats
                    && a.slot == b.slot
                    && a.location == b.location),
        "遠征後の再照合に失敗しました"
    );
    Ok(())
}

#[test]
fn manual_expedition_accepts_japanese_spaces() {
    for input in ["1 3 8", "1　3　8", " 1　 3  8 "] {
        let (n, slots) = manual_selection(input).unwrap();
        assert_eq!(n, 1);
        assert_eq!(slots.split_whitespace().collect::<Vec<_>>(), ["3", "8"]);
    }
    assert!(
        manual_selection("a 3 8")
            .unwrap_err()
            .to_string()
            .contains("遠征先番号")
    );
}
