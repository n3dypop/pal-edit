//! Join player inventory IDs, guild storage and built chests to Level.sav.
//! Only change known slot layouts. Dynamic equipment has a separate keyed row.
#[path = "inventory_catalog.rs"]
mod catalog;
#[path = "inventory_sets.rs"]
mod sets;
pub use sets::{
    ItemSetPlan, Stack as ItemStack, check_stacks as check_item_stacks,
    read_stacks as read_item_stacks,
};
#[path = "inventory_capacity.rs"]
mod capacity;
#[path = "join_delivery.rs"]
mod join_delivery;
#[path = "inventory_swap.rs"]
mod swap;
pub(super) use join_delivery::consume;
#[path = "egg_items.rs"]
mod egg_items;
pub(super) use egg_items::egg_delivery;
#[path = "inventory_expedition.rs"]
mod expedition;
pub(super) use expedition::collect_rewards;

use super::{
    World,
    edit::{Patches, tag_bytes},
    files,
    gvas::{self, Fields, Guid, Tag},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use catalog::{Catalog, Class, Item};

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::Arc,
};

pub type ItemLimits = BTreeMap<String, (u32, u32)>;

pub fn item_limits(g: &Game) -> Result<ItemLimits> {
    Ok(catalog::read(g)?
        .into_iter()
        .map(|(key, item)| (key, (item.limit(), item.durability)))
        .collect())
}

/// Every item ID of the game's item table.
pub(crate) fn item_ids(g: &Game) -> Result<Vec<String>> {
    Ok(catalog::read(g)?
        .into_values()
        .map(|item| item.id)
        .collect())
}

pub(crate) fn item_order(g: &Game) -> Result<BTreeMap<String, (u8, u8, i32)>> {
    Ok(catalog::read(g)?
        .into_iter()
        .map(|(key, item)| (key, item.order()))
        .collect())
}

pub(super) fn icon_keys(g: &Game) -> Result<BTreeMap<String, String>> {
    Ok(catalog::read(g)?
        .into_iter()
        .filter_map(|(id, item)| Some((id, item.icon?.to_ascii_lowercase())))
        .collect())
}

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";
const ARRAY: &str = "ArrayProperty:StructProperty";
const ZERO: Guid = [0; 16];
const EMPTY: &str = "-";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Backpack,
    Key,
    Food,
    Loadout,
    Armor,
    Drop,
    Guild,
    Chest,
}
struct Target {
    category: Option<&'static str>,
    kind: Kind,
    key: String,
    label: String,
}
impl Target {
    fn section(&self) -> &'static str {
        match self.kind {
            Kind::Backpack | Kind::Food | Kind::Drop => "持ち物",
            Kind::Key => "大事なもの",
            Kind::Armor | Kind::Loadout => "装備",
            Kind::Guild => "ギルド倉庫",
            Kind::Chest => "拠点倉庫",
        }
    }
}

fn shared_personal(w: &World, player: usize, id: Guid) -> bool {
    w.profiles
        .iter()
        .enumerate()
        .any(|(other, profile)| other != player && profile.bags.iter().any(|(_, bag)| *bag == id))
}

// A unique container map key can still be linked as both somebody's bag
// and shared storage. Never expose the bag through its shared alias.
fn exclude_shared_aliases(
    targets: &mut HashMap<Guid, Target>,
    profiles: &[super::roster::Profile],
) {
    for (_, id) in profiles.iter().flat_map(|p| &p.bags) {
        if targets
            .get(id)
            .is_some_and(|t| matches!(t.kind, Kind::Chest | Kind::Guild))
        {
            targets.remove(id);
        }
    }
}

#[cfg(test)]
#[test]
fn another_players_bag_cannot_be_edited_as_shared_storage() {
    let target = |kind| Target {
        category: None,
        kind,
        key: String::new(),
        label: String::new(),
    };
    let mut targets = HashMap::from([
        ([1; 16], target(Kind::Backpack)),
        ([2; 16], target(Kind::Chest)),
        ([3; 16], target(Kind::Guild)),
        ([4; 16], target(Kind::Chest)),
    ]);
    let profile = |bags| super::roster::Profile {
        source: String::new(),
        user: ZERO,
        instance: ZERO,
        party: ZERO,
        storage: ZERO,
        bags,
    };
    exclude_shared_aliases(
        &mut targets,
        &[
            profile(vec![("バッグ", [1; 16])]),
            profile(vec![("バッグ", [2; 16]), ("装備", [3; 16])]),
        ],
    );
    assert_eq!(targets.len(), 2);
    assert!(targets.contains_key(&[1; 16]) && targets.contains_key(&[4; 16]));
}

