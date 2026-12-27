//! Splice only selected values and their ancestor lengths. Offsets always
//! refer to the immutable source, including when many edits change its size.
use super::{IV, Pal, Stats, codec::LIMIT, gvas::Tag, roster::Layout, training::*};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

fn contains(ids: &[String], key: &str) -> bool {
    ids.iter().any(|id| id.eq_ignore_ascii_case(key))
}

fn validate_list(old: &[String], new: &[String], limit: usize, active: bool) -> Result<()> {
    if old == new {
        return Ok(());
    }
    ensure!(
        new.len() <= limit.max(old.len()) && new.len() <= 4096,
        "スキル数が上限を超えています"
    );
    let mut counts = HashMap::<_, usize>::new();
    for id in old {
        *counts.entry(id.to_ascii_lowercase()).or_default() += 1;
    }
    for id in new {
        let count = counts.entry(id.to_ascii_lowercase()).or_insert(1);
        ensure!(*count > 0, "スキルが重複しています");
        *count -= 1;
        if old.contains(id) {
            continue;
        }
        let name = if active {
            id.strip_prefix("EPalWazaID::")
                .context("技 ID の形式が異なります")?
        } else {
            id.as_str()
        };
        ensure!(
            !name.is_empty()
                && name.len() <= 256
                && !name.eq_ignore_ascii_case("None")
                && name.chars().all(|c| !c.is_control() && c != ':'),
            "不正なスキル ID です"
        );
    }
    Ok(())
}

fn validate(old: &Stats, new: &Stats) -> Result<()> {
    use crate::gate::limits;
    for (before, after) in old.iv.iter().zip(new.iv) {
        ensure!(
            *before == after || after.is_some_and(|v| v <= limits::IV),
            "個体値は 0〜100 の範囲で指定してください"
        );
    }
    ensure!(
        new.level == old.level || matches!(new.level, Some(1..=limits::LEVEL)),
        "レベルは 1〜80 の範囲で指定してください"
    );
    ensure!(
        new.exp == old.exp || matches!(new.exp, Some(0..)),
        "経験値が不正です"
    );
    validate_list(&old.passives, &new.passives, limits::PASSIVES, false)?;
    validate_list(&old.learned, &new.learned, limits::LEARNED, true)?;
    validate_list(&old.equipped, &new.equipped, limits::EQUIPPED, true)?;
    for id in &new.equipped {
        ensure!(
            contains(&new.learned, id)
                || (contains(&old.equipped, id) && !contains(&old.learned, id)),
            "装備する技を習得済みにするか装備から外してください"
        );
    }
    Ok(())
}

fn string(v: &mut Vec<u8>, s: &str) {
    if s.is_ascii() {
        v.extend((s.len() as i32 + 1).to_le_bytes());
        v.extend_from_slice(s.as_bytes());
        v.push(0);
    } else {
        let units = s.encode_utf16();
        v.extend((-(units.clone().count() as i32 + 1)).to_le_bytes());
        v.extend(units.chain([0]).flat_map(u16::to_le_bytes));
    }
}

fn names(d: &[u8], tag: Option<&Tag>, ids: &[String]) -> Result<Vec<u8>> {
    // Retain original FString encodings of existing names, including mod IDs.
    let mut originals = HashMap::new();
    if let Some(tag) = tag {
        let mut r = tag.reader(d);
        for _ in 0..r.count(4096)? {
            let start = r.offset();
            let id = r.string()?;
            originals.insert(id, &d[start..r.offset()]);
        }
        r.done()?;
    }
    let mut out = (ids.len() as u32).to_le_bytes().to_vec();
    for id in ids {
        if let Some(b) = originals.get(id) {
            out.extend_from_slice(b);
        } else {
            string(&mut out, id);
        }
    }
    Ok(out)
}

// Build only absent properties. Retain property GUIDs and other unknown
// header bytes on existing entries, including the nested array descriptor.
pub(super) fn tag_bytes(key: &str, ty: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let (kind, meta) = ty.split_once(':').map_or((ty, None), |(k, m)| (k, Some(m)));
    string(&mut out, key);
    string(&mut out, kind);
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    if let Some(name) = meta {
        string(&mut out, name);
    }
    if kind == "StructProperty" {
        out.extend([0; 16]);
    }
    if kind == "BoolProperty" {
        out.push(1);
    }
    out.push(0);
    out.extend(payload);
    out
}

