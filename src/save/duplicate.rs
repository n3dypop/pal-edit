//! Keep original roster indices stable while copies are staged. At export,
//! splice records into the owning maps/arrays and verify the resulting links.
use super::{
    Location, Pal, World,
    edit::{Patches, tag_bytes},
    gvas::{Fields, Guid, Tag},
    roster::{Layout, Parsed},
};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";
const ZERO: Guid = [0; 16];

#[derive(Clone, Default)]
pub(super) struct Routes {
    // Instance -> (guild, player component of the instance key)
    pub(super) members: HashMap<Guid, (Guid, Guid)>,
    pub(super) permissions: HashMap<(Guid, Guid), u16>,
    pub(super) caps: HashMap<Guid, u32>,
    pub(super) slots: HashMap<(Guid, u32), Guid>,
}

pub(super) struct Group {
    pub id: Guid,
    pub raw: Tag,
    pub count: usize,
    pub start: usize,
}
pub(super) fn guilds(d: &[u8], world: &Fields) -> Result<Vec<Group>> {
    let (n, mut r) = world.get("GroupSaveDataMap", MAP)?.map(d)?;
    let mut groups = Vec::new();
    let mut seen = HashSet::new();
    for _ in 0..n {
        let id: Guid = r.take(16)?.try_into()?;
        let mut v = r.fields()?;
        if v.get("GroupType", "EnumProperty:EPalGroupType")?.text(d)? != "EPalGroupType::Guild" {
            continue;
        }
        ensure!(id != ZERO && seen.insert(id), "ギルドIDが重複しています");
        let mut raw = v.raw(d)?;
        ensure!(raw.take(16)? == id, "ギルドIDが不一致です");
        raw.string()?;
        let count = raw.count(100_000)?;
        let start = raw.offset();
        raw.take(count * 32)?;
        groups.push(Group {
            id,
            raw: v.map.remove("RawData").unwrap(),
            count,
            start,
        });
    }
    r.done()?;
    Ok(groups)
}

impl Routes {
    pub fn read(d: &[u8], world: &Fields) -> Result<Self> {
        let mut members = HashMap::new();
        for group in guilds(d, world)? {
            for i in 0..group.count {
                let pos = group.start + i * 32;
                let uid = d[pos..pos + 16].try_into()?;
                let instance = d[pos + 16..pos + 32].try_into()?;
                ensure!(
                    members.insert(instance, (group.id, uid)).is_none(),
                    "ギルド内の個体が重複しています"
                );
            }
        }
        Ok(Self {
            members,
            permissions: super::guild_transfer::access(d, world).unwrap_or_default(),
            ..Self::default()
        })
    }
    pub fn same_members(&self, other: &Self) -> bool {
        self.members == other.members && self.slots == other.slots && self.caps == other.caps
    }
}

