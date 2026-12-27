//! Transactions across the active roster, the per-player locker and account.
//! Build and validate the complete file set in memory before publishing it.
use super::{
    edit::{Patches, tag_bytes, text_value},
    gvas::{Fields, Guid, Tag},
    roster::Layout,
    settings::Updates,
    *,
};
use crate::gate::{Game, Mode, Variation, cheat_only};
use std::collections::{HashMap, HashSet};
#[path = "generate.rs"]
mod generate;
#[path = "join_spawn.rs"]
mod join_spawn;
pub use generate::Generate;
const MAP: &str = "MapProperty:StructProperty:StructProperty";
const RAW: &str = "ArrayProperty:ByteProperty";
const ARRAY: &str = "ArrayProperty:StructProperty";
const GUID: &str = "StructProperty:Guid";
const END: &[u8] = b"\x05\0\0\0None\0";
const ZERO: Guid = [0; 16];

#[derive(Clone, Copy)]
pub enum Operation {
    Move,
    Copy {
        count: usize,
        variation: Option<Variation>,
    },
    Delete,
}
#[derive(Clone)]
pub struct Order {
    pub player: usize,
    pub selected: Vec<usize>,
    pub operation: Operation,
    pub destination: Location,
    /// First slot, one-based. Zero selects the first available position.
    pub first: u32,
}
pub struct Target {
    pub location: Location,
    pub capacity: u32,
    /// One-based slot numbers in placement order. A requested first
    /// slot of zero means automatic placement, never a displayed slot.
    pub free: Vec<u32>,
}

fn archive(loc: Location) -> bool {
    matches!(loc, Location::Global | Location::Dimension)
}
fn world_owner(loc: Location, player: usize) -> Option<usize> {
    matches!(loc, Location::Party | Location::Box | Location::Dimension).then_some(player)
}
impl World {
    pub fn materialize(
        &self,
        g: &Game,
        mode: Mode,
        edits: &BTreeMap<usize, Stats>,
    ) -> Result<Self> {
        for (&i, st) in edits {
            g.validate_change(self, i, st, mode)?;
        }
        let (updates, global) = self.prepare(edits, &g.hp_caps(self, edits))?;
        self.rebuild(updates, global)
    }
    pub(super) fn guild(&self, player: usize) -> Result<Guid> {
        let p = self.profiles.get(player).context("プレイヤーが不明です")?;
        let (guild, uid) = self
            .index
            .routes
            .members
            .get(&p.instance)
            .context("ギルドが不明です")?;
        ensure!(p.user == *uid, "ギルドと所有者が一致しません");
        Ok(*guild)
    }
    pub(crate) fn owned_camp_member(&self, player: usize, camp: usize, pal: &Pal) -> bool {
        self.can_manage_base_pals(player)
            && self.guild(player).is_ok_and(|guild| {
                self.index.bases.get(&camp) == Some(&guild)
                    && self
                        .index
                        .routes
                        .members
                        .get(&pal.instance)
                        .is_some_and(|v| v.0 == guild)
            })
    }
    fn container_id(&self, loc: Location, player: usize) -> Result<Guid> {
        let owner = world_owner(loc, player)
            .map(|i| {
                self.profiles
                    .get(i)
                    .map(|p| p.user)
                    .context("プレイヤーを確認できません")
            })
            .transpose()?;
        let guild = self.guild(player)?;
        if let Location::Camp(n) = loc {
            ensure!(
                self.can_manage_base_pals(player),
                "拠点パルの操作権限がありません"
            );
            ensure!(
                self.index.bases.get(&n) == Some(&guild),
                "拠点の所属が一致しません"
            );
        }
        self.index
            .containers
            .iter()
            .find_map(|(id, &key)| (key == (loc, owner)).then_some(*id))
            .context("コンテナがありません")
    }
    /// The highest camp slot that may hold a Pal: the camp level's working
    /// slots, or more where the world already has more in use (its settings
    /// let more Pals work).
    pub fn camp_open(&self, g: &Game, n: usize) -> Option<usize> {
        let cap = g
            .camp_caps()
            .zip(self.camp_level(n))
            .and_then(|(caps, level)| caps.get(level).copied())
            .unwrap_or(0);
        let at = || self.pals.iter().filter(|p| p.location == Location::Camp(n));
        let high = at().map(|p| p.slot as usize).max().unwrap_or(0);
        Some(cap.max(at().count()).max(high))
    }
    /// The places a Pal can go, each with its free slots. Camp slots past
    /// the unlocked ones are left out.
    pub fn targets(&self, g: &Game, player: usize) -> Vec<Target> {
        let mut result = self.all_targets(player);
        for t in &mut result {
            if let Location::Camp(n) = t.location
                && let Some(open) = self.camp_open(g, n)
            {
                t.free.retain(|&slot| slot as usize <= open);
                t.capacity = t.capacity.min(open as u32);
            }
        }
        result
    }
    pub(super) fn all_targets(&self, player: usize) -> Vec<Target> {
        if player >= self.profiles.len().max(1) {
            return Vec::new();
        }
        let mut result = vec![];
        let mut locs = self
            .index
            .containers
            .values()
            .map(|v| v.0)
            .collect::<Vec<_>>();
        locs.extend([Location::Dimension, Location::Global]);
        locs.sort();
        locs.dedup();
        for location in locs {
            let used = self
                .pals
                .iter()
                .filter(|p| p.location == location && p.player == world_owner(location, player))
                .map(|p| p.slot)
                .collect::<HashSet<_>>();
            let (capacity, free) = if archive(location) {
                let Some(s) = self
                    .storage(location, player)
                    .filter(|s| s.problem.is_none() && s.writable)
                else {
                    continue;
                };
                (
                    s.capacity as u32,
                    s.vacant
                        .iter()
                        .copied()
                        .filter(|slot| !used.contains(slot))
                        .collect(),
                )
            } else {
                let Ok(id) = self.container_id(location, player) else {
                    continue;
                };
                let Some(&max) = self
                    .index
                    .routes
                    .caps
                    .get(&id)
                    .filter(|&&cap| cap <= 100_000)
                else {
                    continue;
                };
                (
                    max,
                    (1..=max)
                        .filter(|slot| {
                            !used.contains(slot)
                                && !self.index.routes.slots.contains_key(&(id, *slot - 1))
                        })
                        .collect(),
                )
            };
            result.push(Target {
                location,
                capacity,
                free,
            });
        }
        result
    }
    /// Validate a move preview without materializing files or applying it.
    pub fn check_move(&self, game: &Game, mode: Mode, order: &Order) -> bool {
        matches!(order.operation, Operation::Move) && self.plan(game, mode, order).is_ok()
    }

