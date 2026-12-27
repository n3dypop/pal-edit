//! Bounded, non-recursive reader for the UE 5.1 tagged property format.
//! Only open known structures. The caller retains offsets into the original stream.
use anyhow::{Context, Result, ensure};
use std::{collections::HashMap, ops::Range};

pub(super) type Guid = [u8; 16];

pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn offset(&self) -> usize {
        self.pos
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        ensure!(
            n <= self.bytes.len() - self.pos,
            "プロパティの範囲を超えました"
        );
        self.pos += n;
        Ok(&self.bytes[self.pos - n..self.pos])
    }

    pub fn done(self) -> Result<()> {
        ensure!(
            self.pos == self.bytes.len(),
            "セーブデータに未解析の末尾があります"
        );
        Ok(())
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    pub fn count(&mut self, limit: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        ensure!(n <= limit, "データの要素数が上限を超えました");
        Ok(n)
    }

    pub fn string(&mut self) -> Result<String> {
        let len = self.u32()? as i32;
        ensure!(len.unsigned_abs() <= 65_536, "長すぎる文字列です");
        if len == 0 {
            return Ok(String::new());
        }
        let text = if len > 0 {
            let b = self.take(len as usize)?;
            ensure!(b.last() == Some(&0), "文字列の終端がありません");
            std::str::from_utf8(&b[..b.len() - 1])?.to_owned()
        } else {
            let b = self.take((-len * 2) as usize)?;
            ensure!(b.ends_with(&[0, 0]), "UTF-16 文字列の終端がありません");
            let units = b[..b.len() - 2]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>();
            String::from_utf16(&units)?
        };
        ensure!(!text.contains('\0'), "不正な文字列です");
        Ok(text)
    }

    fn property(&mut self, start_offset: usize) -> Result<Tag> {
        let mut ty = self.string()?;
        ensure!(
            !ty.is_empty() && !ty.contains(':'),
            "不正なプロパティ型です"
        );
        let size_offset = self.pos;
        let size = self.u32()? as usize;
        ensure!(self.u32()? == 0, "未対応の固定長配列です");
        let mut flag = false;
        let metadata = match ty.as_str() {
            "BoolProperty" => {
                let value = self.byte()?;
                ensure!(value <= 1 && size == 0, "不正な真偽値です");
                flag = value == 1;
                0
            }
            "ArrayProperty" | "ByteProperty" | "EnumProperty" | "SetProperty"
            | "StructProperty" => 1,
            "MapProperty" => 2,
            _ => 0,
        };
        let is_struct = ty == "StructProperty";
        for _ in 0..metadata {
            ty.push(':');
            ty.push_str(&self.string()?);
        }
        if is_struct {
            self.take(16)?;
        }
        let has_guid = self.byte()?;
        ensure!(has_guid <= 1, "不正なプロパティ識別子です");
        if has_guid == 1 {
            self.take(16)?;
        }
        let start = self.pos;
        self.take(size)?;
        Ok(Tag {
            start_offset,
            ty,
            flag,
            size_offset,
            body: start..self.pos,
        })
    }

    pub fn fields(&mut self) -> Result<Fields> {
        let mut map = HashMap::new();
        loop {
            let terminator = self.pos;
            let name = self.string()?;
            if name == "None" {
                return Ok(Fields { map, terminator });
            }
            ensure!(
                !name.is_empty() && map.len() < 4096,
                "不正なプロパティ一覧です"
            );
            ensure!(
                map.insert(name, self.property(terminator)?).is_none(),
                "同名のプロパティが重複しています"
            );
        }
    }

    pub fn struct_array(&mut self, name: &str, ty: &str) -> Result<(usize, Reader<'a>)> {
        let (count, tag) = self.array_tag(name, ty)?;
        Ok((count, tag.reader(self.bytes)))
    }
    pub fn array_tag(&mut self, name: &str, ty: &str) -> Result<(usize, Tag)> {
        let count = self.count(100_000)?;
        let start = self.pos;
        ensure!(self.string()? == name, "配列名を確認できません");
        let tag = self.property(start)?;
        ensure!(
            tag.ty == ty && self.pos == self.bytes.len(),
            "構造体配列の形式が異なります"
        );
        Ok((count, tag))
    }
}

pub(super) struct Tag {
    pub start_offset: usize,
    ty: String,
    pub flag: bool,
    pub size_offset: usize,
    pub body: Range<usize>,
}

impl Tag {
    pub fn reader<'a>(&self, d: &'a [u8]) -> Reader<'a> {
        Reader {
            bytes: &d[..self.body.end],
            pos: self.body.start,
        }
    }

    pub fn fields(&self, d: &[u8]) -> Result<Fields> {
        let mut r = self.reader(d);
        let f = r.fields()?;
        r.done()?;
        Ok(f)
    }

    pub fn text(&self, d: &[u8]) -> Result<String> {
        let mut r = self.reader(d);
        let t = r.string()?;
        r.done()?;
        Ok(t)
    }

    pub fn value<const N: usize>(&self, d: &[u8]) -> Result<[u8; N]> {
        d[self.body.clone()]
            .try_into()
            .map_err(|_| anyhow::anyhow!("値の長さが異なります"))
    }

    pub fn map<'a>(&self, d: &'a [u8]) -> Result<(usize, Reader<'a>)> {
        let mut r = self.reader(d);
        ensure!(r.u32()? == 0, "削除情報付きのマップには未対応です");
        Ok((r.count(100_000)?, r))
    }

    pub fn raw<'a>(&self, d: &'a [u8]) -> Result<Reader<'a>> {
        let mut r = self.reader(d);
        ensure!(
            r.u32()? as usize + 4 == self.body.len(),
            "RawData の長さが一致しません"
        );
        Ok(r)
    }
}