fn targets(
    w: &World,
    player: usize,
    updates: &Updates,
    d: &[u8],
    world: &Fields,
) -> Result<HashMap<Guid, Target>> {
    let profile = w.profiles.get(player).context("プレイヤーがいません")?;
    let path = w
        .files
        .as_ref()
        .context("ワールドがありません")?
        .players()
        .nth(player)
        .context("プレイヤー情報がありません")?;
    let p = w.setting_read(updates, path)?;
    let pf = gvas::open(&p, "/Script/Pal.PalWorldPlayerSaveGame")?
        .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
        .fields(&p)?;
    ensure!(
        pf.guid(&p, "PlayerUId")? == profile.user,
        "所持品の所有者が一致しません"
    );
    let inv = pf
        .get("InventoryInfo", "StructProperty:PalPlayerDataInventoryInfo")?
        .fields(&p)?;
    let mut targets = HashMap::new();
    for (kind, key, label, name) in [
        (Kind::Backpack, "bag", "バッグ", "CommonContainerId"),
        (Kind::Key, "key", "大事なもの", "EssentialContainerId"),
        (
            Kind::Armor,
            "gear",
            "防具・装飾品",
            "PlayerEquipArmorContainerId",
        ),
        (Kind::Loadout, "loadout", "装備", "WeaponLoadOutContainerId"),
        (Kind::Food, "food", "エサぶくろ", "FoodEquipContainerId"),
        (Kind::Drop, "drop", "一時枠", "DropSlotContainerId"),
    ] {
        if !inv.map.contains_key(name) {
            continue;
        }
        let id = inv.container(&p, name)?;
        if id != ZERO && !shared_personal(w, player, id) {
            ensure!(
                targets
                    .insert(
                        id,
                        Target {
                            category: None,
                            kind,
                            key: key.into(),
                            label: label.into()
                        }
                    )
                    .is_none(),
                "所持品の収納先が重複しています"
            );
        }
    }
    let Some(&(group, owner)) = w.index.routes.members.get(&profile.instance) else {
        return Ok(targets);
    };
    if group == ZERO || owner != profile.user {
        return Ok(targets);
    }
    if w.can_use_guild_chest(player)
        && let Some(tag) = world.optional("GuildExtraSaveDataMap", MAP)?
    {
        let (n, mut r) = tag.map(d)?;
        for _ in 0..n {
            let id = r.take(16)?;
            let data = r.fields()?;
            if id != group {
                continue;
            }
            if let Some(t) = data.optional(
                "GuildItemStorage",
                "StructProperty:PalGuildItemStorageSaveData",
            )? {
                let f = t.fields(d)?;
                let mut raw = f.raw(d)?;
                if f.get("RawData", RAW)?.body.len() == 24 {
                    let cid: Guid = raw.take(16)?.try_into()?;
                    if cid != ZERO {
                        ensure!(
                            targets
                                .insert(
                                    cid,
                                    Target {
                                        category: None,
                                        kind: Kind::Guild,
                                        key: "guild".into(),
                                        label: "ギルド共有".into()
                                    }
                                )
                                .is_none(),
                            "ギルド倉庫の参照が重複しています"
                        );
                    }
                }
            }
        }
        r.done()?;
    }
    let Some(camps) = world.optional("BaseCampSaveData", MAP)? else {
        return Ok(targets);
    };
    let (n, mut r) = camps.map(d)?;
    let mut bases = HashMap::new();
    for number in 1..=n {
        let id: Guid = r.take(16)?.try_into()?;
        let base = r.fields()?;
        ensure!(base.raw(d)?.take(16)? == id, "拠点の識別子が一致しません");
        if w.index.bases.get(&number) == Some(&group) {
            bases.insert(id, number);
        }
    }
    r.done()?;
    let Some(objects) = world.optional("MapObjectSaveData", ARRAY)? else {
        return Ok(targets);
    };
    let (n, mut r) = objects
        .reader(d)
        .struct_array("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
    let mut counts = HashMap::new();
    for _ in 0..n {
        let obj = r.fields()?;
        let name = obj.get("MapObjectId", "NameProperty")?.text(d)?;
        let kind = match name.as_str() {
            "Refrigerator" => "冷蔵庫",
            "CoolerPalFoodBox" | "PalFoodBox" => "餌箱",
            s if s.starts_with("ItemChest_") => "チェスト",
            _ => continue,
        };
        let model = obj
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?
            .fields(d)?;
        if model.get("RawData", RAW)?.body.len() != 265 {
            continue;
        }
        let mut raw = model.raw(d)?;
        raw.take(32)?;
        let camp: Guid = raw.take(16)?.try_into()?;
        let Some(&number) = bases.get(&camp) else {
            continue;
        };
        if raw.take(16)? != group {
            continue;
        }
        let concrete = obj
            .get(
                "ConcreteModel",
                "StructProperty:PalMapObjectConcreteModelSaveData",
            )?
            .fields(d)?;
        let (modules, mut m) = concrete
            .get("ModuleMap", "MapProperty:EnumProperty:StructProperty")?
            .map(d)?;
        for _ in 0..modules {
            let key = m.string()?;
            let module = m.fields()?;
            if key != "EPalMapObjectConcreteModelModuleType::ItemContainer" {
                continue;
            }
            let id: Guid = module.raw(d)?.take(16)?.try_into()?;
            if id == ZERO {
                continue;
            }
            let ordinal = counts.entry(number).or_insert(0usize);
            *ordinal += 1;
            let label = if crate::i18n::active() {
                format!(
                    "{} {} {ordinal}",
                    crate::i18n::text(&format!("拠点{number}")),
                    crate::i18n::text(kind)
                )
            } else {
                format!("拠点{number} {kind}{ordinal}")
            };
            ensure!(
                targets
                    .insert(
                        id,
                        Target {
                            category: Some(kind),
                            kind: Kind::Chest,
                            key: format!("chest-{number}-{ordinal}"),
                            label
                        }
                    )
                    .is_none(),
                "拠点倉庫の参照が重複しています"
            );
        }
        m.done()?;
    }
    r.done()?;
    Ok(targets)
}

struct List {
    outer: Tag,
    inner: Tag,
    count: usize,
}
impl List {
    fn parse(d: &[u8], mut source: Fields, name: &str, ty: &str) -> Result<Self> {
        let (count, inner) = source.get(name, ARRAY)?.reader(d).array_tag(name, ty)?;
        Ok(Self {
            count,
            outer: source.map.remove(name).unwrap(),
            inner,
        })
    }
    fn resize(&self, batch: &mut Patches, start: isize, count: usize) -> Result<()> {
        ensure!(count <= 100_000, "保管枠が多すぎます");
        batch.length(
            self.outer.body.start,
            self.count,
            count as isize - self.count as isize,
        )?;
        batch.resize(&self.outer, batch.delta - start)?;
        batch.resize(&self.inner, batch.delta - start)
    }
}
struct Slot {
    row: Range<usize>,
    raw: Tag,
    id: String,
    count: u32,
    dynamic: Guid,
    suffix: Range<usize>,
}
struct Bag {
    target: Target,
    cap: u32,
    slots: BTreeMap<u32, Slot>,
    list: List,
    restricted: bool,
    filter: Option<Range<usize>>,
}
struct Dynamic {
    row: Range<usize>,
    raw: Tag,
    id: String,
    tail: Range<usize>,
    version: Option<Range<usize>>,
}
struct Inventory {
    world: Tag,
    containers: Tag,
    bags: BTreeMap<String, Bag>,
    items: HashMap<Guid, Dynamic>,
    dynamic: List,
    refs: HashMap<Guid, usize>,
    version: Option<Range<usize>>,
    egg_slots: egg_items::EggSlots,
}

fn read_slots(
    d: &[u8],
    value: Fields,
    refs: &mut HashMap<Guid, usize>,
    version: &mut Option<Range<usize>>,
    egg_slots: &mut egg_items::EggSlots,
    target: Option<Target>,
) -> Result<Option<Bag>> {
    let cap = value.integer(d, "SlotNum")?;
    let filter = value.get("RawData", RAW).ok().map(|t| t.body.clone());
    // A non-default filter may whitelist or exclude item tags. In this case
    // allow only stock already confirmed in this same chest.
    let restricted = target.as_ref().is_some_and(|t| t.kind == Kind::Chest)
        && !value
            .get("RawData", RAW)
            .is_ok_and(|t| d[t.body.clone()].get(4..) == Some(&[0; 25]));
    let list = List::parse(d, value, "Slots", "StructProperty:PalItemSlotSaveData")?;
    let mut cursor = list.inner.reader(d);
    let mut slots = BTreeMap::new();
    for _ in 0..list.count {
        let start = cursor.offset();
        let mut row = cursor.fields()?;
        let mut r = row.raw(d)?;
        let index = u32::from_le_bytes(r.take(4)?.try_into()?);
        let count = u32::from_le_bytes(r.take(4)?.try_into()?);
        let id = r.string()?;
        r.take(16)?;
        let dynamic: Guid = r.take(16)?.try_into()?;
        if dynamic != ZERO {
            *refs.entry(dynamic).or_default() += 1;
        }
        egg_slots.observe(&id, dynamic, index, start..cursor.offset());
        if target.is_none() {
            continue;
        }
        let raw = row.map.remove("RawData").unwrap();
        let suffix = r.offset()..raw.body.end;
        let slot = Slot {
            row: start..cursor.offset(),
            raw,
            id,
            count,
            dynamic,
            suffix,
        };
        ensure!(
            index < cap && slots.insert(index, slot).is_none(),
            "所持品の枠が重複または範囲外です"
        );
        if version.is_none()
            && let Some(v) = row.optional("CustomVersionData", RAW)?
            && v.body.len() == 48
        {
            version.replace(v.start_offset..v.body.end);
        }
    }
    cursor.done()?;
    if target.is_some() {
        ensure!(cap <= 10_000, "収納先の枠数が異常です");
    }
    Ok(target.map(|target| Bag {
        target,
        cap,
        slots,
        list,
        restricted,
        filter,
    }))
}

impl Inventory {
    fn read(w: &World, player: usize, updates: &Updates, d: &[u8]) -> Result<Self> {
        let mut top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
        let mut fields = top
            .get("worldSaveData", "StructProperty:PalWorldSaveData")?
            .fields(d)?;
        let mut selected = targets(w, player, updates, d, &fields)?;
        exclude_shared_aliases(&mut selected, &w.profiles);
        let guild = w
            .index
            .routes
            .members
            .get(&w.profiles[player].instance)
            .map(|v| v.0);
        let mut bags = BTreeMap::new();
        let mut refs = HashMap::new();
        let mut version = None;
        let mut egg_slots = egg_items::EggSlots::default();
        let (n, mut cursor) = fields.get("ItemContainerSaveData", MAP)?.map(d)?;
        let mut seen = HashSet::new();
        for _ in 0..n {
            let id = cursor.fields()?.guid(d, "ID")?;
            let value = cursor.fields()?;
            ensure!(seen.insert(id), "収納先の ID が重複しています");
            let mut target = selected.remove(&id);
            if let Some(t) = &target {
                let owner = value
                    .get("BelongInfo", "StructProperty:PalItemContainerBelongInfo")?
                    .fields(d)?
                    .guid(d, "GroupId")?;
                if (owner != ZERO || t.kind == Kind::Guild) && Some(owner) != guild {
                    target = None;
                }
            }
            if let Some(bag) =
                read_slots(d, value, &mut refs, &mut version, &mut egg_slots, target)?
            {
                ensure!(
                    bags.insert(bag.target.key.clone(), bag).is_none(),
                    "収納先の区分が重複しています"
                );
            }
        }
        cursor.done()?;
        let containers = fields.map.remove("ItemContainerSaveData").unwrap();
        let dynamic = List::parse(
            d,
            fields,
            "DynamicItemSaveData",
            "StructProperty:PalDynamicItemSaveData",
        )?;
        let mut rows = dynamic.inner.reader(d);
        let mut items = HashMap::new();
        for _ in 0..dynamic.count {
            let start = rows.offset();
            let mut f = rows.fields()?;
            let mut r = f.raw(d)?;
            r.take(16)?;
            let uid: Guid = r.take(16)?.try_into()?;
            let id = r.string()?;
            let raw = f.map.remove("RawData").unwrap();
            let tail = r.offset()..raw.body.end;
            let version = f
                .optional("CustomVersionData", RAW)?
                .map(|t| t.start_offset..t.body.end);
            ensure!(
                items
                    .insert(
                        uid,
                        Dynamic {
                            row: start..rows.offset(),
                            raw,
                            id,
                            tail,
                            version
                        }
                    )
                    .is_none(),
                "装備の識別子が重複しています"
            );
        }
        rows.done()?;
        Ok(Self {
            world: top.map.remove("worldSaveData").unwrap(),
            containers,
            bags,
            items,
            dynamic,
            refs,
            version,
            egg_slots,
        })
    }
}

fn unrestricted_key(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    ![
        "lantern",
        "automealpouch",
        "unlockequipmentslot",
        "additionalinventory",
        "bossdefeatreward",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Filter {
    kind: Kind,
    subtype: u8,
    class: Class,
}
impl Filter {
    fn accepts(self, item: &Item, mode: Mode) -> bool {
        if !item.enabled(mode) || (self.class != Class::Stack && item.class != self.class) {
            return false;
        }
        match self.kind {
            Kind::Armor => item.class == Class::Gear && self.subtype == item.subtype,
            Kind::Loadout => item.category == 1 && item.class == Class::Tool,
            Kind::Food => item.category == 8 && item.class == Class::Stack,
            Kind::Key => item.category == 9 && unrestricted_key(&item.id),
            Kind::Backpack | Kind::Guild | Kind::Chest => !matches!(item.category, 0 | 9 | 11),
            Kind::Drop => false,
        }
    }
}
fn tail_valid(data: &[u8], class: Class) -> bool {
    match class {
        Class::Gear => data.len() == 12 && data[..4] == [0; 4] && data[8..] == [0; 4],
        Class::Tool => {
            data.len() == 29
                && data[..4] == [0; 4]
                && data[12..] == *b"\0\0\0\0\x05\0\0\0None\0\0\0\0\0"
        }
        _ => false,
    }
}
fn wear(data: &[u8]) -> Option<f32> {
    let v = f32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
    (v.is_finite() && v >= 0.).then_some(v)
}
// Exact slot order in the supported 9-slot equipment container.
const ARMOR: [u8; 9] = [20, 21, 22, 22, 58, 57, 22, 22, 67];

impl Inventory {
    pub(super) fn can_add(&self, bag: &Bag, index: u32) -> bool {
        let has = |id: &str| {
            self.bags.get("key").is_some_and(|keys| {
                let mut matches = keys
                    .slots
                    .values()
                    .filter(|s| s.id.eq_ignore_ascii_case(id));
                matches
                    .next()
                    .is_some_and(|s| s.count == 1 && s.dynamic == ZERO)
                    && matches.next().is_none()
            })
        };
        match bag.target.kind {
            Kind::Drop => false,
            Kind::Backpack => {
                index < 42
                    || index
                        < 42 + 3
                            * (1..=4)
                                .filter(|tier| has(&format!("AdditionalInventory_00{tier}")))
                                .count() as u32
            }
            Kind::Food => bag.cap == 5 && has(&format!("AutoMealPouch_Tier{}", index + 1)),
            Kind::Loadout => {
                bag.cap == 6
                    && (index < 4 || has(&format!("UnlockEquipmentSlot_Weapon_0{}", index - 3)))
            }
            Kind::Armor => {
                bag.cap == 9
                    && (!matches!(index, 6 | 7)
                        || has(&format!("UnlockEquipmentSlot_Accessory_0{}", index - 5)))
            }
            Kind::Chest => !bag.restricted || !bag.slots.is_empty(),
            _ => true,
        }
    }
    fn valid(&self, d: &[u8], kind: Kind, slot: &Slot, item: &Item) -> bool {
        let suffix = &d[slot.suffix.clone()];
        let restriction = if kind == Kind::Armor {
            suffix.len() == 25
                && suffix[..12] == [4, 0, 0, 0, 3, 4, 10, 13, 1, 0, 0, 0]
                && suffix[12] == item.subtype
        } else {
            suffix.len() == 20 && suffix[..12] == [0; 12]
        };
        if !restriction || d[slot.suffix.start - 32..slot.suffix.start - 16] != ZERO {
            return false;
        }
        if slot.dynamic == ZERO {
            return item.class == Class::Stack;
        }
        let Some(rec) = self.items.get(&slot.dynamic) else {
            return false;
        };
        self.refs.get(&slot.dynamic) == Some(&1)
            && rec.id.eq_ignore_ascii_case(&slot.id)
            && slot.count == 1
            && d[rec.raw.body.start + 4..rec.raw.body.start + 20] == ZERO
            && tail_valid(&d[rec.tail.clone()], item.class)
    }

    fn equipment_version<'a>(
        &self,
        d: &'a [u8],
        catalog: &Catalog,
        class: Class,
    ) -> Option<&'a [u8]> {
        self.items.values().find_map(|v| {
            if !tail_valid(&d[v.tail.clone()], class)
                || catalog.get(&v.id.to_ascii_lowercase())?.class != class
            {
                return None;
            }
            Some(&d[v.version.as_ref()?.clone()])
        })
    }

    fn settings(
        &self,
        d: &[u8],
        catalog: &Catalog,
        mode: Mode,
        set_target: Option<&str>,
    ) -> Vec<Setting> {
        let mut out = Vec::new();
        let mut choices = HashMap::new();
        let gear = self.equipment_version(d, catalog, Class::Gear).is_some();
        let tool = self.equipment_version(d, catalog, Class::Tool).is_some();
        let supported = |class| match class {
            Class::Gear => gear,
            Class::Tool => tool,
            Class::Stack => true,
            Class::Other => false,
        };
        let mut ordered: Vec<_> = catalog.values().collect();
        ordered.sort_by_key(|i| (i.order(), i.label.as_str(), i.id.as_str()));
        for bag in self.bags.values() {
            let kind = bag.target.kind;
            if set_target.is_some_and(|key| key != bag.target.key) {
                continue;
            }
            let mut offered = false;
            let mut local = HashMap::new();
            for index in 0..bag.cap {
                let slot = bag.slots.get(&index);
                if slot.is_none() {
                    // The ordinary list offers one insertion point per chest.
                    // A set can fill multiple distinct slots in a single edit.
                    if (offered && kind == Kind::Chest && set_target.is_none())
                        || !self.can_add(bag, index)
                    {
                        continue;
                    }
                    offered = true;
                }
                let title = format!("{} {:02}", bag.target.label, index + 1);
                let key = format!("{}/{}", bag.target.key, index);
                let mut push =
                    |suffix: &str, name: String, detail: String, value: String, control| {
                        out.push(Setting {
                            category: bag.target.category.map(Arc::from),
                            section: bag.target.section().into(),
                            key: format!("{key}/{suffix}"),
                            name,
                            detail,
                            value,
                            control,
                        })
                    };
                let id = slot.map_or(EMPTY, |s| s.id.as_str());
                let item = catalog.get(&id.to_ascii_lowercase());
                let display = item.map_or(id, |i| &i.label);
                let count = slot.map_or(0, |s| s.count);
                let unavailable = !self.can_add(bag, index);
                let locked = unavailable
                    || slot.is_some_and(|s| {
                        item.is_none_or(|i| {
                            !i.enabled(mode)
                                || !self.valid(d, kind, s, i)
                                || kind == Kind::Key && !unrestricted_key(&s.id)
                        })
                    })
                    || kind == Kind::Drop
                    || (slot.is_none() && self.version.is_none());
                let class = item.map_or(Class::Stack, |i| i.class);
                let mut changed = false;
                if !locked {
                    let filter = Filter {
                        kind,
                        subtype: if kind == Kind::Armor {
                            item.map_or_else(|| ARMOR[index as usize], |i| i.subtype)
                        } else {
                            0
                        },
                        class,
                    };
                    let choices = if bag.restricted {
                        &mut local
                    } else {
                        &mut choices
                    };
                    let list = choices.entry(filter).or_insert_with(|| {
                        let mut options = Vec::new();
                        options.push((EMPTY.to_owned(), "空き枠（既存の品を削除）".to_owned()));
                        options.extend(
                            ordered
                                .iter()
                                .copied()
                                .filter(|i| {
                                    filter.accepts(i, mode)
                                        && (class != Class::Stack || supported(i.class))
                                        && (!bag.restricted
                                            || bag
                                                .slots
                                                .values()
                                                .any(|s| s.id.eq_ignore_ascii_case(&i.id)))
                                })
                                .map(|i| {
                                    (i.id.clone(), format!("{}　上限 {}", i.label, i.limit()))
                                }),
                        );
                        Arc::new(options)
                    });
                    if list.len() > 1 && item.is_none_or(|i| filter.accepts(i, mode)) {
                        push(
                            "item",
                            title.clone(),
                            if slot.is_none() {
                                if bag.restricted {
                                    "分類設定あり。同じ箱の品に限定".into()
                                } else {
                                    "追加時は数量 1・耐久最大".into()
                                }
                            } else {
                                format!("{display}　{count} 個　変更時は数量 1・耐久最大")
                            },
                            item.map_or_else(|| EMPTY.into(), |i| i.id.clone()),
                            Control::Choice(list.clone()),
                        );
                        changed = true;
                    }
                }
                if !locked
                    && class == Class::Stack
                    && !matches!(kind, Kind::Key | Kind::Loadout | Kind::Armor)
                    && (changed || slot.is_some())
                {
                    // A set may replace an existing stack with an item whose
                    // limit differs. The writer checks the new limit below.
                    let max = if set_target.is_some() {
                        i64::from(i32::MAX)
                    } else {
                        item.map_or(999_999_999, Item::limit) as i64
                    };
                    let label = if slot.is_some() { display } else { "空き枠" };
                    push(
                        "count",
                        format!("{title} 数量"),
                        format!("{label}　{max} まで。0 で空にする"),
                        count.to_string(),
                        Control::Number {
                            min: 0,
                            max,
                            step: 1,
                        },
                    );
                    changed = true;
                }
                if !locked
                    && let (Some(s), Some(i)) = (slot, item)
                    && i.durability > 0
                    && let Some(rec) = self.items.get(&s.dynamic)
                    && let Some(v) = wear(&d[rec.tail.clone()])
                {
                    push(
                        "wear",
                        format!("{title} 耐久"),
                        format!("{}　最大 {}", display, i.durability),
                        format!("{:.0}", v),
                        Control::Number {
                            min: 0,
                            max: i.durability.into(),
                            step: 1,
                        },
                    );
                    changed = true;
                }
                if !changed {
                    let detail = if super::egg::reserved(id) {
                        RESERVED_NOTE
                    } else if unavailable
                        && kind != Kind::Drop
                        && slot
                            .zip(item)
                            .is_some_and(|(s, i)| i.enabled(mode) && self.valid(d, kind, s, i))
                    {
                        WITHDRAW_NOTE
                    } else if item.is_some_and(|i| !i.enabled(mode) && i.enabled(Mode::Cheat)) {
                        "Extended mode 専用"
                    } else if slot.is_none()
                        && (kind == Kind::Armor && !gear || kind == Kind::Loadout && !tool)
                    {
                        "同じ種類の装備形式を確認できません"
                    } else if locked {
                        "保護中・未確認の品または参照"
                    } else {
                        "個別管理の装備"
                    };
                    let actual = slot
                        .and_then(|s| self.items.get(&s.dynamic))
                        .and_then(|v| catalog.get(&v.id.to_ascii_lowercase()))
                        .map_or(display, |i| i.label.as_str());
                    push(
                        "view",
                        title,
                        format!("{detail}　{id}"),
                        format!("{actual}　{count} 個"),
                        Control::ReadOnly,
                    );
                }
            }
        }
        if set_target.is_none() {
            for (available, key, title) in [(tool, "tool", "武器"), (gear, "gear", "防具・装飾品")]
            {
                if !available {
                    out.push(Setting {
                        category: None,
                        section: "診断".into(),
                        key: format!("diagnosis/{key}"),
                        name: title.into(),
                        detail: "同じ種類の装備形式を確認できないため新規追加できません".into(),
                        value: "保護".into(),
                        control: Control::ReadOnly,
                    });
                }
            }
            out.extend(self.swap_field());
        }
        out
    }
}

/// The note of a quest reward's read-only slot. The reward cannot be
/// edited, but it may move within its own container.
pub const WITHDRAW_NOTE: &str = "未解放の枠です。空き枠への移動のみ可能です";
pub const RESERVED_NOTE: &str = "「星の終わり」の報酬・個別編集不可";

pub(super) fn equipped_accessories(
    w: &World,
    player: usize,
    updates: &Updates,
    d: &[u8],
) -> Result<Vec<String>> {
    let inv = Inventory::read(w, player, updates, d)?;
    let gear = inv
        .bags
        .get("gear")
        .context("装飾品の装備状況を確認できません")?;
    ensure!(gear.cap == ARMOR.len() as u32, "装備スロットが未対応です");
    Ok(gear
        .slots
        .iter()
        .filter(|(index, _)| ARMOR.get(**index as usize) == Some(&22))
        .map(|(_, slot)| slot.id.clone())
        .collect())
}

pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let updates = Updates::new();
    let d = w.setting_read(&updates, Path::new(files::LEVEL))?;
    let inv = Inventory::read(w, player, &updates, &d)?;
    let catalog = catalog::read(g)?;
    let mut fields = inv.settings(&d, &catalog, mode, None);
    for (i, (label, id)) in w.profiles[player].bags.iter().enumerate() {
        if shared_personal(w, player, *id) {
            fields.push(Setting {
                category: None,
                section: "診断".into(),
                key: format!("diagnosis/owner/{i}"),
                name: (*label).into(),
                detail: "複数のプレイヤーが同じ個人用収納を参照しています".into(),
                value: "保護".into(),
                control: Control::ReadOnly,
            });
        }
    }
    fields.extend(capacity::fields(&inv, &d, &catalog, mode));
    let unknown = unknown_items(&inv, &catalog);
    if !unknown.is_empty() {
        fields.push(Setting {
            category: None,
            section: "診断".into(),
            key: "diagnosis/dynamic".into(),
            name: "アイテム表にない個別アイテム".into(),
            detail: format!(
                "{}。ゲームはこのワールドを読み込めません（InvalidDynamicItemStaticId）",
                unknown.join("・")
            ),
            value: unknown.len().to_string(),
            control: Control::ReadOnly,
        });
    }
    Ok(fields)
}

