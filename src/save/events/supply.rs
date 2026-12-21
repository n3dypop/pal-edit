use super::*;

const DATE: &str = "StructProperty:DateTime";
const RAW: &str = "ArrayProperty:ByteProperty";

struct Delivery {
    id: Guid,
    model: Guid,
    capsule: bool,
    launched: i64,
    landed: i64,
    info: Fields,
}

fn time(d: &[u8], tag: &Tag) -> Result<i64> {
    Ok(i64::from_le_bytes(tag.value(d)?))
}

// A capsule stores its landing time a second time in the concrete model.
// Meteor deposits have a different payload and no embedded landing clock.
fn landing_offset(d: &[u8], row: &Fields, raw: &[u8], event: &Delivery) -> Result<Option<usize>> {
    let name = row.get("MapObjectId", "NameProperty")?.text(d)?;
    let concrete = row
        .get(
            "ConcreteModel",
            "StructProperty:PalMapObjectConcreteModelSaveData",
        )?
        .fields(d)?;
    let tag = concrete.get("RawData", RAW)?;
    let mut r = tag.raw(d)?;
    ensure!(
        raw.len() == 261
            && raw[16..32] != ZERO
            && r.take(16)? == &raw[16..32]
            && r.take(16)? == event.model
            && r.take(4)? == [0; 4],
        "補給先の実体が一致しません"
    );
    if event.capsule {
        ensure!(
            name == "SupplyDrop" && tag.body.len() == 52,
            "補給箱の形式が異なります"
        );
        let offset = r.offset();
        ensure!(
            r.take(8)? == event.landed.to_le_bytes() && r.take(4)? == [0; 4],
            "着地時刻が一致しません"
        );
        r.done()?;
        Ok(Some(offset))
    } else {
        ensure!(
            name == "MeteorDrop_Damagable"
                && tag.body.len() == 107
                && r.take(4)? == 1i32.to_le_bytes()
                && r.string()? == "MeteorDrop",
            "隕石の形式が異なります"
        );
        Ok(None)
    }
}

fn map_links(d: &[u8], wd: &Fields, events: &[Delivery]) -> Result<HashMap<Guid, Option<usize>>> {
    let mut links = HashMap::new();
    let Some(tag) = wd.optional("MapObjectSaveData", ARRAY)? else {
        return Ok(links);
    };
    let (n, mut r) = tag
        .reader(d)
        .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
    let by_model = events
        .iter()
        .map(|e| (e.model, e))
        .collect::<HashMap<_, _>>();
    let mut seen = HashSet::new();
    for _ in 0..n {
        let row = r.fields()?;
        let m = row
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?
            .fields(d)?;
        let mut bytes = m.raw(d)?;
        if let Ok(id) = bytes.take(16)
            && let Some(event) = by_model.get(id)
        {
            if !seen.insert(event.model) {
                links.remove(&event.model);
                continue;
            }
            let tag = m.get("RawData", RAW)?;
            let raw = &d[tag.body.start + 4..tag.body.end];
            if let Ok(offset) = landing_offset(d, &row, raw, event) {
                links.insert(event.model, offset);
            }
        }
    }
    r.done()?;
    Ok(links)
}