pub(super) struct Fields {
    pub map: HashMap<String, Tag>,
    pub terminator: usize,
}

impl Fields {
    pub fn optional(&self, name: &str, ty: &str) -> Result<Option<&Tag>> {
        let tag = self.map.get(name);
        if let Some(t) = tag {
            ensure!(t.ty == ty, "{name} の形式が異なります");
        }
        Ok(tag)
    }

    pub fn get(&self, name: &str, ty: &str) -> Result<&Tag> {
        self.optional(name, ty)?
            .with_context(|| format!("{name} がありません"))
    }

    pub fn guid(&self, d: &[u8], name: &str) -> Result<Guid> {
        self.get(name, "StructProperty:Guid")?.value(d)
    }

    pub fn integer(&self, d: &[u8], name: &str) -> Result<u32> {
        Ok(u32::from_le_bytes(self.get(name, "IntProperty")?.value(d)?))
    }

    pub fn raw<'a>(&self, d: &'a [u8]) -> Result<Reader<'a>> {
        self.get("RawData", "ArrayProperty:ByteProperty")?.raw(d)
    }

    pub fn flag(&self, name: &str) -> Result<bool> {
        Ok(self.optional(name, "BoolProperty")?.is_some_and(|t| t.flag))
    }

    pub fn container(&self, d: &[u8], name: &str) -> Result<Guid> {
        self.get(name, "StructProperty:PalContainerId")?
            .fields(d)?
            .guid(d, "ID")
    }
}

pub(super) fn open(d: &[u8], class: &str) -> Result<Fields> {
    let mut r = Reader { bytes: d, pos: 0 };
    ensure!(
        r.take(4)? == b"GVAS" && r.u32()? == 3,
        "未対応の GVAS ヘッダです"
    );
    r.take(8)?; // UE4 and UE5 package versions
    ensure!(r.take(4)? == [5, 0, 1, 0], "未対応のエンジン版です");
    r.take(6)?; // patch and changelist
    r.string()?;
    ensure!(r.u32()? == 3, "未対応のカスタムバージョン形式です");
    let count = r.count(4096)?;
    r.take(count * 20)?;
    ensure!(r.string()? == class, "セーブの種類が異なります");
    let fields = r.fields()?;
    ensure!(r.take(4)? == [0; 4], "GVAS の終端が異なります");
    r.done()?;
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{
        duplicate,
        edit::{tag_bytes, text_value},
        training,
    };

    fn fields(data: &[u8]) -> Result<Fields> {
        let mut reader = Reader {
            bytes: data,
            pos: 0,
        };
        let fields = reader.fields()?;
        reader.done()?;
        Ok(fields)
    }

    #[test]
    fn first_slot_array_has_the_normal_layout() -> Result<()> {
        let version = tag_bytes("CustomVersionData", "ArrayProperty:ByteProperty", &[0; 4]);
        let mut data =
            duplicate::initial_slots(vec![(4, [1; 16], [2; 16]), (0, [3; 16], [4; 16])], &version);
        data.extend(text_value("None"));
        let f = fields(&data)?;
        let (n, mut entries) = f
            .get("Slots", training::ARRAY)?
            .reader(&data)
            .struct_array("Slots", "StructProperty:PalCharacterSlotSaveData")?;
        assert_eq!(n, 2);
        for (slot, owner, pal) in [(0, 3, 4), (4, 1, 2)] {
            let entry = entries.fields()?;
            assert_eq!(entry.integer(&data, "SlotIndex")?, slot);
            let mut raw = entry.raw(&data)?;
            assert_eq!(raw.take(16)?, [owner; 16]);
            assert_eq!(raw.take(16)?, [pal; 16]);
            assert_eq!(raw.take(6)?, [0; 6]);
            raw.done()?;
            let v = entry.get("CustomVersionData", "ArrayProperty:ByteProperty")?;
            assert_eq!(data[v.start_offset..v.body.end], version);
        }
        entries.done()
    }

    #[test]
    fn unknown_conditions_cannot_be_reset_to_defaults() -> Result<()> {
        let none = text_value("None");
        let clean = training::Training::read(&none, &fields(&none)?)?;
        assert_eq!((clean.health, clean.hunger, clean.sick), (0, 0, None));
        for (key, ty) in [
            ("PhysicalHealth", training::HEALTH),
            ("HungerType", training::HUNGER),
            ("WorkerSick", training::SICK),
        ] {
            let mut bytes = tag_bytes(key, ty, &text_value("Future::Unknown"));
            bytes.extend(&none);
            let old = training::Training::read(&bytes, &fields(&bytes)?)?;
            assert!(clean.validate(&old).is_err());
            let mut renamed = old.clone();
            renamed.nickname = "Renamed".to_owned();
            renamed.validate(&old)?;
        }
        Ok(())
    }
}
