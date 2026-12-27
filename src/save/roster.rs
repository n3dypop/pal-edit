//! Join player, container, worker and character IDs before enabling edits.
use super::{
    IV, Location, Pal, Stats, editable,
    gvas::{self, Fields, Guid, Tag},
};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";
const ZERO: Guid = [0; 16];

#[derive(Clone)]
pub(super) struct Profile {
    pub source: String,
    pub user: Guid,
    pub instance: Guid,
    pub party: Guid,
    pub storage: Guid,
    /// The player's item containers, by what they hold.
    pub bags: Vec<(&'static str, Guid)>,
}

/// The item containers a player save names, with what each holds.
const BAGS: [(&str, &str); 6] = [
    ("CommonContainerId", "バッグ"),
    ("EssentialContainerId", "大事なもの"),
    ("PlayerEquipArmorContainerId", "防具・装飾品"),
    ("WeaponLoadOutContainerId", "装備"),
    ("FoodEquipContainerId", "エサぶくろ"),
    ("DropSlotContainerId", "一時枠"),
];

impl Profile {
    pub fn read(d: &[u8]) -> Result<Self> {
        let top = gvas::open(d, "/Script/Pal.PalWorldPlayerSaveGame")?;
        let save = top
            .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
            .fields(d)?;
        let user = save.guid(d, "PlayerUId")?;
        let key = save
            .get("IndividualId", "StructProperty:PalInstanceID")?
            .fields(d)?;
        ensure!(
            user != ZERO && user == key.guid(d, "PlayerUId")?,
            "プレイヤーの識別子が一致しません"
        );
        let mut bags = Vec::new();
        if let Some(t) =
            save.optional("InventoryInfo", "StructProperty:PalPlayerDataInventoryInfo")?
        {
            let inv = t.fields(d)?;
            for (key, label) in BAGS {
                if inv.map.contains_key(key) {
                    let id = inv.container(d, key)?;
                    if id != ZERO {
                        bags.push((label, id));
                    }
                }
            }
        }
        Ok(Self {
            source: String::new(),
            user,
            instance: key.guid(d, "InstanceId")?,
            party: save.container(d, "OtomoCharacterContainerId")?,
            storage: save.container(d, "PalStorageContainerId")?,
            bags,
        })
    }
}

pub(super) struct Layout {
    pub row: std::ops::Range<usize>,
    pub iid: std::ops::Range<usize>,
    pub uid: Guid,
    pub fields: Fields,
    pub parameter: Tag,
    pub raw: Option<Tag>,
}

pub(super) struct Parsed {
    pub players: Vec<String>,
    pub revision: u32,
    pub writable: bool,
    pub containers: HashMap<Guid, (Location, Option<Guid>)>,
    pub bases: HashMap<usize, Guid>,
    /// Where each camp stands, in world centimetres.
    pub places: HashMap<usize, [f64; 3]>,
    /// Each guild's base camp level, which sets how many Pals a camp holds.
    pub camp_levels: HashMap<Guid, usize>,
    pub routes: super::duplicate::Routes,
    pub occupied: HashSet<Guid>,
    pub locker: Option<HashMap<Guid, Guid>>,
    pub modded: bool,
    pub pals: Vec<Pal>,
    pub layouts: Vec<Layout>,
    pub world: Tag,
    pub characters: Tag,
    /// Containers a player save names that Level.sav lacks, by player:
    /// the game makes them anew and empty (RepairSaveData 0x142FDE070).
    pub missing: Vec<(usize, String)>,
    /// Each player's level (0 when the save gives none).
    pub player_levels: Vec<u8>,
}

struct Links {
    slots: HashMap<(Guid, u32), Guid>,
    caps: HashMap<Guid, u32>,
    locations: HashMap<Guid, (Location, Option<Guid>)>,
    bases: HashMap<usize, Guid>,
    places: HashMap<usize, [f64; 3]>,
    ambiguous: HashSet<Guid>,
    players: HashMap<Guid, Guid>,
    containers: HashSet<Guid>,
}

impl Links {
    fn read(d: &[u8], world: &Fields, profiles: &[Profile]) -> Result<Self> {
        let (count, mut r) = world.get("CharacterContainerSaveData", MAP)?.map(d)?;
        let mut containers = HashSet::new();
        let mut caps = HashMap::new();
        let mut slots = HashMap::new();
        let mut seen = HashSet::new();
        let mut ambiguous = HashSet::new();
        for _ in 0..count {
            let id = r.fields()?.guid(d, "ID")?;
            let value = r.fields()?;
            ensure!(
                id != ZERO && containers.insert(id),
                "個体コンテナの識別子が重複しています"
            );
            if value.flag("bReferenceSlot")? {
                continue;
            }
            let array = value.optional("Slots", "ArrayProperty:StructProperty")?;
            if array.is_none() && !value.map.contains_key("SlotNum") {
                continue;
            }
            let cap = value.integer(d, "SlotNum")?;
            caps.insert(id, cap);
            let Some(array) = array else {
                continue;
            };
            let (n, mut items) = array
                .reader(d)
                .struct_array("Slots", "StructProperty:PalCharacterSlotSaveData")?;
            for _ in 0..n {
                let slot = items.fields()?;
                let index = slot.integer(d, "SlotIndex")?;
                let mut data = slot.raw(d)?;
                data.take(16)?;
                let instance: Guid = data.take(16)?.try_into()?;
                ensure!(
                    index < cap && slots.insert((id, index), instance).is_none(),
                    "個体スロットが重複または範囲外です"
                );
                if !seen.insert(instance) {
                    ambiguous.insert(instance);
                }
            }
            items.done()?;
        }
        r.done()?;

        let mut locations = HashMap::new();
        for profile in profiles {
            for (id, location) in [
                (profile.party, Location::Party),
                (profile.storage, Location::Box),
            ] {
                ensure!(
                    id != ZERO
                        && locations
                            .insert(id, (location, Some(profile.user)))
                            .is_none(),
                    "所有者コンテナが重複しています　{}",
                    profile.source
                );
            }
        }

        let mut bases = HashMap::new();
        let mut places = HashMap::new();
        if let Some(camps) = world.optional("BaseCampSaveData", MAP)? {
            let (count, mut r) = camps.map(d)?;
            let mut ids = HashSet::new();
            for number in 1..=count {
                let key: Guid = r.take(16)?.try_into()?;
                ensure!(
                    key != ZERO && ids.insert(key),
                    "拠点の識別子が重複しています"
                );
                let base = r.fields()?;
                ensure!(base.raw(d)?.take(16)? == key, "拠点の識別子が一致しません");
                // The camp's transform follows its name and state: a
                // rotation of four doubles, then the location's three.
                let mut header = base.raw(d)?;
                header.take(16)?;
                if header.string().is_ok()
                    && let Ok(tail) = header.take(201)
                    && header.done().is_ok()
                {
                    let xyz: [f64; 3] = std::array::from_fn(|k| {
                        f64::from_le_bytes(tail[33 + 8 * k..41 + 8 * k].try_into().unwrap())
                    });
                    if xyz.iter().all(|v| v.is_finite() && v.abs() <= 2_000_000.) {
                        places.insert(number, xyz);
                    }
                }
                let worker = base
                    .get(
                        "WorkerDirector",
                        "StructProperty:PalBaseCampSaveData_WorkerDirector",
                    )?
                    .fields(d)?;
                // Recognise only the known worker record layout. Older or new
                // layouts remain visible as unclassified, read-only entries.
                let raw = worker.get("RawData", RAW)?;
                if raw.body.len() != 122 {
                    continue;
                }
                let mut data = raw.raw(d)?;
                ensure!(data.take(16)? == key, "拠点と作業員の識別子が一致しません");
                data.take(82)?;
                let id: Guid = data.take(16)?.try_into()?;
                if containers.contains(&id) {
                    // The serialized title can change length (including UTF-16).
                    // Only resolve ownership for the known trailer layout.
                    let mut header = base.raw(d)?;
                    header.take(16)?;
                    if header.string().is_ok()
                        && let Ok(tail) = header.take(201)
                        && header.done().is_ok()
                    {
                        bases.insert(number, tail[85..101].try_into()?);
                    }
                    ensure!(
                        locations
                            .insert(id, (Location::Camp(number), None))
                            .is_none(),
                        "拠点コンテナが重複しています"
                    );
                }
            }
            r.done()?;
        }

        Ok(Self {
            slots,
            bases,
            places,
            caps,
            locations,
            ambiguous,
            players: HashMap::new(),
            containers,
        })
    }

