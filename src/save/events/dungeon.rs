use super::*;
use std::ops::Range;

struct Room {
    id: Guid,
    row: Range<usize>,
    area: String,
    name: String,
    boss: String,
    empty_stage: Option<Guid>,
}

impl Events<'_> {
    // Only the serialized default state is eligible. Unknown extra fields,
    // including a future mechanic involving saved occupants, lock this action.
    fn unused_stage(&self, f: &Fields) -> Result<Option<Guid>> {
        let d = self.d;
        if f.map.len() != 14
            || (f.integer(d, "ReservedDataLayerAssetIndex")? as i32) < 0
            || f.get("EnemySpawnerDataBossRowName", "NameProperty")?
                .text(d)?
                == "None"
            || self.ticks(f, "DisappearTimeAt")?.1 != 0
            || self.ticks(f, "RespawnBossTimeAt")?.1 != 0
        {
            return Ok(None);
        }
        let stage = f
            .get("StageInstanceId", "StructProperty:PalStageInstanceId")?
            .fields(d)?;
        let stage_id = stage.guid(d, "InternalId")?;
        if !stage.flag("bValid")? || stage_id == ZERO {
            return Ok(None);
        }
        let (count, items) = f
            .get("MapObjectSaveData", ARRAY)?
            .reader(d)
            .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
        if count != 0 {
            return Ok(None);
        }
        items.done()?;
        let (count, rewards) = f.get("RewardSaveDataMap", PAIRS)?.map(d)?;
        if count != 0 {
            return Ok(None);
        }
        rewards.done()?;
        let (count, bonus) = f
            .get("ReceivedBonusExpPlayerIds", ARRAY)?
            .reader(d)
            .struct_array("ReceivedBonusExpPlayerIds", "StructProperty:Guid")?;
        if count != 0 {
            return Ok(None);
        }
        bonus.done()?;
        Ok(Some(stage_id))
    }

    pub(super) fn dungeons(&mut self, wd: &Fields, now: i64) -> Result<()> {
        let d = self.d;
        let (Some(markers), Some(areas)) = (
            wd.optional("DungeonPointMarkerSaveData", ARRAY)?,
            wd.optional("DungeonSaveData", ARRAY)?,
        ) else {
            return Ok(());
        };
        let (room_count, inner) = areas
            .reader(d)
            .array_tag("DungeonSaveData", "StructProperty:PalDungeonSaveData")?;
        let mut r = inner.reader(d);
        let mut active = HashMap::new();
        let mut counts = HashMap::<String, usize>::new();
        let mut used = HashSet::new();
        let mut fixed = 0;

        for _ in 0..room_count {
            let start = r.offset();
            let f = r.fields()?;
            let id = f.guid(d, "InstanceId")?;
            let point = f.guid(d, "MarkerPointId")?;
            let ty = f
                .get("DungeonType", "EnumProperty:EPalDungeonType")?
                .text(d)?;
            ensure!(
                id != ZERO && used.insert(id),
                "ダンジョンIDが空または重複しています"
            );
            if ty == "EPalDungeonType::Fixed" {
                fixed += 1;
                continue;
            }
            ensure!(
                ty == "EPalDungeonType::Normal" && point != ZERO,
                "不明なダンジョン形式です"
            );
            let area = f.get("DungeonSpawnAreaId", "NameProperty")?.text(d)?;
            let name = f.get("DungeonLevelName", "NameProperty")?.text(d)?;
            let boss = f
                .get("BossState", "EnumProperty:EPalDungeonInstanceBossState")?
                .text(d)?;
            let empty_stage = if self.mode == Mode::Cheat
                && boss == "EPalDungeonInstanceBossState::Spawned"
                && !area.is_empty()
                && area != "None"
                && !name.is_empty()
                && name != "None"
            {
                self.unused_stage(&f).ok().flatten()
            } else {
                None
            };
            *counts.entry(area.clone()).or_default() += 1;
            let room = Room {
                id,
                area,
                name,
                boss,
                empty_stage,
                row: start..r.offset(),
            };
            ensure!(
                active.insert(point, room).is_none(),
                "複数のダンジョンが同じ入口を使用しています"
            );
        }
        r.done()?;
        let (n, mut r) = markers.reader(d).struct_array(
            "DungeonPointMarkerSaveData",
            "StructProperty:PalDungeonPointMarkerSaveData",
        )?;
        let mut seen = HashSet::new();
        let mut connected = Vec::new();
        let mut links_valid = true;
        for i in 1..=n {
            let f = r.fields()?;
            let point = f.guid(d, "MarkerPointId")?;
            let link = f.get("ConnectedDungeonInstanceId", "StructProperty:Guid")?;
            let id = link.value::<16>(d)?;
            ensure!(
                point != ZERO && seen.insert(point),
                "入口IDの重複または欠落です"
            );
            let (offset, deadline) = self.ticks(&f, "NextRespawnGameTime")?;
            let key = format!("dungeon/{i}");
            if let Some(room) = active.get(&point)
                && room.id == id
                && deadline == 0
            {
                connected.push((i, point, link.body.clone(), offset, room));
                continue;
            }
            if id != ZERO || active.contains_key(&point) || deadline <= 0 {
                links_valid = false;
                self.status(
                    key,
                    format!("入口 {i}"),
                    "インスタンスと時刻を照合できません".into(),
                    "保護".into(),
                );
                continue;
            }
            let remaining = (deadline - now).max(0) / MINUTE;
            let control = if deadline > now && remaining <= 1440 {
                numeric(1, 1440, 10)
            } else {
                Control::ReadOnly
            };
            if let Some(minutes) = self.field(
                key,
                format!("入口 {i}・再出現までのゲーム内分"),
                "未接続の入口。ボス・報酬と攻略履歴は維持".into(),
                remaining,
                control,
            )? {
                self.deadline(now, minutes, offset)?;
            }
        }
        r.done()?;
        self.status(
            "dungeon/fixed".into(),
            "固定ダンジョン".into(),
            "個別の攻略履歴と報酬を保護".into(),
            format!("{fixed} 件"),
        );
        links_valid &= connected.len() == active.len();
        let mut remaining = counts.clone();
        let mut removed = 0;
        let start = self.out.patch.delta;
        for (i, point, link, offset, room) in connected {
            if let Some(stage) = room.empty_stage
                && links_valid
                && counts[&room.area] > 1
            {
                if let Some(minutes) = self.field(
                    format!("dungeon/renew/{i}"),
                    format!("入口 {i}・{} を再出現待ちにする", room.name),
                    concat!(
                        "Extended mode 専用。0 は接続中。1〜1440 のゲーム内分を指定すると",
                        "現在の空のダンジョンを解除して再出現を予約。エリア最後の 1 件は維持"
                    )
                    .into(),
                    0,
                    numeric(1, 1440, 10),
                )? {
                    let left = remaining
                        .get_mut(&room.area)
                        .context("出現エリアがありません")?;
                    ensure!(*left > 1, "{} の全入口を閉じることはできません", room.area);
                    *left -= 1;
                    for (id, n) in [(point, 2), (room.id, 2), (stage, 1)] {
                        ensure!(
                            self.out.retired.insert(id, n).is_none(),
                            "ダンジョンの参照が重複しています"
                        );
                    }
                    self.out.patch.replace(room.row.clone(), Vec::new());
                    self.out.patch.replace(link, ZERO.to_vec());
                    self.deadline(now, minutes, offset)?;
                    removed += 1;
                }
            } else {
                self.status(
                    format!("dungeon/{i}"),
                    format!("入口 {i}・{}", room.name),
                    format!(
                        "接続済み。ボス状態 {}。{}",
                        room.boss
                            .trim_start_matches("EPalDungeonInstanceBossState::"),
                        if self.mode == Mode::Normal {
                            "未探索の通常入口の再出現予約は Extended mode 専用"
                        } else {
                            "攻略状態、参照またはエリア最後の入口を保護"
                        }
                    ),
                    "保護".into(),
                );
            }
        }
        let delta = self.out.patch.delta - start;
        self.out
            .patch
            .length(areas.body.start, room_count, -removed)?;
        self.out.patch.resize(&inner, delta)?;
        self.out.patch.resize(areas, delta)
    }

    fn deadline(&mut self, now: i64, minutes: i64, offset: usize) -> Result<()> {
        let date = now
            .checked_add(minutes * MINUTE)
            .context("再出現時刻が範囲外です")?;
        self.out
            .patch
            .replace(offset..offset + 8, date.to_le_bytes().to_vec());
        Ok(())
    }
}

