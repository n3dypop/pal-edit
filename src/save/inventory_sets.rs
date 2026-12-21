//! Portable, positive stacks only. An unlisted position is never a deletion.
//! The preview owns the verified output so a changed JSON file cannot alter
//! the operation between review and confirmation.
use super::*;
use crate::gate::SUPPORTED_GAME;
use serde::{Deserialize, Serialize};
use std::io::Read;

const BYTES: u64 = 1024 * 1024;
const SLOTS: u32 = 10_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    schema: u32,
    game: String,
    stacks: Vec<Stack>,
}

/// One stack of a set: its one-based slot, item and count. Container
/// keys, owners and dynamic IDs are never part of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stack {
    pub slot: u32,
    pub id: String,
    pub count: u32,
}

/// Checks a set's stacks as a file's would be checked.
pub fn check_stacks(stacks: &[Stack]) -> Result<()> {
    ensure!(
        (1..=SLOTS as usize).contains(&stacks.len()),
        "セットの枠数が範囲外です"
    );
    let mut seen = HashSet::new();
    for s in stacks {
        ensure!(
            (1..=SLOTS).contains(&s.slot) && seen.insert(s.slot),
            "セットの枠番号が不正または重複しています"
        );
    }
    Ok(())
}

/// The stacks of a set file written by an earlier version, checked as
/// when it is applied.
pub fn read_stacks(file: &Path) -> Result<Vec<Stack>> {
    Ok(Set::read(file)?.stacks)
}

impl Set {
    fn read(file: &Path) -> Result<Self> {
        ensure!(
            file.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
            "所持品セットのJSONを指定してください"
        );
        let f = std::fs::File::open(file)?;
        ensure!(
            f.metadata()?.is_file(),
            "所持品セットのファイルを指定してください"
        );
        let mut data = vec![];
        f.take(BYTES + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= BYTES, "所持品セットが大きすぎます");
        let set: Self = serde_json::from_slice(&data).context("所持品セットの形式が不正です")?;
        ensure!(
            set.schema == 1 && set.game == SUPPORTED_GAME,
            "セットの形式またはゲーム版が一致しません"
        );
        check_stacks(&set.stacks)?;
        Ok(set)
    }
}

pub struct ItemSetPlan {
    pub title: String,
    pub changes: Changes,
    pub rows: Vec<(u32, String, String, bool)>,
    pub shared: bool,
    updated: World,
}
impl ItemSetPlan {
    pub fn finish(self) -> World {
        self.updated
    }
}

fn container<'a>(inv: &'a Inventory, key: &str) -> Result<&'a Bag> {
    let bag = inv.bags.get(key).context("収納先を確認できません")?;
    ensure!(
        matches!(
            bag.target.kind,
            Kind::Backpack | Kind::Food | Kind::Chest | Kind::Guild
        ),
        "セットに対応していない収納先です"
    );
    Ok(bag)
}

impl Bag {
    fn allowed(&self, item: &Item, mode: Mode) -> bool {
        item.class == Class::Stack
            && !item.egg
            && Filter {
                kind: self.target.kind,
                class: Class::Stack,
                subtype: 0,
            }
            .accepts(item, mode)
    }
}

struct Stock<'a> {
    bag: &'a Bag,
    // Only stacks with validated layout, slot access and counts are mutable.
    editable: BTreeMap<u32, (&'a Item, u32)>,
    empty: Vec<u32>,
}
impl<'a> Stock<'a> {
    fn inspect(inv: &Inventory, bag: &'a Bag, d: &[u8], catalog: &'a Catalog, mode: Mode) -> Self {
        let mut editable = BTreeMap::new();
        let mut empty = Vec::new();
        for i in 0..bag.cap {
            if !inv.can_add(bag, i) {
                continue;
            }
            if let Some(slot) = bag.slots.get(&i) {
                if let Some(item) = catalog.get(&slot.id.to_ascii_lowercase())
                    && bag.allowed(item, mode)
                    && slot.dynamic == ZERO
                    && (1..=item.limit()).contains(&slot.count)
                    && inv.valid(d, bag.target.kind, slot, item)
                {
                    editable.insert(i, (item, slot.count));
                }
            } else if inv.version.is_some() {
                empty.push(i);
            }
        }
        Self {
            bag,
            editable,
            empty,
        }
    }

