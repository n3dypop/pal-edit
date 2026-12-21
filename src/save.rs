//! Read a local world and export a separately verified copy.
#[path = "save/atlas.rs"]
pub mod atlas;
#[path = "save/codec.rs"]
mod codec;
#[path = "save/condition.rs"]
mod condition;
#[path = "save/duplicate.rs"]
mod duplicate;
#[path = "save/edit.rs"]
mod edit;
#[path = "save/egg.rs"]
mod egg;
#[path = "save/events.rs"]
mod events;
#[path = "save/expedition.rs"]
mod expedition;
#[path = "save/exploration.rs"]
mod exploration;
pub use exploration::camp_workers;
#[path = "save/files.rs"]
mod files;
#[path = "save/food_buffs.rs"]
mod food_buffs;
#[path = "save/guild_transfer.rs"]
mod guild_transfer;
#[path = "save/gvas.rs"]
mod gvas;
#[path = "save/inventory.rs"]
mod inventory;
pub(crate) use inventory::item_ids;
pub use inventory::{ItemSetPlan, ItemStack, RESERVED_NOTE, check_item_stacks, read_item_stacks};
#[path = "save/options.rs"]
mod options;
#[path = "save/player.rs"]
mod player;
pub use player::tables::{outfit_items, relic_skill};
/// A player's total experience at the start of each level (index 1 on),
/// from the game's current table.
pub fn player_xp(game: &crate::gate::Game) -> anyhow::Result<Vec<i64>> {
    player::tables::experience(game)
}
#[path = "save/quest_xp.rs"]
mod quest_xp;
#[path = "save/roster.rs"]
mod roster;
#[path = "save/settings.rs"]
pub mod settings;
#[path = "save/storage.rs"]
mod storage;
#[path = "save/structures.rs"]
pub mod structures;
#[path = "save/transfer.rs"]
pub mod transfer;
#[path = "save/transform.rs"]
pub mod transform;
pub use edit::HpCaps;
pub use files::backup;
pub use files::{global_file, set_global_file};
pub(crate) use player::tables::QuestCache;
pub use storage::Storage;
#[path = "save/training.rs"]
mod training;
pub use training::{
    FEMALE, HEALTHS, HUNGERS, MALE, MAX_NAME, RANK_UP, Training, WORK_COUNT, WORK_IDS,
    friendship_range,
};

