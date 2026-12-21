//! Only create or remove the matching empty, unlocked chest and its storage
//! record together. Never transfer or discard slot data or a live filter ID.
use super::*;
use std::ops::Range;

#[derive(Clone)]
pub(super) struct EmptyBox {
    record: Range<usize>,
    key: usize,
    capacity: u32,
}

impl EmptyBox {
    pub(super) fn supports(&self, name: &str) -> bool {
        matches!(
            (name, self.capacity),
            ("ItemChest_03", 40) | ("ItemChest_04", 54)
        )
    }

    pub(super) fn read(d: &[u8], key: &Fields, row: &Fields, record: Range<usize>) -> Result<Self> {
        let owner = row
            .get("BelongInfo", "StructProperty:PalItemContainerBelongInfo")?
            .fields(d)?;
        let (count, slots) = row
            .get("Slots", "ArrayProperty:StructProperty")?
            .reader(d)
            .array_tag("Slots", "StructProperty:PalItemSlotSaveData")?;
        ensure!(
            key.map.len() == 1
                && row.map.len() == 5
                && row.get("CustomVersionData", RAW)?.body.len() == 48
                && count == 0
                && slots.body.is_empty()
                && owner.map.len() == 2
                && owner.guid(d, "GroupId")? == ZERO
                && !owner.get("bControllableOthers", "BoolProperty")?.flag,
            "空の無施錠チェストを選択してください"
        );
        // The only non-default filter observed on these two models is an
        // exclusion list of item categories. Preserve it byte for byte.
        let mut input = row.raw(d)?;
        ensure!(input.take(12)? == [0; 12], "保管条件を照合できません");
        let mut categories = HashSet::new();
        for _ in 0..input.count(21)? {
            let tag = input.string()?;
            ensure!(
                matches!(
                    tag.as_str(),
                    "Weapon"
                        | "Armor"
                        | "Accessory"
                        | "Glider"
                        | "PalSphere"
                        | "Ammo"
                        | "Food"
                        | "Meal"
                        | "Wood"
                        | "Stone"
                        | "Monster"
                        | "Ore"
                        | "Palegg"
                        | "Proccessing"
                        | "Ingot"
                        | "MaterialOther"
                        | "Blueprint"
                        | "WazaMachine"
                        | "ComsumeUpgrade"
                        | "ConsumeOther"
                        | "Essential"
                ) && categories.insert(tag),
                "収納分類が不正です"
            );
        }
        ensure!(input.take(9)? == [0; 9], "保管の追加情報が不明です");
        input.done()?;
        Ok(Self {
            record,
            key: key.get("ID", "StructProperty:Guid")?.body.start,
            capacity: row.integer(d, "SlotNum")?,
        })
    }

    pub(super) fn patch(
        &self,
        d: &[u8],
        map: &gvas::Tag,
        batch: &mut Patches,
        new_id: Option<Guid>,
    ) -> Result<isize> {
        let (n, _) = map.map(d)?;
        ensure!(
            n > 0
                && (new_id.is_none() || n < 100_000)
                && map.body.start + 8 <= self.record.start
                && self.record.end <= map.body.end,
            "容器の件数または位置が不正です"
        );
        let change = if let Some(uid) = new_id {
            let mut row = d[self.record.clone()].to_vec();
            let at = self.key - self.record.start;
            row[at..at + 16].copy_from_slice(&uid);
            batch.replace(map.body.end..map.body.end, row);
            1
        } else {
            batch.replace(self.record.clone(), vec![]);
            -1
        };
        let delta = change * self.record.len() as isize;
        batch.length(map.body.start + 4, n, change)?;
        batch.resize(map, delta)?;
        Ok(delta)
    }
}