    pub fn transfer(
        &self,
        g: &Game,
        mode: Mode,
        edits: &BTreeMap<usize, Stats>,
        mut order: Order,
    ) -> Result<(Self, Option<usize>)> {
        if !edits.is_empty() || !self.copies.is_empty() {
            let w = self.materialize(g, mode, edits)?;
            for id in &mut order.selected {
                let p = self.pals.get(*id).context("選択した個体がありません")?;
                *id = w
                    .find_pal(self.pal_key(p))
                    .context("編集後の個体を特定できません")?;
            }
            return w.transfer(g, mode, &BTreeMap::new(), order);
        }
        self.publish(self.plan(g, mode, &order)?)
    }
    fn publish(&self, mut plan: Plan) -> Result<(Self, Option<usize>)> {
        let player = plan.player;
        let mut updates = Updates::new();
        let mut global = None;
        let mut level = None;
        let mut sheets = Vec::new();
        let mut expected = Vec::new();
        for (i, p) in self.pals.iter().enumerate() {
            if !plan.removed.contains(&i) {
                expected.push(p.clone());
            }
        }
        expected.extend(plan.entries.iter().map(|x| x.pal.clone()));
        if plan
            .removed
            .iter()
            .any(|&i| self.pals[i].location != Location::Global)
            || plan
                .entries
                .iter()
                .any(|a| a.pal.location != Location::Global)
            || plan
                .entries
                .iter()
                .any(|a| a.source.is_some_and(|i| !archive(self.pals[i].location)))
        {
            let d = self.setting_read(&updates, Path::new(files::LEVEL))?;
            let parsed = roster::parse(&d, &self.profiles, true)?;
            ensure!(
                parsed.writable && self.pals[..self.index.normal] == parsed.pals,
                "ワールドの対応が変わりました"
            );
            plan.capture(self, &d, &parsed.layouts, 0)?;
            level = Some((d, parsed));
        }
        for store in self
            .stores()
            .iter()
            .filter(|s| s.problem.is_none() && s.player.is_none_or(|p| p == player))
        {
            let rewrite = plan
                .removed
                .iter()
                .any(|&i| self.pals[i].location == store.location)
                || plan
                    .entries
                    .iter()
                    .any(|a| a.pal.location == store.location);
            if !rewrite
                && !plan
                    .entries
                    .iter()
                    .any(|a| a.source.is_some_and(|i| store.range.contains(&i)))
            {
                continue;
            }
            let packed = if let Some(path) = &store.path {
                self.files.as_ref().unwrap().read(path)?
            } else {
                self.index
                    .account
                    .as_ref()
                    .context("グローバルパルボックスがありません")?
                    .read()?
            };
            let d = codec::decode(&packed)?;
            let sheet = self.sheet(
                &d,
                store.location,
                store.player,
                &packed[8..12] == b"PlM1",
                self.index.locker.as_ref(),
            )?;
            ensure!(
                self.pals[store.range.clone()] == sheet.pals,
                "保管ファイルが変わりました"
            );
            plan.capture(self, &d, &sheet.layouts, store.range.start)?;
            if rewrite {
                sheets.push((store, packed, d, sheet));
            }
        }
        for (store, packed, d, sheet) in sheets {
            let after = plan.write_sheet(&d, store, &sheet)?;
            if plan
                .entries
                .iter()
                .any(|a| a.source.is_none() && a.pal.location == store.location)
            {
                // Rebuild below validates the updated dimension locker as well.
                let check = self.sheet(
                    &after,
                    store.location,
                    store.player,
                    true,
                    self.index.locker.as_ref(),
                )?;
                for a in plan
                    .entries
                    .iter()
                    .filter(|a| a.source.is_none() && a.pal.location == store.location)
                {
                    let ix = check
                        .pals
                        .iter()
                        .position(|p| p.slot == a.pal.slot)
                        .context("保管先に生成した個体がありません")?;
                    ensure!(
                        after[check.layouts[ix].row.clone()] == storage_row(&a.param, &a.key),
                        "保管先の生成個体データが一致しません"
                    );
                }
            }
            let bytes = codec::encode(&packed, &d, &after)?;
            if let Some(path) = &store.path {
                updates.insert(path.clone(), bytes);
            } else {
                global = Some(bytes);
            }
        }
        if let Some((d, parsed)) = level {
            let after = plan.write_level(self, &d, &parsed)?;
            if d != after {
                self.setting_write(&mut updates, Path::new(files::LEVEL), &after)?;
            }
            plan.loadouts(self, &mut updates)?;
        }
        let next = self.rebuild(updates, global)?;
        let key = |p: &Pal| (p.location, p.player, p.slot, p.instance);
        expected.sort_by_key(key);
        let mut actual = next.pals.clone();
        actual.sort_by_key(key);
        // A new character's status bars come from the written template; the
        // game omits a full sanity value, so they are read back, not predicted.
        for a in plan.entries.iter().filter(|a| a.source.is_none()) {
            let k = key(&a.pal);
            if let (Ok(e), Ok(r)) = (
                expected.binary_search_by_key(&k, key),
                actual.binary_search_by_key(&k, key),
            ) {
                expected[e].vitals = actual[r].vitals;
            }
        }
        ensure!(
            actual == expected,
            "再読み込み時の保管枠・所有者・個体情報に差があります"
        );
        let focus = plan
            .entries
            .first()
            .and_then(|a| next.pals.iter().position(|p| key(p) == key(&a.pal)));
        Ok((next, focus))
    }
    fn plan(&self, g: &Game, mode: Mode, order: &Order) -> Result<Plan> {
        let Order {
            player,
            ref selected,
            operation,
            destination,
            first,
        } = *order;
        ensure!(
            !selected.is_empty() && selected.iter().collect::<HashSet<_>>().len() == selected.len(),
            "個体を重複なく選んでください"
        );
        ensure!(
            self.global_only() || player < self.profiles.len(),
            "プレイヤーを確認できません"
        );
        let mut moves = vec![];
        let count = if let Operation::Copy { count, .. } = operation {
            count
        } else {
            1
        };
        let total = count
            .checked_mul(selected.len())
            .filter(|&v| v > 0 && v <= 100_000)
            .context("体数が範囲外です")?;
        if !matches!(operation, Operation::Delete) {
            let target = self
                .targets(g, player)
                .into_iter()
                .find(|t| t.location == destination)
                .context("移動先を確認できません")?;
            ensure!(first <= target.capacity, "指定スロットが範囲外です");
            if first > 0 && !target.free.contains(&first) {
                ensure!(
                    matches!(operation, Operation::Move) && total == 1,
                    "指定した先頭の枠が使用中です"
                );
                let index = self
                    .pals
                    .iter()
                    .position(|p| {
                        p.location == destination
                            && p.slot == first
                            && p.player == world_owner(destination, player)
                    })
                    .context("入れ替え先が不明です")?;
                let src = self.pals.get(selected[0]).context("個体がありません")?;
                ensure!(index != selected[0], "移動元と同じ枠です");
                moves.push((selected[0], destination, first));
                moves.push((index, src.location, src.slot));
            } else {
                ensure!(
                    first != 0 || target.free.len() >= total,
                    "空き枠が {} 枠足りません",
                    total - target.free.len()
                );
                let mut slots = target.free.into_iter().filter(|&i| i >= first);
                for &id in selected {
                    for _ in 0..count {
                        moves.push((
                            id,
                            destination,
                            slots
                                .next()
                                .context("指定した枠から後の空き枠が足りません")?,
                        ));
                    }
                }
            }
        } else {
            moves.extend(selected.iter().map(|&i| (i, Location::Other, 0)));
        }
        self.plan_moves(g, mode, player, operation, moves)
    }