/// The item IDs of individual items (weapons, armour, eggs) that the
/// game's item table lacks, each once.
fn unknown_items<'a>(inv: &'a Inventory, catalog: &Catalog) -> Vec<&'a str> {
    let mut out: Vec<&str> = inv
        .items
        .values()
        .map(|i| i.id.as_str())
        .filter(|id| !catalog.contains_key(&id.to_ascii_lowercase()))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn fname(s: &str) -> Result<Vec<u8>> {
    ensure!(
        s.is_ascii() && !s.is_empty() && !s.contains('\0'),
        "アイテムIDの形式が異なります"
    );
    let mut b = ((s.len() + 1) as u32).to_le_bytes().to_vec();
    b.extend(s.as_bytes());
    b.push(0);
    Ok(b)
}
fn raw_bytes(payload: &[u8]) -> Vec<u8> {
    let mut b = (payload.len() as u32).to_le_bytes().to_vec();
    b.extend(payload);
    b
}
fn row(payload: &[u8], version: &[u8]) -> Vec<u8> {
    let mut b = tag_bytes("RawData", RAW, &raw_bytes(payload));
    b.extend(version);
    b.extend(b"\x05\0\0\0None\0");
    b
}
fn update_raw(batch: &mut Patches, raw: &Tag, data: &[u8]) -> Result<()> {
    let payload = raw_bytes(data);
    batch.resize(raw, payload.len() as isize - raw.body.len() as isize)?;
    batch.replace(raw.body.clone(), payload);
    Ok(())
}

