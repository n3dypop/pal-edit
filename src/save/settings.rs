//! Typed, scoped changes to the companion files. Each provider validates its
//! own cross-field constraints and operates on the previous provider's output.
use super::{World, codec, exploration, inventory, player};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub type Changes = BTreeMap<String, String>;
pub(super) type Updates = BTreeMap<PathBuf, Vec<u8>>;

#[derive(Clone)]
pub enum Control {
    Number { min: i64, max: i64, step: i64 },
    Toggle,
    Choice(Arc<Vec<(String, String)>>),
    Fog(Arc<super::atlas::fog::Mask>),
    Text(usize),
    ReadOnly,
}
#[derive(Clone)]
pub struct Setting {
    pub section: String,
    pub key: String,
    pub name: String,
    pub detail: String,
    pub value: String,
    pub control: Control,
}
impl Setting {
    /// The value in the form the save stores, so `0120` and `120` are one
    /// value and an input equal to the saved one is no change.
    pub fn normalize(&self, v: &str) -> String {
        let v = v.trim();
        match &self.control {
            Control::Number { .. } => v
                .parse::<i64>()
                .map_or_else(|_| v.to_owned(), |x| x.to_string()),
            _ => v.to_owned(),
        }
    }
    pub fn check(&self, v: &str) -> Result<()> {
        let valid = match &self.control {
            Control::Number { min, max, .. } => {
                v.parse::<i64>().is_ok_and(|x| (*min..=*max).contains(&x))
                    || super::structures::fractional_xy(&self.key, v, *min, *max)
            }
            Control::Toggle => matches!(v, "0" | "1"),
            Control::Choice(options) => options.iter().any(|(id, _)| id == v),
            Control::Fog(mask) => return mask.check(v),
            Control::Text(n) => v.encode_utf16().count() <= *n && !v.chars().any(char::is_control),
            Control::ReadOnly => false,
        };
        ensure!(valid, "{} は入力範囲外または読み取り専用です", self.name);
        Ok(())
    }
}
type Inspect = fn(&World, usize, &Game, Mode) -> Result<Vec<Setting>>;
type Apply = fn(&World, usize, &Game, Mode, &Changes, &mut Updates) -> Result<()>;
const PROVIDERS: [(&str, Inspect, Apply); 11] = [
    (
        "expedition",
        super::expedition::inspect,
        super::expedition::apply,
    ),
    (
        "membership",
        super::guild_transfer::inspect,
        super::guild_transfer::apply,
    ),
    ("player", player::inspect_mode, player::apply),
    (
        "quest",
        player::quests::fixed::inspect,
        player::quests::fixed::apply,
    ),
    ("inventory", inventory::inspect, inventory::apply),
    ("exploration", exploration::inspect, exploration::apply),
    ("egg", super::egg::inspect, super::egg::apply),
    ("options", super::options::inspect, super::options::apply),
    ("events", super::events::inspect, super::events::apply),
    (
        "condition",
        super::condition::inspect,
        super::condition::apply,
    ),
    (
        "structures",
        super::structures::inspect,
        super::structures::apply,
    ),
];

impl World {
    fn setting_bytes(&self, updates: &Updates, path: &Path) -> Result<Vec<u8>> {
        if let Some(b) = updates.get(path) {
            return Ok(b.clone());
        }
        self.files
            .as_ref()
            .context("ワールドを開いてください")?
            .read(path)
    }
    pub(super) fn setting_read(&self, updates: &Updates, path: &Path) -> Result<Vec<u8>> {
        codec::decode(&self.setting_bytes(updates, path)?)
    }
    pub(super) fn setting_write(
        &self,
        updates: &mut Updates,
        path: &Path,
        after: &[u8],
    ) -> Result<()> {
        let packed = self.setting_bytes(updates, path)?;
        let before = codec::decode(&packed)?;
        if before != after {
            let bytes = codec::encode(&packed, &before, after)?;
            ensure!(
                codec::decode(&bytes)? == after,
                "書き出すデータの検証に失敗しました"
            );
            updates.insert(path.to_owned(), bytes);
        }
        Ok(())
    }
    pub fn settings(&self, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
        ensure!(
            self.index.writable && player < self.profiles.len(),
            "対応版のワールドとプレイヤーが必要です"
        );
        let mut out = Vec::new();
        for (prefix, load, _) in PROVIDERS {
            let result = load(self, player, g, mode).and_then(|fields| {
                let mut keys = HashSet::new();
                for field in &fields {
                    ensure!(
                        keys.insert(&field.key),
                        "編集項目のIDが重複しています　{}",
                        field.key
                    );
                }
                Ok(fields)
            });
            match result {
                Ok(fields) => {
                    for mut field in fields {
                        if prefix == "player"
                            && mode == Mode::Normal
                            && field.key.starts_with("claim/")
                        {
                            field.control = Control::ReadOnly;
                        }
                        field.key = format!("{prefix}/{}", field.key);
                        out.push(field);
                    }
                }
                Err(e) => out.push(Setting {
                    key: format!("{prefix}/error"),
                    section: "読込エラー".into(),
                    name: prefix.into(),
                    value: String::new(),
                    detail: format!("{e:#}"),
                    control: Control::ReadOnly,
                }),
            }
        }
        Ok(out)
    }
    pub fn configure(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        changes: &Changes,
    ) -> Result<Self> {
        self.configure_checked(player, g, mode, changes)
            .map(|(w, _)| w)
    }

