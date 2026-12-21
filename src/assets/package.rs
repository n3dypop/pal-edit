//! Cooked packages with their import and export tables, and blueprint class
//! layouts read from them, so placed actors can be decoded. Only bytes are
//! read: nothing is loaded into the game or run.
use super::{
    pak::Pak,
    reader::Reader,
    reflect::{EnumDef, Field, Kind, Reflection, StructDef, Type},
    uprops::{Decoder, Value},
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const TAG: u32 = 0x9e2a_83c1;

pub(super) struct Import {
    pub outer: i32,
    pub name: String,
}

pub(super) struct Export {
    pub class: i32,
    pub outer: i32,
    pub name: String,
    size: u64,
    offset: u64,
}

pub(super) struct Package {
    /// The PAK path without its extension.
    pub path: String,
    pub names: Vec<String>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    header_size: u64,
    head: Vec<u8>,
    /// The whole .uexp; without it, exports are read as ranges.
    body: Option<Vec<u8>>,
}

impl Package {
    /// The header of `path` + `ext` (".uasset" or ".umap"). With `body`,
    /// the .uexp is read whole as well.
    pub fn open(pak: &Pak, path: &str, ext: &str, body: bool) -> Result<Self> {
        let head = pak.load_large(&format!("{path}{ext}"), 96 << 20)?;
        let body = if body {
            Some(pak.load_large(&format!("{path}.uexp"), 512 << 20)?)
        } else {
            None
        };
        Self::parse(path, head, body)
    }

    /// The .uexp read whole, after the header showed it is wanted.
    pub fn with_body(mut self, pak: &Pak) -> Result<Self> {
        self.body = Some(pak.load_large(&format!("{}.uexp", self.path), 512 << 20)?);
        Ok(self)
    }

    fn parse(path: &str, head: Vec<u8>, body: Option<Vec<u8>>) -> Result<Self> {
        let mut r = Reader::new(&head);
        ensure!(r.u32()? == TAG, "{path} はパッケージではありません");
        ensure!(r.u32()? as i32 == -8, "{path} は未対応の版です");
        r.take(16)?; // UE3, UE4, UE5 and licensee versions
        let custom = r.u32()? as usize;
        ensure!(custom <= 1024, "{path} の版情報が不正です");
        r.take(custom * 20)?;
        let header_size = u64::from(r.u32()?);
        r.string()?; // Folder
        r.take(4)?; // Package flags
        let (name_count, name_at) = (r.u32()? as usize, r.u32()? as usize);
        r.take(16)?; // Soft object paths, gatherable text
        let (export_count, export_at) = (r.u32()? as usize, r.u32()? as usize);
        let (import_count, import_at) = (r.u32()? as usize, r.u32()? as usize);
        ensure!(
            name_count <= 4 << 20 && export_count <= 4 << 20 && import_count <= 4 << 20,
            "{path} の表が大きすぎます"
        );
        let mut q = Reader::new(&head);
        q.pos = name_at;
        let mut names = Vec::with_capacity(name_count);
        for _ in 0..name_count {
            names.push(q.string()?);
            q.take(4)?;
        }
        let mut imports = Vec::with_capacity(import_count);
        for i in 0..import_count {
            q.pos = import_at + i * 32;
            q.take(16)?; // Class package and class
            let outer = q.u32()? as i32;
            let name = q.name(&names)?;
            imports.push(Import { outer, name });
        }
        let mut exports = Vec::with_capacity(export_count);
        for i in 0..export_count {
            q.pos = export_at + i * 96;
            let class = q.u32()? as i32;
            q.take(8)?; // Super, template
            let outer = q.u32()? as i32;
            let name = q.name(&names)?;
            q.take(4)?; // Object flags
            let size = q.u64()?;
            let offset = q.u64()?;
            exports.push(Export {
                class,
                outer,
                name,
                size,
                offset,
            });
        }
        let mut head = head;
        head.truncate(header_size as usize);
        Ok(Self {
            path: path.to_owned(),
            names,
            imports,
            exports,
            header_size,
            head,
            body,
        })
    }

    /// The whole .uexp, when it was read.
    pub fn body(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }

    /// The short name an index refers to.
    pub fn object(&self, index: i32) -> Option<&str> {
        match index {
            0 => None,
            i if i < 0 => self.imports.get((-i - 1) as usize).map(|m| m.name.as_str()),
            i => self.exports.get((i - 1) as usize).map(|e| e.name.as_str()),
        }
    }

    /// The package an import lives in, such as "/Script/Engine".
    pub fn import_package(&self, index: i32) -> Option<&str> {
        let mut at = index;
        for _ in 0..16 {
            let m = self.imports.get((-at - 1) as usize)?;
            if m.outer == 0 {
                return Some(&m.name);
            }
            at = m.outer;
        }
        None
    }

    pub fn class_name(&self, e: &Export) -> &str {
        self.object(e.class).unwrap_or_default()
    }

    /// The serialized bytes of export `index` (one-based).
    pub fn bytes(&self, pak: &Pak, index: i32) -> Result<Vec<u8>> {
        let e = self
            .exports
            .get((index - 1) as usize)
            .context("参照先のオブジェクトがありません")?;
        ensure!(e.size <= 32 << 20, "オブジェクトが大きすぎます");
        if e.offset < self.header_size {
            let end = (e.offset + e.size) as usize;
            return Ok(self
                .head
                .get(e.offset as usize..end)
                .context("オブジェクトが範囲外です")?
                .to_vec());
        }
        let at = e.offset - self.header_size;
        match &self.body {
            Some(b) => Ok(b
                .get(at as usize..(at + e.size) as usize)
                .context("オブジェクトが範囲外です")?
                .to_vec()),
            None => pak.load_range(&format!("{}.uexp", self.path), at, e.size),
        }
    }
}

/// Class layouts, native and blueprint, cached by name.
pub(super) struct Layouts<'a> {
    pub pak: &'a Pak,
    pub reflection: &'a Reflection,
    cache: Mutex<HashMap<String, Arc<StructDef>>>,
    /// Blueprint packages already read, for their class defaults.
    packages: Mutex<HashMap<String, Arc<Package>>>,
    unknown: Arc<EnumDef>,
}