#[derive(PartialEq)]
struct Verify {
    bag: String,
    slot: u32,
    id: String,
    count: u32,
    uid: Guid,
    wear: Option<u32>,
}
impl Verify {
    fn check(&self, after: &Inventory, d: &[u8]) -> Result<()> {
        let bag = after
            .bags
            .get(&self.bag)
            .context("更新後の収納先を確認できません")?;
        let slot = bag.slots.get(&self.slot);
        if self.count == 0 {
            ensure!(
                slot.is_none()
                    && (self.uid == ZERO
                        || !after.items.contains_key(&self.uid)
                            && !after.refs.contains_key(&self.uid)),
                "削除した枠に品物が残っています"
            );
            return Ok(());
        }
        let actual = slot.context("更新後の品物が見つかりません")?;
        ensure!(
            actual.id.eq_ignore_ascii_case(&self.id)
                && actual.count == self.count
                && actual.dynamic == self.uid,
            "品物・数量・装備IDが一致しません"
        );
        if self.uid != ZERO {
            let rec = after
                .items
                .get(&self.uid)
                .context("更新後の装備データがありません")?;
            ensure!(
                after.refs.get(&self.uid) == Some(&1) && rec.id.eq_ignore_ascii_case(&self.id),
                "更新後の装備参照が一致しません"
            );
            if self.id.eq_ignore_ascii_case(super::egg::EGG) {
                ensure!(
                    d[rec.tail.clone()] == egg_items::payload(super::egg::HATCHLING)?
                        && d[rec.raw.body.start + 4..rec.raw.body.start + 20] == ZERO
                        && d[actual.suffix.clone()] == [0; 20]
                        && rec.version.is_some(),
                    "更新後のタマゴと中身の参照が一致しません"
                );
            }
            if let Some(value) = self.wear {
                ensure!(
                    wear(&d[rec.tail.clone()]) == Some(value as f32),
                    "更新後の耐久が一致しません"
                );
            }
        }
        Ok(())
    }
}
#[derive(Default)]
struct Equipment {
    patches: Patches,
    new: Vec<u8>,
    ids: HashSet<Guid>,
    removed: usize,
}
impl Equipment {
    fn set(
        &mut self,
        d: &[u8],
        inv: &Inventory,
        catalog: &Catalog,
        item: &Item,
        uid: Guid,
        durability: u32,
    ) -> Result<Guid> {
        ensure!(
            durability <= item.durability,
            "{} の耐久は {} 以下です",
            item.label,
            item.durability
        );
        let id = if uid == ZERO {
            let id: Guid = rand::random();
            ensure!(
                id != ZERO
                    && !inv.items.contains_key(&id)
                    && !inv.refs.contains_key(&id)
                    && self.ids.insert(id),
                "新しい装備IDが重複しました"
            );
            id
        } else {
            uid
        };
        let mut data = ZERO.to_vec();
        data.extend(id);
        data.extend(fname(&item.id)?);
        data.extend([0; 4]);
        data.extend((durability as f32).to_le_bytes());
        data.extend([0; 4]);
        if item.class == Class::Tool {
            data.extend([0; 4]);
            data.extend(fname("None")?);
            data.extend([0; 4]);
        } else {
            ensure!(item.class == Class::Gear, "未対応の装備です");
        }
        if uid == ZERO {
            let version = inv
                .equipment_version(d, catalog, item.class)
                .context("同じ種類の装備形式を確認できません")?;
            self.new.extend(row(&data, version));
        } else {
            let rec = inv.items.get(&uid).context("変更元の装備がありません")?;
            update_raw(&mut self.patches, &rec.raw, &data)?;
        }
        Ok(id)
    }
}