// Look for references even inside opaque RawData. The only permitted GUID
// occurrences are in the retiring instance and its own marker. A saved
// stage in the spawner map or an extra player reference vetoes the batch.
pub(super) fn check_references(
    ids: &HashMap<Guid, usize>,
    w: &World,
    updates: &Updates,
    d: &[u8],
) -> Result<()> {
    let mut prefixes = vec![false; 65536];
    let mut remaining = ids.clone();
    let bucket = |v: &[u8]| u16::from_le_bytes([v[0], v[1]]) as usize;
    for id in ids.keys() {
        prefixes[bucket(id)] = true;
    }
    let mut scan = |bytes: &[u8]| -> Result<()> {
        for slot in bytes.windows(16) {
            if prefixes[bucket(slot)]
                && let Some(n) = remaining.get_mut(slot)
            {
                ensure!(
                    *n > 0,
                    "ダンジョンを参照する別のデータがあります。対象の入口を外してください"
                );
                *n -= 1;
            }
        }
        Ok(())
    };
    scan(d)?;
    let files = w.files.as_ref().context("ワールドを確認できません")?;
    let local = Path::new("LocalData.sav");
    let paths = files
        .players()
        .chain(w.stores().iter().filter_map(|s| s.path.as_deref()))
        .chain(files.contains(local).then_some(local));
    for path in paths {
        scan(&w.setting_read(updates, path)?)?;
    }
    ensure!(
        remaining.values().all(|&count| count == 0),
        "ダンジョン参照が不足しています"
    );
    Ok(())
}