    /// Resolve a complete in-world party change in a single transfer. Slots
    /// released by incoming box members are reused before other empty slots.
    pub(super) fn deploy_party(
        &self,
        g: &Game,
        mode: Mode,
        player: usize,
        desired: [Option<usize>; 5],
    ) -> Result<Self> {
        let slots = self.targets(g, player);
        let target = |location| {
            slots
                .iter()
                .find(|t| t.location == location)
                .context("編成の保管先が見つかりません")
        };
        let party = target(Location::Party)?;
        let boxes = target(Location::Box)?;
        ensure!(party.capacity == 5, "手持ちの上限が 5 枠ではありません");
        let mut expected = [None; 5];
        let mut selected = HashSet::new();
        let mut changed = HashSet::new();
        let mut moves = vec![];
        let mut freed = vec![];
        let mut current = [None; 5];
        for (i, p) in self
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| p.player == Some(player) && p.location == Location::Party)
        {
            ensure!(
                (1..=5).contains(&p.slot) && current[p.slot as usize - 1].replace(i).is_none(),
                "手持ちの番号が不正です"
            );
        }
        for (j, &wanted) in desired.iter().enumerate() {
            let slot = (j + 1) as u32;
            ensure!(
                current[j].is_some() || party.free.contains(&slot),
                "手持ちの空き枠を確認できません"
            );
            let Some(i) = wanted else { continue };
            let p = self.pals.get(i).context("編成の個体が見つかりません")?;
            ensure!(
                p.player == Some(player)
                    && matches!(p.location, Location::Box | Location::Party)
                    && selected.insert(i),
                "手持ちの個体が重複しているか所有者が異なります"
            );
            expected[j] = Some(p.instance);
            changed.insert(p.instance);
            if current[j] != wanted {
                moves.push((i, Location::Party, slot));
                if p.location == Location::Box {
                    freed.push(p.slot);
                }
            }
        }
        ensure!(!selected.is_empty(), "空のセットは適用できません");
        let mut vacant = freed.into_iter().chain(boxes.free.iter().copied());
        for i in current
            .into_iter()
            .flatten()
            .filter(|i| !selected.contains(i))
        {
            let slot = vacant.next().context("ボックスの空き枠が足りません")?;
            moves.push((i, Location::Box, slot));
            changed.insert(self.pals[i].instance);
        }
        ensure!(!moves.is_empty(), "すでに同じ手持ちです");
        let plan = self.plan_moves(g, mode, player, Operation::Move, moves)?;
        let (next, _) = self.publish(plan)?;
        let mut updates = Updates::new();
        super::transform::cache_refresh(&next, player, &mut updates, &changed)?;
        let updated = if updates.is_empty() {
            next
        } else {
            next.rebuild(updates, None)?
        };
        for (j, id) in expected.into_iter().enumerate() {
            let current = updated.pals.iter().find(|p| {
                p.location == Location::Party
                    && p.player == Some(player)
                    && p.slot == (j + 1) as u32
            });
            ensure!(
                current.map(|p| p.instance) == id,
                "手持ちの再照合に失敗しました"
            );
        }
        Ok(updated)
    }
    fn plan_moves(
        &self,
        g: &Game,
        mode: Mode,
        player: usize,
        operation: Operation,
        moves: Vec<(usize, Location, u32)>,
    ) -> Result<Plan> {
        let mut plan = Plan {
            player,
            removed: HashSet::new(),
            entries: vec![],
        };
        let mut used = self.pals.iter().map(|p| p.instance).collect::<HashSet<_>>();
        used.extend(&self.index.active);
        used.extend(self.index.routes.members.keys());
        used.extend(self.index.routes.slots.values());
        if let Some(l) = &self.index.locker {
            used.extend(l.keys());
        }
        for (id, location, slot) in moves {
            let old = self.pals.get(id).context("個体がありません")?;
            if let Some(reason) = self.edit_block(player, old) {
                anyhow::bail!("{}　{reason}", old.id);
            }
            ensure!(
                !cheat_only(old) || mode == Mode::Cheat,
                "Extended mode 専用の個体が含まれます"
            );
            if !archive(old.location) {
                let guild = self.guild(player)?;
                let container = self.container_id(old.location, player)?;
                ensure!(
                    self.index
                        .routes
                        .members
                        .get(&old.instance)
                        .is_some_and(|v| v.0 == guild)
                        && self.index.routes.slots.get(&(container, old.slot - 1))
                            == Some(&old.instance),
                    "ギルド・収納枠の照合に失敗しました"
                );
            }
            let (instance, stats) = if let Operation::Copy { variation, .. } = operation {
                let (id, stats) = g
                    .generate(old, &old.stats, mode, 1, variation)?
                    .pop()
                    .unwrap();
                ensure!(id != ZERO && used.insert(id), "個体IDが重複しました");
                (id, stats)
            } else {
                ensure!(plan.removed.insert(id), "対象が重複しています");
                if matches!(operation, Operation::Delete) {
                    continue;
                }
                if old.location == Location::Global && location != Location::Global {
                    ensure!(
                        !self.index.active.contains(&old.instance)
                            && !self
                                .index
                                .locker
                                .as_ref()
                                .is_some_and(|l| l.contains_key(&old.instance)),
                        "ワールド内に同じIDがあります。複製を使用してください"
                    );
                    g.validate_import(old, mode)?;
                }
                (old.instance, old.stats.clone())
            };
            let mut pal = Pal {
                instance,
                location,
                slot,
                player: world_owner(location, player),
                imported: old.imported
                    || (old.location == Location::Global && location != Location::Global),
                stats,
                ..old.clone()
            };
            if matches!(operation, Operation::Copy { .. }) {
                g.limit_copy_hp(old, &mut pal);
            }
            plan.entries.push(Entry {
                world_row: None,
                source: Some(id),
                pal,
                key: vec![],
                param: vec![],
                uid: ZERO,
            });
        }
        let mut identities = HashSet::new();
        for (id, p) in self.pals.iter().enumerate() {
            if !plan.removed.contains(&id) {
                identities.insert((p.location == Location::Global, p.instance));
            }
        }
        for a in &plan.entries {
            ensure!(
                identities.insert((a.pal.location == Location::Global, a.pal.instance)),
                "移動先に同一IDがあります。複製を使用してください"
            );
        }
        Ok(plan)
    }
}
struct Entry {
    /// Same-world transfers keep the complete original character map row.
    world_row: Option<Vec<u8>>,
    // None is a freshly serialized character, with no source row to capture.
    source: Option<usize>,
    pal: Pal,
    uid: Guid,
    key: Vec<u8>,
    param: Vec<u8>,
}
struct Plan {
    player: usize,
    removed: HashSet<usize>,
    entries: Vec<Entry>,
}
fn key_fields(uid: Guid, id: Guid) -> Vec<u8> {
    let mut v = tag_bytes("PlayerUId", GUID, &uid);
    v.extend(tag_bytes("InstanceId", GUID, &id));
    v.extend(tag_bytes("DebugName", "StrProperty", &[0; 4]));
    v.extend(END);
    v
}
fn slot_fields(id: Guid, index: u32) -> Vec<u8> {
    let mut sub = tag_bytes("ID", GUID, &id);
    sub.extend(END);
    let mut v = tag_bytes("ContainerId", "StructProperty:PalContainerId", &sub);
    v.extend(tag_bytes("SlotIndex", "IntProperty", &index.to_le_bytes()));
    v.extend(END);
    v
}
fn delta_tag(batch: &mut Patches, tag: &Tag, before: isize) -> Result<()> {
    batch.resize(tag, batch.delta - before)
}
fn count_change(
    batch: &mut Patches,
    tag: &Tag,
    before: isize,
    n: usize,
    delta: isize,
) -> Result<()> {
    batch.length(tag.body.start + 4, n, delta)?;
    delta_tag(batch, tag, before)
}
fn storage_row(param: &[u8], key: &[u8]) -> Vec<u8> {
    let mut v = param.to_vec();
    v.extend(tag_bytes("InstanceId", "StructProperty:PalInstanceID", key));
    v.extend(END);
    v
}
const PARAM: &str = "StructProperty:PalIndividualCharacterSaveParameter";
impl Plan {
    fn capture(&mut self, w: &World, d: &[u8], layouts: &[Layout], offset: usize) -> Result<()> {
        for &id in &self.removed {
            let Some(layout) = id.checked_sub(offset).and_then(|i| layouts.get(i)) else {
                continue;
            };
            let f = &layout.fields;
            ensure!(
                f.optional("MapObjectConcreteInstanceIdAssignedToExpedition", GUID)?
                    .is_none_or(|t| t.value::<16>(d).ok() == Some(ZERO)),
                "遠征中の個体はゲーム内で帰還させてから操作してください"
            );
            let p = &w.pals[id];
            if archive(p.location) {
                ensure!(
                    !f.map.contains_key("ItemContainerId")
                        || f.container(d, "ItemContainerId")? == ZERO,
                    "保管中の個体に未解決の持ち物参照があります"
                );
            } else {
                let guild = w.guild(self.player)?;
                ensure!(
                    w.index.routes.members.get(&p.instance) == Some(&(guild, layout.uid)),
                    "所属キーが一致しません"
                );
                let mut value = layout
                    .raw
                    .as_ref()
                    .context("個体情報がありません")?
                    .raw(d)?;
                value.fields()?;
                ensure!(
                    value.take(4)? == [0; 4]
                        && value.take(16)? == guild
                        && value.take(4)? == [0; 4],
                    "個体とギルドの対応を確認できません"
                );
                value.done()?;
            }
        }
        for a in &mut self.entries {
            let Some(source) = a.source else { continue };
            let Some(layout) = source.checked_sub(offset).and_then(|i| layouts.get(i)) else {
                continue;
            };
            let src = &w.pals[source];
            let loc = a.pal.location;
            let f = &layout.fields;
            let mut patch = Patches::default();
            if src.stats != a.pal.stats {
                patch.pal(d, layout, &src.stats, &a.pal.stats)?;
            }
            if a.pal.vitals.hp != src.vitals.hp
                && let Some(limit) = a.pal.vitals.hp
            {
                patch.cap_hp(d, layout, limit)?;
            }
            let cross = src.location == Location::Global && loc != Location::Global;
            a.uid = if cross {
                w.profiles[self.player].user
            } else {
                layout.uid
            };
            if !archive(src.location) {
                ensure!(
                    w.index.routes.members.get(&src.instance)
                        == Some(&(w.guild(self.player)?, layout.uid)),
                    "所属先のキーが不一致です"
                );
            }
            if !archive(loc) {
                let id = w.container_id(loc, self.player)?;
                patch.field(
                    layout,
                    "SlotId",
                    "StructProperty:PalCharacterSlotId",
                    slot_fields(id, a.pal.slot - 1),
                )?;
            } else if !f.map.contains_key("SlotId") {
                patch.field(
                    layout,
                    "SlotId",
                    "StructProperty:PalCharacterSlotId",
                    slot_fields(ZERO, u32::MAX),
                )?;
            }
            if matches!(loc, Location::Camp(_)) {
                patch.clear(layout, "OwnerPlayerUId", GUID)?;
                patch.clear(layout, "OwnedTime", "StructProperty:DateTime")?;
            } else if loc != Location::Global || src.location != Location::Global {
                patch.field(
                    layout,
                    "OwnerPlayerUId",
                    GUID,
                    w.profiles[self.player].user.to_vec(),
                )?;
            }
            if cross {
                if let Some(t) = f.optional("bImportedCharacter", "BoolProperty")? {
                    let pos = t.size_offset + 8;
                    patch.replace(pos..pos + 1, vec![1]);
                } else {
                    patch.field(layout, "bImportedCharacter", "BoolProperty", vec![])?;
                }
            }
            if src.instance != a.pal.instance || loc != src.location {
                patch.clear(
                    layout,
                    "CurrentWorkSuitability",
                    "EnumProperty:EPalWorkSuitability",
                )?;
                patch.clear(
                    layout,
                    "MapObjectConcreteInstanceIdAssignedToExpedition",
                    GUID,
                )?;
                patch.clear(layout, "ItemContainerId", "StructProperty:PalContainerId")?;
            }
            if !archive(src.location) && !archive(loc) {
                if src.instance != a.pal.instance {
                    patch.replace(layout.iid.clone(), a.pal.instance.to_vec());
                }
                patch.resize_pal(layout, patch.delta)?;
                a.world_row = Some(patch.section(d, layout.row.clone())?);
                continue;
            }
            let body = patch.section(d, layout.parameter.body.clone())?;
            a.param = tag_bytes("SaveParameter", PARAM, &body);
            a.key = key_fields(a.uid, a.pal.instance);
        }
        Ok(())
    }