pub(super) fn text_value(value: &str) -> Vec<u8> {
    let mut v = vec![];
    string(&mut v, value);
    v
}

fn work_array(d: &[u8], tag: Option<&Tag>, before: &Training, after: &Training) -> Result<Vec<u8>> {
    let mut seen = [false; WORK_COUNT];
    let mut items = vec![];
    let mut count = 0u32;
    let mut original = None;
    if let Some(t) = tag {
        let (n, inner) = t.reader(d).array_tag(WORK, ENTRY)?;
        let mut r = inner.reader(d);
        for _ in 0..n {
            let start = r.offset();
            let f = r.fields()?;
            count += 1;
            if let Some(i) = work_index(d, &f)? {
                seen[i] = true;
                if before.work[i] != after.work[i] {
                    let value = after.work[i].to_le_bytes();
                    if let Some(rank) = f.optional("Rank", "IntProperty")? {
                        ensure!(rank.body.len() == 4, "作業適性ランクのサイズが不正です");
                        items.extend_from_slice(&d[start..rank.body.start]);
                        items.extend(value);
                        items.extend_from_slice(&d[rank.body.end..r.offset()]);
                    } else {
                        items.extend_from_slice(&d[start..f.terminator]);
                        items.extend(tag_bytes("Rank", "IntProperty", &value));
                        items.extend_from_slice(&d[f.terminator..r.offset()]);
                    }
                    continue;
                }
            }
            items.extend_from_slice(&d[start..r.offset()]);
        }
        r.done()?;
        original = Some(inner);
    }
    for (i, id) in WORK_IDS.iter().enumerate() {
        if seen[i] || after.work[i] == 0 {
            continue;
        }
        let name = format!("EPalWorkSuitability::{id}");
        items.extend(tag_bytes("WorkSuitability", KIND, &text_value(&name)));
        items.extend(tag_bytes(
            "Rank",
            "IntProperty",
            &after.work[i].to_le_bytes(),
        ));
        string(&mut items, "None");
        count += 1;
    }
    let mut out = count.to_le_bytes().to_vec();
    if let Some(inner) = original {
        out.extend_from_slice(&d[inner.start_offset..inner.size_offset]);
        out.extend((items.len() as u32).to_le_bytes());
        out.extend_from_slice(&d[inner.size_offset + 4..inner.body.start]);
        out.extend(items);
    } else {
        out.extend(tag_bytes(WORK, ENTRY, &items));
    }
    Ok(out)
}

#[derive(Default)]
pub(super) struct Patches {
    changes: Vec<(Range<usize>, Vec<u8>)>,
    pub(super) delta: isize,
}

impl Patches {
    pub(super) fn replace(&mut self, r: Range<usize>, v: Vec<u8>) {
        self.delta += v.len() as isize - r.len() as isize;
        self.changes.push((r, v));
    }

    pub(super) fn length(&mut self, offset: usize, n: usize, delta: isize) -> Result<()> {
        if delta != 0 {
            let size = n
                .checked_add_signed(delta)
                .filter(|&len| len <= LIMIT)
                .context("更新後のサイズが範囲外です")?;
            self.replace(offset..offset + 4, (size as u32).to_le_bytes().to_vec());
        }
        Ok(())
    }

    pub(super) fn resize(&mut self, tag: &Tag, delta: isize) -> Result<()> {
        self.length(tag.size_offset, tag.body.len(), delta)
    }

    pub(super) fn field(
        &mut self,
        layout: &Layout,
        key: &str,
        ty: &str,
        payload: Vec<u8>,
    ) -> Result<()> {
        if let Some(tag) = layout.fields.optional(key, ty)? {
            self.resize(tag, payload.len() as isize - tag.body.len() as isize)?;
            self.replace(tag.body.clone(), payload);
        } else {
            // Omitted defaults are added only for an explicitly changed value.
            let tag = tag_bytes(key, ty, &payload);
            let pos = layout.fields.terminator;
            self.replace(pos..pos, tag);
        }
        Ok(())
    }

    pub(super) fn clear(&mut self, layout: &Layout, key: &str, ty: &str) -> Result<()> {
        if let Some(t) = layout.fields.optional(key, ty)? {
            self.replace(t.start_offset..t.body.end, Vec::new());
        }
        Ok(())
    }