impl Inventory {
    fn edit(
        &self,
        d: &[u8],
        catalog: &Catalog,
        mode: Mode,
        changes: &Changes,
    ) -> Result<(Vec<u8>, Vec<Verify>)> {
        self.edit_fields(d, catalog, mode, changes, None)
    }
    fn edit_fields(
        &self,
        d: &[u8],
        catalog: &Catalog,
        mode: Mode,
        changes: &Changes,
        set_target: Option<&str>,
    ) -> Result<(Vec<u8>, Vec<Verify>)> {
        let mut checked = 0;
        for field in self.settings(d, catalog, mode, set_target) {
            if let Some(v) = changes.get(&field.key) {
                let limit = field.key.rsplit_once('/').and_then(|(slot, kind)| {
                    let item =
                        catalog.get(&changes.get(&format!("{slot}/item"))?.to_ascii_lowercase())?;
                    match kind {
                        "count" => Some(i64::from(item.limit())),
                        "wear" => Some(i64::from(item.durability)),
                        _ => None,
                    }
                });
                field.check_with_limit(v, limit)?;
                checked += 1;
            }
        }
        ensure!(checked == changes.len(), "未対応の所持品操作です");
        let moves = match changes.get(swap::FIELD) {
            Some(v) => self.moves(v)?,
            None => HashMap::new(),
        };
        self.check_moves(d, catalog, mode, &moves, changes)?;
        let mut checks = Vec::new();
        let mut equipment = Equipment::default();
        let mut batch = Patches::default();
        for bag in self.bags.values() {
            let start = batch.delta;
            let mut size = bag.slots.len();
            let mut keys = HashMap::<String, usize>::new();
            let mut new_keys = Vec::new();
            for index in 0..bag.cap {
                if let Some(from) = moves.get(&(bag.target.key.clone(), index)) {
                    let moved =
                        self.write_move(d, &mut batch, bag, index, from, &mut checks, &mut size)?;
                    if bag.target.kind == Kind::Key
                        && let Some(id) = moved
                    {
                        *keys.entry(id.to_ascii_lowercase()).or_default() += 1;
                    }
                    continue;
                }
                let key = format!("{}/{}", bag.target.key, index);
                let new = changes.get(&format!("{key}/item"));
                let amount = changes
                    .get(&format!("{key}/count"))
                    .map(|s| s.parse::<u32>())
                    .transpose()?;
                let durability = changes
                    .get(&format!("{key}/wear"))
                    .map(|s| s.parse::<u32>())
                    .transpose()?;
                let old = bag.slots.get(&index);
                let from = old.map_or(EMPTY, |s| s.id.as_str());
                let id = new.map_or(from, String::as_str);
                let replace = !id.eq_ignore_ascii_case(from);
                if bag.target.kind == Kind::Key && id != EMPTY {
                    let lower = id.to_ascii_lowercase();
                    *keys.entry(lower.clone()).or_default() += 1;
                    if replace {
                        new_keys.push(lower);
                    }
                }
                if new.is_none() && amount.is_none() && durability.is_none() {
                    continue;
                }
                let count = amount.unwrap_or_else(|| {
                    if id == EMPTY {
                        0
                    } else if replace {
                        1
                    } else {
                        old.map_or(0, |s| s.count)
                    }
                });
                let mut uid = old.map_or(ZERO, |s| s.dynamic);
                if count == 0 {
                    ensure!(
                        durability.is_none() && (!replace || id == EMPTY),
                        "品物と数量の指定が矛盾しています"
                    );
                    let old = old.context("既に空き枠です")?;
                    if uid != ZERO {
                        let rec = self
                            .items
                            .get(&uid)
                            .context("削除する装備の参照がありません")?;
                        ensure!(
                            self.refs.get(&uid) == Some(&1),
                            "共有中の装備は削除できません"
                        );
                        equipment.removed += 1;
                        equipment.patches.replace(rec.row.clone(), Vec::new());
                    }
                    batch.replace(old.row.clone(), Vec::new());
                    size -= 1;
                    checks.push(Verify {
                        bag: bag.target.key.clone(),
                        slot: index,
                        id: EMPTY.into(),
                        count,
                        uid,
                        wear: None,
                    });
                    continue;
                }
                let item = catalog
                    .get(&id.to_ascii_lowercase())
                    .context("数量に対応する品物を選択してください")?;
                ensure!(
                    item.enabled(mode) && count <= item.limit(),
                    "{} の数量は 1〜{} の範囲です",
                    item.label,
                    item.limit()
                );
                let mut expected = durability;
                if replace {
                    if item.class != Class::Stack {
                        let value = durability.unwrap_or(item.durability);
                        uid = equipment.set(d, self, catalog, item, uid, value)?;
                        expected = Some(value);
                    } else {
                        ensure!(
                            uid == ZERO && durability.is_none(),
                            "装備の参照を空にできません"
                        );
                    }
                    let mut data = index.to_le_bytes().to_vec();
                    data.extend(count.to_le_bytes());
                    data.extend(fname(id)?);
                    data.extend(ZERO);
                    data.extend(uid);
                    if let Some(slot) = old {
                        let mut suffix = d[slot.suffix.clone()].to_vec();
                        // Keep slot restrictions, clear the previous food spoilage timer.
                        let end = suffix.len();
                        suffix[end - 8..end - 4].fill(0);
                        data.extend(suffix);
                        update_raw(&mut batch, &slot.raw, &data)?;
                    } else {
                        let version = self
                            .version
                            .clone()
                            .context("収納枠のバージョンを確認できません")?;
                        if bag.target.kind == Kind::Armor {
                            data.extend([4, 0, 0, 0, 3, 4, 10, 13, 1, 0, 0, 0, item.subtype]);
                            data.extend([0; 12]);
                        } else {
                            data.extend([0; 20]);
                        }
                        let pos = bag
                            .slots
                            .range(index..)
                            .next()
                            .map_or(bag.list.inner.body.end, |(_, s)| s.row.start);
                        batch.replace(pos..pos, row(&data, &d[version]));
                        size += 1;
                    }
                } else {
                    let slot = old.context("空き枠です")?;
                    if amount.is_some() {
                        let pos = slot.raw.body.start + 8;
                        batch.replace(pos..pos + 4, count.to_le_bytes().to_vec());
                    }
                    if let Some(v) = durability {
                        ensure!(
                            v <= item.durability && uid != ZERO,
                            "装備の耐久が範囲外です"
                        );
                        let pos = self
                            .items
                            .get(&uid)
                            .context("装備の情報がありません")?
                            .tail
                            .start
                            + 4;
                        equipment
                            .patches
                            .replace(pos..pos + 4, (v as f32).to_le_bytes().to_vec());
                    }
                }
                checks.push(Verify {
                    bag: bag.target.key.clone(),
                    slot: index,
                    id: id.into(),
                    count,
                    uid,
                    wear: expected,
                });
            }
            ensure!(
                new_keys.iter().all(|id| keys[id] == 1),
                "同じ大事なものを複数所持できません"
            );
            ensure!(size <= bag.cap as usize, "収納先の枠が足りません");
            bag.list.resize(&mut batch, start, size)?;
        }
        batch.resize(&self.containers, batch.delta)?;
        // Both arrays share the same world property. Apply their lengths once.
        if !equipment.new.is_empty() {
            let end = self.dynamic.inner.body.end;
            equipment.patches.replace(end..end, equipment.new);
        }
        let dynamic = equipment
            .patches
            .section(d, self.dynamic.inner.body.clone())?;
        let start = batch.delta;
        if dynamic != d[self.dynamic.inner.body.clone()] {
            batch.replace(self.dynamic.inner.body.clone(), dynamic);
        }
        self.dynamic.resize(
            &mut batch,
            start,
            self.dynamic.count + equipment.ids.len() - equipment.removed,
        )?;
        batch.resize(&self.world, batch.delta)?;
        Ok((batch.finish(d)?, checks))
    }
}

