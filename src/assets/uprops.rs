//! Decoder for cooked, unversioned Unreal property data using the layouts in
//! `reflect`. Unknown struct encodings are rejected rather than skipped, so
//! a row either decodes completely or not at all.
use super::reader::Reader;
use super::reflect::{EnumDef, Kind, Reflection, StructDef, Type};
use anyhow::{Context, Result, bail, ensure};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// A decoded value. Zero-masked (default) fields are kept as `Default` so
/// "not set in the cooked data" is distinguishable from an explicit value.
///
/// JSON form: scalars as themselves, `Default` as null, `List` as an array,
/// `Fields` as an object in declaration order, `Pairs` as `{"$pairs": [...]}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    /// Unsigned values outside the signed range.
    UInt(u64),
    Float(f64),
    Text(String),
    List(Vec<Value>),
    Pairs(Vec<(Value, Value)>),
    Fields(Vec<(Arc<str>, Value)>),
    Default,
}

const PAIRS: &str = "$pairs";

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Bool(b) => s.serialize_bool(*b),
            Value::Int(n) => s.serialize_i64(*n),
            Value::UInt(n) => s.serialize_u64(*n),
            Value::Float(f) => s.serialize_f64(*f),
            Value::Text(t) => s.serialize_str(t),
            Value::Default => s.serialize_unit(),
            Value::List(l) => {
                let mut q = s.serialize_seq(Some(l.len()))?;
                for v in l {
                    q.serialize_element(v)?;
                }
                q.end()
            }
            Value::Pairs(p) => {
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry(PAIRS, p)?;
                m.end()
            }
            Value::Fields(f) => {
                let mut m = s.serialize_map(Some(f.len()))?;
                for (k, v) in f {
                    m.serialize_entry(&**k, v)?;
                }
                m.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Value;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a decoded property value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
                Ok(Value::Bool(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
                Ok(Value::Int(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
                Ok(Value::unsigned(v))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
                Ok(Value::Float(v))
            }
            fn visit_str<E>(self, v: &str) -> Result<Value, E> {
                Ok(Value::Text(v.to_owned()))
            }
            fn visit_string<E>(self, v: String) -> Result<Value, E> {
                Ok(Value::Text(v))
            }
            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Default)
            }
            fn visit_none<E>(self) -> Result<Value, E> {
                Ok(Value::Default)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let mut out = vec![];
                while let Some(v) = a.next_element()? {
                    out.push(v);
                }
                Ok(Value::List(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let mut out = vec![];
                while let Some(k) = a.next_key::<String>()? {
                    if k == PAIRS && out.is_empty() {
                        let p: Vec<(Value, Value)> = a.next_value()?;
                        if a.next_key::<String>()?.is_some() {
                            return Err(de::Error::custom("$pairs に余分な項目があります"));
                        }
                        return Ok(Value::Pairs(p));
                    }
                    out.push((Arc::from(k), a.next_value()?));
                }
                Ok(Value::Fields(out))
            }
        }
        d.deserialize_any(V)
    }
}

impl Value {
    pub(crate) fn unsigned(n: u64) -> Self {
        i64::try_from(n).map_or(Self::UInt(n), Self::Int)
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Fields(f) => f.iter().find(|(n, _)| &**n == name).map(|(_, v)| v),
            _ => None,
        }
    }
    /// Integer, float, bool, or the zero default.
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::UInt(n) => Some(*n as f64),
            Value::Float(n) => Some(*n),
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            Value::Default => Some(0.),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn list(&self) -> &[Value] {
        match self {
            Value::List(v) => v,
            _ => &[],
        }
    }
    pub fn is_default(&self) -> bool {
        matches!(self, Value::Default)
    }

    /// Short human-readable form for tables and diffs.
    pub fn display(&self) -> String {
        match self {
            Value::Bool(b) => if *b { "true" } else { "false" }.into(),
            Value::Int(n) => n.to_string(),
            Value::UInt(n) => n.to_string(),
            Value::Float(n) => {
                let s = format!("{n:.4}");
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
            Value::Text(s) => s.clone(),
            Value::Default => "—".into(),
            Value::List(v) => {
                let parts: Vec<_> = v.iter().take(12).map(Value::display).collect();
                let more = if v.len() > 12 { ", …" } else { "" };
                format!("[{}{more}]", parts.join(", "))
            }
            Value::Pairs(v) => {
                let parts: Vec<_> = v
                    .iter()
                    .take(12)
                    .map(|(k, v)| format!("{}: {}", k.display(), v.display()))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            Value::Fields(f) => {
                let parts: Vec<_> = f
                    .iter()
                    .filter(|(_, v)| !v.is_default())
                    .take(12)
                    .map(|(k, v)| format!("{k}={}", v.display()))
                    .collect();
                format!("({})", parts.join(", "))
            }
        }
    }
}

pub(super) struct Decoder<'a> {
    pub names: &'a [String],
}

/// Structs serialized natively or as raw memory rather than as properties.
fn native(r: &mut Reader, name: &str) -> Result<Option<Value>> {
    let f64s = |r: &mut Reader, n: usize| -> Result<Value> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(Value::Float(f64::from_le_bytes(r.take(8)?.try_into()?)));
        }
        Ok(Value::List(out))
    };
    let f32s = |r: &mut Reader, n: usize| -> Result<Value> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(Value::Float(f64::from(f32::from_le_bytes(
                r.take(4)?.try_into()?,
            ))));
        }
        Ok(Value::List(out))
    };
    let i32s = |r: &mut Reader, n: usize| -> Result<Value> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(Value::Int(i64::from(r.u32()? as i32)));
        }
        Ok(Value::List(out))
    };
    Ok(Some(match name {
        "Vector" | "Rotator" => f64s(r, 3)?,
        "Vector2D" => f64s(r, 2)?,
        "Vector4" | "Quat" => f64s(r, 4)?,
        "Vector3f" | "Rotator3f" => f32s(r, 3)?,
        "Vector2f" => f32s(r, 2)?,
        "LinearColor" => f32s(r, 4)?,
        "IntPoint" => i32s(r, 2)?,
        "IntVector" => i32s(r, 3)?,
        "Box" => {
            let v = f64s(r, 6)?;
            r.take(1)?;
            v
        }
        "Box2D" => {
            let v = f64s(r, 4)?;
            r.take(1)?;
            v
        }
        "Color" => {
            let b = r.take(4)?;
            Value::Text(format!("#{:02X}{:02X}{:02X}{:02X}", b[2], b[1], b[0], b[3]))
        }
        "Guid" => {
            let b = r.take(16)?;
            Value::Text(b.iter().map(|x| format!("{x:02x}")).collect())
        }
        "DateTime" | "Timespan" => Value::Int(r.u64()? as i64),
        "FrameNumber" => Value::Int(i64::from(r.u32()? as i32)),
        // Three mode bytes, then time, value and four tangent numbers.
        "RichCurveKey" => {
            r.take(3)?;
            f32s(r, 6)?
        }
        _ => return Ok(None),
    }))
}

