//! The model owns its concrete, container and local work IDs. The transform
//! and both ends of the support link move together.
#[path = "empty_box.rs"]
mod empty_box;
#[path = "relocation.rs"]
mod relocation;
use super::super::edit::text_value;
use super::*;
pub(super) use relocation::Target;
pub use relocation::{Floor, FloorObject, FloorPlan, FloorTile};
use std::sync::Arc;

const CONNECTOR: &str = "StructProperty:PalMapObjectConnectorSaveData";
const MODULE: &str = "EPalMapObjectConcreteModelModuleType::";

pub(super) struct Part<'a> {
    pub no: usize,
    pub name: &'a str,
    pub title: &'a str,
    pub model: &'a Fields,
    pub object: &'a Fields,
    pub concrete: &'a Fields,
    pub kinds: &'a HashSet<String>,
    pub id: Guid,
    pub base: Guid,
    pub user: Guid,
    pub work: Option<(Guid, &'a Job)>,
    pub store: Option<Guid>,
}

pub(super) fn farm(name: &str) -> bool {
    name.starts_with("FarmBlockV2_") || matches!(name, "Farm_SkillFruits" | "AncientFarmBlock")
}

// Only the observed unlocked, guild-accessible chest configuration. A
// password, private access policy or an unrecognized extension stays put.
pub(super) fn known_module(name: &str, key: &str, bytes: &[u8]) -> bool {
    match key.strip_prefix(MODULE) {
        Some("PasswordLock") => bytes == [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Some("GuildSecurity") => bytes == [2, 0, 0, 0, 2, 3, 0, 0, 0, 0],
        Some("ProductionSupplySource") => bytes == [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Some("Workee") => bytes.get(16..) == Some(&[0; 4][..]),
        Some("ItemContainer") if name == "Farm_SkillFruits" => bytes.len() == 76,
        Some("ItemContainer") => bytes
            .get(16..)
            .is_some_and(|flags| flags == [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0]),
        _ => false,
    }
}

// A farm job stores *local* work bounds, not a second world transform.
// An unknown box or an absolute position would require a separate update.
fn local_work(d: &[u8], name: &str, offset: usize) -> bool {
    let [x, y, z]: [f64; 3] = match name {
        "Farm_SkillFruits" | "FarmBlockV2_wheet" => [350., 350., 12.],
        "FarmBlockV2_Berries" => [250., 250., 12.],
        "AncientFarmBlock" => [180., 160., 30.],
        _ => return false,
    };
    let expected = [
        0.,
        0.,
        z,
        0.,
        0.,
        0.,
        1.,
        0.,
        0.,
        0.,
        x,
        y,
        z,
        (x * x + y * y + z * z).sqrt(),
    ];
    d[offset..offset + 112]
        .as_chunks::<8>()
        .0
        .iter()
        .zip(expected)
        .all(|(&v, w)| (f64::from_le_bytes(v) - w).abs() < 1e-6)
}

pub(super) struct Sign {
    user: Guid,
    raw: usize,
    bytes: usize,
    outer: usize,
    inner: usize,
    size: usize,
}
impl Sign {
    pub(super) fn patch(&self, patch: &mut Patches, value: &str) -> Result<()> {
        ensure!(
            !value.contains(['<', '>']) && (value.is_empty() || !value.trim().is_empty()),
            "看板には < と > を含む文字列や、空白だけの文字列は使えません"
        );
        let mut text = if value.is_empty() {
            vec![0; 4]
        } else {
            text_value(value)
        };
        text.extend(if value.is_empty() { ZERO } else { self.user });
        // Four-byte array size, concrete & model IDs, reserved word, text &
        // writer ID, reserved word. Preserve all other data.
        let start = self.raw + 40;
        let end = self.raw + self.bytes - 4;
        let delta = text.len() as isize - (end - start) as isize;
        patch.replace(start..end, text);
        patch.length(self.raw, self.bytes - 4, delta)?;
        patch.length(self.inner, self.bytes, delta)?;
        patch.length(self.outer, self.size, delta)
    }
}

pub(super) fn sign(d: &[u8], part: &Part<'_>, out: &mut Vec<Entry>) -> Result<()> {
    let raw = part.concrete.get("RawData", RAW)?;
    if raw.body.len() < 64 || !part.kinds.is_empty() {
        return Ok(());
    }
    let mut r = raw.raw(d)?;
    r.take(32)?;
    if r.take(4)? != [0; 4] {
        return Ok(());
    }
    let value = r.string()?;
    if raw.body.end - r.offset() != 20
        || r.take(16)? != if value.is_empty() { ZERO } else { part.user }
        || r.take(4)? != [0; 4]
    {
        return Ok(());
    }
    let ancestor = part.object.get(
        "ConcreteModel",
        "StructProperty:PalMapObjectConcreteModelSaveData",
    )?;
    out.push(Entry {
        field: Field::Sign(Box::new(Sign {
            user: part.user,
            raw: raw.body.start,
            bytes: raw.body.len(),
            inner: raw.size_offset,
            outer: ancestor.size_offset,
            size: ancestor.body.len(),
        })),
        setting: Setting {
            category: None,
            section: "看板".into(),
            key: format!("sign/{}", part.no),
            name: part.title.into(),
            detail: "本文と記入者を同期。空欄で消去。タグ不可、UTF-16 で 24 単位まで".into(),
            value,
            control: Control::Text(24),
        },
    });
    Ok(())
}

pub(super) fn resize(d: &[u8], batch: &mut Patches) -> Result<()> {
    resize_with_containers(d, batch, 0)
}
fn resize_with_containers(d: &[u8], batch: &mut Patches, storage_delta: isize) -> Result<()> {
    let top = gvas::open(d, "/Script/Pal.PalWorldSaveGame")?;
    let world = top.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
    let fields = world.fields(d)?;
    let objects = fields.get("MapObjectSaveData", "ArrayProperty:StructProperty")?;
    let (_, inner) = objects
        .reader(d)
        .array_tag("MapObjectSaveData", "StructProperty:PalMapObjectSaveData")?;
    batch.resize(world, batch.delta)?;
    for tag in [objects, &inner] {
        batch.resize(tag, batch.delta - storage_delta)?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Mapping {
    pub(super) area: relocation::Area,
    bounds: HashMap<Guid, ([f64; 3], f64)>,
    jobs: HashMap<Guid, Guid>,
    repeated: HashSet<Guid>,
    supports: HashMap<Guid, (Guid, usize, Guid)>,
    candidates: Vec<Candidate>,
}

struct Candidate {
    template_ok: bool,
    no: usize,
    kind: String,
    title: String,
    base: Guid,
    parent: Guid,
    value: String,
    location: String,
    place: Place,
}

#[derive(Clone)]
pub(super) struct Place {
    id: Guid,
    concrete: Guid,
    store: Option<Guid>,
    job: Option<Guid>,
    transform: usize,
    link: usize,
    reverse: usize,
    chest: Option<empty_box::EmptyBox>,
}

// Completed pieces with only the model, concrete ID and reserved word.
// Do not infer that any similar payload is safe: camp expansions, buffs,
// terminals and player beds can also have a short concrete record.
fn standalone(kind: &str) -> bool {
    matches!(
        kind,
        "Spa2"
            | "Ancient_Spa"
            | "MedicalPalBed_05"
            | "Ancient_MedicalPalBed"
            | "MedicalPalBed_04"
            | "Sofa02_Stone"
            | "TableDresser01_Stone"
            | "RepairBench"
            | "OperatingTable"
            | "CharacterRankUp"
            | "SkinChange"
            | "BuildableGoddessStatue"
    )
}

fn triple(b: &[u8]) -> [f64; 3] {
    std::array::from_fn(|i| f64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()))
}

impl Mapping {
    pub(super) fn camp(&mut self, d: &[u8], f: &Fields, id: Guid, guild: Guid) -> Result<()> {
        let mut header = f.raw(d)?;
        header.take(16)?;
        header.string()?;
        let tail = header.take(201)?;
        if header.done().is_err() || tail[85..101] != guild {
            return Ok(());
        }
        let center = triple(&tail[33..57]);
        let radius = f64::from(real(tail, 81));
        if (1.0..=100_000.).contains(&radius) && center.iter().all(|v| v.is_finite()) {
            self.bounds.insert(id, (center, radius));
        }
        let Some(tag) = f.optional(
            "WorkCollection",
            "StructProperty:PalBaseCampSaveData_WorkCollection",
        )?
        else {
            return Ok(());
        };
        let mut r = tag.fields(d)?.raw(d)?;
        if r.take(16)? != id {
            return Ok(());
        }
        let n = r.count(100_000)?;
        let list = r.take(n * 16)?;
        if r.take(4)? != [0; 4] || r.done().is_err() {
            return Ok(());
        }
        for key in list.as_chunks::<16>().0 {
            // The same job can be repeated within a camp. Its single
            // Progress record is still unambiguous, but never move the
            // equipment in that case.
            self.jobs
                .entry(*key)
                .and_modify(|v| {
                    self.repeated.insert(*key);
                    if *v != id {
                        *v = ZERO;
                    }
                })
                .or_insert(id);
        }
        Ok(())
    }

    pub(super) fn owns_job(&self, id: Guid, camp: Guid) -> bool {
        self.jobs.get(&id) == Some(&camp)
    }

    pub(super) fn register(&mut self, d: &[u8], part: &Part<'_>) -> Result<()> {
        let Some(&(center, radius)) = self.bounds.get(&part.base) else {
            return Ok(());
        };
        let Some(links) = part.model.optional("Connector", CONNECTOR)? else {
            return Ok(());
        };
        let frame = links.fields(d)?;
        let tag = frame.get("RawData", RAW)?;
        if tag.body.len() < 17 {
            return Ok(());
        }
        let mut input = tag.raw(d)?;
        let link = input.offset();
        let level = integer(d, link);
        input.take(4)?;
        if input.take(1)? != [0xfe] {
            return Ok(());
        }
        let count = input.count(4096)?;
        let at = part.model.get("RawData", RAW)?.body.start + 4;
        let m = &d[at..at + 261];
        if m[152..200] != [0; 48]
            || part
                .model
                .get("EffectMap", "MapProperty:EnumProperty:StructProperty")?
                .body
                .len()
                != 8
        {
            return Ok(());
        }
        if support(part.name) {
            if m[16..32] == ZERO {
                self.area.tile(part, level, count, links, tag)?;
            }
            // Socket FE is a list of attachments, followed by unrelated
            // structural sockets. Only patch the exact matching pair.
            for _ in 0..count {
                let pos = input.offset();
                let child: Guid = input.take(16)?.try_into()?;
                if input.take(1)? == [0xfe] {
                    self.supports
                        .entry(child)
                        .and_modify(|v| v.0 = ZERO)
                        .or_insert((part.id, pos, part.base));
                }
            }
            return Ok(());
        }
        // A single symmetric FE link with zero secondary sockets. Stacked,
        // wall-bearing, free-standing and multi-anchor pieces are excluded.
        if count != 1 || !matches!(level, -1 | 1) || tag.body.len() != 34 || m[16..32] == ZERO {
            return Ok(());
        }
        let parent: Guid = input.take(16)?.try_into()?;
        if parent == ZERO || input.take(5)? != [0xfe, 0, 0, 0, 0] {
            return Ok(());
        }
        let own = part.concrete.get("RawData", RAW)?;
        if own.body.len() < 40 {
            return Ok(());
        }
        let mut payload = own.raw(d)?;
        if payload.take(16)? != &m[16..32]
            || payload.take(16)? != part.id
            || payload.take(4)? != [0; 4]
        {
            return Ok(());
        }
        let allowed = match part.name {
            "Signboard" | "WallSignboard" => {
                let text = payload.string()?;
                part.kinds.is_empty()
                    && own.body.end - payload.offset() == 20
                    && payload.take(16)? == if text.is_empty() { ZERO } else { part.user }
                    && payload.take(4)? == [0; 4]
            }
            kind if standalone(kind) => part.kinds.is_empty() && own.body.len() == 40,
            "EnergyStorage_Electric" => part.kinds.is_empty() && own.body.len() == 48,
            "ItemChest_03" | "ItemChest_04" => {
                part.store.is_some()
                    && part.has(&[
                        "ItemContainer",
                        "PasswordLock",
                        "ProductionSupplySource",
                        "GuildSecurity",
                    ])
                    && own.body.len() == 60
            }
            name if farm(name) => {
                let Some((id, job)) = part.work else {
                    return Ok(());
                };
                let modules_ok = if name == "Farm_SkillFruits" {
                    part.store.is_some() && part.has(&["ItemContainer", "Workee"])
                } else {
                    part.has(&["Workee"])
                };
                payload.string()?;
                let stage = payload.take(1)?[0];
                modules_ok
                    && job.movable
                    && local_work(d, name, job.local_bounds)
                    && !self.repeated.contains(&id)
                    && own.body.end - payload.offset() == 24
                    && if job.active {
                        matches!(stage, 2 | 4 | 5) && job.step == format!("{name}_{stage}")
                    } else {
                        stage == 3 || (name == "Farm_SkillFruits" && matches!(stage, 1 | 4))
                    }
            }
            _ => false,
        };
        if !allowed {
            return Ok(());
        }
        let axis = triple(&m[72..96]);
        let angle = f64::from_le_bytes(m[96..104].try_into()?);
        let norm = axis.iter().map(|x| x * x).sum::<f64>() + angle * angle;
        let [x, y, z] = triple(&m[104..128]);
        if !(0.9999..=1.0001).contains(&norm)
            || ![x, y, z].iter().all(|v| v.is_finite())
            || triple(&m[128..152]) != [1.; 3]
            || (x - center[0]).hypot(y - center[1]) > radius
        {
            return Ok(());
        }
        // The value denotes the physical site, never the occupying model.
        let value = format!(
            "{:016x}{:016x}{:016x}",
            x.to_bits(),
            y.to_bits(),
            z.to_bits()
        );
        let location = format!("#{}　X {x:.0}　Y {y:.0}　Z {z:.0}", part.no);
        let mut candidate = Candidate {
            no: part.no,
            template_ok: false,
            kind: part.name.to_string(),
            title: part.title.to_string(),
            base: part.base,
            parent,
            value,
            location,
            place: Place {
                id: part.id,
                concrete: m[16..32].try_into()?,
                store: part.store,
                job: part.work.map(|(id, _)| id),
                transform: at + 72,
                link,
                reverse: 0,
                chest: None,
            },
        };
        candidate.template_ok =
            Target::template(d, part.object, &candidate.place, part.name).is_ok();
        self.candidates.push(candidate);
        Ok(())
    }

    pub(super) fn resolve(
        self,
        d: &[u8],
        world: &Fields,
        guild: Guid,
        out: &mut Vec<Entry>,
    ) -> Result<()> {
        let mut stores = self
            .candidates
            .iter()
            .filter_map(|entry| entry.place.store)
            .map(|id| (id, false))
            .collect::<HashMap<_, _>>();
        let mut empty = HashMap::new();
        if !stores.is_empty() {
            let (n, mut r) = world.get("ItemContainerSaveData", MAP)?.map(d)?;
            let mut seen = HashSet::new();
            for _ in 0..n {
                let start = r.offset();
                let key = r.fields()?;
                let id = key.guid(d, "ID")?;
                let value = r.fields()?;
                if let Some(valid) = stores.get_mut(&id) {
                    let owner = value
                        .get("BelongInfo", "StructProperty:PalItemContainerBelongInfo")?
                        .fields(d)?
                        .guid(d, "GroupId")?;
                    *valid = id != ZERO
                        && seen.insert(id)
                        && (owner == ZERO || owner == guild)
                        && value.integer(d, "SlotNum")? > 0;
                    if *valid
                        && let Ok(storage) =
                            empty_box::EmptyBox::read(d, &key, &value, start..r.offset())
                    {
                        empty.insert(id, storage);
                    }
                }
            }
            r.done()?;
        }
        let mut sets = std::collections::BTreeMap::<(Guid, String), Vec<Candidate>>::new();
        let area = Arc::new(self.area);
        for mut entry in self.candidates {
            let Some(&(support, pos, base)) = self.supports.get(&entry.place.id) else {
                continue;
            };
            if support != entry.parent
                || base != entry.base
                || entry
                    .place
                    .store
                    .is_some_and(|s| stores.get(&s) != Some(&true))
            {
                continue;
            }
            entry.place.reverse = pos;
            entry.place.chest = entry
                .place
                .store
                .and_then(|id| empty.get(&id))
                .filter(|chest| chest.supports(&entry.kind))
                .cloned();
            area.offer(&entry, self.bounds[&entry.base], out);
            sets.entry((base, entry.kind.clone()))
                .or_default()
                .push(entry);
        }
        let mut rows = Vec::new();
        for (_, group) in sets {
            if group.len() < 2 {
                continue;
            }
            let mut seen = HashSet::new();
            if group.iter().any(|e| !seen.insert(&e.value)) {
                continue;
            }
            let options = Arc::new(
                group
                    .iter()
                    .map(|e| (e.value.clone(), e.location.clone()))
                    .collect(),
            );
            for entry in group {
                rows.push((entry.no,Entry{
                    setting:Setting{ category: None,
                        section:"配置交換".into(),key:format!("swap/{}",entry.no),
                        name:format!("{}　位置",entry.title),
                        detail:"同じ拠点・種類の設備と位置・向き・接続先を交換。収納内容や個別設定は設備と一緒に移動します。".into(),
                        value:entry.value,control:Control::Choice(Arc::clone(&options)),
                    },
                    field:Field::Place(Box::new(entry.place))
                }));
            }
        }
        rows.sort_by_key(|r| r.0);
        out.extend(rows.into_iter().map(|(_, entry)| entry));
        Ok(())
    }
}

impl Part<'_> {
    fn has(&self, expected: &[&str]) -> bool {
        self.kinds.len() == expected.len()
            && self.kinds.iter().all(|key| {
                key.strip_prefix(MODULE)
                    .is_some_and(|s| expected.contains(&s))
            })
    }
}

fn support(name: &str) -> bool {
    matches!(
        name,
        "Glass_roof"
            | "Metal_Roof"
            | "Ancient_roof"
            | "Metal_Foundation"
            | "Ancient_foundation"
            | "Metal_wall"
            | "Glass_wall"
            | "Ancient_wall"
    )
}

impl Place {
    fn references(&self) -> impl Iterator<Item = (Guid, usize)> {
        // Model is present in Model, ConcreteModel and parent Connector.
        // The job stores the model twice and the concrete ID once.
        let has_job = usize::from(self.job.is_some());
        [(self.id, 3 + 2 * has_job), (self.concrete, 2 + has_job)]
            .into_iter()
            .chain(self.store.map(|id| (id, 2)))
            .chain(self.job.map(|id| (id, 3)))
    }
}

pub(super) fn exchange(
    d: &[u8],
    batch: &mut Patches,
    records: &[Entry],
    changes: &Changes,
    expected: &mut HashMap<String, String>,
) -> Result<()> {
    let mut positions = HashMap::new();
    let mut refs = HashMap::new();
    for entry in records {
        if let Field::Place(p) = &entry.field {
            positions
                .entry(&entry.setting.value)
                .and_modify(|v| *v = None)
                .or_insert(Some((&entry.setting, p)));
        }
    }
    for entry in records {
        let Field::Place(a) = &entry.field else {
            continue;
        };
        let origin = &entry.setting;
        let Some(value) = changes.get(&origin.key) else {
            continue;
        };
        if expected.contains_key(&origin.key) {
            continue;
        }
        let (target, b) = positions
            .get(value)
            .copied()
            .flatten()
            .context("交換先の座標が重複または不明です")?;
        ensure!(
            matches!(positions.get(&origin.value), Some(Some(_)))
                && origin.key != target.key
                && !expected.contains_key(&target.key)
                && changes
                    .get(&target.key)
                    .is_none_or(|other| *other == origin.value),
            "配置交換が競合しています。同じ建築物を 2 回以上指定できません"
        );
        target.check(&origin.value)?;
        expected.insert(origin.key.clone(), target.value.clone());
        expected.insert(target.key.clone(), origin.value.clone());
        for (id, n) in a.references().chain(b.references()) {
            ensure!(
                id != ZERO && refs.insert(id, n).is_none(),
                "設備または関連データの ID が重複しています"
            );
        }
        for (from, to, len) in [
            (a.transform, b.transform, 80),
            (a.link, b.link, 30),
            (a.reverse, b.reverse, 16),
        ] {
            batch.replace(from..from + len, d[to..to + len].to_vec());
            batch.replace(to..to + len, d[from..from + len].to_vec());
        }
    }
    relocation::plan(d, batch, records, changes, expected, &mut refs)?;
    verify_refs(d, refs)
}

fn verify_refs(d: &[u8], mut refs: HashMap<Guid, usize>) -> Result<()> {
    if !refs.is_empty() {
        // One scan over the full level guards against extra references in
        // unparsed modules (including live work, shared storage or mod data).
        let mut prefixes = vec![false; 65536];
        for id in refs.keys() {
            prefixes[u16::from_le_bytes([id[0], id[1]]) as usize] = true;
        }
        for id in d.array_windows::<16>() {
            if prefixes[u16::from_le_bytes([id[0], id[1]]) as usize]
                && let Some(count) = refs.get_mut(id)
            {
                *count = count
                    .checked_sub(1)
                    .context("設備や支持材に追加の参照があるため配置変更を中止しました")?;
            }
        }
        ensure!(
            refs.values().all(|&v| v == 0),
            "設備に不足する参照があります"
        );
    }
    Ok(())
}