impl<'a> Layouts<'a> {
    pub fn new(pak: &'a Pak, reflection: &'a Reflection) -> Self {
        Self {
            pak,
            reflection,
            cache: Default::default(),
            packages: Default::default(),
            unknown: Arc::new(EnumDef {
                name: String::new(),
                values: vec![],
            }),
        }
    }

    fn native(&self, name: &str) -> Result<Arc<StructDef>> {
        let key = format!("/Script.{name}");
        if let Some(d) = self.cache.lock().unwrap().get(&key) {
            return Ok(d.clone());
        }
        let d = self.reflection.class(name)?;
        self.cache.lock().unwrap().insert(key, d.clone());
        Ok(d)
    }

    /// A blueprint package by its game path, such as "/Game/Pal/…/BP_X".
    pub fn package(&self, game: &str) -> Result<Arc<Package>> {
        if let Some(p) = self.packages.lock().unwrap().get(game) {
            return Ok(p.clone());
        }
        let rest = game
            .strip_prefix("/Game/")
            .with_context(|| format!("{game} はゲームのパッケージではありません"))?;
        let p = Arc::new(Package::open(
            self.pak,
            &format!("Pal/Content/{rest}"),
            ".uasset",
            true,
        )?);
        self.packages
            .lock()
            .unwrap()
            .insert(game.to_owned(), p.clone());
        Ok(p)
    }

    /// The layout of the class an index of `p` names.
    pub fn class(&self, p: &Package, index: i32, depth: usize) -> Result<Arc<StructDef>> {
        ensure!(depth < 24, "クラスの継承が深すぎます");
        if index > 0 {
            return self.blueprint(p, index, depth);
        }
        let name = p.object(index).context("クラスがありません")?;
        let package = p
            .import_package(index)
            .context("クラスの所属がありません")?;
        if package.starts_with("/Script/") {
            return self.native(name);
        }
        let key = format!("{package}.{name}");
        if let Some(d) = self.cache.lock().unwrap().get(&key) {
            return Ok(d.clone());
        }
        let bp = self.package(package)?;
        let at = bp
            .exports
            .iter()
            .position(|e| e.name == name)
            .with_context(|| format!("{key} がありません"))?;
        let d = self.blueprint(&bp, at as i32 + 1, depth)?;
        self.cache.lock().unwrap().insert(key, d.clone());
        Ok(d)
    }

    /// A BlueprintGeneratedClass export: its own UObject properties, then
    /// SuperStruct, Children and the cooked property list.
    fn blueprint(&self, p: &Package, index: i32, depth: usize) -> Result<Arc<StructDef>> {
        let key = format!("{}#{index}", p.path);
        if let Some(d) = self.cache.lock().unwrap().get(&key) {
            return Ok(d.clone());
        }
        let d = self.blueprint_uncached(p, index, depth)?;
        self.cache.lock().unwrap().insert(key, d.clone());
        Ok(d)
    }

    fn blueprint_uncached(&self, p: &Package, index: i32, depth: usize) -> Result<Arc<StructDef>> {
        let data = p.bytes(self.pak, index)?;
        let mut r = Reader::new(&data);
        let meta = self.native("BlueprintGeneratedClass")?;
        Decoder { names: &p.names }.unversioned(&mut r, &meta, 0)?;
        ensure!(r.u32()? == 0, "クラスの形式が不正です");
        let sup = r.u32()? as i32;
        let children = r.u32()? as usize;
        ensure!(children <= 1 << 16, "クラスの子が多すぎます");
        r.take(children * 4)?;
        let mut fields = self.properties(p, &mut r)?;
        let parent = self.class(p, sup, depth + 1)?;
        fields.extend(parent.fields.iter().cloned());
        Ok(Arc::new(StructDef {
            name: p.exports[(index - 1) as usize].name.clone(),
            size: 0,
            fields,
        }))
    }

