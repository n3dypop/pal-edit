//! Unlocks on the supported fixed-size containers. Never invent extra slots,
//! remove a key, or shrink a container holding items.
use super::*;

#[derive(Clone, Copy)]
struct Family {
    tab: &'static str,
    name: &'static str,
    prefix: &'static str,
    tiers: usize,
    size: u32,
    filter: &'static [u8],
}
const FAMILIES: [Family; 4] = [
    Family {
        tab: "bag",
        name: "拡張ポーチ",
        prefix: "AdditionalInventory_00",
        tiers: 4,
        size: 54,
        filter: &[],
    },
    Family {
        tab: "food",
        name: "エサぶくろ",
        prefix: "AutoMealPouch_Tier",
        tiers: 5,
        size: 5,
        filter: &[8],
    },
    Family {
        tab: "gear",
        name: "アクセサリー枠",
        prefix: "UnlockEquipmentSlot_Accessory_0",
        tiers: 2,
        size: 9,
        filter: &[3, 4, 10],
    },
    Family {
        tab: "loadout",
        name: "追加ホルダー",
        prefix: "UnlockEquipmentSlot_Weapon_0",
        tiers: 2,
        size: 6,
        filter: &[1],
    },
];

fn supported(bag: &Bag, d: &[u8], cap: u32, tags: &[u8]) -> bool {
    let Some(range) = bag.filter.clone() else {
        return false;
    };
    let b = &d[range];
    bag.cap == cap
        && b.len() == 29 + tags.len()
        && b[..4] == ((25 + tags.len()) as u32).to_le_bytes()
        && b[4..8] == (tags.len() as u32).to_le_bytes()
        && b[8..].starts_with(tags)
        && b[8 + tags.len()..].iter().all(|&v| v == 0)
}

impl Family {
    fn label(self, count: usize) -> String {
        match self.tab {
            "bag" => format!("{count} 種・追加 {} 枠", count * 3),
            "food" => format!("{count} 枠"),
            _ => format!("追加 {count} 枠"),
        }
    }
    fn inspect(self, inv: &Inventory, d: &[u8], catalog: &Catalog) -> Result<Vec<String>> {
        let bag = inv.bags.get(self.tab).context("収納先が見つかりません")?;
        let keys = inv.bags.get("key").context("大事なものが見つかりません")?;
        ensure!(
            supported(keys, d, 230, &[9]) && supported(bag, d, self.size, self.filter),
            "未確認の収納形式または枠数です"
        );
        let mut missing = Vec::new();
        for tier in 1..=self.tiers {
            let id = format!("{}{tier}", self.prefix);
            let item = catalog
                .get(&id.to_ascii_lowercase())
                .context("解放品の本体データがありません")?;
            let (kind, amount) = match self.tab {
                "bag" => (66, Some(3.)),
                "loadout" => (55, Some(1.)),
                _ => (55, None),
            };
            ensure!(
                item.id == id
                    && item.class == Class::Stack
                    && item.enabled(Mode::Normal)
                    && item.category == 9
                    && item.subtype == kind
                    && item.extra_slots == amount,
                "解放品の本体データが未対応です"
            );
            let mut slots = keys
                .slots
                .values()
                .filter(|s| s.id.eq_ignore_ascii_case(&id));
            if let Some(slot) = slots.next() {
                ensure!(
                    slots.next().is_none()
                        && slot.count == 1
                        && inv.valid(d, Kind::Key, slot, item)
                        && d[slot.suffix.clone()] == [0; 20],
                    "解放品の形式・数量・重複を確認してください"
                );
            } else {
                missing.push(id);
            }
        }
        let count = self.tiers - missing.len();
        // A conflicting equipped item might still be referenced elsewhere.
        let locked = match self.tab {
            "bag" => (54 - missing.len() as u32 * 3)..54,
            "food" => (count as u32)..5,
            "gear" => (6 + count as u32)..8,
            _ => (4 + count as u32)..6,
        };
        ensure!(
            bag.slots.range(locked).next().is_none(),
            "未解放と推定される枠に所持品があります"
        );
        if self.tab != "bag" {
            ensure!(
                missing
                    .iter()
                    .enumerate()
                    .all(|(n, s)| s == &format!("{}{}", self.prefix, count + n + 1)),
                "解放段階に抜けがあります"
            );
        }
        Ok(missing)
    }
    fn field(self, inv: &Inventory, d: &[u8], catalog: &Catalog, mode: Mode) -> Setting {
        let mut f = Setting {
            category: None,
            key: format!("capacity/{}", self.tab),
            section: "収納拡張".into(),
            name: self.name.into(),
            value: "要確認".into(),
            detail: String::new(),
            control: Control::ReadOnly,
        };
        match self.inspect(inv, d, catalog) {
            Err(e) => f.detail = e.to_string(),
            Ok(missing) => {
                let count = self.tiers - missing.len();
                let free = inv.bags["key"].cap as usize - inv.bags["key"].slots.len();
                f.value = self.label(count);
                f.detail = if missing.is_empty() {
                    "すべての解放品を所持しています".into()
                } else if mode != Mode::Cheat {
                    "解放品の追加は Extended mode 専用です".into()
                } else if free == 0 || inv.version.is_none() {
                    "大事なものの空き枠または保存形式を確認できません".into()
                } else {
                    let mut choices = vec![(count.to_string(), f.value.clone())];
                    for (n, id) in missing.iter().take(free).enumerate() {
                        choices.push((
                            (count + n + 1).to_string(),
                            format!(
                                "{}　{} まで追加",
                                self.label(count + n + 1),
                                catalog[&id.to_ascii_lowercase()].label
                            ),
                        ));
                    }
                    f.value = count.to_string();
                    f.control = Control::Choice(Arc::new(choices));
                    "不足している解放品を順に追加します。持ち物の編集とは別に反映してください。枠数の直接変更や縮小は行いません。".into()
                };
            }
        }
        f
    }
}