impl Decoder<'_> {
    fn name(&self, r: &mut Reader) -> Result<Value> {
        Ok(Value::Text(r.name(self.names)?))
    }

    fn soft_path(&self, r: &mut Reader) -> Result<Value> {
        let package = r.name(self.names)?;
        let asset = r.name(self.names)?;
        let sub = r.string()?;
        Ok(Value::Text(
            match (package.as_str(), asset.as_str(), sub.is_empty()) {
                ("None", "None", true) => String::new(),
                (_, _, true) => format!("{package}.{asset}"),
                _ => format!("{package}.{asset}:{sub}"),
            },
        ))
    }

    fn text(&self, r: &mut Reader) -> Result<Value> {
        let _flags = r.u32()?;
        let history = r.take(1)?[0] as i8;
        Ok(match history {
            -1 => {
                if r.u32()? != 0 {
                    Value::Text(r.string()?)
                } else {
                    Value::Text(String::new())
                }
            }
            0 => {
                let _namespace = r.string()?;
                let _key = r.string()?;
                Value::Text(r.string()?)
            }
            11 => {
                let table = r.name(self.names)?;
                let key = r.string()?;
                Value::Text(format!("{table}:{key}"))
            }
            n => bail!("未対応のテキスト形式 {n} です"),
        })
    }

    fn enum_value(def: &Option<Arc<EnumDef>>, raw: i64) -> Value {
        match def.as_ref().and_then(|d| d.label(raw)) {
            Some(label) => Value::Text(label.to_owned()),
            None => Value::Int(raw),
        }
    }

    /// Container elements use the property's own SerializeItem, which
    /// writes enums by name. Top-level unversioned enums are integers.
    fn element(&self, r: &mut Reader, ty: &Type, depth: usize) -> Result<Value> {
        match ty {
            Type::Enum(Some(_), _) => {
                let name = r.name(self.names)?;
                Ok(Value::Text(
                    name.rsplit("::").next().unwrap_or(&name).to_owned(),
                ))
            }
            _ => self.value(r, ty, depth),
        }
    }

    pub fn value(&self, r: &mut Reader, ty: &Type, depth: usize) -> Result<Value> {
        ensure!(depth < 32, "データの入れ子が深すぎます");
        Ok(match ty {
            Type::Plain(kind) => match kind {
                Kind::Bool => Value::Bool(r.take(1)?[0] != 0),
                Kind::Byte => Value::Int(i64::from(r.take(1)?[0])),
                Kind::Int8 => Value::Int(i64::from(r.take(1)?[0] as i8)),
                Kind::Int16 => Value::Int(i64::from(i16::from_le_bytes(r.take(2)?.try_into()?))),
                Kind::UInt16 => Value::Int(i64::from(u16::from_le_bytes(r.take(2)?.try_into()?))),
                Kind::Int => Value::Int(i64::from(r.u32()? as i32)),
                Kind::UInt32 => Value::Int(i64::from(r.u32()?)),
                Kind::Int64 => Value::Int(r.u64()? as i64),
                Kind::UInt64 => Value::unsigned(r.u64()?),
                Kind::Float => Value::Float(f64::from(f32::from_le_bytes(r.take(4)?.try_into()?))),
                Kind::Double | Kind::Real => {
                    Value::Float(f64::from_le_bytes(r.take(8)?.try_into()?))
                }
                Kind::Name => self.name(r)?,
                Kind::Str => Value::Text(r.string()?),
                Kind::Text => self.text(r)?,
                Kind::Object
                | Kind::Class
                | Kind::Interface
                | Kind::WeakObject
                | Kind::LazyObject => Value::Int(i64::from(r.u32()? as i32)),
                Kind::SoftObject | Kind::SoftClass => self.soft_path(r)?,
                // An object and a function name; a multicast one is a list.
                Kind::Delegate => {
                    r.u32()?;
                    self.name(r)?
                }
                Kind::MulticastDelegate => {
                    let n = r.u32()? as usize;
                    ensure!(n <= 4096, "デリゲートが多すぎます");
                    for _ in 0..n {
                        r.u32()?;
                        self.name(r)?;
                    }
                    Value::Int(n as i64)
                }
                Kind::FieldPath => {
                    let n = r.u32()? as usize;
                    ensure!(n <= 64, "フィールドパスが長すぎます");
                    for _ in 0..n {
                        self.name(r)?;
                    }
                    Value::Int(i64::from(r.u32()? as i32))
                }
                k => bail!("未対応のプロパティ型 {k:?} です"),
            },
            Type::Enum(def, under) => {
                let raw = match self.value(r, under, depth + 1)? {
                    Value::Int(n) => n,
                    _ => bail!("列挙値の基底型が不正です"),
                };
                Self::enum_value(def, raw)
            }
            Type::Struct(def) => self.structure(r, def, depth + 1)?,
            Type::Array(inner) => {
                let n = r.u32()? as usize;
                ensure!(n <= 1 << 20, "配列が大きすぎます（位置 {}）", r.pos - 4);
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    out.push(self.element(r, inner, depth + 1)?);
                }
                Value::List(out)
            }
            Type::Set(inner) => {
                // Elements a blueprint removes from its parent's set.
                let removed = r.u32()? as usize;
                ensure!(removed <= 4096, "集合の削除要素が多すぎます");
                for _ in 0..removed {
                    self.element(r, inner, depth + 1)?;
                }
                let n = r.u32()? as usize;
                ensure!(n <= 1 << 20, "集合が大きすぎます");
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    out.push(self.element(r, inner, depth + 1)?);
                }
                Value::List(out)
            }
            Type::Map(k, v) => {
                // Keys a blueprint removes from its parent's map.
                let removed = r.u32()? as usize;
                ensure!(removed <= 4096, "マップの削除要素が多すぎます");
                for _ in 0..removed {
                    self.element(r, k, depth + 1)?;
                }
                let n = r.u32()? as usize;
                ensure!(n <= 1 << 20, "マップが大きすぎます");
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    let key = self.element(r, k, depth + 1)?;
                    out.push((key, self.element(r, v, depth + 1)?));
                }
                Value::Pairs(out)
            }
        })
    }

    pub fn structure(&self, r: &mut Reader, def: &StructDef, depth: usize) -> Result<Value> {
        if let Some(v) = native(r, &def.name)? {
            return Ok(v);
        }
        match def.name.as_str() {
            "SoftObjectPath" | "SoftClassPath" => return self.soft_path(r),
            // Serialized natively as its display name only.
            "SmartName" => return self.name(r),
            "GameplayTagContainer" => {
                let n = r.u32()? as usize;
                ensure!(n <= 4096, "タグが多すぎます");
                let mut out = vec![];
                for _ in 0..n {
                    out.push(self.name(r)?);
                }
                return Ok(Value::List(out));
            }
            _ => {}
        }
        self.unversioned(r, def, depth)
    }

    /// Fragment header, optional zero mask, then the present values.
    pub fn unversioned(&self, r: &mut Reader, def: &StructDef, depth: usize) -> Result<Value> {
        self.decode_fields(r, def, depth, false)
    }

    /// Numbers explicitly zeroed by a settings blueprint override native
    /// constructor defaults. Unserialized properties still inherit them.
    pub(super) fn decode_fields(
        &self,
        r: &mut Reader,
        def: &StructDef,
        depth: usize,
        settings: bool,
    ) -> Result<Value> {
        let total = def.schema_len();
        let mut fragments = vec![];
        loop {
            let packed = u16::from_le_bytes(r.take(2)?.try_into()?);
            let skip = usize::from(packed & 0x7f);
            let zeros = packed & 0x80 != 0;
            let last = packed & 0x100 != 0;
            let count = usize::from(packed >> 9);
            fragments.push((skip, zeros, count));
            ensure!(fragments.len() <= 4096, "プロパティの区切りが多すぎます");
            if last {
                break;
            }
        }
        let zero_bits: usize = fragments.iter().filter(|f| f.1).map(|f| f.2).sum();
        let mask_len = if zero_bits == 0 {
            0
        } else if zero_bits <= 8 {
            1
        } else if zero_bits <= 16 {
            2
        } else {
            zero_bits.div_ceil(32) * 4
        };
        let mask = r.take(mask_len)?;
        let mut values: Vec<Option<Value>> = vec![None; total];
        let mut index = 0usize;
        let mut bit = 0usize;
        // Flattened schema: (field, element of a static array).
        let mut slots = Vec::with_capacity(total);
        for (i, f) in def.fields.iter().enumerate() {
            for e in 0..f.dim {
                slots.push((i, e));
            }
        }
        for (skip, zeros, count) in fragments {
            index += skip;
            for _ in 0..count {
                let &(field, _) = slots.get(index).with_context(|| {
                    format!(
                        "{} のプロパティ番号が範囲外です（位置 {}）",
                        def.name, r.pos
                    )
                })?;
                let zero = zeros && {
                    let set = mask[bit / 8] & (1 << (bit % 8)) != 0;
                    bit += 1;
                    set
                };
                values[index] = Some(if zero {
                    match &def.fields[field].ty {
                        Type::Plain(Kind::Float | Kind::Double | Kind::Real) if settings => {
                            Value::Float(0.)
                        }
                        Type::Plain(
                            Kind::Byte
                            | Kind::Int8
                            | Kind::Int16
                            | Kind::Int
                            | Kind::Int64
                            | Kind::UInt16
                            | Kind::UInt32
                            | Kind::UInt64,
                        ) if settings => Value::Int(0),
                        _ => Value::Default,
                    }
                } else {
                    self.value(r, &def.fields[field].ty, depth)
                        .with_context(|| format!("{}.{}", def.name, def.fields[field].name))?
                });
                index += 1;
            }
        }
        let mut out = Vec::with_capacity(def.fields.len());
        let mut cursor = 0;
        for f in &def.fields {
            let items: Vec<Value> = values[cursor..cursor + f.dim]
                .iter_mut()
                .map(|v| v.take().unwrap_or(Value::Default))
                .collect();
            cursor += f.dim;
            out.push((
                f.name.clone(),
                if f.dim == 1 {
                    items.into_iter().next().unwrap()
                } else {
                    Value::List(items)
                },
            ));
        }
        Ok(Value::Fields(out))
    }
}