    fn resolve(&self, d: &[u8], f: &Fields, instance: Guid) -> Result<(Location, u32)> {
        let Some(slot) = f.optional("SlotId", "StructProperty:PalCharacterSlotId")? else {
            return Ok((Location::Other, 0));
        };
        let slot = slot.fields(d)?;
        let container = slot.container(d, "ContainerId")?;
        let index = slot.integer(d, "SlotIndex")?;
        let number = index.checked_add(1).context("個体スロットが範囲外です")?;
        if let Some(&(location, owner)) = self.locations.get(&container)
            && !self.ambiguous.contains(&instance)
            && self.slots.get(&(container, index)) == Some(&instance)
            && (owner.is_none()
                || owner
                    == f.optional("OwnerPlayerUId", "StructProperty:Guid")?
                        .map(|t| t.value(d))
                        .transpose()?)
        {
            return Ok((location, number));
        }
        Ok((Location::Other, number))
    }
}

/// The saved status bars. A value the game would not store is left out.
pub(super) fn vitals(d: &[u8], f: &Fields) -> super::Vitals {
    let hp = f
        .optional("Hp", "StructProperty:FixedPoint64")
        .ok()
        .flatten()
        .and_then(|t| t.fields(d).ok())
        .and_then(|hp| hp.get("Value", "Int64Property").ok()?.value(d).ok())
        .map(i64::from_le_bytes)
        .filter(|v| (0..=1_000_000_000_000).contains(v));
    let float = |key: &str| -> Option<f32> {
        let t = f.optional(key, "FloatProperty").ok()?;
        match t {
            Some(t) => t.value(d).ok().map(f32::from_le_bytes),
            // The game omits a full sanity value.
            None if key == "SanityValue" => Some(100.),
            None => None,
        }
        .filter(|v| v.is_finite() && *v >= 0. && *v <= 100_000.)
    };
    super::Vitals {
        hp,
        stomach: float("FullStomach").map(|v| v as u32),
        sanity: float("SanityValue").map(|v| v as u32),
    }
}

pub(super) fn stats(d: &[u8], f: &Fields) -> Result<Stats> {
    let byte = |key| -> Result<Option<u8>> {
        f.optional(key, "ByteProperty:None")?
            .map(|t| Ok(t.value::<1>(d)?[0]))
            .transpose()
    };
    let list = |key, ty| -> Result<Vec<String>> {
        let Some(tag) = f.optional(key, ty)? else {
            return Ok(Vec::new());
        };
        let mut r = tag.reader(d);
        let count = r.count(4096)?;
        let names = (0..count).map(|_| r.string()).collect::<Result<_>>()?;
        r.done()?;
        Ok(names)
    };
    Ok(Stats {
        training: super::Training::read(d, f)?,
        iv: [byte(IV[0])?, byte(IV[1])?, byte(IV[2])?],
        level: byte("Level")?,
        exp: f
            .optional("Exp", "Int64Property")?
            .map(|t| t.value(d).map(i64::from_le_bytes))
            .transpose()?,
        passives: list("PassiveSkillList", "ArrayProperty:NameProperty")?,
        learned: list("MasteredWaza", "ArrayProperty:EnumProperty")?,
        equipped: list("EquipWaza", "ArrayProperty:EnumProperty")?,
    })
}

/// Each player's containers that Level.sav does not hold. An unreadable item
/// map leaves only the character containers checked.
fn missing_containers(
    d: &[u8],
    world: &Fields,
    profiles: &[Profile],
    characters: &HashSet<Guid>,
) -> Vec<(usize, String)> {
    let items: Option<HashSet<Guid>> = (|| -> Result<HashSet<Guid>> {
        let mut out = HashSet::new();
        let (n, mut r) = world.get("ItemContainerSaveData", MAP)?.map(d)?;
        for _ in 0..n {
            out.insert(r.fields()?.guid(d, "ID")?);
            r.fields()?;
        }
        Ok(out)
    })()
    .ok();
    let mut out = Vec::new();
    for (i, p) in profiles.iter().enumerate() {
        for (id, label) in [(p.party, "手持ち"), (p.storage, "パルボックス")] {
            if !characters.contains(&id) {
                out.push((i, label.to_owned()));
            }
        }
        if let Some(items) = &items {
            for (label, id) in &p.bags {
                if !items.contains(id) {
                    out.push((i, (*label).to_owned()));
                }
            }
        }
    }
    out
}

pub(super) fn parse(d: &[u8], profiles: &[Profile], mermaid: bool) -> Result<Parsed> {
    let mut top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
    let revision = top.integer(d, "Revision")?;
    let modded = top.flag("bSavedUsingMod")?;
    let writable = mermaid && editable(top.integer(d, "Version")?, revision);
    let mut world = top
        .get("worldSaveData", "StructProperty:PalWorldSaveData")?
        .fields(d)?;
    let mut links = Links::read(d, &world, profiles)?;
    let missing = missing_containers(d, &world, profiles, &links.containers);
    let (count, mut r) = world.get("CharacterSaveParameterMap", MAP)?.map(d)?;
    let mut instances = HashSet::new();
    let mut entries = Vec::new();
    let mut players: Vec<_> = (1..=profiles.len())
        .map(|i| format!("プレイヤー {i}"))
        .collect();
    let mut player_levels = vec![0u8; profiles.len()];

    for _ in 0..count {
        let start = r.offset();
        let key = r.fields()?;
        let instance = key.guid(d, "InstanceId")?;
        ensure!(
            instance != ZERO && instances.insert(instance),
            "個体の識別子が空または重複しています"
        );
        let mut value = r.fields()?;
        let mut raw = value.raw(d)?;
        let mut inner = raw.fields()?;
        let fields = inner
            .get(
                "SaveParameter",
                "StructProperty:PalIndividualCharacterSaveParameter",
            )?
            .fields(d)?;
        if fields.flag("IsPlayer")? {
            let uid = key.guid(d, "PlayerUId")?;
            if let Some(i) = profiles.iter().position(|p| p.user == uid)
                && let Some(name) = fields.optional("NickName", "StrProperty")?
                && let label = name.text(d)?
                && !label.is_empty()
            {
                players[i] = label;
            }
            if let Some(i) = profiles.iter().position(|p| p.user == uid)
                && let Some(t) = fields.optional("Level", "ByteProperty:None")?
            {
                player_levels[i] = t
                    .value::<1>(d)
                    .context("プレイヤーのレベルを確認できません")?[0];
            }
            ensure!(
                links.players.insert(uid, instance).is_none(),
                "重複したプレイヤーがいます"
            );
            continue;
        }
        let (location, slot) = links.resolve(d, &fields, instance)?;
        let player = if matches!(location, Location::Party | Location::Box) {
            let owner = fields.guid(d, "OwnerPlayerUId")?;
            Some(
                profiles
                    .iter()
                    .position(|p| p.user == owner)
                    .context("所有者が不明です")?,
            )
        } else {
            None
        };
        let text = |key, ty| -> Result<Option<String>> {
            Ok(fields
                .optional(key, ty)?
                .map(|t| t.text(d))
                .transpose()?
                .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("None")))
        };
        let on_expedition = super::expedition::assigned(d, &fields);
        let pal = Pal {
            id: fields.get("CharacterID", "NameProperty")?.text(d)?,
            rare: fields.flag("IsRarePal")?,
            on_expedition,
            imported: fields.flag("bImportedCharacter")?,
            npc: text("UniqueNPCID", "NameProperty")?,
            skin: text("SkinName", "NameProperty")?,
            location,
            player,
            slot,
            instance,
            editable: writable && location != Location::Other && !on_expedition,
            stats: stats(d, &fields)?,
            vitals: vitals(d, &fields),
        };
        let layout = Layout {
            row: start..r.offset(),
            iid: key.get("InstanceId", "StructProperty:Guid")?.body.clone(),
            uid: key.guid(d, "PlayerUId")?,
            fields,
            parameter: inner
                .map
                .remove("SaveParameter")
                .context("個体情報がありません")?,
            raw: Some(
                value
                    .map
                    .remove("RawData")
                    .context("個体データがありません")?,
            ),
        };
        entries.push((pal, layout));
    }
    r.done()?;
    for p in profiles {
        ensure!(
            links.players.get(&p.user) == Some(&p.instance),
            "プレイヤーとワールドの個体情報が一致しません　{}",
            p.source
        );
    }