    fn assignments(
        &self,
        stacks: &[Stack],
        catalog: &'a Catalog,
        mode: Mode,
        positioned: bool,
    ) -> Result<BTreeMap<u32, (&'a Item, u32)>> {
        let mut desired = BTreeMap::new();
        let mut totals = BTreeMap::new();
        for row in stacks {
            let item = catalog
                .get(&row.id.to_ascii_lowercase())
                .with_context(|| format!("セットの{}番に未知の品があります", row.slot))?;
            ensure!(
                item.id == row.id
                    && self.bag.allowed(item, mode)
                    && (1..=item.limit()).contains(&row.count),
                "{}番の品目・数量・収納条件を確認してください",
                row.slot
            );
            if self.bag.restricted {
                ensure!(
                    self.editable.values().any(|(v, _)| v.id == item.id),
                    "分類設定のある箱には、同じ箱で確認済みの品のみ追加できます"
                );
            }
            if positioned {
                let i = row.slot - 1;
                ensure!(
                    self.editable.contains_key(&i) || self.empty.binary_search(&i).is_ok(),
                    "{}番は保護中か収納先の範囲外です",
                    row.slot
                );
                desired.insert(i, (item, row.count));
            } else {
                *totals.entry(&item.id).or_insert(0_u64) += u64::from(row.count);
            }
        }
        // A refill establishes a minimum total per ID, never additional copies
        // on each click. Overflow goes to free slots in ascending order.
        let mut empty = self.empty.iter();
        for (id, requested) in totals {
            let item = &catalog[&id.to_ascii_lowercase()];
            let same = || self.editable.iter().filter(|(_, (v, _))| v.id == *id);
            ensure!(
                self.bag
                    .slots
                    .values()
                    .filter(|s| s.id.eq_ignore_ascii_case(id))
                    .count()
                    == same().count(),
                "{} に保護中または数量不明の枠が含まれています",
                item.label
            );
            let existing: u64 = same().map(|(_, (_, count))| u64::from(*count)).sum();
            let mut left = requested.saturating_sub(existing);
            for (&i, &(_, count)) in same() {
                let add = left.min(u64::from(item.limit() - count)) as u32;
                if add > 0 {
                    desired.insert(i, (item, count + add));
                    left -= u64::from(add);
                }
            }
            while left > 0 {
                let &i = empty.next().context("必要な空き枠が不足しています")?;
                let n = left.min(u64::from(item.limit())) as u32;
                desired.insert(i, (item, n));
                left -= u64::from(n);
            }
        }
        Ok(desired)
    }
}

impl World {
    fn item_set_data(&self, player: usize) -> Result<(Vec<u8>, Inventory)> {
        ensure!(
            self.index.writable && self.copies.is_empty(),
            "対応版のワールドが必要です。個体の複製は先に反映してください"
        );
        let updates = Updates::new();
        let d = self.setting_read(&updates, Path::new(files::LEVEL))?;
        let inv = Inventory::read(self, player, &updates, &d)?;
        Ok((d, inv))
    }

    /// Save only verified, ordinary stacks from one player or guild container.
    /// Returns the number saved and the number of occupied slots left out.
    pub fn save_item_set(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        key: &str,
        path: &Path,
    ) -> Result<(usize, usize)> {
        let (stacks, omitted) = self.item_set_stacks(player, g, mode, key)?;
        let n = stacks.len();
        let data = serde_json::to_vec_pretty(&Set {
            schema: 1,
            game: SUPPORTED_GAME.into(),
            stacks,
        })?;
        ensure!(data.len() as u64 <= BYTES, "所持品セットが大きすぎます");
        crate::write_json(path, &data)?;
        Ok((n, omitted))
    }