    fn training(&mut self, d: &[u8], l: &Layout, a: &Training, b: &Training) -> Result<()> {
        b.validate(a)?;
        if a.nickname != b.nickname {
            for key in ["NickName", "FilteredNickName"] {
                if b.nickname.is_empty() && l.raw.is_some() {
                    self.clear(l, key, "StrProperty")?;
                } else {
                    self.field(l, key, "StrProperty", text_value(&b.nickname))?;
                }
            }
        }
        if a.gender != b.gender {
            if b.gender.is_empty() {
                if l.raw.is_some() {
                    self.clear(l, "Gender", GENDER)?;
                } else {
                    self.field(l, "Gender", GENDER, text_value("EPalGenderType::None"))?;
                }
            } else {
                self.field(l, "Gender", GENDER, text_value(&b.gender))?;
            }
        }
        if a.awakened != b.awakened {
            // BoolProperty stores the bit after size and index, outside its zero-length body.
            if let Some(t) = l.fields.optional("bIsAwakening", "BoolProperty")? {
                let pos = t.size_offset + 8;
                self.replace(pos..pos + 1, vec![u8::from(b.awakened)]);
            } else if b.awakened {
                self.field(l, "bIsAwakening", "BoolProperty", Vec::new())?;
            }
        }
        if a.sealed != b.sealed {
            // The same layout as bIsAwakening: the bit after size and index.
            if let Some(t) = l.fields.optional("bIsPartnerSkillSealed", "BoolProperty")? {
                let pos = t.size_offset + 8;
                self.replace(pos..pos + 1, vec![u8::from(b.sealed)]);
            } else if b.sealed {
                self.field(l, "bIsPartnerSkillSealed", "BoolProperty", Vec::new())?;
            }
        }
        for (k, x, y) in SOULS
            .into_iter()
            .enumerate()
            .map(|(i, k)| (k, a.souls[i], b.souls[i]))
            .chain([
                ("Rank", a.rank, b.rank),
                ("FavoriteIndex", a.favorite, b.favorite),
            ])
        {
            if x != y {
                self.field(l, k, "ByteProperty:None", vec![y])?;
            }
        }
        if a.progress != b.progress {
            if b.progress == 0 && l.raw.is_some() {
                self.clear(l, "RankUpExp", "UInt16Property")?;
            } else {
                self.field(
                    l,
                    "RankUpExp",
                    "UInt16Property",
                    b.progress.to_le_bytes().to_vec(),
                )?;
            }
        }
        if a.friendship != b.friendship {
            self.field(
                l,
                "FriendshipPoint",
                "IntProperty",
                b.friendship.to_le_bytes().to_vec(),
            )?;
        }
        // Conditions: the healthy value is the property left out, as the
        // game writes it.
        for (key, ty, x, y, list, e) in [
            (
                "PhysicalHealth",
                super::training::HEALTH,
                a.health,
                b.health,
                &super::training::HEALTHS[..],
                "EPalStatusPhysicalHealthType",
            ),
            (
                "HungerType",
                super::training::HUNGER,
                a.hunger,
                b.hunger,
                &super::training::HUNGERS[..],
                "EPalStatusHungerType",
            ),
        ] {
            if x != y {
                if y == 0 {
                    self.clear(l, key, ty)?;
                } else {
                    let name = list.get(usize::from(y)).context("状態の値が不正です")?;
                    self.field(l, key, ty, text_value(&format!("{e}::{name}")))?;
                }
            }
        }
        if a.sick != b.sick {
            match b.sick {
                None => self.clear(l, "WorkerSick", super::training::SICK)?,
                Some(i) => {
                    let name = super::SICKNESSES
                        .get(usize::from(i))
                        .context("病気の種類が不正です")?;
                    self.field(
                        l,
                        "WorkerSick",
                        super::training::SICK,
                        text_value(&format!("EPalBaseCampWorkerSickType::{name}")),
                    )?;
                }
            }
        }
        if a.work != b.work {
            self.field(
                l,
                WORK,
                ARRAY,
                work_array(d, l.fields.optional(WORK, ARRAY)?, a, b)?,
            )?;
        }
        Ok(())
    }

