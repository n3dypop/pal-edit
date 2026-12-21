//! The encounter awards a static furnishing blueprint and an unhatched
//! individual. Keep the two new backpack slots and the dynamic row together.
use super::super::egg::{BLUEPRINT, EGG, HATCHLING, reserved};
use super::*;

// Include slots outside the editable inventory (e.g. an incubator).
#[derive(Default)]
pub(super) struct EggSlots {
    existing: bool,
    rows: HashMap<Guid, (u32, Range<usize>)>,
}

impl EggSlots {
    pub(super) fn observe(&mut self, id: &str, uid: Guid, index: u32, row: Range<usize>) {
        self.existing |= reserved(id);
        if uid != ZERO && id.starts_with("PalEgg_") {
            self.rows.insert(uid, (index, row));
        }
    }
}

fn reward_slot(index: u32, id: &str, dynamic: Guid, version: &[u8]) -> Result<Vec<u8>> {
    let mut slot = index.to_le_bytes().to_vec();
    slot.extend(1u32.to_le_bytes());
    slot.extend(fname(id)?);
    slot.extend(ZERO);
    slot.extend(dynamic);
    slot.extend([0; 20]);
    Ok(row(&slot, version))
}

pub(super) fn payload(species: &str) -> Result<Vec<u8>> {
    let mut tail = vec![0; 4];
    tail.extend(fname(species)?);
    // Unhatched non-breeding eggs have no inherited SaveParameter. Leave
    // random stats, ownership and capture counters to the game on hatching.
    tail.extend(fname("None")?);
    tail.extend([0; 28]);
    Ok(tail)
}

// Only use the version tag of a referenced, structurally matching egg from
// this world. Do not transplant another egg's ID, stats or parent metadata.
fn version<'a>(
    inv: &Inventory,
    d: &'a [u8],
    catalog: &Catalog,
    slot_version: &[u8],
) -> Result<&'a [u8]> {
    let mut version = None;
    for (id, (index, slot)) in &inv.egg_slots.rows {
        let Some(entry) = inv.items.get(id) else {
            continue;
        };
        let Some(item) = catalog.get(&entry.id.to_ascii_lowercase()) else {
            continue;
        };
        if !item.egg
            || item.category != 5
            || item.subtype != 30
            || item.max != 1
            || inv.refs.get(id) != Some(&1)
            || d[slot.clone()] != reward_slot(*index, &entry.id, *id, slot_version)?
        {
            continue;
        }
        let mut r = entry.raw.raw(d)?;
        if r.take(16)? != ZERO {
            continue;
        }
        r.take(16)?;
        r.string()?;
        if r.take(4)? != [0; 4] {
            continue;
        }
        let species = r.string()?;
        if species.is_empty()
            || species == "None"
            || !species.is_ascii()
            || d[entry.tail.clone()] != payload(&species)?
        {
            continue;
        }
        let Some(v) = entry.version.as_ref() else {
            continue;
        };
        let bytes = &d[v.clone()];
        if bytes.len() != tag_bytes("CustomVersionData", RAW, &[0; 48]).len()
            || d[entry.row.clone()] != row(&d[entry.raw.body.start + 4..entry.raw.body.end], bytes)
        {
            continue;
        }
        let value = &bytes[bytes.len() - 48..];
        let slot = &slot_version[slot_version.len() - 48..];
        if value[..8] != [44, 0, 0, 0, 2, 0, 0, 0]
            || slot[..8] != value[..8]
            || slot[28..] != value[8..28]
            || value[24..28] != 1i32.to_le_bytes()
            || value[44..] != 1i32.to_le_bytes()
            || slot[24..28] != 1i32.to_le_bytes()
        {
            continue;
        }
        ensure!(
            version.is_none_or(|old| old == bytes),
            "タマゴのバージョンが混在しています"
        );
        version = Some(bytes);
    }
    version.context("このワールドに受領形式を照合できる未孵化の通常のタマゴがありません")
}

pub(in crate::save) fn egg_delivery(
    w: &World,
    player: usize,
    g: &Game,
    commit: bool,
    updates: &mut Updates,
) -> Result<()> {
    let catalog = catalog::read(g)?;
    let book = catalog
        .get(&BLUEPRINT.to_ascii_lowercase())
        .context("本体に設計図がありません")?;
    let egg = catalog
        .get(&EGG.to_ascii_lowercase())
        .context("本体に報酬のタマゴがありません")?;
    ensure!(
        book.class == Class::Stack
            && book.legal
            && book.category == 12
            && book.subtype == 63
            && book.limit() >= 1
            && egg.egg
            && egg.category == 5
            && egg.subtype == 30
            && egg.limit() == 1,
        "本体の設計図・タマゴの型が異なります"
    );
    let d = w.setting_read(updates, Path::new(files::LEVEL))?;
    let inv = Inventory::read(w, player, updates, &d)?;
    ensure!(
        !inv.egg_slots.existing
            && !inv
                .items
                .values()
                .any(|item| item.id.eq_ignore_ascii_case(EGG)),
        "設計図かタマゴが既に所持品・収納または動的アイテムにあります"
    );
    let bag = inv
        .bags
        .get("bag")
        .context("報酬の受取先を確認できません")?;
    // Only the bag slots the player has unlocked, as the inventory editor.
    let mut empty = (0..bag.cap).filter(|&i| !bag.slots.contains_key(&i) && inv.can_add(bag, i));
    let (Some(book_index), Some(egg_index)) = (empty.next(), empty.next()) else {
        anyhow::bail!("受領にはバッグに空きが 2 枠必要です")
    };
    let slot_version = inv
        .version
        .as_ref()
        .context("バッグの保存形式を確認できません")?;
    let dynamic_version = version(&inv, &d, &catalog, &d[slot_version.clone()])?;
    if !commit {
        return Ok(());
    }
    let uid: Guid = rand::random();
    ensure!(
        uid != ZERO
            && !inv.items.contains_key(&uid)
            && !inv.refs.contains_key(&uid)
            && !d.windows(16).any(|bytes| bytes == uid),
        "新しいタマゴの識別子が重複しました"
    );
    let mut batch = Patches::default();
    let mut checks = vec![];
    for (index, id, dynamic) in [(book_index, BLUEPRINT, ZERO), (egg_index, EGG, uid)] {
        let pos = bag
            .slots
            .range(index..)
            .next()
            .map_or(bag.list.inner.body.end, |(_, s)| s.row.start);
        batch.replace(
            pos..pos,
            reward_slot(index, id, dynamic, &d[slot_version.clone()])?,
        );
        checks.push(Verify {
            bag: "bag".into(),
            slot: index,
            id: id.into(),
            count: 1,
            uid: dynamic,
            wear: None,
        });
    }
    bag.list.resize(&mut batch, 0, bag.list.count + 2)?;
    batch.resize(&inv.containers, batch.delta)?;
    let before = batch.delta;
    let mut item = ZERO.to_vec();
    item.extend(uid);
    item.extend(fname(EGG)?);
    item.extend(payload(HATCHLING)?);
    let end = inv.dynamic.inner.body.end;
    batch.replace(end..end, row(&item, dynamic_version));
    inv.dynamic
        .resize(&mut batch, before, inv.dynamic.count + 1)?;
    batch.resize(&inv.world, batch.delta)?;
    let after = batch.finish(&d)?;
    drop(d);
    verify_and_write(w, player, updates, inv, after, checks, &catalog)
}
