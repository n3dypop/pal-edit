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
pub(crate) mod expedition;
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
pub use inventory::{
    ItemLimits, ItemSetPlan, ItemStack, RESERVED_NOTE, WITHDRAW_NOTE, check_item_stacks,
    item_limits, read_item_stacks,
};
pub(crate) use inventory::{item_ids, item_order};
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
pub use files::{GlobalSource, check_running, global_file, set_global_file};
pub(crate) use player::tables::{QuestCache, join_characters};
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

/// The game revisions whose worlds can be edited. A world keeps the
/// revision that last wrote it until the game saves it again, and 1.1.1
/// (106792) writes the same format as 1.1.0 (106683).
const REVISIONS: [u32; 2] = [106683, 106792];
/// The `Version` those revisions write.
const FORMAT: u32 = 100;

/// Whether a world last written by this version and revision can be edited.
fn editable(version: u32, revision: u32) -> bool {
    version == FORMAT && REVISIONS.contains(&revision)
}
const IV: [&str; 3] = ["Talent_HP", "Talent_Shot", "Talent_Defense"];

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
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

impl Stats {
    /// Equipped initial moves can be absent from MasteredWaza. A new
    /// assignment must still be learned or already equipped in the save.
    pub(crate) fn permits_equipped(&self, original: &Stats, id: &str) -> bool {
        let has = |set: &[String]| set.iter().any(|v| v.eq_ignore_ascii_case(id));
        has(&self.learned) || (has(&original.equipped) && !has(&original.learned))
    }

    pub(crate) fn known_moves(&self) -> Vec<String> {
        let mut moves = self.learned.clone();
        for id in &self.equipped {
            if !moves.iter().any(|v| v.eq_ignore_ascii_case(id)) {
                moves.push(id.clone());
            }
        }
        moves
    }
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

// A settings preview can retain the previous world while copies are
// staged or undone. Share immutable file buffers, never the preview cache.
impl Clone for World {
    fn clone(&self) -> Self {
        Self {
            title: self.title.clone(),
            players: self.players.clone(),
            pals: self.pals.clone(),
            revision: self.revision,
            modded: self.modded,
            player_levels: self.player_levels.clone(),
            files: self.files.clone(),
            index: self.index.clone(),
            profiles: self.profiles.clone(),
            copies: self.copies.clone(),
            plan_cache: Default::default(),
        }
    }
}

/// Global storage may contain an ID also present in this world. Neither
/// player indices nor slot numbers identify a Pal across a rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PalKey {
    instance: gvas::Guid,
    location: Location,
    owner: Option<gvas::Guid>,
}

fn host_uid(id: &gvas::Guid) -> bool {
    id[..12] == [0; 12] && id[12..] == 1u32.to_le_bytes()
}

impl World {
    // LocalData belongs to the host, independent of the player list order.
    fn is_host(&self, player: usize) -> bool {
        self.profiles.get(player).is_some_and(|p| host_uid(&p.user))
    }

    /// Stable identity for a comparison. The local host UID alone is the
    /// same in unrelated single player saves.
    pub fn player_identity(&self, player: usize) -> Option<([u8; 16], [u8; 16])> {
        let p = self.profiles.get(player)?;
        (p.instance != [0; 16] && p.user != [0; 16]).then_some((p.user, p.instance))
    }
    pub fn missing_containers(&self) -> &[(usize, String)] {
        &self.index.missing
    }
    pub fn pal_key(&self, pal: &Pal) -> PalKey {
        PalKey {
            instance: pal.instance,
            location: pal.location,
            owner: pal.player.map(|i| self.profiles[i].user),
        }
    }

    /// Only for restoring view focus. A mutation must always use find_pal
    /// and stop if it cannot identify its target.
    pub fn focus_after_save(&self, key: PalKey, slot: u32) -> Option<usize> {
        self.find_pal(key).or_else(|| {
            self.pals
                .iter()
                .enumerate()
                .filter(|(_, p)| p.location == key.location && self.pal_key(p).owner == key.owner)
                .min_by_key(|(_, p)| p.slot.abs_diff(slot))
                .map(|(i, _)| i)
        })
    }

