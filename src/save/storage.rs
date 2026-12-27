//! Personal dimension files are part of the world snapshot. The account
//! archive is separate and may contain copies of IDs that exist in a world.
use super::{
    Location, Pal, Stats, World, codec, edit, files,
    gvas::{self, Guid, Tag},
    roster::{self, Layout},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

const ARRAY: &str = "SaveParameterArray";
const ZERO: Guid = [0; 16];

#[derive(Clone)]
pub struct Storage {
    pub location: Location,
    pub player: Option<usize>,
    pub capacity: usize,
    pub(super) added: usize,
    pub(super) vacant: Vec<u32>,
    pub locked: usize,
    pub writable: bool,
    pub problem: Option<String>,
    pub(super) range: Range<usize>,
    pub(super) path: Option<PathBuf>,
}

impl Storage {
    pub fn count(&self) -> usize {
        self.range.len() + self.added
    }
    /// World-relative file for a dimension store. Global storage is tracked by the account.
    pub fn relative_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    pub fn matches_path(&self, path: &Path) -> bool {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .zip(path.file_name())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

#[derive(Clone, Default)]
pub(super) struct Index {
    pub normal: usize,
    pub containers: HashMap<Guid, (Location, Option<Guid>)>,
    pub bases: HashMap<usize, Guid>,
    pub places: HashMap<usize, [f64; 3]>,
    pub camp_levels: HashMap<Guid, usize>,
    pub writable: bool,
    pub locker: Option<HashMap<Guid, Guid>>,
    pub active: HashSet<Guid>,
    pub missing: Vec<(usize, String)>,
    pub account: Option<files::Account>,
    pub(super) stores: Vec<Storage>,
    pub(super) routes: super::duplicate::Routes,
    duplicates: HashSet<Guid>,
}

impl Index {
    pub fn from_parsed(parsed: &roster::Parsed) -> Self {
        Self {
            routes: parsed.routes.clone(),
            normal: parsed.pals.len(),
            containers: parsed.containers.clone(),
            bases: parsed.bases.clone(),
            places: parsed.places.clone(),
            camp_levels: parsed.camp_levels.clone(),
            writable: parsed.writable,
            locker: parsed.locker.clone(),
            active: parsed.occupied.clone(),
            missing: parsed.missing.clone(),
            ..Self::default()
        }
    }
}

pub(super) struct Sheet {
    pub pals: Vec<Pal>,
    pub layouts: Vec<Layout>,
    pub empty: BTreeMap<u32, Range<usize>>,
    pub inner: Tag,
    pub outer: Tag,
    pub capacity: usize,
}

fn profile_key(id: &Guid) -> String {
    id.as_chunks::<4>()
        .0
        .iter()
        .map(|b| format!("{:08X}", u32::from_le_bytes(*b)))
        .collect()
}

impl World {
    pub fn stores(&self) -> &[Storage] {
        &self.index.stores
    }
    pub fn storage(&self, loc: Location, player: usize) -> Option<&Storage> {
        self.stores()
            .iter()
            .filter(|store| store.location == loc && store.player.is_none_or(|v| player == v))
            .min_by_key(|store| store.player.is_none())
    }
    /// The slots the game gives the container at `loc` of `player`, as
    /// saved (its SlotNum): empty boxes and pages included. None when the
    /// container is unknown or unreadable.
    pub fn slot_count(&self, loc: Location, player: usize) -> Option<usize> {
        let caps = &self.index.routes.caps;
        let cap = |id: &Guid| caps.get(id).map(|&c| c as usize);
        let count = match loc {
            Location::Party => cap(&self.profiles.get(player)?.party),
            Location::Box => cap(&self.profiles.get(player)?.storage),
            Location::Camp(_) => self
                .index
                .containers
                .iter()
                .find(|(_, (at, _))| *at == loc)
                .and_then(|(id, _)| cap(id)),
            Location::Dimension | Location::Global => self
                .storage(loc, player)
                .filter(|s| s.problem.is_none())
                .map(|s| s.capacity),
            Location::Other => None,
        };
        count.filter(|&n| (1..=100_000).contains(&n))
    }

    /// Where camp `n` stands, in world centimetres, if known.
    pub fn camp_numbers(&self) -> impl Iterator<Item = usize> + '_ {
        self.index.bases.keys().copied()
    }
    pub fn camp_place(&self, n: usize) -> Option<[f64; 3]> {
        self.index.places.get(&n).copied()
    }

    /// The base camp level of camp `n`'s guild, if known.
    pub fn camp_level(&self, n: usize) -> Option<usize> {
        self.index
            .camp_levels
            .get(self.index.bases.get(&n)?)
            .copied()
    }

    /// `p`'s slot number, zero-padded to the digits of its container's
    /// last slot, as every slot number in one list lines up.
    pub fn slot_text(&self, p: &Pal) -> String {
        if p.slot == 0 {
            return "–".into();
        }
        let width = self
            .slot_count(p.location, p.player.unwrap_or(0))
            .map_or(2, |n| n.to_string().len());
        format!("{:0width$}", p.slot)
    }

    pub fn global_only(&self) -> bool {
        self.files.is_none()
    }

    /// Level.sav loads its companions. Explicitly opening the account file
    /// does not scan sibling worlds or assume a connection to a particular one.
    pub fn open_with_storage(path: &Path) -> Result<Self> {
        let source = files::GlobalSource::choose(path, files::global_file(), |_, _| None);
        Self::open_with_source(path, source)
    }

    pub fn global_source(&self) -> files::GlobalSource {
        self.files
            .as_ref()
            .map(|s| s.source.clone())
            .unwrap_or_default()
    }

    pub fn global_path(&self) -> Option<&Path> {
        self.index.account.as_ref().map(|a| a.path.as_path())
    }

    pub fn open_with_source(path: &Path, source: files::GlobalSource) -> Result<Self> {
        if path.is_file()
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(files::GLOBAL))
        {
            let mut world = Self {
                title: Some("グローバルパルボックス".into()),
                players: vec![],
                pals: vec![],
                revision: 0,
                modded: false,
                player_levels: vec![],
                files: None,
                profiles: vec![],
                copies: vec![],
                plan_cache: Default::default(),
                index: Index::default(),
            };
            world.attach_global(path)?;
            return Ok(world);
        }
        let dir = if path.is_file() {
            ensure!(
                path.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(files::LEVEL)),
                "Level.sav または GlobalPalStorage.sav を選んでください"
            );
            path.parent().context("ワールドがありません")?
        } else {
            path
        };
        let mut world = Self::open(dir)?;
        world.files.as_mut().unwrap().source = source.clone();
        world.attach_dimensions();
        if let files::GlobalSource::Unresolved(path) = source {
            world.failed(Location::Global, None, None,
                format!("グローバルパルボックスは未選択です。開き直して使用するファイルを選んでください。設定の指定先　{}", path.display()));
        } else if let Some(path) = world.files.as_ref().unwrap().global_path()
            && (source != files::GlobalSource::Nearby || path.try_exists().unwrap_or(true))
            && let Err(err) = world.attach_global(&path)
        {
            world.failed(
                Location::Global,
                None,
                None,
                format!("{}　{err:#}", path.display()),
            );
        }
        Ok(world)
    }

    /// World::open and partial rebuilds can omit companion archives. Check
    /// those files before an operation which depends on a unique individual.
    pub(super) fn event_storage(&self) -> Result<Option<Self>> {
        let files = self.files.as_ref().context("ワールドがありません")?;
        let missing = |location| !self.stores().iter().any(|s| s.location == location);
        let dimension = missing(Location::Dimension) && files.dimensions().next().is_some();
        let global = files
            .global_path()
            .filter(|p| missing(Location::Global) && p.try_exists().unwrap_or(true));
        if !dimension && global.is_none() {
            return Ok(None);
        }
        ensure!(
            self.stores().iter().all(|s| s.problem.is_none()),
            "保管先の照合に失敗しました"
        );
        let mut loaded = self.rebuild(Default::default(), None)?;
        if let Some(path) = global {
            loaded
                .attach_global(&path)
                .context("グローバルパルボックスの重複を確認できません")?;
        }
        Ok(Some(loaded))
    }

    pub(super) fn rebuild(
        &self,
        updates: super::settings::Updates,
        global: Option<Vec<u8>>,
    ) -> Result<Self> {
        let mut next = if let Some(files) = &self.files {
            let mut files = files.clone();
            for (p, b) in updates {
                files.read(&p)?;
                files.pending.insert(p, b.into());
            }
            let mut w = Self::from_snapshot(files)?;
            w.attach_dimensions();
            w
        } else {
            ensure!(updates.is_empty(), "ワールドの更新先がありません");
            Self {
                title: self.title.clone(),
                players: vec![],
                pals: vec![],
                revision: 0,
                modded: false,
                player_levels: vec![],
                files: None,
                profiles: vec![],
                copies: vec![],
                plan_cache: Default::default(),
                index: Index::default(),
            }
        };
        if let Some(mut account) = self.index.account.clone() {
            if let Some(b) = global {
                account.pending = Some(b.into());
            }
            next.attach(&account.read()?, Location::Global, None, None)?;
            next.index.account = Some(account);
        } else {
            ensure!(
                global.is_none(),
                "グローバルパルボックスの更新先がありません"
            );
            if let Some(problem) = self
                .storage(Location::Global, 0)
                .and_then(|s| s.problem.clone())
            {
                next.failed(Location::Global, None, None, problem);
            }
        }
        // A structural operation must materialize pending duplicates before
        // rebuilding from the file set. IDs are stable even if rows reorder.
        if !self.copies.is_empty() {
            let present: std::collections::BTreeSet<_> =
                next.pals.iter().map(|p| next.pal_key(p)).collect();
            ensure!(
                self.pals[self.original_count()..]
                    .iter()
                    .all(|p| present.contains(&self.pal_key(p))),
                "複製の編集内容がありません"
            );
        }
        // No write may lose a player's container: the game would make it
        // anew and empty.
        if let Some((p, label)) = next
            .index
            .missing
            .iter()
            .find(|m| !self.index.missing.contains(m))
        {
            anyhow::bail!(
                "プレイヤー {} の{label}の収納先がなくなるため書き込みません",
                p + 1
            );
        }
        for prev in self.stores().iter().filter(|s| s.problem.is_none()) {
            ensure!(
                next.stores().iter().any(|s| s.location == prev.location
                    && s.player == prev.player
                    && s.problem.is_none()
                    && s.capacity == prev.capacity
                    && s.locked <= prev.locked),
                "保管データの再照合に失敗しました"
            );
        }
        Ok(next)
    }
    fn attach_dimensions(&mut self) {
        let world = self;
        let files = world.files.as_ref().unwrap();
        let paths = files.dimensions().map(Path::to_owned).collect::<Vec<_>>();
        let owners: HashMap<String, usize> = files
            .players()
            .zip(&world.profiles)
            .enumerate()
            .filter_map(|(i, (path, profile))| {
                let owner = profile_key(&profile.user);
                path.file_stem()?
                    .eq_ignore_ascii_case(&owner)
                    .then(|| (owner.to_ascii_lowercase(), i))
            })
            .collect();
        for path in paths {
            let stem = path
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            let key = stem.strip_suffix("_dps").unwrap();
            let owner = owners.get(key).copied();
            let Some(player) = owner else {
                world.failed(
                    Location::Dimension,
                    None,
                    Some(path),
                    "パル次元ストレージの所有者とファイル名を照合できません".into(),
                );
                continue;
            };
            let result = world
                .files
                .as_ref()
                .unwrap()
                .read(&path)
                .and_then(|packed| {
                    world.attach(
                        &packed,
                        Location::Dimension,
                        Some(player),
                        Some(path.clone()),
                    )
                });
            if let Err(err) = result {
                world.failed(
                    Location::Dimension,
                    Some(player),
                    Some(path),
                    format!("{err:#}"),
                );
            }
        }
        // A duplicate across two players' dimension files has no unique owner.
        let mut seen = HashSet::new();
        for pal in &world.pals[world.index.normal..] {
            if !seen.insert(pal.instance) {
                world.index.duplicates.insert(pal.instance);
            }
        }
        for storage in &mut world.index.stores {
            for pal in &mut world.pals[storage.range.clone()] {
                if pal.editable && world.index.duplicates.contains(&pal.instance) {
                    pal.editable = false;
                    storage.locked += 1;
                }
            }
        }
    }

    fn failed(
        &mut self,
        location: Location,
        player: Option<usize>,
        path: Option<PathBuf>,
        why: String,
    ) {
        self.index.stores.push(Storage {
            added: 0,
            vacant: Vec::new(),
            location,
            player,
            capacity: 0,
            range: self.pals.len()..self.pals.len(),
            locked: 0,
            writable: false,
            problem: Some(why),
            path,
        });
    }

    fn attach_global(&mut self, path: &Path) -> Result<()> {
        let (account, packed) = files::Account::open(path)?;
        self.attach(&packed, Location::Global, None, None)?;
        self.index.account = Some(account);
        Ok(())
    }

    fn attach(
        &mut self,
        packed: &[u8],
        location: Location,
        player: Option<usize>,
        path: Option<PathBuf>,
    ) -> Result<()> {
        let d = codec::decode(packed).map_err(super::input_error)?;
        let sheet = self.sheet(
            &d,
            location,
            player,
            &packed[8..12] == b"PlM1",
            self.index.locker.as_ref(),
        )?;
        let start = self.pals.len();
        let locked = sheet.pals.iter().filter(|p| !p.editable).count();
        self.pals.extend(sheet.pals);
        self.index.stores.push(Storage {
            added: 0,
            vacant: sheet.empty.into_keys().collect(),
            location,
            player,
            capacity: sheet.capacity,
            range: start..self.pals.len(),
            locked,
            writable: &packed[8..12] == b"PlM1",
            problem: None,
            path,
        });
        Ok(())
    }

    pub(super) fn sheet(
        &self,
        d: &[u8],
        location: Location,
        player: Option<usize>,
        mermaid: bool,
        locker: Option<&HashMap<Guid, Guid>>,
    ) -> Result<Sheet> {
        let global = location == Location::Global;
        let (class, entry) = if global {
            (
                "/Script/Pal.PalGlobalPalStorageSaveGame",
                "StructProperty:PalGlobalPalStorageSaveParameter",
            )
        } else {
            (
                "/Script/Pal.PalDimensionPalStorageSaveGame",
                "StructProperty:PalDimensionPalStorageSaveParameter",
            )
        };
        let mut top = gvas::open(d, class)?;
        let (capacity, inner) = top
            .get(ARRAY, "ArrayProperty:StructProperty")?
            .reader(d)
            .array_tag(ARRAY, entry)?;
        ensure!(capacity > 0, "保管スロットがありません");
        let outer = top.map.remove(ARRAY).unwrap();
        let mut cursor = inner.reader(d);
        let mut pals = Vec::new();
        let mut layouts = Vec::new();
        let mut seen = HashSet::new();
        let mut duplicates = HashSet::new();
        let mut empty = BTreeMap::new();
        for index in 0..capacity {
            let start = cursor.offset();
            let mut row = cursor.fields()?;
            let key = row
                .get("InstanceId", "StructProperty:PalInstanceID")?
                .fields(d)?;
            let instance = key.guid(d, "InstanceId")?;
            let uid = key.guid(d, "PlayerUId")?;
            let fields = row
                .get(
                    "SaveParameter",
                    "StructProperty:PalIndividualCharacterSaveParameter",
                )?
                .fields(d)?;
            let id = fields.get("CharacterID", "NameProperty")?.text(d)?;
            if id.is_empty() || id.eq_ignore_ascii_case("None") {
                ensure!(
                    instance == ZERO,
                    "保管枠 {} に種別不明のIDがあります",
                    index + 1
                );
                if uid == ZERO {
                    empty.insert((index + 1) as u32, start..cursor.offset());
                }
                continue;
            }
            ensure!(
                !fields.flag("IsPlayer")?,
                "保管枠にプレイヤーが含まれています"
            );
            if !seen.insert(instance) {
                duplicates.insert(instance);
            }
            let name = |key| -> Result<Option<String>> {
                Ok(fields
                    .optional(key, "NameProperty")?
                    .map(|t| t.text(d))
                    .transpose()?
                    .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("None")))
            };
            let linked = if global {
                true
            } else {
                let owner = fields
                    .optional("OwnerPlayerUId", "StructProperty:Guid")?
                    .map(|t| t.value::<16>(d))
                    .transpose()?;
                self.index.writable
                    && owner.is_some()
                    && owner == player.map(|i| self.profiles[i].user)
                    && locker.and_then(|map| map.get(&instance)) == Some(&uid)
                    && !self.index.active.contains(&instance)
                    && !self.index.duplicates.contains(&instance)
            };
            // SlotId inside SaveParameter can refer to a former container.
            // Only the array ordinal is the storage position.
            let on_expedition = super::expedition::assigned(d, &fields);
            pals.push(Pal {
                id,
                rare: fields.flag("IsRarePal")?,
                on_expedition,
                imported: fields.flag("bImportedCharacter")?,
                npc: name("UniqueNPCID")?,
                skin: name("SkinName")?,
                location,
                slot: (index + 1) as u32,
                player,
                instance,
                editable: mermaid && instance != ZERO && linked && !on_expedition,
                stats: roster::stats(d, &fields)
                    .with_context(|| format!("保管枠 {} を読めません", index + 1))?,
                vitals: roster::vitals(d, &fields),
            });
            layouts.push(Layout {
                row: start..cursor.offset(),
                iid: key.get("InstanceId", "StructProperty:Guid")?.body.clone(),
                uid,
                fields,
                parameter: row.map.remove("SaveParameter").unwrap(),
                raw: None,
            });
        }
        cursor.done()?;
        for p in &mut pals {
            if duplicates.contains(&p.instance) {
                p.editable = false;
            }
        }
        Ok(Sheet {
            empty,
            capacity,
            pals,
            layouts,
            inner,
            outer,
        })
    }

    pub(super) fn storage_output(
        &self,
        storage: &Storage,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
        additions: &[(usize, &Pal)],
        updated_locker: Option<&HashMap<Guid, Guid>>,
    ) -> Result<Vec<u8>> {
        let packed = if let Some(path) = &storage.path {
            self.files
                .as_ref()
                .context("ワールドがありません")?
                .read(path)?
        } else {
            self.index
                .account
                .as_ref()
                .context("グローバルパルボックスがありません")?
                .read()?
        };
        let d = codec::decode(&packed)?;
        let parse = |data: &[u8], locker| {
            self.sheet(
                data,
                storage.location,
                storage.player,
                &packed[8..12] == b"PlM1",
                locker,
            )
        };
        let mut sheet = parse(&d, self.index.locker.as_ref())?;
        ensure!(
            self.pals.get(storage.range.clone()) == Some(&sheet.pals[..]),
            "保管データの対応が変わりました。開き直してください"
        );
        let mut batch = edit::modifications(&d, &sheet.pals, &sheet.layouts, edits, caps)?;
        for &(i, new) in additions {
            let target = sheet
                .empty
                .remove(&new.slot)
                .context("複製先の保管枠が空ではありません")?;
            let layout = &sheet.layouts[i];
            let mut changes = edit::Patches::default();
            if let Some(t) = layout
                .fields
                .optional("ItemContainerId", "StructProperty:PalContainerId")?
            {
                let id = t.fields(&d)?;
                changes.replace(
                    id.get("ID", "StructProperty:Guid")?.body.clone(),
                    ZERO.to_vec(),
                );
            }
            if let Some(t) = layout.fields.optional(
                "MapObjectConcreteInstanceIdAssignedToExpedition",
                "StructProperty:Guid",
            )? {
                changes.replace(t.body.clone(), ZERO.to_vec());
            }
            let row = super::duplicate::row(&d, layout, &sheet.pals[i], new, changes)?;
            ensure!(
                batch.delta.saturating_add_unsigned(row.len()) <= super::codec::LIMIT as isize,
                "複製後のデータが大きすぎます"
            );
            batch.replace(target, row);
            sheet.pals.push(new.clone());
        }
        // Array length includes original edits and all replacements, once.
        batch.resize(&sheet.inner, batch.delta)?;
        batch.resize(&sheet.outer, batch.delta)?;
        let after = batch.finish(&d)?;
        for (&index, st) in edits {
            sheet.pals[index].stats = st.clone();
            lower_hp(&mut sheet.pals[index], caps.get(&index));
        }
        drop(sheet.layouts);
        let bytes = codec::encode(&packed, &d, &after)?;
        drop(d);
        let readback = codec::decode(&bytes)?;
        ensure!(readback == after, "保管データの展開結果が一致しません");
        drop(after);
        sheet.pals.sort_by_key(|p| p.slot);
        let checked = parse(&readback, updated_locker.or(self.index.locker.as_ref()))?;
        ensure!(
            checked.capacity == storage.capacity && checked.pals == sheet.pals,
            "保管枠・個体・編集内容の再読み込みが一致しません"
        );
        Ok(bytes)
    }
}

/// The read-back HP of a pal whose max HP an edit lowered.
pub(super) fn lower_hp(p: &mut Pal, cap: Option<&i64>) {
    if let (Some(&cap), Some(hp)) = (cap, p.vitals.hp)
        && hp > cap
    {
        p.vitals.hp = Some(cap);
    }
}