impl Events<'_> {
    pub(super) fn supply(&mut self, wd: &Fields, real: i64) -> Result<()> {
        let d = self.d;
        let Some(t) = wd.optional("SupplySaveData", "StructProperty:PalSupplySaveData")? else {
            return Ok(());
        };
        let f = t.fields(d)?;
        let Some(map) = f.optional("SupplyInfos", PAIRS)? else {
            return Ok(());
        };
        let last = f.guid(d, "LastSupplyGuid")?;
        let last_time = f.get("LastSupplyTime", DATE)?;
        let date = time(d, last_time)?;
        let lottery = f.get("LastLotteryTime", DATE)?;
        let checked = time(d, lottery)?;
        let (n, mut r) = map.map(d)?;
        let mut valid = date > 0 && date <= checked && checked <= real;
        let mut events = Vec::new();
        let mut seen = HashSet::new();
        let mut models = HashSet::new();
        for _ in 0..n {
            let id: Guid = r.take(16)?.try_into()?;
            ensure!(seen.insert(id), "補給イベントが重複しています");
            let info = r.fields()?;
            let ty = info
                .get("SupplyType", "EnumProperty:EPalSupplyType")?
                .text(d)?;
            let launched = time(d, info.get("SupplyTime", DATE)?)?;
            let landed = time(d, info.get("SupplyLandedTime", DATE)?)?;
            let model = info.guid(d, "SupplyMapObjectId")?;
            let capsule = ty == "EPalSupplyType::Capsule";
            valid &= (capsule || ty == "EPalSupplyType::Meteor")
                && id != ZERO
                && model != ZERO
                && models.insert(model)
                && info.guid(d, "SupplySpawnerGuid")? == id
                && launched > 0
                && launched < landed
                && landed <= real;
            events.push(Delivery {
                id,
                model,
                capsule,
                launched,
                landed,
                info,
            });
        }
        r.done()?;
        if events.is_empty() {
            return Ok(());
        }
        let mut order = (0..events.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| events[i].launched);
        let latest = *order.last().context("補給履歴がありません")?;
        valid &= events[latest].id == last
            && events[latest].launched == date
            && order
                .windows(2)
                .all(|pair| events[pair[0]].landed < events[pair[1]].launched);
        let links = if valid && self.mode == Mode::Cheat {
            map_links(d, wd, &events).unwrap_or_default()
        } else {
            HashMap::new()
        };
        for (index, e) in events.iter_mut().enumerate() {
            let i = index + 1;
            let name = if !valid {
                "補給イベント"
            } else if e.capsule {
                "補給物資"
            } else {
                "隕石"
            };
            let protected = !valid
                || !e.info.guid(d, "MapLocationId").is_ok_and(|id| id != ZERO)
                || ["bWipedOut_Pal", "bWipedOut_NPC"]
                    .iter()
                    .any(|k| !e.info.get(k, "BoolProperty").is_ok_and(|flag| !flag.flag));
            if protected || !links.contains_key(&e.model) {
                self.status(
                    format!("supply/{i}"),
                    format!("{name} {i}"),
                    if protected {
                        "進行中・回収状況または時系列を照合できません"
                    } else if self.mode != Mode::Cheat {
                        "Extended mode 専用。配置と回収履歴を保護"
                    } else {
                        "現地モデルと着地記録を照合できません"
                    }
                    .into(),
                    if e.launched > 0 && e.launched <= real {
                        format!("{} 分前", (real - e.launched) / MINUTE)
                    } else {
                        "不明".into()
                    },
                );
                continue;
            }
            let duration = e.landed - e.launched;
            let control = numeric((duration - 1) / SECOND + 1, (real - 1) / SECOND, 60);
            let label = if index == latest {
                "直近。最終発生記録も同期。"
            } else {
                ""
            };
            if let Some(secs) = self.field(
                format!("supply-age/{i}"),
                format!("{name} {i}・発生からの経過秒数"),
                format!(
                    "Extended mode 専用。{label}着地までの時間と発生順を維持。配置・回収状態は変更しません"
                ),
                (real - e.launched) / SECOND,
                control,
            )? {
                e.launched = real - secs * SECOND;
                e.landed = e
                    .launched
                    .checked_add(duration)
                    .context("着地時刻が範囲外です")?;
                for (key, value) in [("SupplyTime", e.launched), ("SupplyLandedTime", e.landed)] {
                    self.out.patch.replace(
                        e.info.get(key, DATE)?.body.clone(),
                        value.to_le_bytes().to_vec(),
                    );
                }
                if let Some(pos) = links[&e.model] {
                    self.out
                        .patch
                        .replace(pos..pos + 8, e.landed.to_le_bytes().to_vec());
                }
                if index == latest {
                    self.out
                        .patch
                        .replace(last_time.body.clone(), e.launched.to_le_bytes().to_vec());
                }
            }
        }
        if valid {
            let max = (real - date) / SECOND;
            let control = if self.mode == Mode::Cheat && max > 0 {
                numeric(0, max, 10)
            } else {
                Control::ReadOnly
            };
            let value = self.field(
                "lottery".into(),
                "補給・隕石の抽選経過秒数".into(),
                "直近の発生から現在まで。Extended mode 専用".into(),
                (real - checked) / SECOND,
                control,
            )?;
            let next = if let Some(age) = value {
                let next = real - age * SECOND;
                self.out
                    .patch
                    .replace(lottery.body.clone(), next.to_le_bytes().to_vec());
                next
            } else {
                checked
            };
            ensure!(
                events[latest].launched <= next
                    && events[latest].landed <= real
                    && order
                        .windows(2)
                        .all(|p| events[p[0]].landed < events[p[1]].launched),
                "補給・隕石の発生順、着地時刻または直近の抽選時刻と矛盾します"
            );
        }
        Ok(())
    }
}