impl World {
    pub fn original_count(&self) -> usize {
        self.pals.len() - self.copies.len()
    }
    pub fn origin(&self, i: usize) -> usize {
        i.checked_sub(self.original_count())
            .and_then(|j| self.copies.get(j))
            .copied()
            .unwrap_or(i)
    }
    pub fn copy_slots(&self, source: usize, player: usize) -> Result<(Location, Vec<u32>)> {
        let p = self.pals.get(source).context("複製元がありません")?;
        ensure!(self.may_edit(player, p), "閲覧のみの個体は複製できません");
        ensure!(
            p.player.is_none_or(|i| i == player),
            "別のプレイヤーの個体です"
        );
        let base = &self.pals[self.origin(source)];
        let capacity = match p.location {
            Location::Party | Location::Box | Location::Camp(_) => {
                let prof = self
                    .profiles
                    .get(player)
                    .context("プレイヤーを確認できません")?;
                let routes = &self.index.routes;
                let (guild, uid) = routes
                    .members
                    .get(&base.instance)
                    .context("ギルドの所属を照合できません")?;
                ensure!(
                    routes.members.get(&prof.instance) == Some(&(*guild, prof.user))
                        && (*uid == ZERO || *uid == prof.user),
                    "選択したプレイヤーとギルド・所有者を照合できません"
                );
                let cap = *routes
                    .caps
                    .get(&prof.storage)
                    .context("ボックスの容量が不明です")?;
                ensure!(cap <= 100_000, "ボックス容量が範囲外です");
                cap
            }
            Location::Dimension | Location::Global => {
                let store = self
                    .storage(p.location, player)
                    .context("保管先がありません")?;
                let staged = self.pals[self.original_count()..]
                    .iter()
                    .filter(|q| q.location == p.location && q.player == p.player)
                    .map(|q| q.slot)
                    .collect::<HashSet<_>>();
                return Ok((
                    p.location,
                    store
                        .vacant
                        .iter()
                        .copied()
                        .filter(|slot| !staged.contains(slot))
                        .collect(),
                ));
            }
            Location::Other => anyhow::bail!("所属不明の個体です"),
        };
        let mut used = self
            .pals
            .iter()
            .filter(|q| q.location == Location::Box && q.player == Some(player))
            .map(|q| q.slot)
            .collect::<HashSet<_>>();
        {
            let id = self.profiles[player].storage;
            for &(container, slot) in self.index.routes.slots.keys() {
                if container == id {
                    used.insert(slot + 1);
                }
            }
        }
        let free = (1..=capacity).filter(|slot| !used.contains(slot)).collect();
        Ok((Location::Box, free))
    }
    pub(crate) fn stage_copies(
        &mut self,
        source: usize,
        player: usize,
        generated: Vec<(Guid, super::Stats)>,
    ) -> Result<std::ops::Range<usize>> {
        let (location, slots) = self.copy_slots(source, player)?;
        ensure!(
            !generated.is_empty() && generated.len() <= slots.len(),
            "空き枠が不足しています"
        );
        let mut used = self.pals.iter().map(|p| p.instance).collect::<HashSet<_>>();
        used.extend(&self.index.active);
        used.extend(self.index.routes.members.keys());
        used.extend(self.index.routes.slots.values());
        if let Some(map) = &self.index.locker {
            used.extend(map.keys());
        }
        for (id, _) in &generated {
            ensure!(
                *id != ZERO && used.insert(*id),
                "生成した個体IDが重複しました"
            );
        }
        let start = self.pals.len();
        let origin = self.origin(source);
        let owner = (location != Location::Global).then_some(player);
        for ((instance, stats), slot) in generated.into_iter().zip(slots) {
            let pal = Pal {
                instance,
                location,
                player: owner,
                slot,
                stats,
                ..self.pals[source].clone()
            };
            self.copies.push(origin);
            self.pals.push(pal);
        }
        self.recount();
        Ok(start..self.pals.len())
    }
    pub fn undo_copies(&mut self, from: usize) {
        let n = self.original_count();
        self.pals.truncate(from.max(n));
        self.copies.truncate(self.pals.len() - n);
        self.recount();
    }
    fn recount(&mut self) {
        let added = &self.pals[self.original_count()..];
        for store in &mut self.index.stores {
            store.added = added
                .iter()
                .filter(|p| p.location == store.location && p.player == store.player)
                .count();
        }
    }
}

// Preserve the complete source row (including unknown properties), except
// for identity, container links, and the fields explicitly being changed.
pub(super) fn row(
    d: &[u8],
    layout: &Layout,
    old: &Pal,
    new: &Pal,
    mut changes: Patches,
) -> Result<Vec<u8>> {
    changes.replace(layout.iid.clone(), new.instance.to_vec());
    if old.stats != new.stats {
        changes.pal(d, layout, &old.stats, &new.stats)?;
    }
    if new.vitals.hp != old.vitals.hp
        && let Some(cap) = new.vitals.hp
    {
        changes.cap_hp(d, layout, cap)?;
    }
    changes.resize_pal(layout, changes.delta)?;
    changes.section(d, layout.row.clone())
}

fn grow_raw(batch: &mut Patches, tag: &Tag, extra: isize) -> Result<()> {
    batch.resize(tag, extra)?;
    batch.length(tag.body.start, tag.body.len() - 4, extra)
}

impl World {
    fn box_row(
        &self,
        d: &[u8],
        layout: &Layout,
        old: &Pal,
        new: &Pal,
        guild: Guid,
    ) -> Result<Vec<u8>> {
        let player = &self.profiles[new.player.context("ボックスの所有者が不明です")?];
        let raw = layout.raw.as_ref().context("個体データがありません")?;
        let mut tail = raw.raw(d)?;
        tail.fields()?;
        ensure!(
            tail.take(4)? == [0; 4] && tail.take(16)? == guild && tail.take(4)? == [0; 4],
            "個体のギルド情報が一致しません"
        );
        tail.done()?;
        let mut patch = Patches::default();
        let slot = layout
            .fields
            .get("SlotId", "StructProperty:PalCharacterSlotId")?
            .fields(d)?;
        let container = slot
            .get("ContainerId", "StructProperty:PalContainerId")?
            .fields(d)?;
        patch.replace(
            container.get("ID", "StructProperty:Guid")?.body.clone(),
            player.storage.to_vec(),
        );
        patch.replace(
            slot.get("SlotIndex", "IntProperty")?.body.clone(),
            (new.slot - 1).to_le_bytes().to_vec(),
        );
        if matches!(old.location, Location::Camp(_)) {
            patch.field(
                layout,
                "OwnerPlayerUId",
                "StructProperty:Guid",
                player.user.to_vec(),
            )?;
            patch.clear(
                layout,
                "CurrentWorkSuitability",
                "EnumProperty:EPalWorkSuitability",
            )?;
        }
        // Never alias an inventory or bring an active work assignment along.
        patch.clear(layout, "ItemContainerId", "StructProperty:PalContainerId")?;
        patch.clear(
            layout,
            "MapObjectConcreteInstanceIdAssignedToExpedition",
            "StructProperty:Guid",
        )?;
        row(d, layout, old, new, patch)
    }
}

