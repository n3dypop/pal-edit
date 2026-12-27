//! Typed, scoped changes to the companion files. Each provider validates its
//! own cross-field constraints and operates on the previous provider's output.
use super::{World, codec, exploration, inventory, player};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, bail, ensure};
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
    /// Group rows by the actual building or container type, independent
    /// of numbering and of the translated field name.
    pub category: Option<Arc<str>>,
    pub section: String,
    pub key: String,
    pub name: String,
    pub detail: String,
    pub value: String,
    pub control: Control,
}
// Restrict character conversion to numeric inputs. In particular,
// never rewrite a nickname, identifier or binding.
fn numeric_input(v: &str) -> String {
    v.trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '－' | '−' => '-',
            '＋' => '+',
            '．' => '.',
            _ => c,
        })
        .collect()
}

impl Setting {
    pub fn half_hours(&self) -> bool {
        matches!(
            self.key.as_str(),
            "PalEggDefaultHatchingTime"
                | "options/PalEggDefaultHatchingTime"
                | "exploration/options/PalEggDefaultHatchingTime"
        )
    }

    pub fn pending_limit(
        &self,
        changes: &Changes,
        limits: &inventory::ItemLimits,
        fields: &[Setting],
    ) -> Option<i64> {
        if self.key == "events/lottery"
            && let Control::Number { max, .. } = self.control
        {
            return fields
                .iter()
                .filter(|f| f.key.starts_with("events/supply-age/") && f.value.parse() == Ok(max))
                .filter_map(|f| changes.get(&f.key).unwrap_or(&f.value).parse().ok())
                .min();
        }
        if !self.key.starts_with("inventory/") {
            return None;
        }

        let (base, kind) = self.key.rsplit_once('/')?;
        if !matches!(self.control, Control::Number { .. }) {
            return None;
        }
        let id = changes.get(&format!("{base}/item"))?;
        let (count, wear) = limits.get(&id.to_ascii_lowercase())?;
        match kind {
            "count" => Some(i64::from(*count)),
            "wear" => Some(i64::from(*wear)),
            _ => None,
        }
    }

    pub fn check_with_limit(&self, v: &str, limit: Option<i64>) -> Result<()> {
        if let (Some(max), Control::Number { min, step, .. }) = (limit, &self.control) {
            let mut adjusted = self.clone();
            adjusted.control = Control::Number {
                min: *min,
                max,
                step: *step,
            };
            adjusted.check(v)
        } else {
            self.check(v)
        }
    }