    fn write_sheet(&self, d: &[u8], store: &Storage, sheet: &storage::Sheet) -> Result<Vec<u8>> {
        let mut batch = Patches::default();
        let mut slots = sheet.empty.clone();
        let mut erased = HashSet::new();
        for &id in self.removed.iter().filter(|i| store.range.contains(i)) {
            let i = id - store.range.start;
            let slot = sheet.pals[i].slot;
            slots.insert(slot, sheet.layouts[i].row.clone());
            erased.insert(slot);
        }
        for a in self
            .entries
            .iter()
            .filter(|a| a.pal.location == store.location)
        {
            let target = slots
                .remove(&a.pal.slot)
                .context("保管先の枠が使用中です")?;
            erased.remove(&a.pal.slot);
            ensure!(!a.param.is_empty(), "複製元データがありません");
            let row = storage_row(&a.param, &a.key);
            ensure!(
                batch.delta.saturating_add_unsigned(row.len()) <= codec::LIMIT as isize,
                "保管ファイルが大きすぎます"
            );
            batch.replace(target, row);
        }
        if !erased.is_empty() {
            let empty = if let Some(r) = sheet.empty.values().next() {
                d[r.clone()].to_vec()
            } else {
                let mut fields = tag_bytes("CharacterID", "NameProperty", &text_value("None"));
                fields.extend(END);
                storage_row(
                    &tag_bytes("SaveParameter", PARAM, &fields),
                    &key_fields(ZERO, ZERO),
                )
            };
            for slot in erased {
                batch.replace(slots[&slot].clone(), empty.clone());
            }
        }
        batch.resize(&sheet.inner, batch.delta)?;
        batch.resize(&sheet.outer, batch.delta)?;
        batch.finish(d)
    }