fn append_map(
    batch: &mut Patches,
    tag: &Tag,
    count: usize,
    n: usize,
    data: Vec<u8>,
    prior: isize,
) -> Result<()> {
    if n == 0 {
        return Ok(());
    }
    ensure!(count + n <= 100_000, "追加後の要素数が上限を超えます");
    batch.length(tag.body.start + 4, count, n as isize)?;
    batch.resize(tag, prior + data.len() as isize)?;
    batch.replace(tag.body.end..tag.body.end, data);
    Ok(())
}

impl World {
    pub(super) fn additions(
        &self,
        d: &[u8],
        parsed: &mut Parsed,
        batch: &mut Patches,
        copies: &[(usize, Pal)],
        stat_delta: isize,
    ) -> Result<()> {
        let world = parsed.world.fields(d)?;
        let mut rows = Vec::new();
        let mut boxes = HashMap::<Guid, Vec<(u32, Guid, Guid)>>::new();
        let mut groups = HashMap::<Guid, Vec<u8>>::new();
        let mut lockers = Vec::new();
        let mut total = 0;
        for (i, new) in copies {
            let old = &self.pals[*i];
            if new.location == Location::Dimension {
                lockers.push((old.instance, new.instance));
                continue;
            }
            if new.location != Location::Box {
                continue;
            }
            let layout = &parsed.layouts[*i];
            let (guild, uid) = *parsed
                .routes
                .members
                .get(&old.instance)
                .context("所属が不明です")?;
            ensure!(uid == layout.uid, "ギルド内の所有者が一致しません");
            let owner = &self.profiles[new.player.context("所有者が不明です")?];
            let slot = new.slot - 1;
            ensure!(
                parsed
                    .routes
                    .slots
                    .insert((owner.storage, slot), new.instance)
                    .is_none(),
                "ボックスの枠に空きがありません"
            );
            ensure!(
                parsed
                    .routes
                    .members
                    .insert(new.instance, (guild, uid))
                    .is_none(),
                "ギルド内でIDが重複しました"
            );
            let addition = self.box_row(d, layout, old, new, guild)?;
            ensure!(
                rows.len() + addition.len() <= super::codec::LIMIT,
                "複製後のデータが大きすぎます"
            );
            rows.extend(addition);
            total += 1;
            boxes
                .entry(owner.storage)
                .or_default()
                .push((slot, uid, new.instance));
            let group = groups.entry(guild).or_default();
            group.extend(uid);
            group.extend(new.instance);
            parsed.pals.push(new.clone());
        }
        if total > 0 {
            append_map(
                batch,
                &parsed.characters,
                parsed.occupied.len(),
                total,
                rows,
                stat_delta,
            )?;
            write_slots(d, &world, batch, boxes)?;
            let map = world.get("GroupSaveDataMap", MAP)?;
            let start = batch.delta;
            for group in guilds(d, &world)? {
                let Some(data) = groups.remove(&group.id) else {
                    continue;
                };
                let end = group.start + group.count * 32;
                batch.length(group.start - 4, group.count, (data.len() / 32) as isize)?;
                grow_raw(batch, &group.raw, data.len() as isize)?;
                batch.replace(end..end, data);
            }
            ensure!(groups.is_empty(), "追加先のギルドがありません");
            batch.resize(map, batch.delta - start)?;
            parsed
                .pals
                .sort_by_key(|p| (p.location, p.player, p.slot, p.instance));
        } else {
            batch.resize(&parsed.characters, stat_delta)?;
        }
        if !lockers.is_empty() {
            let tag = world.get(
                "InLockerCharacterInstanceIDArray",
                "SetProperty:StructProperty",
            )?;
            let (count, mut r) = tag.map(d)?;
            let mut records = HashMap::new();
            for _ in 0..count {
                let start = r.offset();
                let entry = r.fields()?;
                records.insert(
                    entry.guid(d, "InstanceId")?,
                    (
                        start..r.offset(),
                        entry.get("InstanceId", "StructProperty:Guid")?.body.clone(),
                    ),
                );
            }
            r.done()?;
            let map = parsed.locker.as_mut().context("ロッカーを確認できません")?;
            let mut data = Vec::new();
            for &(old, new) in &lockers {
                let (range, field) = records.get(&old).context("ロッカーに複製元がありません")?;
                let uid = *map.get(&old).context("ロッカー内の所有者が不明です")?;
                ensure!(map.insert(new, uid).is_none(), "ロッカーIDが重複しました");
                data.extend(&d[range.start..field.start]);
                data.extend(new);
                data.extend(&d[field.end..range.end]);
            }
            append_map(batch, tag, count, lockers.len(), data, 0)?;
        }
        Ok(())
    }
}

