//! Edits to known map objects and their associated work and attachment records.
#[path = "structures/paint.rs"]
mod paint;
#[path = "structures/placement.rs"]
mod placement;
pub use placement::{Floor, FloorObject, FloorPlan, FloorTile};

use super::{
    World,
    edit::Patches,
    files,
    gvas::{self, Fields, Guid},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
};

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";
const ZERO: Guid = [0; 16];

pub(super) fn text_rows(g: &Game) -> Result<HashMap<String, String>> {
    // Composite FText table from the user's own build.
    let (names, data) = g.assets.table("DT_MapObjectNameText")?;
    let mut b = data.get(20..).context("建築名のヘッダが不明です")?;
    fn num(src: &mut &[u8]) -> Result<u32> {
        Ok(u32::from_le_bytes(
            *src.split_off(..4)
                .and_then(|v| v.first_chunk::<4>())
                .context("建築名が途中で切れています")?,
        ))
    }
    fn string(src: &mut &[u8]) -> Result<String> {
        let n = num(src)? as i32;
        ensure!(n.unsigned_abs() <= 8192, "建築名が長すぎます");
        let bytes = src
            .split_off(..(n.unsigned_abs() as usize * if n < 0 { 2 } else { 1 }))
            .context("建築名の長さが不正です")?;
        if n >= 0 {
            return Ok(std::str::from_utf8(bytes)?.trim_end_matches('\0').into());
        }
        let codes = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect::<Vec<_>>();
        Ok(String::from_utf16(&codes)?.trim_end_matches('\0').into())
    }
    let mut labels = HashMap::new();
    let count = num(&mut b)?;
    ensure!(count < 10000, "建築名の行数が不正です");
    for _ in 0..count {
        let name = names
            .get(num(&mut b)? as usize)
            .context("建築名の参照先が不明です")?;
        let n = num(&mut b)?;
        let key = if n > 0 {
            format!("{name}_{}", n - 1)
        } else {
            name.clone()
        };
        ensure!(
            b.split_off(..7) == Some(&[0, 3, 0, 0, 0, 0, 0][..]),
            "建築名の形式が異なります"
        );
        let ns = string(&mut b)?;
        let id = string(&mut b)?;
        let text = string(&mut b)?;
        if ns == "DT_MapObjectNameText_Common"
            && id.eq_ignore_ascii_case(&format!("{key}_TextData"))
            && !matches!(text.trim(), "" | "-")
            && key.to_ascii_lowercase().starts_with("mapobject_name_")
        {
            labels.insert(key.to_ascii_lowercase(), text);
        }
    }
    crate::save::player::tables::translate(g, "DT_MapObjectNameText", &mut labels);
    let labels = labels
        .into_iter()
        .filter_map(|(k, v)| Some((k.strip_prefix("mapobject_name_")?.to_owned(), v)))
        .collect();
    Ok(labels)
}

enum Field {
    Int(usize),
    Switch(usize),
    Float(usize),
    Rate(usize),
    Growth(usize, f32),
    Lottery(usize, i64),
    Place(Box<placement::Place>),
    Move(Box<placement::Target>),
    Axis,
    Sign(Box<placement::Sign>),
    Paint(Box<paint::Group>),
    View,
}
struct Entry {
    setting: Setting,
    field: Field,
}
impl Entry {
    fn write(&self, data: &mut [u8], value: &str) -> Result<()> {
        self.setting.check(value)?;
        let n = value.parse::<i64>()?;
        match self.field {
            Field::Int(pos) => data[pos..pos + 4].copy_from_slice(&i32::try_from(n)?.to_le_bytes()),
            Field::Switch(pos) => data[pos] = u8::from(n == 0),
            Field::Float(pos) => data[pos..pos + 4].copy_from_slice(&(n as f32).to_le_bytes()),
            Field::Rate(pos) => {
                data[pos..pos + 4].copy_from_slice(&(n as f32 / 10000.).to_le_bytes())
            }
            Field::Growth(pos, total) => {
                let ratio = n as f32 / 10000.;
                data[pos..pos + 4].copy_from_slice(&ratio.to_le_bytes());
                data[pos + 12..pos + 16].copy_from_slice(&(total * ratio).to_le_bytes());
            }
            Field::Lottery(pos, now) => {
                ensure!(n == 1, "再抽選は待ち時間の短縮だけ指定できます");
                data[pos..pos + 8].copy_from_slice(&now.to_le_bytes());
            }
            Field::View
            | Field::Place(_)
            | Field::Move(_)
            | Field::Axis
            | Field::Sign(_)
            | Field::Paint(_) => {
                anyhow::bail!("数値の項目ではありません")
            }
        }
        Ok(())
    }
}