/// Struct names a cooked DataTable may name as its row type.
pub(super) fn row_struct(reflection: &Reflection, names: &[String]) -> Result<Arc<StructDef>> {
    let mut found = vec![];
    for n in names {
        if reflection.has_struct(n)
            && reflection
                .ancestors(n)
                .is_ok_and(|a| a.iter().any(|s| s == "TableRowBase"))
        {
            found.push(n.as_str());
        }
    }
    found.sort_unstable();
    found.dedup();
    match found.as_slice() {
        [one] => reflection.structure(one),
        [] => bail!("行の構造体を特定できません"),
        many => bail!("行の構造体の候補が複数あります: {}", many.join(", ")),
    }
}

#[cfg(test)]
mod zero_mask_tests {
    use super::*;
    use crate::assets::reflect::Field;

    #[test]
    fn masked_setting_overrides_default_but_skipped_setting_does_not() {
        let schema = StructDef {
            name: "Settings".into(),
            size: 8,
            fields: ["inherited", "overridden"]
                .map(|name| Field {
                    name: name.into(),
                    dim: 1,
                    ty: Type::Plain(Kind::Int),
                })
                .into(),
        };
        let d = Decoder { names: &[] };
        let bytes = [0x81, 0x03, 0x01];
        let read = |settings| {
            d.decode_fields(&mut Reader::new(&bytes), &schema, 0, settings)
                .unwrap()
        };
        assert!(read(true).get("inherited").unwrap().is_default());
        assert_eq!(serde_json::to_value(read(true)).unwrap()["overridden"], 0);
        assert!(read(false).get("overridden").unwrap().is_default());
    }
}