pub(super) fn slot_row(index: u32, uid: Guid, iid: Guid, version: &[u8]) -> Vec<u8> {
    let mut data = tag_bytes("SlotIndex", "IntProperty", &index.to_le_bytes());
    let mut raw = 38u32.to_le_bytes().to_vec();
    raw.extend(uid);
    raw.extend(iid);
    raw.extend([0; 6]);
    data.extend(tag_bytes("RawData", RAW, &raw));
    data.extend(version);
    data.extend(b"\x05\0\0\0None\0");
    data
}

pub(super) fn initial_slots(mut entries: Vec<(u32, Guid, Guid)>, version: &[u8]) -> Vec<u8> {
    entries.sort_by_key(|v| v.0);
    let mut payload = (entries.len() as u32).to_le_bytes().to_vec();
    let mut body = Vec::new();
    for (slot, owner, instance) in entries {
        body.extend(slot_row(slot, owner, instance, version));
    }
    payload.extend(tag_bytes(
        "Slots",
        "StructProperty:PalCharacterSlotSaveData",
        &body,
    ));
    tag_bytes("Slots", "ArrayProperty:StructProperty", &payload)
}

fn write_slots(
    d: &[u8],
    world: &Fields,
    batch: &mut Patches,
    mut boxes: HashMap<Guid, Vec<(u32, Guid, Guid)>>,
) -> Result<()> {
    let map = world.get("CharacterContainerSaveData", MAP)?;
    let (n, mut r) = map.map(d)?;
    let start = batch.delta;
    // Reuse the version descriptor from this save, never another slot's flags.
    let mut version = None;
    let mut targets = Vec::new();
    let mut missing = vec![];
    for _ in 0..n {
        let id = r.fields()?.guid(d, "ID")?;
        let mut fields = r.fields()?;
        if fields.flag("bReferenceSlot")? {
            continue;
        }
        let Some(tag) = fields.map.remove("Slots") else {
            if let Some(entries) = boxes.remove(&id) {
                missing.push((fields.terminator, entries));
            }
            continue;
        };
        if version.is_some() && !boxes.contains_key(&id) {
            continue;
        }
        let (count, inner) = tag
            .reader(d)
            .array_tag("Slots", "StructProperty:PalCharacterSlotSaveData")?;
        let mut cursor = inner.reader(d);
        let mut indices = Vec::new();
        for _ in 0..count {
            let pos = cursor.offset();
            let f = cursor.fields()?;
            indices.push((f.integer(d, "SlotIndex")?, pos));
            if version.is_none()
                && f.get("RawData", RAW)?.body.len() == 42
                && let Some(v) = f.optional("CustomVersionData", RAW)?
            {
                version = Some(&d[v.start_offset..v.body.end]);
            }
        }
        cursor.done()?;
        if let Some(entries) = boxes.remove(&id) {
            targets.push((tag, inner, indices, entries));
        }
    }
    r.done()?;
    ensure!(boxes.is_empty(), "ボックスが見つかりません");
    let version = version.context("スロットのバージョン情報がありません")?;
    for (pos, entries) in missing {
        batch.replace(pos..pos, initial_slots(entries, version));
    }
    for (outer, inner, indices, mut entries) in targets {
        let before = batch.delta;
        entries.sort_by_key(|v| v.0);
        batch.length(outer.body.start, indices.len(), entries.len() as isize)?;
        for (index, uid, iid) in entries {
            let data = slot_row(index, uid, iid, version);
            let pos = indices
                .iter()
                .find(|(i, _)| *i > index)
                .map_or(inner.body.end, |&(_, pos)| pos);
            batch.replace(pos..pos, data);
        }
        batch.resize(&inner, batch.delta - before)?;
        batch.resize(&outer, batch.delta - before)?;
    }
    batch.resize(map, batch.delta - start)
}
