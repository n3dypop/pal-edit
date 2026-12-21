//! Transfer only goods already serialized in a finished expedition's
//! private container. No rolling, synthesizing, or retaining a second copy.
use super::*;

const BELONG: &str = "StructProperty:PalItemContainerBelongInfo";
type Rewards = BTreeMap<String, u64>;

fn contents(
    d: &[u8],
    row: Fields,
    guild: Guid,
    allowed: &HashSet<String>,
    catalog: &Catalog,
) -> Result<Rewards> {
    let owner = row.get("BelongInfo", BELONG)?.fields(d)?;
    let group = owner.guid(d, "GroupId")?;
    ensure!(
        owner.map.len() == 2
            && !owner.get("bControllableOthers", "BoolProperty")?.flag
            && (group == ZERO || group == guild),
        "遠征報酬の所属・操作権限を照合できません"
    );
    let mut filter = row.raw(d)?;
    ensure!(
        row.map.len() == 5
            && row.get("CustomVersionData", RAW)?.body.len() == 48
            && filter.take(25)? == [0; 25],
        "遠征報酬の保管形式を照合できません"
    );
    filter.done()?;
    let cap = row.integer(d, "SlotNum")?;
    let list = List::parse(d, row, "Slots", "StructProperty:PalItemSlotSaveData")?;
    ensure!(
        (1..=10_000).contains(&cap) && (1..=cap as usize).contains(&list.count),
        "報酬が空か枠数が不正です"
    );
    let mut slots = list.inner.reader(d);
    let mut items = Rewards::new();
    let mut used = HashSet::new();
    for _ in 0..list.count {
        let slot = slots.fields()?;
        ensure!(
            slot.map.len() == 2 && slot.get("CustomVersionData", RAW)?.body.len() == 48,
            "報酬の枠に未知の情報があります"
        );
        let mut raw = slot.raw(d)?;
        let index = u32::from_le_bytes(raw.take(4)?.try_into()?);
        ensure!(
            index < cap && used.insert(index),
            "報酬の枠番号が重複または範囲外です"
        );
        let amount = u32::from_le_bytes(raw.take(4)?.try_into()?);
        let id = raw.string()?.to_ascii_lowercase();
        ensure!(
            raw.take(52)? == [0; 52],
            "個別データ付きの遠征報酬はゲーム内で受け取ってください"
        );
        raw.done()?;
        let item = catalog.get(&id).context("遠征報酬の品目が不明です")?;
        ensure!(
            allowed.contains(&id)
                && item.class == Class::Stack
                && item.enabled(Mode::Normal)
                && !item.egg
                && matches!(item.category, 1..=8 | 12)
                && (1..=item.limit()).contains(&amount),
            "対象外の遠征報酬または数量です　{}",
            item.label
        );
        *items.entry(id).or_default() += u64::from(amount);
    }
    slots.done()?;
    Ok(items)
}

fn extract(
    d: &[u8],
    container: Guid,
    guild: Guid,
    allowed: &HashSet<String>,
    catalog: &Catalog,
) -> Result<(Vec<u8>, Rewards)> {
    // The caller has already cleared the verified facility reference in
    // the pending world. The only surviving reference must be this map key.
    ensure!(
        container != ZERO && d.windows(16).filter(|b| *b == container).take(2).count() == 1,
        "遠征報酬の保管先が不明か他のデータから参照中です"
    );
    let top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
    let world = top.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
    let fields = world.fields(d)?;
    let containers = fields.get("ItemContainerSaveData", MAP)?;
    let (count, mut rows) = containers.map(d)?;
    let mut source = None;
    for _ in 0..count {
        let start = rows.offset();
        let key = rows.fields()?;
        let row = rows.fields()?;
        if key.guid(d, "ID")? == container {
            ensure!(
                key.map.len() == 1 && source.is_none(),
                "遠征報酬のキーを確認できません"
            );
            source = Some((
                start..rows.offset(),
                contents(d, row, guild, allowed, catalog)?,
            ));
        }
    }
    rows.done()?;
    let (range, rewards) = source.context("遠征報酬の保管先がありません")?;
    let mut batch = Patches::default();
    batch.replace(range, Vec::new());
    batch.length(containers.body.start + 4, count, -1)?;
    batch.resize(containers, batch.delta)?;
    batch.resize(world, batch.delta)?;
    Ok((batch.finish(d)?, rewards))
}

fn deposit(inv: &Inventory, d: &[u8], catalog: &Catalog, rewards: &Rewards) -> Result<Changes> {
    let bag = inv.bags.get("bag").context("受取人のバッグがありません")?;
    let mut changes = Changes::new();
    let mut free = (0..bag.cap).filter(|&i| !bag.slots.contains_key(&i) && inv.can_add(bag, i));
    for (id, &qty) in rewards {
        let item = &catalog[id];
        let mut left = qty;
        for (&index, slot) in bag
            .slots
            .iter()
            .filter(|(_, s)| s.id.eq_ignore_ascii_case(id))
        {
            ensure!(
                inv.can_add(bag, index)
                    && inv.valid(d, Kind::Backpack, slot, item)
                    && (1..=item.limit()).contains(&slot.count),
                "既存の {} の枠または数量が不正です",
                item.label
            );
            let n = left.min(u64::from(item.limit() - slot.count));
            if n > 0 {
                changes.insert(
                    format!("bag/{index}/count"),
                    (slot.count + n as u32).to_string(),
                );
                left -= n;
            }
        }
        while left != 0 {
            let index = free
                .next()
                .context("すべての遠征報酬を受け取るにはバッグに空きが必要です")?;
            let n = left.min(u64::from(item.limit()));
            changes.insert(format!("bag/{index}/item"), item.id.clone());
            changes.insert(format!("bag/{index}/count"), n.to_string());
            left -= n;
        }
    }
    Ok(changes)
}

pub(in crate::save) fn collect_rewards(
    w: &World,
    player: usize,
    g: &Game,
    container: Guid,
    allowed: &HashSet<String>,
    updates: &mut Updates,
) -> Result<()> {
    let actor = w
        .profiles
        .get(player)
        .context("遠征報酬の受取人が不明です")?;
    let &(guild, user) = w
        .index
        .routes
        .members
        .get(&actor.instance)
        .context("遠征報酬の所属が不明です")?;
    ensure!(
        guild != ZERO && user == actor.user,
        "遠征報酬の受取人を確認できません"
    );
    let files = w.files.as_ref().context("ワールドがありません")?;
    let local = Path::new("LocalData.sav");
    for path in files
        .players()
        .chain(files.dimensions())
        .chain(files.contains(local).then_some(local))
    {
        ensure!(
            !w.setting_read(updates, path)?
                .windows(16)
                .any(|b| b == container),
            "他の保存先から参照中の遠征報酬です"
        );
    }
    let catalog = catalog::read(g)?;
    let level = w.setting_read(updates, Path::new(files::LEVEL))?;
    let (d, rewards) = extract(&level, container, guild, allowed, &catalog)?;
    drop(level);
    let inv = Inventory::read(w, player, updates, &d)?;
    let changes = deposit(&inv, &d, &catalog, &rewards)?;
    let (after, checks) = inv.edit(&d, &catalog, Mode::Normal, &changes)?;
    drop(d);
    ensure!(
        !after.windows(16).any(|v| v == container),
        "遠征報酬の容器参照が残っています"
    );
    verify_and_write(w, player, updates, inv, after, checks, &catalog)
}