    fn write_level(&self, w: &World, d: &[u8], parsed: &roster::Parsed) -> Result<Vec<u8>> {
        let world = parsed.world.fields(d)?;
        let mut batch = Patches::default();
        let mut removed = HashSet::new();
        let mut release = HashSet::new();
        let mut items = HashSet::new();
        let mut locker = HashSet::new();
        for &i in &self.removed {
            let old = &w.pals[i];
            if old.location == Location::Global {
                continue;
            }
            if old.location == Location::Dimension {
                locker.insert(old.instance);
                continue;
            }
            let layout = &parsed.layouts[i];
            let dest = self.entries.iter().find(|a| a.source == Some(i));
            // Reordering slots within a container keeps the same worker and cargo.
            let leaving = dest.is_none_or(|a| a.pal.location != old.location);
            if leaving {
                release.insert(old.instance);
            }
            if leaving && layout.fields.map.contains_key("ItemContainerId") {
                let id = layout.fields.container(d, "ItemContainerId")?;
                if id != ZERO {
                    ensure!(items.insert(id), "運搬コンテナが重複しています");
                }
            }
            ensure!(removed.insert(old.instance), "対象の個体IDが重複しています");
            batch.replace(layout.row.clone(), vec![]);
        }
        let active = self
            .entries
            .iter()
            .filter(|a| !archive(a.pal.location))
            .collect::<Vec<_>>();
        let mut guilds_added = vec![];
        if !active.is_empty() {
            let guild = w.guild(self.player)?;
            let (_, mut cursor) = parsed.characters.map(d)?;
            cursor.fields()?;
            let v = cursor.fields()?;
            let ver = v.get("CustomVersionData", RAW)?;
            let version = &d[ver.start_offset..ver.body.end];
            let mut records = Vec::new();
            for a in &active {
                if let Some(original) = &a.world_row {
                    ensure!(
                        records.len().saturating_add(original.len()) <= codec::LIMIT,
                        "個体データが大きすぎます"
                    );
                    records.extend(original);
                    guilds_added.extend(a.uid);
                    guilds_added.extend(a.pal.instance);
                    continue;
                }
                ensure!(!a.param.is_empty(), "移動元を確認できません");
                let mut value = Vec::from([0u8; 4]);
                value.extend(&a.param);
                value.extend(END);
                value.extend([0; 4]);
                value.extend(guild);
                value.extend([0; 4]);
                let size = (value.len() - 4) as u32;
                value[..4].copy_from_slice(&size.to_le_bytes());
                records.extend(&a.key);
                records.extend(tag_bytes("RawData", RAW, &value));
                records.extend(version);
                records.extend(END);
                ensure!(records.len() <= codec::LIMIT, "個体データが大きすぎます");
                guilds_added.extend(a.uid);
                guilds_added.extend(a.pal.instance);
            }
            let end = parsed.characters.body.end;
            batch.replace(end..end, records);
        }
        count_change(
            &mut batch,
            &parsed.characters,
            0,
            parsed.occupied.len(),
            active.len() as isize - removed.len() as isize,
        )?;
        if !removed.is_empty() || !active.is_empty() {
            let start = batch.delta;
            let guild = w.guild(self.player)?;
            let group = duplicate::guilds(d, &world)?
                .into_iter()
                .find(|g| g.id == guild)
                .context("ギルドがありません")?;
            let mut records = vec![];
            let end = group.start + group.count * 32;
            for pair in d[group.start..end].as_chunks::<32>().0 {
                if !removed.contains(&pair[16..]) {
                    records.extend_from_slice(pair);
                }
            }
            ensure!(
                records.len() + removed.len() * 32 == group.count * 32,
                "ギルドから個体を特定できません"
            );
            records.extend(guilds_added);
            batch.replace(group.start..end, records);
            batch.length(
                group.start - 4,
                group.count,
                active.len() as isize - removed.len() as isize,
            )?;
            batch.length(
                group.raw.body.start,
                group.raw.body.len() - 4,
                batch.delta - start,
            )?;
            delta_tag(&mut batch, &group.raw, start)?;
            delta_tag(&mut batch, world.get("GroupSaveDataMap", MAP)?, start)?;
            write_slots(w, self.player, d, &world, &mut batch, &removed, &active)?;
            if !release.is_empty() {
                release_work(d, &world, &mut batch, &release)?;
            }
            if !items.is_empty() {
                for (i, layout) in parsed.layouts.iter().enumerate() {
                    if !release.contains(&w.pals[i].instance)
                        && layout.fields.map.contains_key("ItemContainerId")
                    {
                        ensure!(
                            !items.contains(&layout.fields.container(d, "ItemContainerId")?),
                            "共有中の持ち物は解除できません"
                        );
                    }
                }
                release_items(d, &world, &mut batch, items.clone())?;
            }
        }
        if !locker.is_empty()
            || self
                .entries
                .iter()
                .any(|a| a.pal.location == Location::Dimension)
        {
            let tag = world.get(
                "InLockerCharacterInstanceIDArray",
                "SetProperty:StructProperty",
            )?;
            let (n, mut r) = tag.map(d)?;
            let start = batch.delta;
            let mut delta = 0;
            for _ in 0..n {
                let pos = r.offset();
                if locker.remove(&r.fields()?.guid(d, "InstanceId")?) {
                    batch.replace(pos..r.offset(), vec![]);
                    delta -= 1;
                }
            }
            r.done()?;
            ensure!(locker.is_empty(), "ロッカーに対象がありません");
            for a in self
                .entries
                .iter()
                .filter(|a| a.pal.location == Location::Dimension)
            {
                ensure!(!a.key.is_empty(), "ロッカーに追加するIDがありません");
                batch.replace(tag.body.end..tag.body.end, a.key.clone());
                delta += 1;
            }
            count_change(&mut batch, tag, start, n, delta)?;
        }
        batch.resize(&parsed.world, batch.delta)?;
        let out = batch.finish(d)?;
        check_released_items(&out, &items)?;
        let check = roster::parse(&out, &w.profiles, true)?;
        for a in active.iter().filter(|a| a.source.is_none()) {
            let ix = check
                .pals
                .iter()
                .position(|p| p.instance == a.pal.instance)
                .context("生成した個体がありません")?;
            let layout = &check.layouts[ix];
            let container = w.container_id(a.pal.location, self.player)?;
            ensure!(
                layout.uid == a.uid
                    && out[layout.parameter.start_offset..layout.parameter.body.end] == a.param
                    && check.routes.slots.get(&(container, a.pal.slot - 1))
                        == Some(&a.pal.instance),
                "生成後の所有者・スロット・個体データが一致しません"
            );
        }
        let mut members = parsed.routes.members.clone();
        let mut locked = parsed.locker.clone();
        for &i in &self.removed {
            let p = &w.pals[i];
            if !archive(p.location) {
                members.remove(&p.instance);
            }
            if p.location == Location::Dimension {
                locked.as_mut().context("ロッカー不明")?.remove(&p.instance);
            }
        }
        for a in &self.entries {
            if !archive(a.pal.location) {
                members.insert(a.pal.instance, (w.guild(self.player)?, a.uid));
            }
            if a.pal.location == Location::Dimension {
                locked
                    .as_mut()
                    .context("ロッカー不明")?
                    .insert(a.pal.instance, a.uid);
            }
        }
        ensure!(
            members == check.routes.members && locked == check.locker,
            "所属・ロッカーの再検査に失敗しました"
        );
        Ok(out)
    }