pub(super) fn fields(inv: &Inventory, d: &[u8], catalog: &Catalog, mode: Mode) -> Vec<Setting> {
    FAMILIES
        .iter()
        .map(|f| f.field(inv, d, catalog, mode))
        .collect()
}

pub(super) fn apply(
    inv: &Inventory,
    d: &[u8],
    catalog: &Catalog,
    mode: Mode,
    changes: &Changes,
) -> Result<(Vec<u8>, Vec<Verify>)> {
    ensure!(mode == Mode::Cheat, "収納拡張は Extended mode 専用です");
    let keys = inv.bags.get("key").context("大事なものが見つかりません")?;
    let version = &d[inv.version.clone().context("保存形式が不明です")?];
    let mut free = (0..keys.cap).filter(|i| !keys.slots.contains_key(i));
    let mut batch = Patches::default();
    let mut checks = Vec::new();
    let mut seen = 0;
    for family in FAMILIES {
        let f = family.field(inv, d, catalog, mode);
        let Some(value) = changes.get(&f.key) else {
            continue;
        };
        f.check(value)?;
        let missing = family.inspect(inv, d, catalog)?;
        let n = value
            .parse::<usize>()?
            .checked_sub(family.tiers - missing.len())
            .filter(|&n| n > 0 && n <= missing.len())
            .context("解放する段階を選んでください")?;
        seen += 1;
        for id in missing.into_iter().take(n) {
            let i = free.next().context("大事なものの空き枠が不足しています")?;
            let mut data = i.to_le_bytes().to_vec();
            data.extend(1u32.to_le_bytes());
            data.extend(fname(&id)?);
            data.extend([0; 52]);
            let pos = keys
                .slots
                .range(i..)
                .next()
                .map_or(keys.list.inner.body.end, |(_, s)| s.row.start);
            batch.replace(pos..pos, row(&data, version));
            checks.push(Verify {
                bag: "key".into(),
                slot: i,
                id,
                count: 1,
                uid: ZERO,
                wear: None,
            });
        }
    }
    ensure!(
        seen == changes.len() && !checks.is_empty(),
        "収納拡張と他の品目は別々に反映してください"
    );
    keys.list
        .resize(&mut batch, 0, keys.slots.len() + checks.len())?;
    batch.resize(&inv.containers, batch.delta)?;
    batch.resize(&inv.world, batch.delta)?;
    Ok((batch.finish(d)?, checks))
}
