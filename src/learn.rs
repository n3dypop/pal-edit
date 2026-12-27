//! Rules extracted from the local game installation. No fallback to a
//! different build's skill numbers or translated display names.
use std::collections::{BTreeMap, BTreeSet};

use crate::assets::Assets;
use anyhow::{Context, Result};

#[path = "learn/enumeration.rs"]
mod enumeration;
#[path = "learn/growth.rs"]
mod growth;
pub use growth::Growth;
#[path = "learn/humans.rs"]
mod humans;
#[path = "learn/tables.rs"]
mod tables;

pub use enumeration::enumeration;

/// Display values from the local Waza table. A missing zero-masked
/// field is kept separate from a numeric combat value.
#[derive(Clone, Copy)]
pub(super) struct ActionInfo {
    pub element: u8,
    pub display_power: Option<u32>,
    pub cooldown: Option<f32>,
}

#[derive(Clone, Copy)]
pub(crate) struct PassiveEffect {
    pub kind: u16,
    pub amount: Option<f32>,
    pub target: u8,
}

/// Species keys retain the game's variant prefix and are ASCII lowercase.
/// Active skills retain their enum prefix as stored in the save.
#[derive(Default)]
pub struct Learn {
    pub(crate) expedition_loot: BTreeMap<String, BTreeSet<String>>,
    /// Read-only hints, indexed by exact form. Never used to authorize edits.
    pub pal_info: BTreeMap<String, String>,
    pub growth: BTreeMap<String, Growth>,
    pub crystals: BTreeMap<u8, String>,
    pub books: BTreeMap<u8, String>,
    pub trust: BTreeMap<i32, i32>,
    humans: BTreeMap<String, humans::Human>,
    pub levels: BTreeMap<String, Vec<(u8, String)>>,
    pub actions: BTreeSet<String>,
    pub(super) action_info: BTreeMap<String, ActionInfo>,
    /// All enabled fruit entries, whether distributed or not.
    pub fruits: BTreeSet<String>,
    /// Enabled fruit also found in a positive-weight pool, shop or boss reward.
    pub obtainable_fruits: BTreeSet<String>,
    pub boss_fruits: BTreeSet<String>,
    /// Fruit only a skill fruit farm grows, from a fruit of its element.
    pub farm_fruits: BTreeSet<String>,
    pub blocked: BTreeSet<String>,
    /// CaptureAdditionalMasteredWaza on the highest-difficulty KingWhale.
    /// Unavailable if the encounter and capture overrides cannot be linked.
    pub high_moves: Vec<String>,
    pub high_level: Option<u8>,
    pub high_error: Option<String>,
    /// Special egg pools. These are not general breeding permissions.
    pub eggs: BTreeMap<String, BTreeSet<String>>,
    /// A legal breeding item grants both parents' equipped, inheritable moves.
    pub special_cake: bool,
    pub passives: BTreeSet<String>,
    pub passive_ranks: BTreeMap<String, i8>,
    /// Includes non-selectable group effects. Display only.
    pub(crate) passive_values: BTreeMap<String, [Option<PassiveEffect>; 4]>,
    pub(crate) hp_modifiers: BTreeMap<String, f32>,
    pub random_passives: BTreeSet<String>,
    pub rare_passives: BTreeSet<String>,
    /// Possible lucky founders from ordinary, positive-weight spawns.
    pub wild: BTreeSet<String>,
    pub world_passives: BTreeSet<String>,
    pub mutation_passives: BTreeSet<String>,
    pub surgery: BTreeSet<String>,
    pub fixed: BTreeMap<String, Vec<String>>,
    /// No explicit inheritance exclusions in the supported passive schema.
    /// Route checks must still constrain where each passive originates.
    pub blocked_passives: BTreeSet<String>,
    /// Minimum cumulative Pal experience per level.
    pub exp: BTreeMap<u8, i64>,
}

impl Learn {
    pub fn load(assets: &Assets) -> Result<Self> {
        let ids = assets
            .enumeration("EPalWazaID::")
            .context("本体の技 ID 対応表を読み取れません")?;
        let mut rules = tables::load(assets, &ids)?;
        rules.humans = humans::load(assets, &rules).context("人間の習得条件を確認できません")?;
        Ok(rules)
    }
}

fn bytes<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    data.get(offset..)
        .and_then(|tail| tail.first_chunk::<N>())
        .copied()
        .context("本体のデータが途中で切れています")
}

fn word(data: &[u8], offset: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(bytes(data, offset)?))
}

fn dword(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(data, offset)?))
}