fn number(min: i64, max: i64) -> Control {
    Control::Number { min, max, step: 1 }
}

// A translated layout retains each original sub-centimetre offset. The
// public settings list uses a prefix, unlike the structure provider itself.
pub(super) fn fractional_xy(key: &str, value: &str, min: i64, max: i64) -> bool {
    let Some((n, axis)) = key
        .strip_prefix("structures/")
        .unwrap_or(key)
        .strip_prefix("move/")
        .and_then(|k| k.split_once('/'))
    else {
        return false;
    };
    let Some((whole, fraction)) = value.strip_prefix('-').unwrap_or(value).split_once('.') else {
        return false;
    };
    matches!(axis, "x" | "y" | "z")
        && n.parse::<usize>().is_ok_and(|n| n > 0)
        && value.len() <= 36
        && !whole.is_empty()
        && !fraction.is_empty()
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
        && value
            .parse::<f64>()
            .is_ok_and(|x| (min as f64..=max as f64).contains(&x))
}
fn integer(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
fn real(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

fn spawners(d: &[u8], world: &Fields, out: &mut Vec<Entry>) -> Result<()> {
    let Some(spawns) = world.optional("MapObjectSpawnerInStageSaveData", MAP)? else {
        return Ok(());
    };
    let time = world
        .get("GameTimeSaveData", "StructProperty:PalGameTimeSaveData")?
        .fields(d)?;
    let now = i64::from_le_bytes(time.get("GameDateTimeTicks", "Int64Property")?.value(d)?);
    ensure!(now > 0, "ワールド時刻が不正です");
    let (n, mut stages) = spawns.map(d)?;
    for stage in 1..=n {
        stages.fields()?;
        let table = stages.fields()?;
        let (count, mut groups) = table
            .get("SpawnerDataMapByLevelObjectInstanceId", MAP)?
            .map(d)?;
        let mut ids = HashSet::<Guid>::new();
        for group in 1..=count {
            let id: Guid = groups.take(16)?.try_into()?;
            ensure!(ids.insert(id), "同じフィールド生成地点があります");
            let row = groups.fields()?;
            let (n, mut items) = row
                .get("ItemMap", "MapProperty:IntProperty:StructProperty")?
                .map(d)?;
            let mut keys = HashSet::new();
            for _ in 0..n {
                let slot = i32::from_le_bytes(items.take(4)?.try_into()?);
                ensure!(keys.insert(slot), "フィールドの抽選枠が重複しています");
                let item = items.fields()?;
                let timer = item.get("NextLotteryGameTime", "Int64Property")?;
                let next = i64::from_le_bytes(timer.value(d)?);
                // Negative values are sentinels. Never reschedule a live object.
                if id == ZERO
                    || slot < 0
                    || next < now
                    || item.guid(d, "MapObjectInstanceId")? != ZERO
                {
                    continue;
                }
                let ready = next == now;
                out.push(Entry {
                    setting: Setting {
                        category: None,
                        section: "フィールド".into(),
                        key: format!("lottery/{stage}/{group}/{slot}"),
                        name: format!("再抽選　エリア{stage} 地点 {group} 枠{}", slot as i64 + 1),
                        detail: format!(
                            "未出現・残り {} ゲーム秒　オンで抽選時刻を現在に設定",
                            (next - now) / 10_000_000
                        ),
                        value: u8::from(ready).to_string(),
                        control: if ready {
                            Control::ReadOnly
                        } else {
                            Control::Toggle
                        },
                    },
                    field: Field::Lottery(timer.body.start, now),
                });
            }
            items.done()?;
        }
        groups.done()?;
    }
    stages.done()
}

// A Progress job must match the building, concrete object, camp, camp job
// collection and reverse Workee link. Never rewrite recipes or assignments.
struct Job {
    local_bounds: usize,
    camp: Guid,
    model: Guid,
    concrete: Guid,
    amount: f32,
    required: f32,
    offset: usize,
    step: String,
    active: bool,
    movable: bool,
}
fn production(d: &[u8], world: &Fields) -> Result<HashMap<Guid, Job>> {
    let mut jobs = HashMap::new();
    let Some(work) = world.optional("WorkSaveData", "ArrayProperty:StructProperty")? else {
        return Ok(jobs);
    };
    let (n, mut rows) = work
        .reader(d)
        .struct_array("WorkSaveData", "StructProperty:PalWorkSaveData")?;
    for _ in 0..n {
        let row = rows.fields()?;
        if row
            .get("WorkableType", "EnumProperty:EPalWorkableType")?
            .text(d)?
            != "EPalWorkableType::Progress"
        {
            continue;
        }
        let tag = row.get("RawData", RAW)?;
        if tag.body.len() < 235 {
            continue;
        }
        let mut r = tag.raw(d)?;
        let id: Guid = r.take(16)?.try_into()?;
        let local_bounds = r.offset();
        r.take(112)?;
        let camp = r.take(16)?.try_into()?;
        let model: Guid = r.take(16)?.try_into()?;
        let concrete = r.take(16)?.try_into()?;
        let state = r.take(1)?[0];
        if !matches!(state, 1 | 3) {
            continue;
        }
        let points = r.count(256)?;
        r.take(points * 48 + 1)?;
        let step = r.string()?;
        r.take(14)?;
        let pos = r.offset();
        if tag.body.end - pos != 50
            || d[pos..pos + 4] != [0; 4]
            || d[pos + 25] != 2
            || d[pos + 26..pos + 42] != model
        {
            continue;
        }
        let required = real(d, pos + 4);
        let amount = real(d, pos + 13);
        let active = state == 1
            && (1.0..=16_777_216.).contains(&required)
            && (0.0..required).contains(&amount);
        let dormant = state == 3 && step == "None" && required == 0. && amount == 0.;
        if !active && !dormant {
            continue;
        }
        let (assigned, slots) = row
            .get("WorkAssignMap", "MapProperty:IntProperty:StructProperty")?
            .map(d)?;
        let movable = points == 0 && assigned == 0 && slots.done().is_ok();
        ensure!(
            id != ZERO
                && jobs
                    .insert(
                        id,
                        Job {
                            local_bounds,
                            camp,
                            model,
                            concrete,
                            required,
                            amount,
                            offset: pos + 13,
                            active,
                            movable,
                            step,
                        }
                    )
                    .is_none(),
            "製造作業の識別子が重複しています"
        );
    }
    rows.done()?;
    Ok(jobs)
}
fn inspect_level(
    w: &World,
    player: usize,
    g: &Game,
    d: &[u8],
    palette: Option<&paint::Palette>,
    mut identities: Option<&mut HashMap<usize, (Guid, Guid)>>,
) -> Result<Vec<Entry>> {
    let profile = w.profiles.get(player).context("プレイヤーがいません")?;
    let top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
    let world = top
        .get("worldSaveData", "StructProperty:PalWorldSaveData")?
        .fields(d)?;
    let mut out = Vec::new();
    spawners(d, &world, &mut out)?;
    let Some(&(guild, user)) = w.index.routes.members.get(&profile.instance) else {
        return Ok(out);
    };
    ensure!(
        guild != ZERO && user == profile.user,
        "プレイヤーとギルドを照合できません"
    );
    let jobs = production(d, &world)?;
    let mut warning = |key: &str, name: &str, detail: String| {
        out.push(Entry {
            setting: Setting {
                category: None,
                section: "建築物".into(),
                key: format!("notice/{key}"),
                name: name.into(),
                detail,
                value: "確認できません".into(),
                control: Control::ReadOnly,
            },
            field: Field::View,
        });
    };
    let labels = match text_rows(g) {
        Ok(v) if !v.is_empty() => v,
        result => {
            let detail = result.err().map_or_else(
                || "対象の建築名がありません".to_string(),
                |e| format!("{e:#}"),
            );
            warning(
                "names",
                "建築物の名称",
                format!("DT_MapObjectNameText　{detail}"),
            );
            HashMap::new()
        }
    };
    let (n, mut r) = world.get("BaseCampSaveData", MAP)?.map(d)?;
    let mut camps = HashMap::new();
    let mut mapping = placement::Mapping::default();
    if let Err(e) = mapping.area.read_limits(w, g) {
        warning(
            "limits",
            "建築数の上限",
            format!("WorldOption.sav・DT_BuildObjectDataTable　{e:#}"),
        );
    }
    let mut colors = paint::Groups::default();
    for number in 1..=n {
        let id: Guid = r.take(16)?.try_into()?;
        let f = r.fields()?;
        if w.index.bases.get(&number) == Some(&guild) && f.raw(d)?.take(16)? == id {
            camps.insert(id, number);
            mapping.camp(d, &f, id, guild)?;
        }
    }
    r.done()?;
    let (n, mut r) = world
        .get("MapObjectSaveData", "ArrayProperty:StructProperty")?
        .reader(d)
        .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
    let mut seen = HashSet::new();
    for no in 1..=n {
        let object = r.fields()?;
        let model = object
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?
            .fields(d)?;
        let tag = model.get("RawData", RAW)?;
        if tag.body.len() != 265 {
            mapping.area.incomplete = true;
            continue;
        }
        let m = model.raw(d)?.take(261)?;
        let id: Guid = m[..16].try_into()?;
        ensure!(
            id != ZERO && seen.insert(id),
            "建築物の ID が空か重複しています"
        );
        let base: Guid = m[32..48].try_into()?;
        if let Some(ids) = identities.as_deref_mut() {
            ids.insert(no, (id, m[16..32].try_into()?));
        }
        mapping.area.observe(d, &object, &model, m, no, id)?;
        let Some(camp) = camps.get(&base) else {
            continue;
        };
        if m[48..64] != guild || m[200..216] != user {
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
        let label = labels.get(&name.to_ascii_lowercase()).unwrap_or(&name);
        let title = format!("拠点{camp} {label}　#{no}");
        let (hp, max) = (integer(m, 64), integer(m, 68));
        if !(1..=max).contains(&hp) {
            continue;
        }
        let mut push = |section: &str,
                        key: &str,
                        attr: &str,
                        detail: String,
                        value: i64,
                        control: Control,
                        field: Field| {
            out.push(Entry {
                setting: Setting {
                    category: Some(label.as_str().into()),
                    section: section.into(),
                    key: format!("{key}/{no}"),
                    name: format!("{title} {attr}"),
                    detail,
                    value: value.to_string(),
                    control,
                },
                field,
            });
        };
        // Avoid changing health while a repair job points at this structure.
        if m[152..168] == ZERO {
            if palette.is_some()
                && m[16..32] == ZERO
                && labels.contains_key(&name.to_ascii_lowercase())
            {
                colors.observe(d, &model, &name, label, *camp)?;
            }
            push(
                "建築物",
                "hp",
                "耐久",
                format!("{name}　最大 {max}"),
                hp as i64,
                number(1, max as i64),
                Field::Int(tag.body.start + 4 + 64),
            );
        }
        let concrete = object
            .get(
                "ConcreteModel",
                "StructProperty:PalMapObjectConcreteModelSaveData",
            )?
            .fields(d)?;
        let mut work = None;
        let mut store = None;
        let mut movable = true;
        let mut kinds = HashSet::new();
        let (n, mut modules) = concrete
            .get("ModuleMap", "MapProperty:EnumProperty:StructProperty")?
            .map(d)?;
        for _ in 0..n {
            let key = modules.string()?;
            let module = modules.fields()?;
            let raw = module.get("RawData", RAW)?;
            let pos = raw.body.start + 4;
            movable &= raw.body.len() >= 4
                && integer(d, raw.body.start) == (raw.body.len() - 4) as i32
                && placement::known_module(&name, &key, &d[pos..raw.body.end]);
            ensure!(
                kinds.insert(key.clone()),
                "設備の連動モジュールが重複しています"
            );
            if key == "EPalMapObjectConcreteModelModuleType::ItemContainer" && raw.body.len() >= 20
            {
                store = Some(module.raw(d)?.take(16)?.try_into()?);
            }
            if key == "EPalMapObjectConcreteModelModuleType::Workee" && raw.body.len() == 24 {
                let target: Guid = module.raw(d)?.take(16)?.try_into()?;
                if let Some(job) = jobs.get(&target)
                    && job.model == id
                    && job.concrete == m[16..32]
                    && job.camp == base
                    && m[16..32] != ZERO
                    && mapping.owns_job(target, base)
                {
                    work = Some((target, job));
                }
            } else if key == "EPalMapObjectConcreteModelModuleType::Switch"
                && raw.body.len() == 9
                && d[pos] <= 1
            {
                // EPalMapObjectSwitchState::On = 0, Off = 1.
                push(
                    "設備",
                    "switch",
                    "スイッチ",
                    name.clone(),
                    i64::from(d[pos] == 0),
                    Control::Toggle,
                    Field::Switch(pos),
                );
            } else if key == "EPalMapObjectConcreteModelModuleType::PasswordLock" {
                if raw.body.len() < 17 || d[pos] > 1 {
                    continue;
                }
                push(
                    "設備",
                    "lock",
                    "施錠",
                    format!(
                        "{name}　{}・暗証番号と権限は保護中",
                        if d[pos] == 0 {
                            "施錠中"
                        } else {
                            "解錠済み"
                        }
                    ),
                    i64::from(d[pos] == 0),
                    Control::ReadOnly,
                    Field::View,
                );
            }
        }
        modules.done()?;
        let part = placement::Part {
            no,
            name: &name,
            title: &title,
            model: &model,
            object: &object,
            concrete: &concrete,
            kinds: &kinds,
            id,
            base,
            user,
            work,
            store,
        };
        if movable {
            mapping.register(d, &part)?;
        }
        let raw = concrete.get("RawData", RAW)?;
        if raw.body.len() < 36 {
            continue;
        }
        let mut payload = concrete.raw(d)?;
        if payload.take(16)? != &m[16..32] || payload.take(16)? != id {
            continue;
        }
        let start = payload.offset();
        let body = &d[start..raw.body.end];
        if name == "Signboard" || name == "WallSignboard" {
            placement::sign(d, &part, &mut out)?;
            continue;
        }
        if let Some((_, job)) = work
            && job.active
            && !name.starts_with("Farm")
            && name != "AncientFarmBlock"
        {
            let limit = (job.required.ceil() as i64) - 1;
            push(
                "設備",
                "production",
                "製造・採集進捗",
                format!("{name}　必要な作業量 {:.2} 未満", job.required),
                job.amount as i64,
                number(0, limit),
                Field::Float(job.offset),
            );
        }
        if matches!(
            name.as_str(),
            "EnergyStorage_Electric" | "ElectricGenerator_Large" | "AncientElectricGenerator"
        ) && body.len() == 12
        {
            let amount = real(body, 4);
            if amount.is_finite() && (0.0..=16_777_216.).contains(&amount) {
                push(
                    "設備",
                    "energy",
                    "蓄電量",
                    format!("{name}　現在量の範囲内で調整"),
                    amount as i64,
                    number(0, amount as i64),
                    Field::Float(start + 4),
                );
            }
        } else if placement::farm(&name) {
            let Some((_, job)) = work else { continue };
            payload.take(4)?;
            let crop = payload.string()?;
            let state = payload.take(1)?[0];
            let pos = payload.offset();
            if raw.body.end - pos != 24 {
                continue;
            }
            let crop = g.assets.item(&crop).unwrap_or(crop);
            if job.active {
                if !matches!(state, 2 | 4 | 5) || job.step != format!("{name}_{state}") {
                    continue;
                }
                let limit = (job.required.ceil() as i64) - 1;
                push(
                    "設備",
                    "field_job",
                    "農作業の進捗",
                    format!(
                        "{crop}　{}　必要な作業量 {:.2} 未満",
                        job.step, job.required
                    ),
                    job.amount as i64,
                    number(0, limit),
                    Field::Float(job.offset),
                );
            } else if state != 3 && !(name == "Farm_SkillFruits" && matches!(state, 1 | 4)) {
                continue;
            }
            let (growth, water, total, elapsed) = (
                real(d, pos),
                real(d, pos + 4),
                real(d, pos + 8),
                real(d, pos + 12),
            );
            if (0.0..=1.0).contains(&water) {
                push(
                    "設備",
                    "water",
                    "水分",
                    format!("{crop}　10000 で満水"),
                    (water * 10000.).round() as i64,
                    number(0, 10000),
                    Field::Rate(pos + 4),
                );
            }
            if state == 3
                && (0.0..1.0).contains(&growth)
                && total > 0.
                && total.is_finite()
                && (growth * total - elapsed).abs() < 0.01
            {
                push(
                    "設備",
                    "growth",
                    "生育",
                    format!("{crop}　生育中・0〜9999。収穫期への移行はゲーム内で行います"),
                    (growth * 10000.).round().min(9999.) as i64,
                    number(0, 9999),
                    Field::Growth(pos, total),
                );
            }
        }
    }
    r.done()?;
    mapping.resolve(d, &world, guild, &mut out)?;
    if let Some(palette) = palette {
        colors.push(d, palette, &mut out);
    }
    Ok(out)
}

/// Single-player cache scoped to a World. Rebuilds and reopened files always
/// start empty. The save path only uses fresh parses, never preview data.
pub(super) type PlanCache = Mutex<Option<(usize, Arc<FloorPlan>)>>;

impl World {
    /// Reuse geometry captured by settings() or load the building data once
    /// if the caller asks for a preview before opening settings.
    pub fn floor_plan(&self, player: usize, g: &Game) -> Result<Arc<FloorPlan>> {
        ensure!(
            self.index.writable && player < self.profiles.len(),
            "対応版のワールドとプレイヤーが必要です"
        );
        if let Some((p, plan)) = &*self.plan_cache.lock().unwrap_or_else(|e| e.into_inner())
            && *p == player
        {
            return Ok(Arc::clone(plan));
        }
        Ok(read_with_plan(self, player, g, Mode::Normal)?.1)
    }
}

fn read_with_plan(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
) -> Result<(Vec<Setting>, Arc<FloorPlan>)> {
    let data = w.setting_read(&Updates::new(), Path::new(files::LEVEL))?;
    let palette = paint::palette(w, player, &Updates::new());
    let mut ids = HashMap::new();
    let entries = inspect_level(w, player, g, &data, palette.as_ref(), Some(&mut ids))?;
    let plan = Arc::new(FloorPlan::capture(
        ids,
        entries.iter().filter_map(|entry| match &entry.field {
            Field::Move(t) => Some(t.as_ref()),
            _ => None,
        }),
    ));
    let mut settings = Vec::new();
    if palette.is_none()
        && w.is_host(player)
        && w.files
            .as_ref()
            .is_some_and(|f| f.contains(Path::new("LocalData.sav")))
    {
        settings.push(Setting {
            category: None,
            section: "建築物".into(),
            key: "notice/palette".into(),
            name: "建築色".into(),
            detail:
                "LocalData.sav の建築パレットを確認できません。一括塗装と色の編集を保護しています"
                    .into(),
            value: "確認できません".into(),
            control: Control::ReadOnly,
        });
    }
    if mode == Mode::Cheat {
        settings.extend(entries.iter().filter_map(|e| match &e.field {
            Field::Move(t) => t.build_setting(),
            _ => None,
        }));
        settings.extend(entries.iter().filter_map(|e| match &e.field {
            Field::Move(t) => t.remove_setting(),
            _ => None,
        }));
    }
    settings.extend(
        entries
            .into_iter()
            .map(|e| e.setting)
            .chain(palette.iter().flat_map(paint::Palette::slots)),
    );
    *w.plan_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((player, Arc::clone(&plan)));
    Ok((settings, plan))
}

pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    if !w.can_build(player) {
        return Ok(vec![]);
    }
    Ok(read_with_plan(w, player, g, mode)?.0)
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(w.can_build(player), "ギルドで建築が許可されていません");
    if let Some((key, value)) = changes
        .iter()
        .find(|(k, _)| k.starts_with("build/") || k.starts_with("dismantle/"))
    {
        let remove = key.starts_with("dismantle/");
        ensure!(
            changes.len() == 1 && mode == Mode::Cheat,
            "新設・解体は Extended mode で建築物を 1 台ずつ反映してください"
        );
        let path = Path::new(files::LEVEL);
        let data = w.setting_read(updates, path)?;
        let records = inspect_level(w, player, g, &data, None, None)?;
        let donor = records
            .iter()
            .find_map(|r| match &r.field {
                Field::Move(t)
                    if (if remove {
                        t.remove_setting()
                    } else {
                        t.build_setting()
                    })
                    .is_some_and(|s| &s.key == key) =>
                {
                    Some(t)
                }
                _ => None,
            })
            .context("新設・解体できる設備を選択してください")?;
        if remove {
            donor.check_external(w, updates)?;
        }
        let next = donor.edit_piece(&data, value, remove, |bytes| {
            inspect_level(w, player, g, bytes, None, None)
        })?;
        return w.setting_write(updates, path, &next);
    }
    let changes = &paint::split(w, player, updates, changes)?;
    if changes.is_empty() {
        return Ok(());
    }
    let palette = paint::palette(w, player, updates);
    let colors = || palette.as_ref().context("建築パレットを照合できません");
    let path = Path::new(files::LEVEL);
    let mut data = w.setting_read(updates, path)?;
    let mut expected = HashMap::new();
    let records = inspect_level(w, player, g, &data, palette.as_ref(), None)?;
    let mut batch = Patches::default();
    for record in &records {
        if let Some(value) = changes.get(&record.setting.key) {
            record.setting.check(value)?;
            match &record.field {
                Field::Place(_) | Field::Move(_) | Field::Axis => continue,
                Field::Sign(sign) => sign.patch(&mut batch, value)?,
                Field::Paint(group) => group.apply(&mut data, colors()?, value)?,
                _ => record.write(&mut data, value)?,
            }
            expected.insert(record.setting.key.clone(), value.clone());
        }
    }
    placement::exchange(&data, &mut batch, &records, changes, &mut expected)?;
    ensure!(
        changes
            .iter()
            .all(|(key, value)| expected.get(key) == Some(value)),
        "設備の編集対象を照合できません"
    );
    if batch.delta != 0 {
        placement::resize(&data, &mut batch)?;
    }
    let data = batch.finish(&data)?;
    let after = inspect_level(w, player, g, &data, palette.as_ref(), None)?;
    // Ordinary controls display whole centimetres. Compare the actual
    // reread doubles for both horizontal axes before accepting a group edit.
    for record in &after {
        if let Field::Move(t) = &record.field {
            t.check_precise(&mut expected)?;
        }
    }
    for record in after {
        if let Some(value) = expected.remove(&record.setting.key) {
            match record.field {
                Field::Paint(group) => group.check(&data, colors()?, &value)?,
                _ => ensure!(
                    record.setting.value == value,
                    "設備の再読み込み結果が一致しません"
                ),
            }
        }
    }
    ensure!(expected.is_empty(), "更新した設備の参照がありません");
    w.setting_write(updates, path, &data)
}