    /// Lowers the saved current HP to `cap` when it is above it. HP is
    /// never raised by an edit.
    pub(super) fn cap_hp(&mut self, d: &[u8], layout: &Layout, cap: i64) -> Result<()> {
        if let Some(t) = layout
            .fields
            .optional("Hp", "StructProperty:FixedPoint64")?
        {
            let hp = t.fields(d)?;
            let value = hp.get("Value", "Int64Property")?;
            if i64::from_le_bytes(value.value(d)?) > cap {
                self.replace(value.body.clone(), cap.to_le_bytes().to_vec());
            }
        }
        Ok(())
    }

    pub(super) fn pal(
        &mut self,
        d: &[u8],
        layout: &Layout,
        old: &Stats,
        new: &Stats,
    ) -> Result<()> {
        validate(old, new)?;
        self.training(d, layout, &old.training, &new.training)?;
        for ((key, a), b) in IV
            .into_iter()
            .chain(["Level"])
            .zip(old.iv.into_iter().chain([old.level]))
            .zip(new.iv.into_iter().chain([new.level]))
        {
            if a != b {
                self.field(
                    layout,
                    key,
                    "ByteProperty:None",
                    vec![b.context("数値を削除できません")?],
                )?;
            }
        }
        if old.exp != new.exp {
            self.field(
                layout,
                "Exp",
                "Int64Property",
                new.exp
                    .context("経験値を削除できません")?
                    .to_le_bytes()
                    .to_vec(),
            )?;
        }
        for (key, ty, a, b) in [
            (
                "PassiveSkillList",
                "ArrayProperty:NameProperty",
                &old.passives,
                &new.passives,
            ),
            (
                "MasteredWaza",
                "ArrayProperty:EnumProperty",
                &old.learned,
                &new.learned,
            ),
            (
                "EquipWaza",
                "ArrayProperty:EnumProperty",
                &old.equipped,
                &new.equipped,
            ),
        ] {
            if a != b {
                self.field(
                    layout,
                    key,
                    ty,
                    names(d, layout.fields.optional(key, ty)?, b)?,
                )?;
            }
        }
        Ok(())
    }
    pub(super) fn resize_pal(&mut self, layout: &Layout, growth: isize) -> Result<()> {
        self.resize(&layout.parameter, growth)?;
        if let Some(raw) = &layout.raw {
            self.resize(raw, growth)?;
            self.length(raw.body.start, raw.body.len() - 4, growth)?;
        }
        Ok(())
    }

    pub(super) fn finish(self, d: &[u8]) -> Result<Vec<u8>> {
        self.section(d, 0..d.len())
    }
    pub(super) fn section(mut self, d: &[u8], bounds: Range<usize>) -> Result<Vec<u8>> {
        self.changes.sort_by_key(|(range, _)| range.start);
        let size = bounds
            .len()
            .checked_add_signed(self.delta)
            .filter(|&n| n <= LIMIT)
            .context("編集結果のサイズが範囲外です")?;
        let mut result = Vec::with_capacity(size);
        let mut pos = bounds.start;
        for (range, body) in self.changes {
            result.extend_from_slice(
                d.get(pos..range.start)
                    .context("編集対象のバイト範囲が重複しています")?,
            );
            result.extend(body);
            pos = range.end;
        }
        result.extend_from_slice(
            d.get(pos..bounds.end)
                .context("編集範囲がファイル末尾を超えています")?,
        );
        ensure!(result.len() == size, "更新後のサイズが一致しません");
        Ok(result)
    }
}

/// Max HP after an edit, by pal index, for edits that lower it.
pub type HpCaps = BTreeMap<usize, i64>;

pub(super) fn modifications(
    d: &[u8],
    pals: &[Pal],
    layouts: &[Layout],
    edits: &BTreeMap<usize, Stats>,
    caps: &HpCaps,
) -> Result<Patches> {
    let mut batch = Patches::default();
    for (&i, new) in edits {
        let pal = pals.get(i).context("個体がありません")?;
        if new == &pal.stats {
            continue;
        }
        ensure!(pal.editable, "この個体は閲覧のみです");
        let start = batch.delta;
        batch.pal(d, &layouts[i], &pal.stats, new)?;
        if let Some(&cap) = caps.get(&i) {
            batch.cap_hp(d, &layouts[i], cap)?;
        }
        batch.resize_pal(&layouts[i], batch.delta - start)?;
    }
    Ok(batch)
}