    fn properties(&self, p: &Package, r: &mut Reader) -> Result<Vec<Field>> {
        let n = r.u32()? as usize;
        ensure!(n <= 4096, "プロパティが多すぎます");
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.field(p, r, 0)?.context("プロパティの型がありません")?);
        }
        Ok(out)
    }

    /// One cooked FProperty: type, name, flags, ArrayDim, ElementSize,
    /// PropertyFlags, RepIndex, RepNotify, condition, then what its type
    /// adds.
    fn field(&self, p: &Package, r: &mut Reader, depth: usize) -> Result<Option<Field>> {
        ensure!(depth < 16, "プロパティの入れ子が深すぎます");
        let kind = r.name(&p.names)?;
        if kind == "None" {
            return Ok(None);
        }
        let name = r.name(&p.names)?;
        r.take(4)?;
        let dim = (r.u32()? as usize).clamp(1, 4096);
        r.take(4 + 8 + 2)?;
        r.name(&p.names)?;
        r.take(1)?;
        let inner = |r: &mut Reader| -> Result<Type> {
            Ok(self
                .field(p, r, depth + 1)?
                .context("内側のプロパティがありません")?
                .ty)
        };
        let plain = |k| Type::Plain(k);
        let ty = match kind.strip_suffix("Property").unwrap_or(&kind) {
            "Bool" => {
                r.take(6)?;
                plain(Kind::Bool)
            }
            "Byte" => {
                let e = r.u32()?;
                if e == 0 {
                    plain(Kind::Byte)
                } else {
                    Type::Enum(Some(self.unknown.clone()), Box::new(plain(Kind::Byte)))
                }
            }
            "Enum" => {
                r.take(4)?;
                Type::Enum(Some(self.unknown.clone()), Box::new(inner(r)?))
            }
            "Object" | "WeakObject" | "LazyObject" | "Interface" => {
                r.take(4)?;
                plain(Kind::Object)
            }
            "SoftObject" => {
                r.take(4)?;
                plain(Kind::SoftObject)
            }
            "Class" => {
                r.take(8)?;
                plain(Kind::Object)
            }
            "SoftClass" => {
                r.take(8)?;
                plain(Kind::SoftObject)
            }
            "Struct" => {
                let s = r.u32()? as i32;
                Type::Struct(self.structure(p, s)?)
            }
            "Array" => Type::Array(Box::new(inner(r)?)),
            "Set" => Type::Set(Box::new(inner(r)?)),
            "Map" => {
                let k = inner(r)?;
                Type::Map(Box::new(k), Box::new(inner(r)?))
            }
            "Delegate" => {
                r.take(4)?;
                plain(Kind::Delegate)
            }
            "MulticastDelegate" | "MulticastInlineDelegate" | "MulticastSparseDelegate" => {
                r.take(4)?;
                plain(Kind::MulticastDelegate)
            }
            "FieldPath" => {
                r.name(&p.names)?;
                plain(Kind::FieldPath)
            }
            "Int" => plain(Kind::Int),
            "Int8" => plain(Kind::Int8),
            "Int16" => plain(Kind::Int16),
            "Int64" => plain(Kind::Int64),
            "UInt16" => plain(Kind::UInt16),
            "UInt32" => plain(Kind::UInt32),
            "UInt64" => plain(Kind::UInt64),
            "Float" => plain(Kind::Float),
            "Double" => plain(Kind::Double),
            "Name" => plain(Kind::Name),
            "Str" => plain(Kind::Str),
            "Text" => plain(Kind::Text),
            other => bail!("未対応のプロパティ型 {other} です"),
        };
        Ok(Some(Field {
            name: name.into(),
            dim,
            ty,
        }))
    }

    /// A struct a blueprint property names: native, or a user-defined
    /// struct in its own package.
    fn structure(&self, p: &Package, index: i32) -> Result<Arc<StructDef>> {
        let name = p.object(index).context("構造体がありません")?;
        let package = if index < 0 {
            p.import_package(index).unwrap_or_default().to_owned()
        } else {
            String::new()
        };
        if package.starts_with("/Script/") {
            return self.reflection.structure(name);
        }
        let key = format!("{package}.{name}#struct");
        if let Some(d) = self.cache.lock().unwrap().get(&key) {
            return Ok(d.clone());
        }
        let owner = if index > 0 {
            bail!("パッケージ内の構造体は未対応です");
        } else {
            self.package(&package)?
        };
        let at = owner
            .exports
            .iter()
            .position(|e| e.name == name)
            .with_context(|| format!("{key} がありません"))?;
        let data = owner.bytes(self.pak, at as i32 + 1)?;
        let mut r = Reader::new(&data);
        let meta = self.native("UserDefinedStruct")?;
        Decoder {
            names: &owner.names,
        }
        .unversioned(&mut r, &meta, 0)?;
        ensure!(r.u32()? == 0, "構造体の形式が不正です");
        r.take(4)?; // SuperStruct
        let children = r.u32()? as usize;
        ensure!(children <= 1 << 16, "構造体の子が多すぎます");
        r.take(children * 4)?;
        let fields = self.properties(&owner, &mut r)?;
        let d = Arc::new(StructDef {
            name: name.to_owned(),
            size: 0,
            fields,
        });
        self.cache.lock().unwrap().insert(key, d.clone());
        Ok(d)
    }

    /// Export `index` of `p` decoded with its class layout.
    pub fn decode(&self, p: &Package, index: i32) -> Result<Value> {
        let e = p
            .exports
            .get((index - 1) as usize)
            .context("参照先のオブジェクトがありません")?;
        let layout = self.class(p, e.class, 0)?;
        let data = p.bytes(self.pak, index)?;
        Decoder { names: &p.names }.unversioned(&mut Reader::new(&data), &layout, 0)
    }

    /// The class defaults of a blueprint class `p` imports, decoded.
    pub fn defaults(&self, p: &Package, class: i32) -> Option<Value> {
        if class >= 0 {
            return None;
        }
        let name = p.object(class)?;
        let package = p.import_package(class)?;
        if package.starts_with("/Script/") {
            return None;
        }
        let bp = self.package(package).ok()?;
        let at = bp
            .exports
            .iter()
            .position(|e| e.name == format!("Default__{name}"))?;
        self.decode(&bp, at as i32 + 1).ok()
    }
}