    pub fn find_pal(&self, key: PalKey) -> Option<usize> {
        let mut matches = self
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| self.pal_key(p) == key);
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }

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
            let name = path.display().to_string();
            let mut profile = (|| -> Result<_> {
                let data = codec::decode(&files.read(path)?)
                    .map_err(input_error)
                    .context("プレイヤーの展開に失敗しました")?;
                roster::Profile::read(&data)
                    .map_err(input_error)
                    .context("プレイヤーの解析に失敗しました")
            })()
            .with_context(|| name.clone())?;
            profile.source = name;
            profiles.push(profile);
        }
        let packed = files.read(Path::new("Level.sav"))?;
        let data = codec::decode(&packed)
            .map_err(input_error)
            .context("Level.sav の展開に失敗しました")?;
        let parsed = roster::parse(&data, &profiles, &packed[8..12] == b"PlM1")
            .map_err(input_error)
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
    pub(crate) fn export_draft(
        &self,
        dest: &Path,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
    ) -> Result<()> {
        let (updates, global) = self.prepare(edits, caps)?;
        files::export_draft(
            self.files.as_ref(),
            self.index.account.as_ref(),
            global.as_deref(),
            dest,
            &updates,
        )
    }

    /// The opened files' sizes on disk, by full path.
    pub fn file_sizes(&self) -> std::collections::HashMap<PathBuf, u64> {
        self.files
            .as_ref()
            .map(files::Snapshot::sizes)
            .unwrap_or_default()
    }
    /// Resolve the entire write set before acquiring any recovery markers.
    pub(crate) fn overwrite(
        &self,
        edits: &BTreeMap<usize, Stats>,
        caps: &edit::HpCaps,
        backup: &Path,
    ) -> Result<(Vec<PathBuf>, Option<PathBuf>)> {
        let (updates, global) = self.prepare(edits, caps)?;
        let account = self.index.account.as_ref();
        let data = global
            .as_deref()
            .or_else(|| account?.pending.as_ref().map(|b| b.as_slice()));
        files::overwrite(self.files.as_ref(), account.zip(data), &updates, backup)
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
                "読み込み後に個体一覧が変更されています。開き直してください"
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

/// Keep decoder internals out of the save dialog. The local diagnostic
/// contains only the decoder error, without the save or the file path.
fn input_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<std::str::Utf8Error>()
        || error.is::<std::string::FromUtf16Error>()
        || error.is::<oozextract::OozError>()
        || error.is::<zip::result::ZipError>()
        || error.downcast_ref::<std::io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
            ) || e.to_string().contains("checksum")
                || e.to_string().contains("deflate")
        })
    {
        if let Some(dir) = crate::home::sub("Logs")
            && std::fs::create_dir_all(&dir).is_ok()
        {
            let _ = std::fs::write(dir.join("last-decode-error.txt"), format!("{error:#}"));
        }
        return anyhow::anyhow!("データが壊れているか、未対応の形式です");
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_equipment_counts_for_inheritance_without_unlocking_new_moves() {
        let mut before = roster::stats(
            &[],
            &gvas::Fields {
                map: Default::default(),
                terminator: 0,
            },
        )
        .unwrap();
        before.learned = vec!["learned".into()];
        before.equipped = vec!["Initial".into(), "Learned".into()];
        let mut after = before.clone();
        assert_eq!(after.known_moves(), ["learned", "Initial"]);
        assert!(after.permits_equipped(&before, "initial"));
        after.learned.clear();
        assert!(!after.permits_equipped(&before, "learned"));
        assert!(!after.permits_equipped(&before, "new"));
    }

    #[test]
    fn selection_survives_copy_and_reordering_without_changing_a_preview() {
        let profile = |user| roster::Profile {
            source: String::new(),
            user,
            instance: [0; 16],
            party: [0; 16],
            storage: [0; 16],
            bags: vec![],
        };
        let mut host = [0; 16];
        host[12] = 1;
        let pal = Pal {
            id: String::new(),
            rare: false,
            on_expedition: false,
            imported: false,
            npc: None,
            skin: None,
            location: Location::Box,
            slot: 1,
            player: Some(1),
            editable: true,
            instance: [5; 16],
            vitals: Vitals::default(),
            stats: roster::stats(
                &[],
                &gvas::Fields {
                    map: Default::default(),
                    terminator: 0,
                },
            )
            .unwrap(),
        };
        let mut world = std::sync::Arc::new(World {
            title: None,
            players: vec![],
            pals: vec![pal.clone()],
            revision: 0,
            modded: false,
            player_levels: vec![],
            files: None,
            index: Default::default(),
            profiles: vec![profile([1; 16]), profile(host)],
            copies: vec![],
            plan_cache: Default::default(),
        });
        assert!(!world.is_host(0) && world.is_host(1) && !world.is_host(2));
        let key = world.pal_key(&pal);
        let preview = world.clone();
        let w = std::sync::Arc::make_mut(&mut world);
        w.profiles.swap(0, 1);
        w.pals[0].player = Some(0);
        w.pals[0].slot = 7;
        w.pals.insert(
            0,
            Pal {
                instance: [6; 16],
                ..pal.clone()
            },
        );
        w.pals.push(pal.clone());
        w.pals.push(Pal {
            location: Location::Dimension,
            player: Some(0),
            ..pal
        });
        assert_eq!(w.find_pal(key), Some(1));
        assert_eq!(preview.find_pal(key), Some(0));
        assert_eq!(preview.pals.len(), 1);
        let mut global = w.pals[1].clone();
        global.location = Location::Global;
        global.player = None;
        let global_key = w.pal_key(&global);
        let global_index = w.pals.len();
        w.pals.push(global.clone());
        assert_eq!(w.find_pal(key), Some(1));
        assert_eq!(w.find_pal(global_key), Some(global_index));
        global.slot += 1;
        w.pals.push(global);
        assert_eq!(w.find_pal(global_key), None);
        assert_eq!(w.find_pal(key), Some(1));
        w.pals.truncate(global_index);
        w.pals.push(w.pals[1].clone());
        assert_eq!(w.find_pal(key), None);
        w.pals.pop();
        w.pals.remove(1);
        assert_eq!(w.find_pal(key), None);
        assert_eq!(w.focus_after_save(key, 7), None);
        w.pals[0].player = Some(0);
        assert_eq!(w.focus_after_save(key, 7), Some(0));
    }

    #[test]
    fn only_checked_revisions_are_editable() {
        assert!(REVISIONS.iter().all(|&r| editable(FORMAT, r)));
        assert!(!editable(FORMAT, 106792 + 1) && !editable(FORMAT + 1, 106792));
        // The supported game writes one of them.
        let own = crate::gate::SUPPORTED_GAME.rsplit('.').next().unwrap();
        assert_eq!(own.parse(), Ok(REVISIONS[1]));
    }
}
