//! Struct and enum layouts from the static reflection records compiled into
//! the game executable (UE 5.1 `UECodeGen_Private` parameter tables). The
//! records are read as data from the PE sections. Nothing is loaded, mapped
//! as code or executed. Every layout is later checked by consuming the
//! cooked rows exactly.
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
};

/// `EPropertyGenFlags` without the NativeBool / ObjectPtr bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Byte,
    Int8,
    Int16,
    Int,
    Int64,
    UInt16,
    UInt32,
    UInt64,
    Float,
    Double,
    Bool,
    SoftClass,
    WeakObject,
    LazyObject,
    SoftObject,
    Class,
    Object,
    Interface,
    Name,
    Str,
    Array,
    Map,
    Set,
    Struct,
    Delegate,
    MulticastDelegate,
    Text,
    Enum,
    FieldPath,
    Real,
}

impl Kind {
    fn from(flags: u8) -> Result<Self> {
        use Kind::*;
        Ok(match flags & 0x3f {
            0 => Byte,
            1 => Int8,
            2 => Int16,
            3 => Int,
            4 => Int64,
            5 => UInt16,
            6 => UInt32,
            7 => UInt64,
            10 => Float,
            11 => Double,
            12 => Bool,
            13 => SoftClass,
            14 => WeakObject,
            15 => LazyObject,
            16 => SoftObject,
            17 => Class,
            18 => Object,
            19 => Interface,
            20 => Name,
            21 => Str,
            22 => Array,
            23 => Map,
            24 => Set,
            25 => Struct,
            26 => Delegate,
            27 | 28 => MulticastDelegate,
            29 => Text,
            30 => Enum,
            31 => FieldPath,
            32 => Real,
            n => bail!("未知のプロパティ型 {n} です"),
        })
    }
}

#[derive(Clone, Debug)]
pub enum Type {
    Plain(Kind),
    /// Byte (with or without an enum) and enum classes keep their width.
    Enum(Option<Arc<EnumDef>>, Box<Type>),
    Struct(Arc<StructDef>),
    Array(Box<Type>),
    Set(Box<Type>),
    Map(Box<Type>, Box<Type>),
}

#[derive(Clone, Debug)]
pub struct Field {
    /// Shared by every decoded row, so tables do not copy field names.
    pub name: Arc<str>,
    pub dim: usize,
    pub ty: Type,
}

#[derive(Debug)]
pub struct StructDef {
    pub name: String,
    pub size: u64,
    pub fields: Vec<Field>,
}

impl StructDef {
    /// Own fields come first, then inherited ones, as in the unversioned schema.
    pub fn schema_len(&self) -> usize {
        self.fields.iter().map(|f| f.dim).sum()
    }
}

#[derive(Debug)]
pub struct EnumDef {
    pub name: String,
    pub values: Vec<(i64, String)>,
}

impl EnumDef {
    pub fn label(&self, value: i64) -> Option<&str> {
        self.values
            .iter()
            .find(|(v, _)| *v == value)
            .map(|(_, n)| n.rsplit("::").next().unwrap_or(n))
    }
}

struct Section {
    address: u64,
    data: Vec<u8>,
}

struct Image {
    base: u64,
    /// `.rdata` and `.data` only. Function bodies are read on demand.
    sections: Vec<Section>,
    text: (u64, u64, u64), // address, file offset, length
    file: Mutex<File>,
}