    /// The value in the form the save stores, so `0120` and `120` are one
    /// value and an input equal to the saved one is no change.
    pub fn normalize(&self, v: &str) -> String {
        let v = v.trim();
        match &self.control {
            Control::Number { .. } => {
                let v = numeric_input(v);
                if self.half_hours()
                    && let Some(n) = v.strip_suffix(".5").and_then(|s| s.parse::<u16>().ok())
                {
                    return format!("{n}.5");
                }
                v.parse::<i64>().map_or(v, |x| x.to_string())
            }
            _ => v.to_owned(),
        }
    }
    pub fn check(&self, v: &str) -> Result<()> {
        let valid = match &self.control {
            Control::Number { min, max, .. } => {
                let value = self.normalize(v);
                if self.half_hours()
                    && let Some(n) = value
                        .strip_suffix(".5")
                        .and_then(|n| n.parse::<u16>().ok())
                        .map(i64::from)
                {
                    ensure!(
                        (*min..*max).contains(&n),
                        "{} は {min} 〜 {max} の範囲で入力してください",
                        self.name
                    );
                    return Ok(());
                }
                if super::structures::fractional_xy(&self.key, &value, *min, *max) {
                    return Ok(());
                }
                let n = value.parse::<i64>().map_err(|_| {
                    anyhow::anyhow!({
                        if self.half_hours() {
                            "孵化時間は 0.5 時間刻みで入力してください".to_owned()
                        } else {
                            format!("{} は整数で入力してください", self.name)
                        }
                    })
                })?;
                ensure!(
                    (*min..=*max).contains(&n),
                    "{} は {min} 〜 {max} の範囲で入力してください",
                    self.name
                );
                true
            }
            Control::Toggle => matches!(v, "0" | "1"),
            Control::Choice(options) => options.iter().any(|(id, _)| id == v),
            Control::Fog(mask) => return mask.check(v),
            Control::Text(n) => v.encode_utf16().count() <= *n && !v.chars().any(char::is_control),
            Control::ReadOnly => bail!("{} は読み取り専用です", self.name),
        };
        ensure!(valid, "{} の入力を確認してください", self.name);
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

pub struct Conflict<'a> {
    pub reason: &'static str,
    pub keys: Vec<&'a str>,
}

/// Return all incompatible operations so the editor can link directly to
/// the affected rows before running the more expensive provider checks.
pub fn conflicts(changes: &Changes) -> Vec<Conflict<'_>> {
    if changes.len() < 2 {
        return vec![];
    }
    let mut out = vec![];
    let mut single = vec![];
    let mut reward = vec![];
    let mut xp = vec![];
    let mut condition = vec![];
    let mut recovery = false;
    let mut manage = false;
    let mut inventory = vec![];
    let mut capacity = false;
    let mut other = false;
    for (key, v) in changes {
        let k = key.as_str();
        if [
            "membership/",
            "structures/dismantle/",
            "structures/build/",
            "expedition/",
            "quest/claim/",
            "player/claim/",
            "player/return/",
        ]
        .iter()
        .any(|p| k.starts_with(p))
            || k.starts_with("condition/preset/manage/") && v == "deploy"
        {
            single.push(k);
        }
        if k == "exploration/record/foodNpc/step"
            || (k.starts_with("exploration/record/PalDisplayNPCDataTableProgress/") && v != "order")
            || k.starts_with("exploration/record/NpcItemTradeFlag/")
            || k.starts_with("exploration/record/NPCAchivementRewardFlag/")
        {
            reward.push(k);
        }
        if matches!(
            k,
            "player/Exp"
                | "player/Level"
                | "player/TechnologyPoint"
                | "player/UnusedStatusPoint"
                | "exploration/options/ExpRate"
        ) || (k == "exploration/options/Difficulty" && v != "Custom")
            || k.starts_with("player/GotStatusPointList/")
            || k.starts_with("player/GotExStatusPointList/")
        {
            xp.push(k);
        }
        if k.starts_with("condition/") {
            condition.push(k);
            recovery |= k.starts_with("condition/restore/");
            manage |= k.starts_with("condition/preset/manage/");
        }
        if k.starts_with("inventory/") {
            inventory.push(k);
            if k.starts_with("inventory/capacity/") {
                capacity = true;
            } else {
                other = true;
            }
        }
    }
    if !single.is_empty() {
        out.push(Conflict{reason:"ギルド操作・遠征・新設と解体・最終報告・加入と復帰・手持ち切替は 1 件ずつ反映してください",keys:single});
    }
    if !reward.is_empty() && !xp.is_empty() {
        reward.extend(xp);
        out.push(Conflict{reason:"報酬の受取とレベル・経験値・獲得倍率・能力値・スキル・技術ポイントは別に反映してください",keys:reward});
    }
    if manage && condition.len() > 1
        || recovery
            && condition
                .iter()
                .any(|k| !k.starts_with("condition/restore/"))
    {
        out.push(Conflict {
            reason: "回復・プリセットのセット操作・他の状態変更は分けて反映してください",
            keys: condition,
        });
    }
    if capacity && other {
        out.push(Conflict {
            reason: "収納拡張と他の品目は別々に反映してください",
            keys: inventory,
        });
    }
    if let Some(swap) = changes.get("inventory/swap") {
        let mut moved = BTreeMap::new();
        for (a, b) in swap.split_whitespace().filter_map(|t| t.split_once('>')) {
            let lhs = moved.get(a).copied().unwrap_or(a);
            let rhs = moved.get(b).copied().unwrap_or(b);
            moved.insert(a, rhs);
            moved.insert(b, lhs);
        }
        let mut keys = vec!["inventory/swap"];
        for k in changes.keys() {
            if let Some((slot, "item" | "count" | "wear")) = k
                .strip_prefix("inventory/")
                .and_then(|v| v.rsplit_once('/'))
                && moved.get(slot).is_some_and(|&origin| origin != slot)
            {
                keys.push(k);
            }
        }
        if keys.len() > 1 {
            out.push(Conflict {
                reason: "入れ替える枠の品物・数量・耐久は別に反映してください",
                keys,
            });
        }
    }
    out
}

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
                            && let Some(id) = field.key.strip_prefix("claim/")
                            && matches!(field.control, Control::Toggle)
                        {
                            if mode == Mode::Normal {
                                field.control = Control::ReadOnly;
                            } else if let Err(e) = self.check_join_reward(player, g, id) {
                                field.control = Control::ReadOnly;
                                field.detail = format!("{e:#}　{}", field.detail);
                            }
                        }
                        field.key = format!("{prefix}/{}", field.key);
                        out.push(field);
                    }
                }
                Err(e) => out.push(Setting {
                    category: None,
                    key: format!("{prefix}/error"),
                    section: "読み込みエラー".into(),
                    name: match prefix {
                        "expedition" => "遠征",
                        "membership" => "ギルド移行",
                        "player" => "プレイヤー",
                        "quest" => "クエスト",
                        "inventory" => "持ち物",
                        "exploration" => "探索と記録",
                        "egg" => "タマゴ",
                        "options" => "共通設定",
                        "events" => "野外イベント",
                        "condition" => "パルの状態",
                        "structures" => "建築物",
                        _ => "読み込みエラー",
                    }
                    .into(),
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
        let conflicts = conflicts(changes);
        ensure!(
            conflicts.is_empty(),
            "{}",
            conflicts
                .iter()
                .map(|c| c.reason)
                .collect::<Vec<_>>()
                .join("\n")
        );
        let fields = self.settings(player, g, mode)?;
        let mut normalized = changes.clone();
        let mut existing_errors = HashSet::new();
        let mut matched = 0;
        let limits = if changes
            .keys()
            .any(|k| k.starts_with("inventory/") && k.ends_with("/item"))
        {
            inventory::item_limits(g)?
        } else {
            inventory::ItemLimits::default()
        };
        for field in &fields {
            if field.section == "読み込みエラー" {
                if let Some(prefix) = field.key.strip_suffix("error")
                    && changes.keys().any(|k| k.starts_with(prefix))
                {
                    bail!("{}　{}", field.name, field.detail);
                }
                existing_errors.insert((field.key.clone(), field.detail.clone()));
                continue;
            }
            if let Some(v) = normalized.get_mut(&field.key) {
                if matches!(field.control, Control::Number { .. }) {
                    *v = field.normalize(v);
                }
                let limit = field.pending_limit(changes, &limits, &fields);
                field.check_with_limit(v, limit)?;
                matched += 1;
            }
        }
        ensure!(matched == changes.len(), "編集対象を再確認できません");
        let changes = &normalized;
        super::atlas::validate_coordinates(g, &fields, changes)?;
        let verify = |updated: Self| -> Result<(Self, Vec<Setting>)> {
            let after = updated.settings(player, g, mode)?;
            for field in after.iter().filter(|row| row.section == "読み込みエラー") {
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
            category: None,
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

    #[test]
    fn numeric_conversions_keep_text_and_half_hours_separate() {
        let mut n = setting(Control::Number {
            min: 0,
            max: 240,
            step: 1,
        });
        assert_eq!(n.normalize("＋０１２"), "12");
        assert_eq!(n.normalize("－３"), "-3");
        assert!(n.check("０．５").is_err());
        n.key = "exploration/options/PalEggDefaultHatchingTime".into();
        assert_eq!(n.normalize("０．５"), "0.5");
        for input in ["0", "０．５", "239.5", "240"] {
            n.check(input).unwrap();
        }
        for input in ["-0.5", "0.1", "240.5", "NaN"] {
            assert!(n.check(input).is_err());
        }
        assert_eq!(setting(Control::Text(30)).normalize("１２"), "１２");
    }

    #[test]
    fn reward_conflicts_with_difficulty_presets_that_can_set_exp_rate() {
        let difficulty = "exploration/options/Difficulty";
        let mut c = Changes::from([("exploration/record/foodNpc/step".to_owned(), "1".to_owned())]);
        for preset in ["Easy", "Normal", "Hard"] {
            c.insert(difficulty.into(), preset.into());
            assert_eq!(conflicts(&c).len(), 1);
        }
        c.insert(difficulty.into(), "Custom".into());
        assert!(conflicts(&c).is_empty());
        c.insert("exploration/options/ExpRate".into(), "150".into());
        assert_eq!(conflicts(&c).len(), 1);
        c.remove("exploration/record/foodNpc/step");
        c.insert(
            "exploration/record/PalDisplayNPCDataTableProgress/a".into(),
            "order".into(),
        );
        assert!(conflicts(&c).is_empty());
    }

    #[test]
    fn incompatible_changes_are_grouped_and_cancelled_swaps_are_ignored() {
        let mut c = Changes::new();
        for key in [
            "player/Level",
            "exploration/record/NPCAchivementRewardFlag/x",
            "inventory/bag/2/count",
            "expedition/site/123",
        ] {
            c.insert(key.into(), "1".into());
        }
        c.insert("inventory/swap".into(), "bag/1>bag/2".into());
        assert_eq!(conflicts(&c).len(), 3);
        c.insert("inventory/swap".into(), "bag/1>bag/2 bag/1>bag/2".into());
        assert_eq!(conflicts(&c).len(), 2);
    }
}