pub(super) struct Exchange {
    pub take: Option<(String, u32)>,
    pub give: (String, u32),
    pub display: bool,
}

// Use the same verified slot editor as manual changes. The caller only writes
// the matching record flags after this complete transaction has succeeded.
pub(super) fn exchange(
    w: &World,
    player: usize,
    g: &Game,
    exchanges: &[Exchange],
    updates: &mut Updates,
) -> Result<()> {
    let d = w.setting_read(updates, Path::new(files::LEVEL))?;
    let inv = Inventory::read(w, player, updates, &d)?;
    let bag = inv.bags.get("bag").context("報酬の受取先がありません")?;
    let catalog = catalog::read(g)?;
    let mut slots = (0..bag.cap)
        .map(|index| {
            bag.slots
                .get(&index)
                .map_or((EMPTY, 0), |s| (s.id.as_str(), s.count))
        })
        .collect::<Vec<_>>();
    let available = (0..bag.cap)
        .map(|i| inv.can_add(bag, i))
        .collect::<Vec<_>>();
    let before = slots.clone();
    for request in exchanges {
        for (taking, (id, qty)) in request
            .take
            .iter()
            .map(|p| (true, p))
            .chain([(false, &request.give)])
        {
            let item = catalog
                .get(&id.to_ascii_lowercase())
                .context("本体で品物を確認できません")?;
            ensure!(
                item.class == Class::Stack
                    && item.enabled(Mode::Normal)
                    && if taking {
                        item.category == 8
                    } else if request.display {
                        matches!(
                            (item.category, item.subtype),
                            (1, 12)
                                | (2, 16)
                                | (5, 23 | 24 | 28 | 29 | 59)
                                | (6, 35..=38 | 40 | 42 | 44 | 60 | 61)
                                | (7, 33)
                                | (8, 50 | 52)
                                | (12, 63)
                        )
                    } else {
                        matches!(item.category, 2 | 6)
                    }
                    && (1..=item.limit()).contains(qty),
                "未対応の依頼品・報酬です　{id}"
            );
            for slot in bag.slots.values().filter(|s| s.id.eq_ignore_ascii_case(id)) {
                ensure!(
                    inv.valid(&d, Kind::Backpack, slot, item)
                        && (1..=item.limit()).contains(&slot.count),
                    "{} の収納形式・数量を確認できません",
                    item.label
                );
            }
            let mut left = *qty;
            for (_, slot) in slots
                .iter_mut()
                .enumerate()
                .filter(|(i, s)| available[*i] && s.0.eq_ignore_ascii_case(id))
            {
                if taking {
                    let amount = slot.1.min(left);
                    left -= amount;
                    slot.1 -= amount;
                    if slot.1 == 0 {
                        slot.0 = EMPTY;
                    }
                } else {
                    let amount = (item.limit() - slot.1).min(left);
                    left -= amount;
                    slot.1 += amount;
                }
                if left == 0 {
                    break;
                }
            }
            ensure!(
                !taking || left == 0,
                "バッグに {} が {} 個不足しています",
                item.label,
                left
            );
            if left > 0 {
                let (_, slot) = slots
                    .iter_mut()
                    .enumerate()
                    .find(|(i, s)| available[*i] && s.0 == EMPTY)
                    .context("報酬を受け取るにはバッグに空きが必要です")?;
                *slot = (&item.id, left);
            }
        }
    }
    let mut changes = Changes::new();
    for (index, ((old, count), (id, qty))) in before.into_iter().zip(slots).enumerate() {
        if old != id {
            changes.insert(format!("bag/{index}/item"), id.to_owned());
        }
        if count != qty || old != id {
            changes.insert(format!("bag/{index}/count"), qty.to_string());
        }
    }
    ensure!(!changes.is_empty(), "報酬の増減を確認できません");
    let (after, checks) = inv.edit(&d, &catalog, Mode::Normal, &changes)?;
    drop(d);
    verify_and_write(w, player, updates, inv, after, checks, &catalog)
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let path = Path::new(files::LEVEL);
    let d = w.setting_read(updates, path)?;
    let inv = Inventory::read(w, player, updates, &d)?;
    let catalog = catalog::read(g)?;
    let (after, checks) = if changes.keys().any(|k| k.starts_with("capacity/")) {
        capacity::apply(&inv, &d, &catalog, mode, changes)?
    } else {
        inv.edit(&d, &catalog, mode, changes)?
    };
    drop(d);
    verify_and_write(w, player, updates, inv, after, checks, &catalog)
}