impl Image {
    fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("{} を読めません", path.display()))?;
        let mut dos = [0; 64];
        file.read_exact(&mut dos)?;
        ensure!(&dos[..2] == b"MZ", "本体のファイル形式が不正です");
        file.seek(SeekFrom::Start(
            u32::from_le_bytes(dos[60..64].try_into()?).into(),
        ))?;
        let mut pe = [0; 24];
        file.read_exact(&mut pe)?;
        let count = u16::from_le_bytes([pe[6], pe[7]]);
        let size = u16::from_le_bytes([pe[20], pe[21]]);
        ensure!(
            &pe[..4] == b"PE\0\0" && (1..=96).contains(&count) && size >= 32,
            "本体の PE ヘッダーが不正です"
        );
        let mut opt = vec![0; usize::from(size)];
        file.read_exact(&mut opt)?;
        ensure!(
            u16::from_le_bytes([opt[0], opt[1]]) == 0x20b,
            "64 ビット版のゲーム本体が必要です"
        );
        let base = u64::from_le_bytes(opt[24..32].try_into()?);
        let length = file.metadata()?.len();
        let mut headers = vec![];
        for _ in 0..count {
            let mut s = [0; 40];
            file.read_exact(&mut s)?;
            headers.push(s);
        }
        let mut sections = vec![];
        let mut text = None;
        for s in headers {
            let dword =
                |at: usize| u64::from(u32::from_le_bytes(s[at..at + 4].try_into().unwrap()));
            let (virt, address, raw, pos) = (dword(8), dword(12), dword(16), dword(20));
            let size = virt.min(raw);
            ensure!(pos + size <= length, "本体のセクションが範囲外です");
            match &s[..8] {
                b".text\0\0\0" => text = Some((base + address, pos, size)),
                b".rdata\0\0" | b".data\0\0\0" => {
                    ensure!(size <= 256 << 20, "本体の定数領域が大きすぎます");
                    file.seek(SeekFrom::Start(pos))?;
                    let mut data = vec![0; size as usize];
                    file.read_exact(&mut data)?;
                    sections.push(Section {
                        address: base + address,
                        data,
                    });
                }
                _ => {}
            }
        }
        Ok(Self {
            base,
            sections,
            text: text.context("本体のコード領域がありません")?,
            file: Mutex::new(file),
        })
    }

    fn slice(&self, va: u64, len: usize) -> Option<&[u8]> {
        self.sections.iter().find_map(|s| {
            let at = usize::try_from(va.checked_sub(s.address)?).ok()?;
            s.data.get(at..at.checked_add(len)?)
        })
    }
    fn u64(&self, va: u64) -> Result<u64> {
        let b = self.slice(va, 8).context("参照先が定数領域の外です")?;
        Ok(u64::from_le_bytes(b.try_into()?))
    }
    fn u32(&self, va: u64) -> Result<u32> {
        let b = self.slice(va, 4).context("参照先が定数領域の外です")?;
        Ok(u32::from_le_bytes(b.try_into()?))
    }
    /// A short NUL-terminated UTF-16 identifier at `va`, if there is one.
    fn wide(&self, va: u64) -> Option<String> {
        let s = self.sections.iter().find_map(|s| {
            let at = usize::try_from(va.checked_sub(s.address)?).ok()?;
            s.data.get(at..)
        })?;
        let mut out = String::new();
        for pair in s.as_chunks::<2>().0.iter().take(128) {
            match u16::from_le_bytes([pair[0], pair[1]]) {
                0 => return (out.len() >= 2).then_some(out),
                c @ (0x30..=0x39 | 0x41..=0x5a | 0x61..=0x7a | 0x5f) => out.push(c as u8 as char),
                _ => return None,
            }
        }
        None
    }
    fn cstr(&self, va: u64) -> Result<&str> {
        let s = self
            .sections
            .iter()
            .find_map(|s| {
                let at = usize::try_from(va.checked_sub(s.address)?).ok()?;
                s.data.get(at..)
            })
            .context("名前が定数領域の外です")?;
        let end = s
            .iter()
            .take(512)
            .position(|&b| b == 0)
            .context("名前が長すぎます")?;
        Ok(std::str::from_utf8(&s[..end])?)
    }

    /// `Z_Construct_UScriptStruct_*` and `Z_Construct_UEnum_*` load a cached
    /// pointer, then pass their static parameter block to the constructor in
    /// RDX (`lea rdx, [rip+disp32]`). Only that operand is decoded.
    fn params_of(&self, function: u64) -> Result<u64> {
        let (address, pos, len) = self.text;
        let at = function
            .checked_sub(address)
            .filter(|&n| n + 64 <= len)
            .context("型の参照がコード領域の外です")?;
        let mut code = [0; 64];
        {
            let mut file = self
                .file
                .lock()
                .map_err(|_| anyhow::anyhow!("本体を読めません"))?;
            file.seek(SeekFrom::Start(pos + at))?;
            file.read_exact(&mut code)?;
        }
        let i = code
            .windows(3)
            .take(40)
            .position(|w| w == [0x48, 0x8d, 0x15])
            .context("型の構築情報を確認できません")?;
        let disp = i32::from_le_bytes(code[i + 3..i + 7].try_into()?);
        Ok((function as i64 + i as i64 + 7 + i64::from(disp)) as u64)
    }
}

