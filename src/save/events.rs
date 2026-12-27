//! Reconcile event schedules against their markers, stages and concrete objects.
//! No modifications to awards, loot claims, or player completion counters.
#[path = "events/camps.rs"]
mod camps;
#[path = "events/dungeon.rs"]
mod dungeon;
pub(super) use dungeon::shift as shift_dungeon_clocks;
#[path = "events/supply.rs"]
mod supply;
use super::{
    World,
    edit::Patches,
    files,
    gvas::{self, Fields, Guid, Tag},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

const PAIRS: &str = "MapProperty:StructProperty:StructProperty";
const ARRAY: &str = "ArrayProperty:StructProperty";
const ZERO: Guid = [0; 16];
const SECOND: i64 = 10_000_000;
const MINUTE: i64 = 60 * SECOND;

pub(super) fn inspect(w: &World, _: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let d = w.setting_read(&Updates::new(), Path::new(files::LEVEL))?;
    parse(&d, g, mode, &Changes::new()).map(|p| p.entries)
}

pub(super) fn apply(
    w: &World,
    _: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let path = Path::new(files::LEVEL);
    let d = w.setting_read(updates, path)?;
    let edits = parse(&d, g, mode, changes)?;
    if !edits.retired.is_empty() {
        dungeon::check_references(&edits.retired, w, updates, &d)?;
    }
    let after = edits.patch.finish(&d)?;
    let verified = parse(&after, g, mode, &Changes::new())?;
    let by_key = verified
        .entries
        .iter()
        .map(|s| (&*s.key, &*s.value))
        .collect::<HashMap<_, _>>();
    for (key, value) in &edits.swapped {
        ensure!(
            by_key.get(key.as_str()) == Some(&value.as_str()),
            "交換した野営地の再照合に失敗しました"
        );
    }
    for (key, value) in changes {
        if edits.swapped.contains_key(key) {
            continue;
        }
        // A rescheduled instance is now an unoccupied marker with a deadline.
        let target = key
            .strip_prefix("dungeon/renew/")
            .map(|i| format!("dungeon/{i}"));
        ensure!(
            by_key.get(target.as_deref().unwrap_or(key)) == Some(&value.as_str()),
            "フィールドイベントの再読み込みが一致しません　{key}"
        );
    }
    w.setting_write(updates, path, &after)
}

#[derive(Default)]
struct ResultSet {
    entries: Vec<Setting>,
    patch: Patches,
    retired: HashMap<Guid, usize>,
    swapped: Changes,
}

struct Events<'a> {
    d: &'a [u8],
    game: &'a Game,
    mode: Mode,
    changes: &'a Changes,
    out: ResultSet,
}

fn parse(d: &[u8], game: &Game, mode: Mode, changes: &Changes) -> Result<ResultSet> {
    let top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
    ensure!(
        super::editable(top.integer(d, "Version")?, top.integer(d, "Revision")?),
        "未対応のイベント形式です"
    );
    let world = top.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
    let wd = world.fields(d)?;
    let time = wd
        .get("GameTimeSaveData", "StructProperty:PalGameTimeSaveData")?
        .fields(d)?;
    let clock = |k| -> Result<i64> {
        let ticks = i64::from_le_bytes(time.get(k, "Int64Property")?.value(d)?);
        ensure!(ticks > 0, "ゲーム内時間の形式が異なります");
        Ok(ticks)
    };
    let mut e = Events {
        d,
        game,
        mode,
        changes,
        out: ResultSet::default(),
    };
    e.dungeons(&wd, clock("GameDateTimeTicks")?)?;
    e.invaders(&wd)?;
    e.enemy_camps(&wd)?;
    e.supply(&wd, clock("RealDateTimeTicks")?)?;
    e.oilrig(&wd)?;
    e.out.patch.resize(world, e.out.patch.delta)?;
    Ok(e.out)
}

fn numeric(min: i64, max: i64, step: i64) -> Control {
    Control::Number { min, max, step }
}