    fn loadouts(&self, w: &World, updates: &mut Updates) -> Result<()> {
        let gone = self
            .removed
            .iter()
            .filter_map(|&i| {
                let p = &w.pals[i];
                (!archive(p.location)
                    && !self.entries.iter().any(|a| {
                        a.source == Some(i)
                            && matches!(a.pal.location, Location::Box | Location::Party)
                    }))
                .then_some(p.instance)
            })
            .collect::<HashSet<_>>();
        let path = Path::new("LocalData.sav");
        if gone.is_empty() || !w.files.as_ref().is_some_and(|f| f.contains(path)) {
            return Ok(());
        }
        let d = w.setting_read(updates, path)?;
        let top = gvas::open(&d, "/Script/Pal.PalLocalWorldSaveGame")?;
        let root = top
            .get("SaveData", "StructProperty:PalLocalSaveData")?
            .fields(&d)?;
        let Some(tag) = root.optional("Local_OtomoLoadoutSaveData", ARRAY)? else {
            return Ok(());
        };
        let (n, mut loadouts) = tag.reader(&d).struct_array(
            "Local_OtomoLoadoutSaveData",
            "StructProperty:PalOtomoLoadoutData",
        )?;
        let mut batch = Patches::default();
        for _ in 0..n {
            let preset = loadouts.fields()?;
            let (len, mut r) = preset
                .get("LoadoutPals", ARRAY)?
                .reader(&d)
                .struct_array("LoadoutPals", "StructProperty:PalOtomoLoadoutElementData")?;
            for _ in 0..len {
                let f = r.fields()?;
                let id = f
                    .get("PalInstanceID", "StructProperty:PalInstanceID")?
                    .fields(&d)?
                    .guid(&d, "InstanceId")?;
                if gone.contains(&id) && f.flag("ValidState")? {
                    let pos = f.get("ValidState", "BoolProperty")?.size_offset + 8;
                    batch.replace(pos..pos + 1, vec![0]);
                }
            }
            r.done()?;
        }
        loadouts.done()?;
        let after = batch.finish(&d)?;
        if after != d {
            w.setting_write(updates, path, &after)?;
        }
        Ok(())
    }
}
fn write_slots(
    w: &World,
    player: usize,
    d: &[u8],
    fields: &Fields,
    batch: &mut Patches,
    removed: &HashSet<Guid>,
    active: &[&Entry],
) -> Result<()> {
    let map = fields.get("CharacterContainerSaveData", MAP)?;
    let start = batch.delta;
    let (n, mut r) = map.map(d)?;
    let mut targets = HashMap::<Guid, Vec<&Entry>>::new();
    for a in active {
        targets
            .entry(w.container_id(a.pal.location, player)?)
            .or_default()
            .push(a);
    }
    let mut seen = HashSet::new();
    let mut version = None;
    let mut had_slots = false;
    let mut missing = vec![];
    let mut waiting = Vec::new();
    for _ in 0..n {
        let id = r.fields()?.guid(d, "ID")?;
        let mut v = r.fields()?;
        let reference = v.flag("bReferenceSlot")?;
        let Some(outer) = v.map.remove("Slots") else {
            if !reference && let Some(additions) = targets.remove(&id) {
                let entries = additions
                    .iter()
                    .map(|a| (a.pal.slot - 1, a.uid, a.pal.instance))
                    .collect();
                missing.push((v.terminator, entries));
            }
            continue;
        };
        let (len, inner) = outer
            .reader(d)
            .array_tag("Slots", "StructProperty:PalCharacterSlotSaveData")?;
        had_slots |= !reference && len != 0;
        let mut items = inner.reader(d);
        let mut rest = Vec::new();
        let mut drop_count = 0;
        let mut delta = 0;
        for _ in 0..len {
            let pos = items.offset();
            let f = items.fields()?;
            let raw = f.get("RawData", RAW)?;
            let mut data = raw.raw(d)?;
            let user: Guid = data.take(16)?.try_into()?;
            let instance: Guid = data.take(16)?.try_into()?;
            if !reference
                && version.is_none()
                && raw.body.len() == 42
                && let Some(tag) = f.optional("CustomVersionData", RAW)?
            {
                version = Some(&d[tag.start_offset..tag.body.end]);
            }
            if removed.contains(&instance) {
                ensure!(
                    raw.body.len() == 42
                        && data.take(6)? == [0; 6]
                        && w.index
                            .routes
                            .members
                            .get(&instance)
                            .is_some_and(|v| v.1 == user),
                    "収納枠の所有者や利用状態を確認できません"
                );
                ensure!(
                    !reference && seen.insert(instance),
                    "参照用の枠にも登録されています。ゲーム内で登録を解除してください"
                );
                drop_count += 1;
                delta -= (items.offset() - pos) as isize;
                batch.replace(pos..items.offset(), vec![]);
            } else {
                rest.push((f.integer(d, "SlotIndex")?, pos));
            }
        }
        items.done()?;
        let additions = targets.remove(&id).unwrap_or_default();
        if !additions.is_empty() || drop_count > 0 {
            waiting.push((outer, inner, len, rest, additions, drop_count, delta));
        }
    }
    r.done()?;
    ensure!(
        seen == *removed && targets.is_empty(),
        "収納先と個体の対応が異なります"
    );
    // Empty containers have no slot from which to copy CustomVersionData.
    // Use the supported version only for a world without any real slots.
    // A populated world with unknown rows must still fail closed.
    let empty_version;
    if !had_slots && version.is_none() {
        empty_version = tag_bytes(
            "CustomVersionData",
            RAW,
            &[
                24, 0, 0, 0, 1, 0, 0, 0, 56, 11, 0, 222, 73, 73, 215, 206, 151, 223, 45, 153, 192,
                193, 195, 105, 1, 0, 0, 0,
            ],
        );
        version = Some(empty_version.as_slice());
    }
    for (pos, entries) in missing {
        batch.replace(
            pos..pos,
            duplicate::initial_slots(entries, version.context("枠の形式を確認できません")?),
        );
    }
    for (outer, inner, len, rest, mut adds, drop_count, mut delta) in waiting {
        batch.length(
            outer.body.start,
            len,
            adds.len() as isize - drop_count as isize,
        )?;
        adds.sort_by_key(|a| a.pal.slot);
        for a in adds {
            let slot = a.pal.slot - 1;
            let data = duplicate::slot_row(
                slot,
                a.uid,
                a.pal.instance,
                version.context("枠の形式を確認できません")?,
            );
            delta += data.len() as isize;
            let at = rest
                .iter()
                .find(|(s, _)| *s > slot)
                .map_or(inner.body.end, |&(_, pos)| pos);
            batch.replace(at..at, data);
        }
        batch.resize(&inner, delta)?;
        batch.resize(&outer, delta)?;
    }
    delta_tag(batch, map, start)
}
pub(super) fn release_work(
    d: &[u8],
    world: &Fields,
    batch: &mut Patches,
    removed: &HashSet<Guid>,
) -> Result<()> {
    let Some(work) = world.optional("WorkSaveData", ARRAY)? else {
        return Ok(());
    };
    let (n, inner) = work
        .reader(d)
        .array_tag("WorkSaveData", "StructProperty:PalWorkSaveData")?;
    let mut cursor = inner.reader(d);
    let before = batch.delta;
    for _ in 0..n {
        let row = cursor.fields()?;
        let Some(map) = row.optional("WorkAssignMap", "MapProperty:IntProperty:StructProperty")?
        else {
            continue;
        };
        let (count, mut r) = map.map(d)?;
        let mut change = 0;
        let start = batch.delta;
        for _ in 0..count {
            let pos = r.offset();
            r.take(4)?;
            let entry = r.fields()?;
            let raw = entry.get("RawData", RAW)?;
            ensure!(raw.body.len() == 66, "未対応の作業割り当て形式です");
            let mut data = raw.raw(d)?;
            data.take(37)?;
            if removed.contains(data.take(16)?) {
                batch.replace(pos..r.offset(), vec![]);
                change -= 1;
            }
        }
        r.done()?;
        count_change(batch, map, start, count, change)?;
    }
    cursor.done()?;
    delta_tag(batch, &inner, before)?;
    delta_tag(batch, work, before)
}

