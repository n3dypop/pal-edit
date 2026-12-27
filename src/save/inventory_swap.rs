//! Drags on the player page. Two slots trade their whole content: item,
//! count, the item's record and its state, so nothing about an item changes
//! but its place. Each drag is one `from>to` pair in order; together they
//! form one permutation of the player's own slots, checked before writing.
use super::*;

pub(super) const FIELD: &str = "swap";
/// The player's own containers. Chests and guild storage are not offered.
const BAGS: [&str; 5] = ["bag", "key", "gear", "loadout", "food"];
/// A container key and a slot index.
pub(super) type At = (String, u32);

fn retain_moves(map: &mut HashMap<At, At>, occupied: impl Fn(&At) -> bool) {
    map.retain(|to, from| to != from && (occupied(to) || occupied(from)));
}

impl Inventory {
    pub(super) fn swap_field(&self) -> Option<Setting> {
        BAGS.iter()
            .any(|b| self.bags.contains_key(*b))
            .then(|| Setting {
                category: None,
                section: "持ち物".into(),
                key: FIELD.into(),
                name: "持ち物の入れ替え".into(),
                detail: "プレイヤー画面のドラッグで指定。入れ物/番号>入れ物/番号 の組".into(),
                value: String::new(),
                control: Control::Text(4000),
            })
    }

    fn at(&self, s: &str) -> Result<At> {
        let (bag, n) = s.split_once('/').context("入れ替えの指定が不正です")?;
        let index = n
            .parse::<u32>()
            .ok()
            .filter(|i| i.to_string() == n)
            .context("入れ替えの指定が不正です")?;
        ensure!(
            BAGS.contains(&bag) && self.bags.get(bag).is_some_and(|b| index < b.cap),
            "入れ替え先の枠が不正です　{s}"
        );
        Ok((bag.to_owned(), index))
    }

    /// Where each slot's content comes from after the swaps in `value`.
    pub(super) fn moves(&self, value: &str) -> Result<HashMap<At, At>> {
        let tokens = value.split_whitespace().collect::<Vec<_>>();
        ensure!(tokens.len() <= 256, "入れ替えが多すぎます");
        let mut map: HashMap<At, At> = HashMap::new();
        for token in tokens {
            let (a, b) = token.split_once('>').context("入れ替えの指定が不正です")?;
            let (a, b) = (self.at(a)?, self.at(b)?);
            ensure!(a != b, "同じ枠どうしは入れ替えられません");
            let from_a = map.get(&a).cloned().unwrap_or_else(|| a.clone());
            let from_b = map.get(&b).cloned().unwrap_or_else(|| b.clone());
            map.insert(a, from_b);
            map.insert(b, from_a);
        }
        // Empty slots have no identity. Ignore empty-to-empty edges only
        // after composing the entire chain of swaps.
        let occupied = |at: &At| self.bags[&at.0].slots.contains_key(&at.1);
        retain_moves(&mut map, occupied);
        Ok(map)
    }

    /// A slot the editor shows read-only: its item cannot move either. A
    /// quest reward is read-only too, but it may move within its container
    /// (`stays`): only its place changes, so the quest sees it still held.
    fn locked_slot(
        &self,
        d: &[u8],
        catalog: &Catalog,
        mode: Mode,
        bag: &Bag,
        slot: &Slot,
        stays: bool,
    ) -> bool {
        if super::super::egg::reserved(&slot.id) {
            return !stays
                || bag.target.kind == Kind::Drop
                || d[slot.suffix.start - 32..slot.suffix.start - 16] != ZERO;
        }
        bag.target.kind == Kind::Drop
            || catalog.get(&slot.id.to_ascii_lowercase()).is_none_or(|i| {
                !i.enabled(mode)
                    || !self.valid(d, bag.target.kind, slot, i)
                    || bag.target.kind == Kind::Key && !unrestricted_key(&slot.id)
            })
    }