// Index two-byte prefixes once per operation. Match full GUIDs even
// inside opaque modules, without scanning the level once per deletion.
pub(super) fn no_references(removed: &HashSet<Guid>) -> impl Fn(&[u8]) -> bool + '_ {
    let mut prefixes = vec![false; 1 << 16];
    for uid in removed {
        prefixes[u16::from_le_bytes([uid[0], uid[1]]) as usize] = true;
    }
    move |bytes| {
        !bytes
            .windows(16)
            .any(|b| prefixes[u16::from_le_bytes([b[0], b[1]]) as usize] && removed.contains(b))
    }
}

fn verify_and_write(
    w: &World,
    player: usize,
    updates: &mut Updates,
    inv: Inventory,
    after: Vec<u8>,
    checks: Vec<Verify>,
    catalog: &Catalog,
) -> Result<()> {
    let path = Path::new(files::LEVEL);
    let checked = Inventory::read(w, player, updates, &after)?;
    // The game refuses a whole world whose individual items name an item
    // its table lacks (InvalidDynamicItemStaticId, 0x1432D1A80): no write
    // may add one.
    let before: HashSet<&str> = unknown_items(&inv, catalog).into_iter().collect();
    if let Some(id) = unknown_items(&checked, catalog)
        .into_iter()
        .find(|id| !before.contains(id))
    {
        anyhow::bail!("本体のアイテム表にない ID {id} の個別アイテムができるため書き込みません");
    }
    ensure!(
        checked.bags.keys().eq(inv.bags.keys()),
        "収納先の再読み込み結果が一致しません"
    );
    for test in &checks {
        test.check(&checked, &after)?;
    }
    let removed = checks
        .iter()
        .filter(|c| c.count == 0 && c.uid != ZERO)
        .map(|c| c.uid)
        .collect::<HashSet<_>>();
    if !removed.is_empty() {
        // Unknown references in other structures must not become dangling IDs.
        let clean = no_references(&removed);
        ensure!(clean(&after), "削除対象を参照するワールド情報があります");
        let files = w.files.as_ref().context("ワールドがありません")?;
        let local = Path::new("LocalData.sav");
        for p in files
            .players()
            .chain(files.dimensions())
            .chain(files.contains(local).then_some(local))
        {
            ensure!(
                clean(&w.setting_read(updates, p)?),
                "プレイヤー・次元・ローカルデータから参照中の装備は削除できません"
            );
        }
    }
    w.setting_write(updates, path, &after)
}