/// An animation montage's timing, as the game plays it.
#[derive(Clone, Debug, Default)]
pub struct Montage {
    /// Seconds at a play rate of 1.
    pub length: f64,
    /// `RateScale`; 1 when unset.
    pub rate: f64,
    /// Notify name and time.
    pub notifies: Vec<(String, f64)>,
    /// Section name and start time (`LinkValue`).
    pub sections: Vec<(String, f64)>,
}

impl Montage {
    /// Seconds to play it once at its own rate.
    pub fn played(&self) -> f64 {
        self.length / self.rate
    }
}

impl super::Assets {
    /// The animation montage named `name` (file stem, any case) under the
    /// game's animation folder.
    pub fn montage(&self, name: &str) -> Result<Montage> {
        let want = format!("/{}.uasset", name.to_ascii_lowercase());
        let file = self
            .pak
            .files_in("pal/content/pal/animation/", ".uasset")
            .into_iter()
            .find(|f| f.ends_with(&want))
            .with_context(|| format!("アニメーション {name} がありません"))?
            .to_owned();
        let path = format!(
            "Pal/Content/{}",
            file.trim_end_matches(".uasset")
                .trim_start_matches("pal/content/")
        );
        let reflection = self.reflection()?;
        let layouts = Layouts::new(&self.pak, reflection);
        let p = Package::open(&self.pak, &path, ".uasset", true)?;
        let at = p
            .exports
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(name))
            .with_context(|| format!("アニメーション {name} の本体がありません"))?;
        let v = layouts.decode(&p, at as i32 + 1)?;
        let number = |v: &Value, k: &str| v.get(k).and_then(Value::number);
        let length = number(&v, "SequenceLength")
            .filter(|l| *l > 0.)
            .with_context(|| format!("アニメーション {name} の長さがありません"))?;
        let rate = number(&v, "RateScale").filter(|r| *r > 0.).unwrap_or(1.);
        let list = |k: &str, label: &str| -> Vec<(String, f64)> {
            match v.get(k) {
                Some(Value::List(l)) => l
                    .iter()
                    .map(|n| {
                        (
                            n.get(label).and_then(Value::text).unwrap_or("").to_owned(),
                            number(n, "LinkValue").unwrap_or(0.),
                        )
                    })
                    .collect(),
                _ => vec![],
            }
        };
        Ok(Montage {
            length,
            rate,
            notifies: list("Notifies", "NotifyName"),
            sections: list("CompositeSections", "SectionName"),
        })
    }

    /// One export of a package decoded with its class layout, for private
    /// checks only. `path` is the PAK path without its extension; `export`
    /// is a name, or `#` and a 1-based index for a name used twice.
    #[doc(hidden)]
    pub fn export_for_qa(&self, path: &str, export: &str) -> Result<Value> {
        let reflection = self.reflection()?;
        let layouts = Layouts::new(&self.pak, reflection);
        let p = Package::open(&self.pak, path, ".uasset", true)?;
        let at = match export.strip_prefix('#') {
            Some(index) => index
                .parse::<usize>()?
                .checked_sub(1)
                .context("番号は 1 からです")?,
            None => p
                .exports
                .iter()
                .position(|e| e.name == export)
                .context("オブジェクトがありません")?,
        };
        layouts.decode(&p, at as i32 + 1)
    }

    /// Every export's name, class and outer index, for private checks only.
    #[doc(hidden)]
    pub fn exports_for_qa(&self, path: &str) -> Result<Vec<(String, String, i32)>> {
        let p = Package::open(&self.pak, path, ".uasset", false)?;
        Ok(p.exports
            .iter()
            .map(|e| (e.name.clone(), p.class_name(e).to_owned(), e.outer))
            .collect())
    }

    /// Every import's name and outer index, for private checks only.
    #[doc(hidden)]
    pub fn imports_for_qa(&self, path: &str) -> Result<Vec<(String, i32)>> {
        let p = Package::open(&self.pak, path, ".uasset", false)?;
        Ok(p.imports
            .iter()
            .map(|m| (m.name.clone(), m.outer))
            .collect())
    }

    /// One export's serialized bytes and the package's names, for private
    /// checks only.
    #[doc(hidden)]
    pub fn export_bytes_for_qa(&self, path: &str, export: &str) -> Result<(Vec<String>, Vec<u8>)> {
        let p = Package::open(&self.pak, path, ".uasset", true)?;
        let at = match export.strip_prefix('#') {
            Some(index) => index
                .parse::<usize>()?
                .checked_sub(1)
                .context("番号は 1 からです")?,
            None => p
                .exports
                .iter()
                .position(|e| e.name == export)
                .context("オブジェクトがありません")?,
        };
        Ok((p.names.clone(), p.bytes(&self.pak, at as i32 + 1)?))
    }
}