    /// The verified, ordinary stacks of one container, as a set keeps
    /// them, and the number of occupied slots left out.
    pub fn item_set_stacks(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        key: &str,
    ) -> Result<(Vec<Stack>, usize)> {
        let (d, inv) = self.item_set_data(player)?;
        let bag = container(&inv, key)?;
        let catalog = catalog::read(g)?;
        let stock = Stock::inspect(&inv, bag, &d, &catalog, mode);
        let stacks: Vec<_> = stock
            .editable
            .into_iter()
            .map(|(i, (item, count))| Stack {
                slot: i + 1,
                id: item.id.clone(),
                count,
            })
            .collect();
        ensure!(!stacks.is_empty(), "この収納先に登録可能な品がありません");
        let omitted = bag.slots.len() - stacks.len();
        Ok((stacks, omitted))
    }

    /// Resolve the target from the active player. Never trust a container
    /// address supplied by the preset or update a second container.
    pub fn preview_item_set(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        key: &str,
        path: &Path,
        positioned: bool,
    ) -> Result<Option<ItemSetPlan>> {
        let set = Set::read(path)?;
        self.preview_item_stacks(player, g, mode, key, &set.stacks, positioned)
    }

    /// The same check for stacks kept by the editor.
    pub fn preview_item_stacks(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        key: &str,
        stacks: &[Stack],
        positioned: bool,
    ) -> Result<Option<ItemSetPlan>> {
        check_stacks(stacks)?;
        let (d, inv) = self.item_set_data(player)?;
        let bag = container(&inv, key)?;
        let catalog = catalog::read(g)?;
        let stock = Stock::inspect(&inv, bag, &d, &catalog, mode);
        let mut local = Changes::new();
        let mut rows = Vec::new();
        for (i, (item, count)) in stock.assignments(stacks, &catalog, mode, positioned)? {
            let old = stock.editable.get(&i).copied();
            if old.is_some_and(|(v, n)| v.id == item.id && n == count) {
                continue;
            }
            let changed = old.is_none_or(|(v, _)| v.id != item.id);
            let reduction = old.is_some_and(|(_, n)| changed || count < n);
            let label = |v: &Item, n: u32| format!("{}　{} 個　({})", v.label, n, v.id);
            let before = old.map_or_else(|| "空き枠".to_string(), |(v, n)| label(v, n));
            rows.push((i + 1, before, label(item, count), reduction));
            if changed {
                local.insert(format!("{key}/{i}/item"), item.id.clone());
            }
            local.insert(format!("{key}/{i}/count"), count.to_string());
        }
        // Nothing to add is a finished check, not a refusal.
        if rows.is_empty() {
            return Ok(None);
        }
        let shared = matches!(bag.target.kind, Kind::Guild | Kind::Chest);
        let action = if positioned {
            "指定枠に反映"
        } else {
            "不足分を補充"
        };
        let title = format!("{}　{}　{} 枠", bag.target.label, action, rows.len());
        let (after, checks) = inv.edit_fields(&d, &catalog, mode, &local, Some(key))?;
        ensure!(
            checks.len() == rows.len()
                && checks
                    .iter()
                    .all(|v| v.bag == key && v.count > 0 && v.uid == ZERO),
            "対象外の収納枠に変更があります"
        );
        drop(d);
        let mut updates = Updates::new();
        verify_and_write(self, player, &mut updates, inv, after, checks, &catalog)?;
        let updated = self.rebuild(updates, None)?;
        ensure!(
            updated.pals == self.pals,
            "所持品以外の個体情報に差があります"
        );
        let changes = local
            .into_iter()
            .map(|(k, v)| (format!("inventory/{k}"), v))
            .collect();
        Ok(Some(ItemSetPlan {
            title,
            changes,
            rows,
            shared,
            updated,
        }))
    }
}