    entries.sort_by_key(|(p, _)| (p.location, p.player, p.slot, p.instance));
    let (pals, layouts) = entries.into_iter().unzip();
    // Older worlds may have no locker. An unreadable index prevents edits to
    // dimension storage without preventing access to the ordinary roster.
    let locker = locker_index(d, &world).ok();
    let camp_levels = super::guild_transfer::Guild::groups(d, &world)
        .map(|v| v.into_iter().map(|g| (g.id, g.level)).collect())
        .unwrap_or_default();
    let mut routes = super::duplicate::Routes::read(d, &world).unwrap_or_default();
    // Guild parsing can disable transfers, but it does not invalidate
    // slot counts or positions that were independently verified.
    routes.caps = links.caps;
    routes.slots = links.slots;
    Ok(Parsed {
        missing,
        player_levels,
        containers: links.locations,
        bases: links.bases,
        places: links.places,
        camp_levels,
        routes,
        writable,
        occupied: instances,
        locker,
        players,
        revision,
        modded,
        pals,
        layouts,
        world: top
            .map
            .remove("worldSaveData")
            .context("ワールド情報がありません")?,
        characters: world
            .map
            .remove("CharacterSaveParameterMap")
            .context("個体一覧がありません")?,
    })
}

fn locker_index(d: &[u8], world: &Fields) -> Result<HashMap<Guid, Guid>> {
    let (count, mut r) = world
        .get(
            "InLockerCharacterInstanceIDArray",
            "SetProperty:StructProperty",
        )?
        .map(d)?;
    let mut index = HashMap::with_capacity(count);
    for _ in 0..count {
        let f = r.fields()?;
        let id = f.guid(d, "InstanceId")?;
        ensure!(
            id != ZERO && index.insert(id, f.guid(d, "PlayerUId")?).is_none(),
            "ロッカー内のIDが重複または空です"
        );
    }
    r.done()?;
    Ok(index)
}