    /// Every slot taking part may hold what lands in it, and none of them
    /// is also edited by hand in the same batch.
    pub(super) fn check_moves(
        &self,
        d: &[u8],
        catalog: &Catalog,
        mode: Mode,
        moves: &HashMap<At, At>,
        changes: &Changes,
    ) -> Result<()> {
        for ((key, index), (from_key, from)) in moves {
            let bag = &self.bags[key];
            let title = format!("{} {:02}", bag.target.label, index + 1);
            ensure!(
                ["item", "count", "wear"]
                    .iter()
                    .all(|p| !changes.contains_key(&format!("{key}/{index}/{p}"))),
                "入れ替えた枠は同じ反映で編集できません　{title}"
            );
            match bag.slots.get(index) {
                Some(slot) => {
                    // Where this slot's own content goes.
                    let stays = moves
                        .iter()
                        .find(|(_, f)| f.0 == *key && f.1 == *index)
                        .is_some_and(|(to, _)| to.0 == *key);
                    ensure!(
                        !self.locked_slot(d, catalog, mode, bag, slot, stays),
                        "保護中の品は入れ替えできません　{title}"
                    )
                }
                None => ensure!(
                    self.can_add(bag, *index) && self.version.is_some(),
                    "{title} は使えない枠です"
                ),
            }
            let source = &self.bags[from_key];
            let Some(slot) = source.slots.get(from) else {
                continue;
            };
            ensure!(
                !self.locked_slot(d, catalog, mode, source, slot, from_key == key),
                "保護中の品は入れ替えできません　{} {:02}",
                source.target.label,
                from + 1
            );
            ensure!(self.can_add(bag, *index), "{title} は使えない枠です");
            // A quest reward stays in its own container, where it was held.
            if super::super::egg::reserved(&slot.id) {
                continue;
            }
            let item = catalog
                .get(&slot.id.to_ascii_lowercase())
                .context("本体で品物を確認できません")?;
            let subtype = if bag.target.kind == Kind::Armor {
                ensure!(bag.cap == ARMOR.len() as u32, "装備スロットが未対応です");
                ARMOR[*index as usize]
            } else {
                0
            };
            let filter = Filter {
                kind: bag.target.kind,
                subtype,
                class: Class::Stack,
            };
            ensure!(
                filter.accepts(item, mode),
                "{} は {title} に置けません",
                item.label
            );
        }
        Ok(())
    }

    /// Writes slot `index` of `bag` with the original content of `from`.
    /// Returns the item now there.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn write_move(
        &self,
        d: &[u8],
        batch: &mut Patches,
        bag: &Bag,
        index: u32,
        (from_key, from): &At,
        checks: &mut Vec<Verify>,
        size: &mut usize,
    ) -> Result<Option<String>> {
        let old = bag.slots.get(&index);
        let Some(s) = self.bags.get(from_key).and_then(|b| b.slots.get(from)) else {
            let old = old.context("既に空き枠です")?;
            batch.replace(old.row.clone(), Vec::new());
            *size -= 1;
            // The record moved with the item, so it is not checked as gone.
            checks.push(Verify {
                bag: bag.target.key.clone(),
                slot: index,
                id: EMPTY.into(),
                count: 0,
                uid: ZERO,
                wear: None,
            });
            return Ok(None);
        };
        let mut data = index.to_le_bytes().to_vec();
        data.extend(s.count.to_le_bytes());
        data.extend(fname(&s.id)?);
        data.extend_from_slice(&d[s.suffix.start - 32..s.suffix.start - 16]);
        data.extend(s.dynamic);
        // The last eight bytes are the item's own state, such as food's
        // spoilage timer; the rest is the slot's restriction.
        let carried = &d[s.suffix.clone()];
        let state = &carried[carried
            .len()
            .checked_sub(8)
            .context("所持品の形式が不明です")?..];
        if let Some(slot) = old {
            let mut suffix = d[slot.suffix.clone()].to_vec();
            let end = suffix.len();
            ensure!(end >= 8, "所持品の形式が不明です");
            suffix[end - 8..].copy_from_slice(state);
            data.extend(suffix);
            update_raw(batch, &slot.raw, &data)?;
        } else {
            let version = self
                .version
                .clone()
                .context("収納枠のバージョンを確認できません")?;
            if bag.target.kind == Kind::Armor {
                data.extend([4, 0, 0, 0, 3, 4, 10, 13, 1, 0, 0, 0, ARMOR[index as usize]]);
                data.extend([0; 4]);
            } else {
                data.extend([0; 12]);
            }
            data.extend(state);
            let pos = bag
                .slots
                .range(index..)
                .next()
                .map_or(bag.list.inner.body.end, |(_, s)| s.row.start);
            batch.replace(pos..pos, row(&data, &d[version]));
            *size += 1;
        }
        checks.push(Verify {
            bag: bag.target.key.clone(),
            slot: index,
            id: s.id.clone(),
            count: s.count,
            uid: s.dynamic,
            wear: None,
        });
        Ok(Some(s.id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_swaps_ignore_only_empty_and_unchanged_edges() {
        let a = |index| ("bag".to_string(), index);
        let mut moves = HashMap::from([(a(0), a(8)), (a(8), a(9)), (a(9), a(0)), (a(1), a(1))]);
        retain_moves(&mut moves, |at| at.1 < 2);
        assert_eq!(moves, HashMap::from([(a(0), a(8)), (a(9), a(0))]));
        retain_moves(&mut moves, |_| false);
        assert!(moves.is_empty());
    }
}