impl Events<'_> {
    fn field(
        &mut self,
        key: String,
        title: String,
        desc: String,
        val: i64,
        control: Control,
    ) -> Result<Option<i64>> {
        let section = if key.starts_with("dungeon/") {
            "ダンジョン"
        } else {
            "野外イベント"
        };
        let setting = Setting {
            category: None,
            section: section.into(),
            key,
            name: title,
            detail: desc,
            value: val.to_string(),
            control,
        };
        let changed = if let Some(v) = self.changes.get(&setting.key) {
            setting.check(v)?;
            Some(v.parse()?)
        } else {
            None
        };
        self.out.entries.push(setting);
        Ok(changed)
    }
    fn status(&mut self, key: String, name: String, detail: String, value: String) {
        let section = if key.starts_with("dungeon/") {
            "ダンジョン"
        } else {
            "野外イベント"
        };
        self.out.entries.push(Setting {
            category: None,
            key,
            section: section.into(),
            name,
            detail,
            value,
            control: Control::ReadOnly,
        });
    }
    fn ticks(&self, f: &Fields, k: &str) -> Result<(usize, i64)> {
        let v = f.get(k, "StructProperty:GameDateTime")?.fields(self.d)?;
        let tag = v.get("Ticks", "Int64Property")?;
        Ok((tag.body.start, i64::from_le_bytes(tag.value(self.d)?)))
    }

    fn invaders(&mut self, wd: &Fields) -> Result<()> {
        let d = self.d;
        let (Some(invaders), Some(bases)) = (
            wd.optional("InvaderSaveData", PAIRS)?,
            wd.optional("BaseCampSaveData", PAIRS)?,
        ) else {
            return Ok(());
        };
        let (n, mut r) = bases.map(d)?;
        let mut ids = HashMap::new();
        for i in 1..=n {
            let id: Guid = r.take(16)?.try_into()?;
            ensure!(
                id != ZERO && ids.insert(id, i).is_none(),
                "拠点のIDが重複または空です"
            );
            r.fields()?;
        }
        r.done()?;
        let (n, mut r) = invaders.map(d)?;
        for _ in 0..n {
            let id: Guid = r.take(16)?.try_into()?;
            let f = r.fields()?;
            let Some(i) = ids.remove(&id) else {
                continue;
            };
            let key = format!("invader/{i}");
            let elapsed = f.get("CoolTimeElapsed", "FloatProperty")?;
            let finish = f.get("CoolTimeFinish", "FloatProperty")?;
            let t = f32::from_le_bytes(elapsed.value(d)?);
            let end = f32::from_le_bytes(finish.value(d)?);
            let title = format!("拠点 {i}・襲撃の待機時間");
            let protected = if f.get("bIsInvading", "BoolProperty")?.flag {
                Some("襲撃が進行中です")
            } else if end == 0. {
                Some("待機時間が未設定です")
            } else if !(1.0..=86400.).contains(&end) || !(0.0..end).contains(&t) {
                Some("襲撃の待機時間が対象範囲外です")
            } else {
                None
            };
            if let Some(reason) = protected {
                self.status(key, title, reason.into(), "保護".into());
                continue;
            }
            if let Some(v) = self.field(
                key,
                title,
                format!("経過秒数。設定済みの待機期間 {end:.1} 秒以内"),
                t.floor() as i64,
                numeric(0, end.ceil() as i64 - 1, 60),
            )? {
                self.out
                    .patch
                    .replace(elapsed.body.clone(), (v as f32).to_le_bytes().to_vec());
            }
        }
        r.done()
    }

    fn oilrig(&mut self, wd: &Fields) -> Result<()> {
        let d = self.d;
        let Some(t) = wd.optional("OilrigSaveData", "StructProperty:PalOilrigSaveData")? else {
            return Ok(());
        };
        let f = t.fields(d)?;
        let Some(map) = f.optional("OilrigMap", "MapProperty:EnumProperty:StructProperty")? else {
            return Ok(());
        };
        let (n, mut r) = map.map(d)?;
        for _ in 0..n {
            let id = r.string()?;
            let row = r.fields()?;
            let ty = id.trim_start_matches("EPalOilrigType::");
            if !matches!(ty, "TypeA" | "TypeB" | "TypeC") {
                continue;
            }
            let cleared = row.get("Clear", "BoolProperty")?.flag;
            let alarm = row.get("Alarm", "BoolProperty")?.flag;
            self.status(
                format!("rig/{ty}"),
                format!("オイルリグ {ty}"),
                "イベント中の設備・戦闘・報酬の整合性を保護".into(),
                if cleared {
                    "攻略済み"
                } else if alarm {
                    "警戒中"
                } else {
                    "未攻略"
                }
                .into(),
            );
        }
        r.done()
    }
}