/// Numbers from the game's own balance settings (`BP_PalGameSetting`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct GameSettings {
    /// Every number set on the settings object, by field name.
    pub values: HashMap<String, f64>,
    /// The damage scales `GetWeakScale` returns, smallest first: two
    /// resistances, neutral, one weakness and two weaknesses.
    pub weak: Vec<f64>,
    /// Species a special mutation draws more often, with their weight
    /// (`Combi_SpecialMutationExtraCandidates`).
    pub extra_candidates: Vec<(String, u32)>,
    /// What each breeding item does, from `DA_BreedingItemEffectData`.
    pub breeding_items: Vec<BreedingItem>,
    /// Technologies every player starts with (`DefaultUnlockTechnology`).
    #[serde(default)]
    pub default_techs: Vec<String>,
    /// The pals of its kind each condensation takes, from ★0
    /// (`CharacterRankUpRequiredNumMap`).
    #[serde(default)]
    pub rank_up: Vec<u16>,
    /// What each kind of work does at each suitability rank, 0 to the
    /// top (`WorkSuitabilityDefineDataMap` and its three special kinds).
    #[serde(default)]
    pub work: WorkRanks,
    /// The arena ranks and the points each starts at, lowest first
    /// (`Arena_RankRequirePoints`).
    #[serde(default)]
    pub arena_ranks: Vec<(String, i64)>,
    /// Every list and map of numbers on the settings object, flattened:
    /// field name to (key path, number). A list's keys are its indexes, a
    /// map's its keys without the enum prefix, and a struct's fields join
    /// with a dot (`VeryHard.WorkSpeedRate`, `0.EggScale`).
    #[serde(default)]
    pub lists: std::collections::BTreeMap<String, Vec<(String, f64)>>,
    /// The tower and field bosses fought in a boss battle
    /// (`BP_PalBossBattleManager.BossInfoMap`).
    #[serde(default)]
    pub bosses: Vec<Boss>,
    /// The boss's HP scale by the number of players in the battle.
    #[serde(default)]
    pub boss_hp: Vec<(u32, f64)>,
}

/// One boss battle and its difficulties.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Boss {
    /// `GrassBoss` and the like.
    pub key: String,
    pub levels: Vec<BossLevel>,
    /// Items given the first time only.
    pub once: Vec<String>,
    pub field: bool,
}

/// A boss at one difficulty.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BossLevel {
    pub difficulty: String,
    pub pal: String,
    pub level: u32,
    /// Seconds to win.
    pub time_limit: u32,
    /// Item, chance in percent, fewest and most.
    pub rewards: Vec<(String, f64, u32, u32)>,
    /// The boss and difficulty whose win opens this one.
    pub unlocked_by: Option<(String, String)>,
}

/// Work done per second at each suitability rank, by work ID, and the
/// extra each gathering kind gets.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkRanks {
    pub speeds: std::collections::BTreeMap<String, Vec<f64>>,
    /// Drops per gathering (`DropNumRate`).
    pub collection: Vec<f64>,
    /// Damage to trees, and the hardest material cut.
    pub deforest: Vec<(f64, String)>,
    /// Damage to rock, and the hardest ore mined.
    pub mining: Vec<(f64, String)>,
    /// How far a carrier picks items up, in centimetres.
    pub transport_range: Vec<f64>,
}

/// One breeding item (a cake) and its effect on each egg it makes.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BreedingItem {
    pub item: String,
    /// Points added to each inherited individual value: a draw from
    /// this range, both ends included.
    pub talent: Option<(u32, u32)>,
    /// Percentage points added to the chance of a mutation.
    pub mutation: f64,
    /// Eggs one item makes.
    pub eggs: u32,
    /// Whether the child inherits every active skill of both parents.
    pub all_actives: bool,
    /// How many passives the child inherits, in place of the usual draw.
    pub passives: Option<u32>,
}

impl GameSettings {
    pub fn get(&self, field: &str) -> Option<f64> {
        self.values.get(field).copied()
    }

    /// One flattened list or map, empty when the blueprint leaves it unset.
    pub fn list(&self, field: &str) -> &[(String, f64)] {
        self.lists.get(field).map_or(&[], Vec::as_slice)
    }

    /// One number of a flattened list or map by its key path.
    pub fn at(&self, field: &str, key: &str) -> Option<f64> {
        self.list(field).iter().find(|(k, _)| k == key).map(|e| e.1)
    }

    /// `field` as the game uses it: the blueprint's number, else its
    /// [`baseline`] (the executable's default when the blueprint leaves the
    /// field unset, or the last value read when the settings cannot be).
    pub fn number(&self, field: &str) -> f64 {
        self.get(field).unwrap_or_else(|| baseline(field))
    }
}