use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const SUPPORTED_REVISION: u32 = 106683;
const IV: [&str; 3] = ["Talent_HP", "Talent_Shot", "Talent_Defense"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Location {
    Party,
    Box,
    Camp(usize),
    Other,
    Dimension,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub training: Training,
    pub iv: [Option<u8>; 3],
    pub level: Option<u8>,
    pub exp: Option<i64>,
    pub passives: Vec<String>,
    pub learned: Vec<String>,
    pub equipped: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Pal {
    pub id: String,
    pub rare: bool,
    pub on_expedition: bool,
    pub imported: bool,
    pub npc: Option<String>,
    pub skin: Option<String>,
    pub location: Location,
    pub slot: u32,
    /// Index of the verified party or storage owner in this world.
    pub player: Option<usize>,
    pub editable: bool,
    pub stats: Stats,
    /// Current HP, fullness and sanity as last saved. Shown only.
    pub vitals: Vitals,
    instance: gvas::Guid,
}

/// The status bars of the game's pal screen, as stored in the save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vitals {
    /// Thousandths of an HP point (FixedPoint64).
    pub hp: Option<i64>,
    /// Fullness and sanity, rounded down.
    pub stomach: Option<u32>,
    pub sanity: Option<u32>,
}

/// EPalBaseCampWorkerSickType after NoneSick, in the enum's order.
pub const SICKNESSES: [&str; 8] = [
    "Cold",
    "Sprain",
    "Bulimia",
    "GastricUlcer",
    "Fracture",
    "Weakness",
    "DepressionSprain",
    "DisturbingElement",
];

impl Pal {
    /// Lucky Pals share the boss ID prefix. The slot widget gives
    /// IsRarePal priority, so the two presentation categories are disjoint.
    pub fn boss(&self) -> bool {
        !self.rare
            && self
                .id
                .get(..5)
                .is_some_and(|p| p.eq_ignore_ascii_case("BOSS_"))
    }

    /// Stable choice key in save byte order. Verify the owner and current
    /// location again when applying a selection.
    pub fn selection_id(&self) -> String {
        format!("{:032x}", u128::from_be_bytes(self.instance))
    }
    /// The key the settings screen gives this pal's rows.
    pub fn setting_id(&self) -> String {
        format!("{:032x}", u128::from_le_bytes(self.instance))
    }
}

pub struct World {
    pub title: Option<String>,
    pub players: Vec<String>,
    pub pals: Vec<Pal>,
    pub revision: u32,
    pub modded: bool,
    /// Each player's level, for the game's level cap on partners.
    pub player_levels: Vec<u8>,
    files: Option<files::Snapshot>,
    index: storage::Index,
    profiles: Vec<roster::Profile>,
    copies: Vec<usize>,
    plan_cache: structures::PlanCache,
}

impl World {
    fn title(files: &files::Snapshot) -> Result<String> {
        let data = codec::decode(&files.read(Path::new("LevelMeta.sav"))?)?;
        let top = gvas::open(&data, "/Script/Pal.PalWorldBaseInfoSaveGame")?;
        let info = top
            .get("SaveData", "StructProperty:PalWorldBaseInfoSaveData")?
            .fields(&data)?;
        info.get("WorldName", "StrProperty")?.text(&data)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        Self::from_snapshot(files::Snapshot::scan(dir)?)
    }
    fn from_snapshot(files: files::Snapshot) -> Result<Self> {
        let mut profiles = Vec::new();
        for path in files.players() {
            let data =
                codec::decode(&files.read(path)?).context("プレイヤーの展開に失敗しました")?;
            profiles.push(roster::Profile::read(&data).context("プレイヤーの解析に失敗しました")?);
        }
        let packed = files.read(Path::new("Level.sav"))?;
        let data = codec::decode(&packed).context("Level.sav の展開に失敗しました")?;
        let parsed = roster::parse(&data, &profiles, &packed[8..12] == b"PlM1")
            .context("Level.sav の解析に失敗しました")?;
        let index = storage::Index::from_parsed(&parsed);
        Ok(Self {
            title: Self::title(&files).ok().filter(|t| !t.is_empty()),
            players: parsed.players,
            pals: parsed.pals,
            revision: parsed.revision,
            modded: parsed.modded,
            player_levels: parsed.player_levels,
            files: Some(files),
            profiles,
            copies: vec![],
            plan_cache: Default::default(),
            index,
        })
    }

    pub(crate) fn export(
        &self,
        dest: &Path,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
    ) -> Result<()> {
        let (updates, global) = self.prepare(edits, caps)?;
        let account = self.index.account.as_ref();
        let data = global
            .as_deref()
            .or_else(|| account?.pending.as_ref().map(|b| b.as_slice()));
        files::export(self.files.as_ref(), account.zip(data), dest, &updates)
    }
    /// The opened files' sizes on disk, by full path.
    pub fn file_sizes(&self) -> std::collections::HashMap<PathBuf, u64> {
        self.files
            .as_ref()
            .map(files::Snapshot::sizes)
            .unwrap_or_default()
    }
    /// While `run` overwrites the opened files, a note in the world folder
    /// names the backup, so a save cut short is found when it is opened.
    pub(crate) fn while_saving<T>(
        &self,
        backup: &Path,
        run: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let note = self
            .files
            .as_ref()
            .context("ワールドがありません")?
            .dir()
            .join(files::SAVING);
        std::fs::write(&note, backup.display().to_string())?;
        let result = run();
        std::fs::remove_file(&note)?;
        result
    }
    /// Writes the edits over the opened files. Returns the files replaced.
    pub(crate) fn overwrite(
        &self,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
    ) -> Result<Vec<PathBuf>> {
        let (updates, global) = self.prepare(edits, caps)?;
        let account = self.index.account.as_ref();
        let data = global
            .as_deref()
            .or_else(|| account?.pending.as_ref().map(|b| b.as_slice()));
        files::overwrite(self.files.as_ref(), account.zip(data), &updates)
    }
    pub fn pending(&self) -> bool {
        self.pending_files().next().is_some()
    }
    pub fn pending_files(&self) -> impl Iterator<Item = &Path> {
        self.files
            .iter()
            .flat_map(|s| s.pending.keys().map(|p| p.as_path()))
            .chain(
                self.index
                    .account
                    .iter()
                    .filter_map(|a| a.pending.as_ref().map(|_| Path::new(files::GLOBAL))),
            )
    }
    fn prepare(
        &self,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
    ) -> Result<(settings::Updates, Option<Vec<u8>>)> {
        ensure!(
            self.files.is_some() || !edits.is_empty() || self.pending(),
            "変更がありません"
        );
        let mut updates = BTreeMap::new();
        let mut global = None;
        let normal = edits
            .range(..self.index.normal)
            .map(|(&i, st)| (i, st.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut copies = Vec::new();
        for i in self.original_count()..self.pals.len() {
            let mut p = self.pals[i].clone();
            p.stats = edits.get(&i).context("複製の編集内容がありません")?.clone();
            storage::lower_hp(&mut p, caps.get(&i));
            copies.push((self.origin(i), p));
        }
        let mut count = normal.len() + copies.len();
        let mut locker = None;
        let level_additions = copies.iter().any(|(_, p)| p.location != Location::Global);
        if !normal.is_empty() || (edits.is_empty() && !self.pending()) || level_additions {
            let level = Path::new(files::LEVEL);
            let packed = self
                .files
                .as_ref()
                .context("ワールドがありません")?
                .read(level)?;
            let before = codec::decode(&packed)?;
            let mut expected = roster::parse(&before, &self.profiles, &packed[8..12] == b"PlM1")?;
            ensure!(
                self.pals.get(..self.index.normal) == Some(&expected.pals[..]),
                "読込後に個体一覧が変更されています。開き直してください"
            );
            let mut batch =
                edit::modifications(&before, &expected.pals, &expected.layouts, &normal, caps)?;
            let stat_delta = batch.delta;
            for (index, stats) in normal {
                expected.pals[index].stats = stats;
                storage::lower_hp(&mut expected.pals[index], caps.get(&index));
            }
            if level_additions {
                self.additions(&before, &mut expected, &mut batch, &copies, stat_delta)?;
            } else {
                batch.resize(&expected.characters, stat_delta)?;
            }
            batch.resize(&expected.world, batch.delta)?;
            let after = batch.finish(&before)?;
            let output = codec::encode(&packed, &before, &after)?;
            drop(before);
            let data = codec::decode(&output)?;
            ensure!(data == after, "保存後の再展開結果が一致しません");
            let checked = roster::parse(&data, &self.profiles, true)?;
            ensure!(
                checked.pals == expected.pals
                    && checked.revision == expected.revision
                    && checked.modded == expected.modded
                    && checked.locker == expected.locker
                    && checked.routes.same_members(&expected.routes),
                "保存後の個体・所属・編集内容が一致しません"
            );
            ensure!(
                checked.missing.iter().all(|m| expected.missing.contains(m)),
                "保存後にプレイヤーの収納先がなくなります"
            );
            locker = checked.locker;
            updates.insert(level.to_owned(), output);
        }
        for storage in self.stores() {
            let local = edits
                .range(storage.range.clone())
                .map(|(&i, st)| (i - storage.range.start, st.clone()))
                .collect::<BTreeMap<_, _>>();
            let additions = copies
                .iter()
                .filter(|(i, _)| storage.range.contains(i))
                .map(|(i, p)| (i - storage.range.start, p))
                .collect::<Vec<_>>();
            ensure!(
                additions.len() == storage.added,
                "複製先の保管枠が不一致です"
            );
            if local.is_empty() && additions.is_empty() {
                continue;
            }
            count += local.len();
            let local_caps = caps
                .range(storage.range.clone())
                .map(|(&i, &c)| (i - storage.range.start, c))
                .collect();
            let data =
                self.storage_output(storage, &local, &local_caps, &additions, locker.as_ref())?;
            if let Some(path) = &storage.path {
                updates.insert(path.clone(), data);
            } else {
                global = Some(data);
            }
        }
        ensure!(count == edits.len(), "変更する個体の保管場所が不明です");
        Ok((updates, global))
    }
}