    /// Parse the complete result after all providers have applied their edits.
    /// Keep pre-existing failures isolated, but never accept a new one.
    pub fn configure_checked(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        changes: &Changes,
    ) -> Result<(Self, Vec<Setting>)> {
        ensure!(!changes.is_empty(), "変更がありません");
        ensure!(
            changes.len() == 1
                || !changes.keys().any(|k| {
                    k.starts_with("membership/")
                        || k.starts_with("structures/dismantle/")
                        || k.starts_with("structures/build/")
                        || k.starts_with("expedition/")
                }),
            "ギルド移行・遠征・設備の新設と解体は 1 件ずつ反映してください"
        );
        ensure!(
            changes.len() == 1 || !changes.keys().any(|k| k.starts_with("quest/claim/")),
            "経験値の最終報告は 1 件ずつ反映してください"
        );
        if changes.keys().any(|k| {
            k == "exploration/record/foodNpc/step"
                || k.starts_with("exploration/record/PalDisplayNPCDataTableProgress/")
                || k.starts_with("exploration/record/NpcItemTradeFlag/")
                || k.starts_with("exploration/record/NPCAchivementRewardFlag/")
        }) {
            ensure!(
                !changes.keys().any(|k| matches!(
                    k.as_str(),
                    "player/Exp"
                        | "player/Level"
                        | "player/TechnologyPoint"
                        | "player/UnusedStatusPoint"
                        | "exploration/options/ExpRate"
                ) || k.starts_with("player/GotStatusPointList/")
                    || k.starts_with("player/GotExStatusPointList/")),
                "報酬の経験値を計算するため、レベル・経験値・獲得倍率・能力値・スキル・技術ポイントは受取とは別に反映してください"
            );
        }
        let fields = self.settings(player, g, mode)?;
        super::atlas::validate_coordinates(g, &fields, changes)?;
        let mut existing_errors = HashSet::new();
        let mut matched = 0;
        for field in fields {
            if field.section == "読込エラー" {
                existing_errors.insert((field.key, field.detail));
                continue;
            }
            if let Some(v) = changes.get(&field.key) {
                field.check(v)?;
                matched += 1;
            }
        }
        ensure!(matched == changes.len(), "編集対象を再確認できません");
        let verify = |updated: Self| -> Result<(Self, Vec<Setting>)> {
            let after = updated.settings(player, g, mode)?;
            for field in after.iter().filter(|row| row.section == "読込エラー") {
                ensure!(
                    existing_errors.contains(&(field.key.clone(), field.detail.clone())),
                    "一括反映後の再検査で {} を読み込めなくなりました　{}",
                    field.name,
                    field.detail
                );
            }
            Ok((updated, after))
        };
        if let Some((quest, value)) = changes
            .iter()
            .find_map(|(key, v)| Some((key.strip_prefix("player/claim/")?, v)))
        {
            ensure!(
                changes.len() == 1 && value == "1",
                "NPCの加入・再加入の確定は 1 組ずつ単独で反映してください"
            );
            return verify(self.claim_pair(g, player, mode, quest)?);
        }
        if let Some((quest, value)) = changes
            .iter()
            .find_map(|(key, v)| Some((key.strip_prefix("player/return/")?, v)))
        {
            ensure!(
                changes.len() == 1 && value == "1",
                "加入済みペアの復帰は単独で反映してください"
            );
            let (updated, _) = self.return_pair(g, player, mode, quest)?;
            return verify(updated);
        }
        if let Some(index) = changes.iter().find_map(|(k, v)| {
            if v != "deploy" {
                return None;
            }
            k.strip_prefix("condition/preset/manage/")?
                .parse::<usize>()
                .ok()
        }) {
            ensure!(
                changes.len() == 1,
                "手持ちの切替は 1 セットずつ単独で反映してください"
            );
            return verify(super::condition::deploy(self, g, player, mode, index)?);
        }
        let mut updates = Updates::new();
        // Apply prerequisites before technology, and player skin inventory
        // before character appearances. Listing order is independent.
        let mut providers = PROVIDERS;
        providers.sort_by_key(|(name, _, _)| match *name {
            "player" => 1,
            "condition" => 2,
            "egg" => 3,
            _ => 0,
        });
        for (name, _, apply) in providers {
            let prefix = format!("{name}/");
            let local = changes
                .iter()
                .filter_map(|(key, v)| Some((key.strip_prefix(&prefix)?.to_string(), v.clone())))
                .collect::<Changes>();
            if !local.is_empty() {
                apply(self, player, g, mode, &local, &mut updates)?;
            }
        }
        ensure!(!updates.is_empty(), "変更がありません");
        verify(self.rebuild(updates, None)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(control: Control) -> Setting {
        Setting {
            section: String::new(),
            key: "k".into(),
            name: "n".into(),
            detail: String::new(),
            value: String::new(),
            control,
        }
    }

    #[test]
    fn numbers_compare_as_the_save_stores_them() {
        let n = setting(Control::Number {
            min: 0,
            max: 999,
            step: 1,
        });
        assert_eq!(n.normalize(" 0120 "), "120");
        assert_eq!(n.normalize("007"), "7");
        assert_eq!(n.normalize("abc"), "abc");
        let text = setting(Control::Text(8));
        assert_eq!(text.normalize(" 007 "), "007");
    }
}