/// Every list and map of numbers on the settings object; see
/// [`GameSettings::lists`].
fn number_lists(
    decoded: &serde_json::Value,
) -> std::collections::BTreeMap<String, Vec<(String, f64)>> {
    fn key(v: &serde_json::Value) -> Option<String> {
        match v {
            serde_json::Value::String(s) => Some(s.rsplit("::").next()?.to_owned()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::Object(o) => o.get("Key").and_then(key),
            _ => None,
        }
    }
    fn walk(prefix: &str, v: &serde_json::Value, depth: u8, out: &mut Vec<(String, f64)>) {
        let join = |k: &str| {
            if prefix.is_empty() {
                k.to_owned()
            } else {
                format!("{prefix}.{k}")
            }
        };
        match v {
            serde_json::Value::Number(n) => {
                if let Some(n) = n.as_f64() {
                    out.push((prefix.to_owned(), n));
                }
            }
            serde_json::Value::Bool(b) => out.push((prefix.to_owned(), f64::from(u8::from(*b)))),
            _ if depth == 0 => {}
            serde_json::Value::Array(a) => {
                for (i, e) in a.iter().enumerate() {
                    walk(&join(&i.to_string()), e, depth - 1, out);
                }
            }
            serde_json::Value::Object(o) => {
                if let Some(pairs) = o.get("$pairs").and_then(|p| p.as_array()) {
                    for p in pairs {
                        if let (Some(k), Some(v)) = (p.get(0).and_then(key), p.get(1)) {
                            walk(&join(&k), v, depth - 1, out);
                        }
                    }
                } else {
                    for (k, e) in o {
                        walk(&join(k), e, depth - 1, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = std::collections::BTreeMap::new();
    for (k, v) in decoded.as_object().into_iter().flatten() {
        if v.is_array() || v.is_object() {
            let mut list = vec![];
            walk("", v, 3, &mut list);
            if !list.is_empty() {
                out.insert(k.clone(), list);
            }
        }
    }
    out
}

/// The `UPalGameSetting` numbers Pal Edit computes with, at their value in
/// `dex::facts::READ_FROM`: the settings blueprint's where it sets one, else
/// the default the executable's constructor gives. Each is also a fact in
/// `dex::facts::FACTS`, so a game update that changes one is listed there.
/// Code that has the settings reads them with [`GameSettings::number`];
/// the save model, which has not, uses these.
pub const BASELINE: &[(&str, f64)] = &[
    ("CharacterMaxLevel", 80.),
    ("CharacterMaxRank", 5.),
    ("OtomoLevelSyncAddMaxLevel", 3.),
    ("StatusCalculate_LevelMultiply_HP", 0.5),
    ("StatusCalculate_TribePlus_HP", 10.),
    ("StatusCalculate_ConstPlus_HP", 500.),
    ("StatusCalculate_LevelMultiply_Attack", 0.075),
    ("StatusCalculate_ConstPlus_Attack", 100.),
    ("StatusCalculate_LevelMultiply_Defense", 0.075),
    ("StatusCalculate_ConstPlus_Defense", 50.),
    ("StatusCalculate_TribeMultiply_CraftSpeed", 0.7),
    ("StatusCalculate_GenkaiToppa_PerAdd", 0.05),
    ("StatusCalculate_Talent_PerAdd", 0.003),
    ("AwakeningStatusMultiply", 1.1),
    ("AddMaxHPPerHPRank", 0.03),
    ("AddAttackPerAttackRank", 0.03),
    ("AddDefencePerDefenceRank", 0.03),
    ("AddWorkSpeedPerWorkSpeedRank", 0.03),
    ("FriendshipPoint_Min", -15000.),
    ("FriendshipPoint_Max", 250000.),
    ("NickNameMaxLength", 24.),
    (
        "MaxUseablePoint_SumStatusPointAndExStatusPoint_PerParameter",
        50.,
    ),
    ("SellItemRate", 0.1),
    ("PalPriceConstantValueA", 0.038),
    ("CharacterMakeColorLimit_SV", 1.7),
    ("WorkSuitabilityMaxRank", 10.),
];

/// `field` at its [`BASELINE`] value. Every field the editor computes
/// with is listed there; an unlisted one is a mistake in the editor.
pub fn baseline(field: &str) -> f64 {
    BASELINE
        .iter()
        .find(|(name, _)| *name == field)
        .map(|(_, v)| *v)
        .unwrap_or_else(|| {
            debug_assert!(false, "{field} has no baseline");
            0.
        })
}

/// [`baseline`] for an integer setting such as a limit.
pub fn baseline_int(field: &str) -> i64 {
    baseline(field) as i64
}

impl super::Assets {
    /// The game's balance settings, read from the settings blueprint once,
    /// or taken from the kept copy.
    pub fn balance(&self) -> Result<GameSettings> {
        self.balance
            .get_or_init(|| match self.pak.kept_copy() {
                Some(k) => k
                    .result("balance")
                    .ok_or_else(|| "保存したゲームデータにゲーム設定がありません".to_owned())
                    .and_then(|j| serde_json::from_str(j).map_err(|e| e.to_string())),
                None => self.read_balance().map_err(|e| format!("{e:#}")),
            })
            .clone()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// The class defaults of one blueprint under `Pal/Content/Pal/Blueprint/`,
    /// decoded with the executable's layouts. Only data is read.
    pub fn class_defaults(&self, sub: &str) -> Result<serde_json::Value> {
        let path = format!("Pal/Content/Pal/Blueprint/{sub}");
        let reflection = self.reflection()?;
        let layouts = Layouts::new(&self.pak, reflection);
        let p = Package::open(&self.pak, &path, ".uasset", true)?;
        let cdo = p
            .exports
            .iter()
            .position(|e| e.name.starts_with("Default__"))
            .context("クラスの既定値がありません")?;
        Ok(serde_json::to_value(layouts.decode(&p, cdo as i32 + 1)?)?)
    }

    /// Every boss battle and the HP scale by player count.
    #[allow(clippy::type_complexity)]
    fn boss_battles(&self) -> Result<(Vec<Boss>, Vec<(u32, f64)>)> {
        let v = self.class_defaults("System/BP_PalBossBattleManager")?;
        let pairs = |v: &serde_json::Value| -> Vec<serde_json::Value> {
            v.get("$pairs")
                .and_then(|p| p.as_array())
                .cloned()
                .unwrap_or_default()
        };
        let key = |v: &serde_json::Value| -> String {
            let s = v
                .as_str()
                .map(str::to_owned)
                .or_else(|| v.get("Key").and_then(|k| k.as_str()).map(str::to_owned))
                .unwrap_or_default();
            s.rsplit("::").next().unwrap_or_default().to_owned()
        };
        let num = |v: &serde_json::Value, f: &str| v.get(f).and_then(|n| n.as_f64()).unwrap_or(0.);
        let mut bosses = vec![];
        for p in v.get("BossInfoMap").map(pairs).unwrap_or_default() {
            let (Some(k), Some(info)) = (p.get(0), p.get(1)) else {
                continue;
            };
            let mut levels = vec![];
            for d in info
                .get("DifficultyParameter")
                .map(pairs)
                .unwrap_or_default()
            {
                let (Some(dk), Some(dp)) = (d.get(0), d.get(1)) else {
                    continue;
                };
                let rewards = dp
                    .get("SuccessItemList")
                    .and_then(|l| l.as_array())
                    .into_iter()
                    .flatten()
                    .map(|r| {
                        (
                            r.get("ItemName").map(key).unwrap_or_default(),
                            num(r, "Rate"),
                            num(r, "Min") as u32,
                            num(r, "Max") as u32,
                        )
                    })
                    .filter(|r| !r.0.is_empty())
                    .collect();
                let by = dp.get("UnlockTriggerBossType").map(key).unwrap_or_default();
                levels.push(BossLevel {
                    difficulty: key(dk),
                    pal: dp.get("PalID").map(key).unwrap_or_default(),
                    level: num(dp, "Level") as u32,
                    time_limit: num(dp, "BattleTimeLimit") as u32,
                    rewards,
                    unlocked_by: (!by.is_empty()).then(|| {
                        (
                            by,
                            dp.get("UnlockTriggerDifficulty")
                                .map(key)
                                .unwrap_or_default(),
                        )
                    }),
                });
            }
            bosses.push(Boss {
                key: key(k),
                levels,
                once: info
                    .get("OneTimeRewards")
                    .and_then(|l| l.as_array())
                    .into_iter()
                    .flatten()
                    .map(key)
                    .filter(|s| !s.is_empty())
                    .collect(),
                field: info.get("bIsFieldBoss").and_then(|b| b.as_bool()) == Some(true),
            });
        }
        let hp = v
            .get("MultiPlayerBossHPMap")
            .map(pairs)
            .unwrap_or_default()
            .iter()
            .filter_map(|p| Some((p.get(0)?.as_u64()? as u32, p.get(1)?.as_f64()?)))
            .collect();
        Ok((bosses, hp))
    }

    fn read_balance(&self) -> Result<GameSettings> {
        const PATH: &str = "Pal/Content/Pal/Blueprint/System/BP_PalGameSetting";
        let reflection = self.reflection()?;
        let layouts = Layouts::new(&self.pak, reflection);
        let p = Package::open(&self.pak, PATH, ".uasset", true)?;
        let at = |pred: &dyn Fn(&str) -> bool| {
            p.exports
                .iter()
                .position(|e| pred(&e.name))
                .map(|i| i as i32 + 1)
        };
        let cdo = at(&|n| n.starts_with("Default__")).context("ゲーム設定がありません")?;
        let decoded = serde_json::to_value(layouts.decode(&p, cdo)?)?;
        let values = decoded
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
            .collect();
        // The function's script pushes each scale as a float constant
        // (EX_FloatConst, 0x1E); those are its only floats.
        let mut weak = vec![];
        if let Some(f) = at(&|n| n == "GetWeakScale") {
            let code = p.bytes(&self.pak, f)?;
            for i in 0..code.len().saturating_sub(4) {
                if code[i] == 0x1e
                    && let Some(b) = code[i + 1..].first_chunk::<4>()
                {
                    let v = f64::from(f32::from_le_bytes(*b));
                    if (0.1..=10.).contains(&v) && !weak.iter().any(|w: &f64| (w - v).abs() < 1e-6)
                    {
                        weak.push(v);
                    }
                }
            }
            weak.sort_by(f64::total_cmp);
        }
        if weak.len() != 5 || !weak.iter().any(|w| (w - 1.).abs() < 1e-6) {
            weak.clear();
        }
        let extra_candidates = decoded
            .get("Combi_SpecialMutationExtraCandidates")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let id = c.get("CharacterID")?.get("Key")?.as_str()?;
                Some((id.to_owned(), c.get("Weight")?.as_u64()? as u32))
            })
            .collect();
        let default_techs = decoded
            .get("DefaultUnlockTechnology")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|t| Some(t.get("Key")?.as_str()?.to_owned()))
            .collect();
        // Rank 1 to 4, each the step to the next star.
        let mut steps: Vec<(u64, u64)> = decoded
            .pointer("/CharacterRankUpRequiredNumMap/$pairs")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p.get(0)?.as_u64()?, p.get(1)?.as_u64()?)))
            .collect();
        steps.sort();
        let rank_up = if steps
            .iter()
            .enumerate()
            .all(|(i, (r, n))| *r == i as u64 + 1 && (1..=1000).contains(n))
        {
            steps.into_iter().map(|(_, n)| n as u16).collect()
        } else {
            vec![]
        };
        let (bosses, boss_hp) = self.boss_battles().unwrap_or_default();
        Ok(GameSettings {
            values,
            weak,
            extra_candidates,
            breeding_items: self.breeding_items(&layouts).unwrap_or_default(),
            default_techs,
            rank_up,
            work: work_ranks(&decoded),
            lists: number_lists(&decoded),
            bosses,
            boss_hp,
            arena_ranks: {
                let mut v: Vec<(String, i64)> = decoded
                    .pointer("/Arena_RankRequirePoints/$pairs")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let k = p.get(0)?.as_str()?;
                        Some((k.rsplit("::").next()?.to_owned(), p.get(1)?.as_i64()?))
                    })
                    .collect();
                v.sort_by_key(|r| r.1);
                v
            },
        })
    }

    /// Each cake's effect, keyed by item ID in the data asset's map.
    fn breeding_items(&self, layouts: &Layouts) -> Result<Vec<BreedingItem>> {
        const PATH: &str = "Pal/Content/Pal/DataAsset/MapObject/Breeding/DA_BreedingItemEffectData";
        let p = Package::open(&self.pak, PATH, ".uasset", true)?;
        let at = p
            .exports
            .iter()
            .position(|e| e.name == "DA_BreedingItemEffectData")
            .context("配合アイテムのデータがありません")?;
        let decoded = serde_json::to_value(layouts.decode(&p, at as i32 + 1)?)?;
        let pairs = decoded
            .pointer("/ItemEffectMap/$pairs")
            .and_then(|v| v.as_array())
            .context("配合アイテムの表がありません")?;
        let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_f64());
        Ok(pairs
            .iter()
            .filter_map(|pair| {
                let item = pair.get(0)?.get("Key")?.as_str()?.to_owned();
                let e = pair.get(1)?;
                let talent = match (num(e, "TalentBonusMin"), num(e, "TalentBonusMax")) {
                    (None, None) => None,
                    (lo, hi) => Some((lo.unwrap_or(0.) as u32, hi.unwrap_or(0.) as u32)),
                };
                Some(BreedingItem {
                    item,
                    talent,
                    mutation: num(e, "MutationRateBonusPercent").unwrap_or(0.),
                    eggs: num(e, "BreedCount").unwrap_or(1.).max(1.) as u32,
                    all_actives: e.get("bInheritAllActiveSkills")
                        == Some(&serde_json::Value::Bool(true)),
                    passives: num(e, "PassiveInheritCountOverride").map(|n| n as u32),
                })
            })
            .collect())
    }
}