// The Pal and its private empty cargo row are gone. A surviving reference
// (for example from a chest) means the container was not private after all.
fn check_released_items(level: &[u8], items: &HashSet<Guid>) -> Result<()> {
    ensure!(
        items.is_empty() || inventory::no_references(items)(level),
        "削除対象を参照するワールド情報があります"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn released_cargo_must_not_leave_a_chest_reference() {
    let items = HashSet::from([[1; 16], [2; 16]]);
    let mut level = vec![0; 7];
    level.extend([2; 16]);
    assert!(check_released_items(&level, &items).is_err());
    level[22] = 3;
    assert!(check_released_items(&level, &items).is_ok());
    assert!(check_released_items(&[1; 16], &HashSet::new()).is_ok());
}

fn release_items(
    d: &[u8],
    world: &Fields,
    batch: &mut Patches,
    mut items: HashSet<Guid>,
) -> Result<()> {
    let map = world.get("ItemContainerSaveData", MAP)?;
    let (n, mut r) = map.map(d)?;
    let before = batch.delta;
    let count = items.len();
    for _ in 0..n {
        let pos = r.offset();
        let id = r.fields()?.guid(d, "ID")?;
        let entry = r.fields()?;
        if items.remove(&id) {
            ensure!(
                entry.get("Slots", ARRAY)?.reader(d).count(100_000)? == 0,
                "運搬中の持ち物があります。ゲーム内で運搬完了後に操作してください"
            );
            batch.replace(pos..r.offset(), vec![]);
        }
    }
    r.done()?;
    ensure!(items.is_empty(), "運搬コンテナが不明です");
    count_change(batch, map, before, n, -(count as isize))
}