/// Layouts are resolved lazily and cached by parameter address.
pub struct Reflection {
    image: Image,
    by_name: HashMap<String, Vec<u64>>,
    structs: Mutex<HashMap<u64, Arc<StructDef>>>,
    enums: Mutex<HashMap<u64, Arc<EnumDef>>>,
    /// Native classes by name without their U or A prefix: the
    /// `Z_Construct_UClass_*` functions that register them.
    class_names: std::sync::OnceLock<HashMap<String, Vec<u64>>>,
    classes: Mutex<HashMap<u64, Arc<StructDef>>>,
}

const STRUCT_FLAGS: u32 = 0x45; // RF_Public | RF_Transient | RF_MarkAsNative

impl Reflection {
    /// The executable next to the selected `Pal-Windows.pak`.
    pub fn for_pak(pak: &Path) -> Result<Self> {
        let game = pak
            .ancestors()
            .nth(3)
            .context("本体 PAK の配置を確認してください")?;
        Self::open(&game.join("Binaries/Win64/Palworld-Win64-Shipping.exe"))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let image = Image::open(path)?;
        // FStructParams: Outer, Super, StructOps, Name, SizeOf, AlignOf,
        // PropertyArray, NumProperties, ObjectFlags, StructFlags.
        let mut by_name: HashMap<String, Vec<u64>> = HashMap::new();
        for s in &image.sections {
            let (words, _) = s.data.as_chunks::<8>();
            for i in 0..words.len() {
                let Some(rest) = s.data.get(i * 8..i * 8 + 72) else {
                    break;
                };
                let align = u64::from_le_bytes(rest[40..48].try_into()?);
                if u32::from_le_bytes(rest[60..64].try_into()?) != STRUCT_FLAGS
                    || !matches!(align, 1 | 2 | 4 | 8 | 16)
                {
                    continue;
                }
                let size = u64::from_le_bytes(rest[32..40].try_into()?);
                let count = u32::from_le_bytes(rest[56..60].try_into()?);
                let props = u64::from_le_bytes(rest[48..56].try_into()?);
                if size == 0 || size > 1 << 20 || count > 4096 || (count > 0) != (props != 0) {
                    continue;
                }
                let name = u64::from_le_bytes(rest[24..32].try_into()?);
                if let Ok(name) = image.cstr(name)
                    && !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    by_name
                        .entry(name.to_owned())
                        .or_default()
                        .push(s.address + i as u64 * 8);
                }
            }
        }
        ensure!(
            by_name.contains_key("TableRowBase") && by_name.len() > 1000,
            "本体の構造体情報を確認できません"
        );
        Ok(Self {
            image,
            by_name,
            structs: Default::default(),
            enums: Default::default(),
            class_names: Default::default(),
            classes: Default::default(),
        })
    }

    /// `FClassRegisterCompiledInInfo` records: the class constructor, its
    /// StaticClass, then a pointer to its UTF-16 name such as "AActor".
    fn class_index(&self) -> &HashMap<String, Vec<u64>> {
        self.class_names.get_or_init(|| {
            let img = &self.image;
            let (text, _, len) = img.text;
            let code = |v: u64| v >= text && v < text + len;
            let mut out: HashMap<String, Vec<u64>> = HashMap::new();
            for s in &img.sections {
                let (words, _) = s.data.as_chunks::<8>();
                for i in 2..words.len() {
                    let name = u64::from_le_bytes(words[i]);
                    let outer = u64::from_le_bytes(words[i - 2]);
                    let inner = u64::from_le_bytes(words[i - 1]);
                    if !code(outer) || !code(inner) || outer == inner {
                        continue;
                    }
                    let Some(text) = img.wide(name) else {
                        continue;
                    };
                    let Some(rest) = text.strip_prefix(['U', 'A']) else {
                        continue;
                    };
                    if !rest.is_empty() {
                        out.entry(rest.to_owned()).or_default().push(outer);
                    }
                }
            }
            out
        })
    }

    /// A native class's unversioned layout: its own properties, then each
    /// ancestor's. `name` has no U or A prefix, as in cooked imports.
    pub fn class(&self, name: &str) -> Result<Arc<StructDef>> {
        let found = self
            .class_index()
            .get(name)
            .with_context(|| format!("クラス {name} が本体にありません"))?;
        let mut params = found
            .iter()
            .filter_map(|&f| self.image.params_of(f).ok())
            .collect::<Vec<_>>();
        params.sort_unstable();
        params.dedup();
        match params.as_slice() {
            [one] => self.class_at(*one, name, 0),
            _ => bail!("クラス {name} を特定できません"),
        }
    }

    /// FClassParams: DependencySingletons at +24 (the first is the super
    /// class, or for UObject its package), PropertyArray at +40,
    /// NumDependencySingletons at +56, NumProperties at +64.
    fn class_at(&self, at: u64, name: &str, depth: usize) -> Result<Arc<StructDef>> {
        ensure!(depth < 32, "クラスの継承が深すぎます");
        if let Some(c) = self.classes.lock().unwrap().get(&at) {
            return Ok(c.clone());
        }
        let img = &self.image;
        let count = u64::from(img.u32(at + 64)?);
        ensure!(count < 4096, "{name} のプロパティ数が不正です");
        let mut fields = vec![];
        if count > 0 {
            let array = img.u64(at + 40)?;
            let mut records = Vec::with_capacity(count as usize);
            for i in 0..count {
                records.push(img.u64(array + i * 8)?);
            }
            let mut cursor = records.len();
            while cursor > 0 {
                fields.push(self.property(&records, &mut cursor, depth)?);
            }
            fields.reverse();
        }
        if img.u32(at + 56)? > 0 {
            let first = img.u64(img.u64(at + 24)?)?;
            // UObject's own constructor has no parameter block to read; a
            // package's parameters start with its name, "/Script/…".
            let parent = img.params_of(first).ok().filter(|&parent| {
                !img.u64(parent)
                    .and_then(|p| img.cstr(p))
                    .is_ok_and(|n| n.starts_with("/Script/"))
            });
            if let Some(parent) = parent {
                let up = self.class_at(parent, "", depth + 1)?;
                fields.extend(up.fields.iter().cloned());
            }
        }
        let def = Arc::new(StructDef {
            name: name.to_owned(),
            size: 0,
            fields,
        });
        self.classes.lock().unwrap().insert(at, def.clone());
        Ok(def)
    }

    pub fn has_struct(&self, name: &str) -> bool {
        self.by_name.get(name).is_some_and(|v| v.len() == 1)
    }

    pub fn structure(&self, name: &str) -> Result<Arc<StructDef>> {
        match self.by_name.get(name).map(Vec::as_slice) {
            Some([at]) => self.struct_at(*at, 0),
            Some(_) => bail!("構造体 {name} が複数あります"),
            None => bail!("構造体 {name} が本体にありません"),
        }
    }

    /// The names of the struct's ancestors, nearest first.
    pub fn ancestors(&self, name: &str) -> Result<Vec<String>> {
        let Some(&[first]) = self.by_name.get(name).map(Vec::as_slice) else {
            bail!("構造体 {name} を特定できません");
        };
        let mut at = first;
        let mut out = vec![];
        for _ in 0..32 {
            let sup = self.image.u64(at + 8)?;
            if sup == 0 {
                return Ok(out);
            }
            at = self.image.params_of(sup)?;
            out.push(self.image.cstr(self.image.u64(at + 24)?)?.to_owned());
        }
        bail!("構造体の継承が深すぎます")
    }

    fn struct_at(&self, at: u64, depth: usize) -> Result<Arc<StructDef>> {
        ensure!(depth < 24, "構造体の入れ子が深すぎます");
        if let Some(s) = self.structs.lock().unwrap().get(&at) {
            return Ok(s.clone());
        }
        let img = &self.image;
        ensure!(img.u32(at + 60)? == STRUCT_FLAGS, "構造体情報が不正です");
        let name = img.cstr(img.u64(at + 24)?)?.to_owned();
        let size = img.u64(at + 32)?;
        let array = img.u64(at + 48)?;
        let count = img.u32(at + 56)? as u64;
        let mut records = Vec::with_capacity(count as usize);
        for i in 0..count {
            records.push(img.u64(array + i * 8)?);
        }
        // Inner, key, value and underlying records precede their owner.
        // UE constructs the list backwards, so consume it the same way.
        let mut cursor = records.len();
        let mut own = vec![];
        while cursor > 0 {
            own.push(self.property(&records, &mut cursor, depth)?);
        }
        own.reverse();
        // The unversioned schema follows PropertyLink: a struct's own
        // properties first, then each ancestor's.
        let mut fields = own;
        let sup = img.u64(at + 8)?;
        if sup != 0 {
            let parent = self.struct_at(img.params_of(sup)?, depth + 1)?;
            fields.extend(parent.fields.iter().cloned());
        }
        let def = Arc::new(StructDef { name, size, fields });
        self.structs.lock().unwrap().insert(at, def.clone());
        Ok(def)
    }

    fn property(&self, records: &[u64], cursor: &mut usize, depth: usize) -> Result<Field> {
        let img = &self.image;
        *cursor = cursor
            .checked_sub(1)
            .context("補助プロパティが不足しています")?;
        let r = records[*cursor];
        let name = img.cstr(img.u64(r)?)?.to_owned();
        let kind = Kind::from(img.slice(r + 24, 1).context("プロパティ情報が不正です")?[0])?;
        let dim = (img.u32(r + 32)? & 0xffff).max(1) as usize;
        let extra = || img.u64(r + 64);
        let inner =
            |cursor: &mut usize| -> Result<Type> { Ok(self.property(records, cursor, depth)?.ty) };
        let ty = match kind {
            Kind::Struct => Type::Struct(self.struct_at(img.params_of(extra()?)?, depth + 1)?),
            Kind::Byte => {
                let e = extra()?;
                Type::Enum(
                    (e != 0)
                        .then(|| self.enum_at(img.params_of(e)?))
                        .transpose()?,
                    Box::new(Type::Plain(Kind::Byte)),
                )
            }
            Kind::Enum => {
                let e = extra()?;
                let def = (e != 0)
                    .then(|| self.enum_at(img.params_of(e)?))
                    .transpose()?;
                Type::Enum(def, Box::new(inner(cursor)?))
            }
            Kind::Array => Type::Array(Box::new(inner(cursor)?)),
            Kind::Set => Type::Set(Box::new(inner(cursor)?)),
            Kind::Map => {
                let key = inner(cursor)?;
                let value = inner(cursor)?;
                Type::Map(Box::new(key), Box::new(value))
            }
            k => Type::Plain(k),
        };
        Ok(Field {
            name: name.into(),
            dim,
            ty,
        })
    }

    fn enum_at(&self, at: u64) -> Result<Arc<EnumDef>> {
        if let Some(e) = self.enums.lock().unwrap().get(&at) {
            return Ok(e.clone());
        }
        // FEnumParams: Outer, DisplayNameFunc, Name, CppType, Enumerators, Num.
        let img = &self.image;
        let name = img.cstr(img.u64(at + 16)?)?.to_owned();
        let list = img.u64(at + 32)?;
        let count = img.u32(at + 40)?;
        ensure!(count <= 4096, "{name} の列挙子が多すぎます");
        let mut values = Vec::with_capacity(count as usize);
        for i in 0..u64::from(count) {
            let text = img.cstr(img.u64(list + i * 16)?)?.to_owned();
            let value = img.u64(list + i * 16 + 8)? as i64;
            values.push((value, text));
        }
        let def = Arc::new(EnumDef { name, values });
        self.enums.lock().unwrap().insert(at, def.clone());
        Ok(def)
    }

    #[doc(hidden)]
    pub fn base(&self) -> u64 {
        self.image.base
    }
}