/// The per-rank work tables from the decoded settings object.
fn work_ranks(d: &serde_json::Value) -> WorkRanks {
    let nums = |v: Option<&serde_json::Value>| -> Vec<f64> {
        v.and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .map(|n| n.as_f64().unwrap_or(0.))
            .collect()
    };
    let mut out = WorkRanks::default();
    for pair in d
        .pointer("/WorkSuitabilityDefineDataMap/$pairs")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        if let Some(id) = pair.get(0).and_then(|v| v.as_str()) {
            out.speeds.insert(
                id.to_owned(),
                nums(pair.get(1).and_then(|v| v.get("CraftSpeeds"))),
            );
        }
    }
    let special = |key: &str, list: &str| -> (Vec<f64>, Vec<serde_json::Value>) {
        let v = d.get(key);
        (
            nums(v.and_then(|v| v.pointer("/CommonDefineData/CraftSpeeds"))),
            v.and_then(|v| v.get(list))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default(),
        )
    };
    let damage = |rows: &[serde_json::Value]| -> Vec<(f64, String)> {
        rows.iter()
            .map(|r| {
                (
                    r.get("DamageRate").and_then(|v| v.as_f64()).unwrap_or(0.),
                    r.get("MaterialSubType")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
            .collect()
    };
    let (speed, rows) = special(
        "WorkSuitabilityDefineData_Collection",
        "CollectionDefineData",
    );
    out.speeds.insert("Collection".into(), speed);
    out.collection = rows
        .iter()
        .map(|r| r.get("DropNumRate").and_then(|v| v.as_f64()).unwrap_or(0.))
        .collect();
    let (speed, rows) = special("WorkSuitabilityDefineData_Deforest", "DeforestDefineData");
    out.speeds.insert("Deforest".into(), speed);
    out.deforest = damage(&rows);
    let (speed, rows) = special("WorkSuitabilityDefineData_Mining", "MiningDefineData");
    out.speeds.insert("Mining".into(), speed);
    out.mining = damage(&rows);
    out.transport_range = nums(d.get("TransportItemAbsorbRangeByWorkSuitabilityRank"));
    out.speeds.retain(|_, v| !v.is_empty());
    out
}
