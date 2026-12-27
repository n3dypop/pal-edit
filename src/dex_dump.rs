//! The game's data tables, decoded once and kept as one compact file in
//! the editor's data folder (GameData), so later starts read them in a moment
//! instead of finding each table in the large PAK again. The file belongs to
//! one game build and language; any change makes a new one.
use crate::assets::datatable::{DataTable, Value};
use crate::assets::{self, Assets};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

/// Bumped whenever the decoder or this layout changes.
const FORMAT: u32 = 3;
const MAGIC: &[u8; 8] = b"PALDUMP\0";

pub type Tables = BTreeMap<String, DataTable>;
pub type Failures = Vec<(String, String)>;

/// The decoded tables and why the others did not decode.
pub struct Kept {
    pub tables: Tables,
    pub failures: Failures,
}

/// The file for this game build and language.
fn path(a: &Assets) -> Option<PathBuf> {
    Some(
        a.cache_dir()?
            .join(format!("tables-{}-{}.bin", a.version(), a.language())),
    )
}

fn path_for(version: &str, language: &str) -> Option<PathBuf> {
    let dir = super::snapshot_dir()?;
    Some(dir.join(format!("tables-{version}-{language}.bin")))
}

/// The PAK's size and change time: a patched game of the same version
/// still makes a new file.
fn stamp_of(pak: &std::path::Path) -> (u64, u64) {
    let meta = std::fs::metadata(pak).ok();
    let len = meta.as_ref().map_or(0, |m| m.len());
    let time = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    (len, time)
}

/// Whether the tables are already kept for this game: its header fits.
pub fn ready(a: &Assets) -> bool {
    has_header(path(a), header(a))
}

/// Whether the tables are kept for the game at `pak` of `version`.
pub fn ready_at(pak: &std::path::Path, version: &str, language: &str) -> bool {
    let head = header_for(pak, version, language);
    has_header(path_for(version, language), head)
}

pub(crate) fn verify(a: &Assets) -> Result<()> {
    read_file(&path(a).context("保存先のフォルダを決められません")?, a).map(|_| ())
}

fn has_header(path: Option<PathBuf>, head: Vec<u8>) -> bool {
    let Some(mut f) = path.and_then(|p| std::fs::File::open(p).ok()) else {
        return false;
    };
    let mut got = vec![0; head.len()];
    f.read_exact(&mut got).is_ok() && got == head
}

/// The tables, from the kept file when it fits, else decoded from the game
/// and kept for next time. `progress` hears (done, total) while decoding.
pub fn tables(a: &Assets, progress: &(dyn Fn(usize, usize) + Sync)) -> (Tables, Failures) {
    if let Some(p) = path(a)
        && let Ok(found) = read_file(&p, a)
    {
        return found;
    }
    // Started from the kept copy, nothing is decoded from the game.
    if a.is_kept() {
        return (
            BTreeMap::new(),
            vec![(
                "*".into(),
                "保存した表を読めません。設定の「ゲームデータ」の「読み込み直す」で作り直してください".into(),
            )],
        );
    }
    let stems = a.table_stems();
    let total = stems.len();
    // Decoded on several threads; each table is independent.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new((BTreeMap::new(), vec![]));
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 8);
    progress(0, total);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                use std::sync::atomic::Ordering::Relaxed;
                while let Some(stem) = stems.get(next.fetch_add(1, Relaxed)) {
                    let decoded = a.decode_table(stem);
                    let mut f = found.lock().unwrap_or_else(|e| e.into_inner());
                    match decoded {
                        Ok(t) => {
                            f.0.insert(stem.clone(), t);
                        }
                        Err(e) => f.1.push((stem.clone(), format!("{e:#}"))),
                    }
                    drop(f);
                    progress(done.fetch_add(1, Relaxed) + 1, total);
                }
            });
        }
    });
    let (tables, mut failures): (Tables, Failures) =
        found.into_inner().unwrap_or_else(|e| e.into_inner());
    failures.sort();
    if let Some(p) = path(a) {
        // Keeping the file is an optimisation; a failure only costs time.
        let _ = write_file(&p, a, &tables, &failures);
    }
    (tables, failures)
}

/// Removes the kept tables of one game version, every language.
pub fn forget(version: &str) -> std::io::Result<()> {
    let Some(dir) = super::snapshot_dir() else {
        return Ok(());
    };
    if !assets::kept::valid_version(version) {
        return Ok(());
    }
    let start = format!("tables-{version}-");
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if assets::LANGUAGES
            .iter()
            .any(|(lang, _)| name == format!("{start}{lang}.bin"))
        {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// Decodes and keeps the tables if they are not kept yet.
pub fn prepare(a: &Assets, progress: &(dyn Fn(usize, usize) + Sync)) {
    if !ready(a) {
        let _ = tables(a, progress);
    }
}

// ---- writing ----

struct Out {
    buf: Vec<u8>,
    strings: HashMap<Arc<str>, u32>,
    order: Vec<Arc<str>>,
}

impl Out {
    fn uint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.buf.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
    }
    fn string(&mut self, s: &str) {
        let n = match self.strings.get(s) {
            Some(&n) => n,
            None => {
                let k: Arc<str> = Arc::from(s);
                let n = self.order.len() as u32;
                self.order.push(k.clone());
                self.strings.insert(k, n);
                n
            }
        };
        self.uint(u64::from(n));
    }
    fn value(&mut self, v: &Value) {
        match v {
            Value::Default => self.buf.push(0),
            Value::Bool(false) => self.buf.push(1),
            Value::Bool(true) => self.buf.push(2),
            Value::Int(n) => {
                self.buf.push(3);
                // Zigzag, so small negatives stay short.
                self.uint(((n << 1) ^ (n >> 63)) as u64);
            }
            Value::UInt(n) => {
                self.buf.push(9);
                self.uint(*n);
            }
            Value::Float(f) => {
                self.buf.push(4);
                self.buf.extend_from_slice(&f.to_le_bytes());
            }
            Value::Text(s) => {
                self.buf.push(5);
                self.string(s);
            }
            Value::List(l) => {
                self.buf.push(6);
                self.uint(l.len() as u64);
                for x in l {
                    self.value(x);
                }
            }
            Value::Pairs(p) => {
                self.buf.push(7);
                self.uint(p.len() as u64);
                for (k, x) in p {
                    self.value(k);
                    self.value(x);
                }
            }
            Value::Fields(f) => {
                self.buf.push(8);
                self.uint(f.len() as u64);
                for (k, x) in f {
                    self.string(k);
                    self.value(x);
                }
            }
        }
    }
}

fn header(a: &Assets) -> Vec<u8> {
    header_for(a.path(), a.version(), a.language())
}

fn header_for(pak: &std::path::Path, version: &str, language: &str) -> Vec<u8> {
    let (len, time) = stamp_of(pak);
    let mut h = MAGIC.to_vec();
    h.extend_from_slice(&FORMAT.to_le_bytes());
    h.extend_from_slice(&len.to_le_bytes());
    h.extend_from_slice(&time.to_le_bytes());
    for s in [version, language] {
        h.extend_from_slice(&(s.len() as u32).to_le_bytes());
        h.extend_from_slice(s.as_bytes());
    }
    h
}

fn write_file(
    path: &std::path::Path,
    a: &Assets,
    tables: &Tables,
    failures: &Failures,
) -> Result<()> {
    let mut out = Out {
        buf: Vec::with_capacity(16 << 20),
        strings: HashMap::new(),
        order: vec![],
    };
    out.uint(tables.len() as u64);
    for (stem, t) in tables {
        out.string(stem);
        out.string(&t.stem);
        out.string(&t.row_struct);
        out.uint(t.rows.len() as u64);
        for (k, v) in &t.rows {
            out.string(k);
            out.value(v);
        }
    }
    out.uint(failures.len() as u64);
    for (s, e) in failures {
        out.string(s);
        out.string(e);
    }
    let dir = path.parent().context("保存先がありません")?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = crate::assets::kept::temporary(dir)?;
    {
        let f = tmp.as_file_mut();
        let mut w = flate2::CrcWriter::new(std::io::BufWriter::new(f));
        w.write_all(&header(a))?;
        // The strings, then the body that points into them.
        let mut table = Vec::new();
        let put = |v: u64, b: &mut Vec<u8>| {
            let mut v = v;
            while v >= 0x80 {
                b.push(v as u8 | 0x80);
                v >>= 7;
            }
            b.push(v as u8);
        };
        put(out.order.len() as u64, &mut table);
        for s in &out.order {
            put(s.len() as u64, &mut table);
            table.extend_from_slice(s.as_bytes());
        }
        w.write_all(&(table.len() as u64).to_le_bytes())?;
        w.write_all(&table)?;
        w.write_all(&(out.buf.len() as u64).to_le_bytes())?;
        w.write_all(&out.buf)?;
        let crc = w.crc().sum();
        w.get_mut().write_all(&crc.to_le_bytes())?;
        w.flush()?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

// ---- reading ----

struct In<'a> {
    b: &'a [u8],
    at: usize,
    strings: Vec<Arc<str>>,
    budget: usize,
}

impl In<'_> {
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(bytes)
            .context("保存データの件数が壊れています")?;
        Ok(())
    }

    fn byte(&mut self) -> Result<u8> {
        let v = *self
            .b
            .get(self.at)
            .context("保存データが途中で切れています")?;
        self.at += 1;
        Ok(v)
    }
    fn uint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            ensure!(shift < 63 || b < 2, "保存データの数が壊れています");
            v |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Ok(v);
            }
        }
        bail!("保存データの数が壊れています")
    }
    fn count(&mut self) -> Result<usize> {
        let n = self.uint()? as usize;
        ensure!(
            n <= self.b.len().saturating_sub(self.at),
            "保存データの件数が壊れています"
        );
        Ok(n)
    }
    fn arc(&mut self) -> Result<Arc<str>> {
        let n = self.uint()? as usize;
        self.strings
            .get(n)
            .cloned()
            .context("保存データの文字列が壊れています")
    }
    fn string(&mut self) -> Result<String> {
        let s = self.arc()?;
        self.charge(s.len())?;
        Ok(s.to_string())
    }
    fn value(&mut self, depth: u32) -> Result<Value> {
        self.charge(2 * std::mem::size_of::<Value>())?;
        ensure!(depth < 64, "保存データが深すぎます");
        Ok(match self.byte()? {
            0 => Value::Default,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => {
                let z = self.uint()?;
                Value::Int(((z >> 1) as i64) ^ -((z & 1) as i64))
            }
            4 => {
                let b = self
                    .b
                    .get(self.at..self.at + 8)
                    .context("保存データが途中で切れています")?;
                self.at += 8;
                Value::Float(f64::from_le_bytes(b.try_into()?))
            }
            5 => Value::Text(self.string()?),
            6 => {
                let n = self.count()?;
                let mut l = Vec::with_capacity(n.min(256));
                for _ in 0..n {
                    l.push(self.value(depth + 1)?);
                }
                Value::List(l)
            }
            7 => {
                let n = self.count()?;
                let mut l = Vec::with_capacity(n.min(256));
                for _ in 0..n {
                    l.push((self.value(depth + 1)?, self.value(depth + 1)?));
                }
                Value::Pairs(l)
            }
            8 => {
                let n = self.count()?;
                let mut l = Vec::with_capacity(n.min(256));
                for _ in 0..n {
                    l.push((self.arc()?, self.value(depth + 1)?));
                }
                Value::Fields(l)
            }
            9 => Value::unsigned(self.uint()?),
            t => bail!("保存データの種類 {t} が不明です"),
        })
    }
}

fn read_file(path: &std::path::Path, a: &Assets) -> Result<(Tables, Failures)> {
    let mut f = std::fs::File::open(path)?;
    let mut all = Vec::new();
    ensure!(
        f.metadata()?.len() <= 128 << 20,
        "保存データの件数が壊れています"
    );
    f.read_to_end(&mut all)?;
    let (all, trailer) = all
        .split_at_checked(all.len().saturating_sub(4))
        .context("保存データが途中で切れています")?;
    let mut crc = flate2::Crc::new();
    crc.update(all);
    ensure!(
        trailer == crc.sum().to_le_bytes(),
        "保存したゲームデータが壊れています"
    );
    let head = header(a);
    ensure!(all.starts_with(&head), "別の本体の保存データです");
    let mut at = head.len();
    let chunk = |at: &mut usize| -> Result<&[u8]> {
        let n = u64::from_le_bytes(
            all.get(*at..*at + 8)
                .context("保存データが途中で切れています")?
                .try_into()?,
        ) as usize;
        ensure!(
            n <= all.len().saturating_sub(*at + 8),
            "保存データが途中で切れています"
        );
        let s = all
            .get(*at + 8..*at + 8 + n)
            .context("保存データが途中で切れています")?;
        *at += 8 + n;
        Ok(s)
    };
    let table = chunk(&mut at)?;
    let body = chunk(&mut at)?;
    let mut t = In {
        b: table,
        at: 0,
        budget: 512 << 20,
        strings: vec![],
    };
    let n = t.count()?;
    let mut strings = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        let len = t.count()?;
        t.charge(len + 48)?;
        let s = table
            .get(t.at..t.at + len)
            .context("保存データの文字列が途中で切れています")?;
        t.at += len;
        strings.push(Arc::from(std::str::from_utf8(s)?));
    }
    let mut r = In {
        b: body,
        at: 0,
        budget: t.budget,
        strings,
    };
    let mut tables = BTreeMap::new();
    for _ in 0..r.count()? {
        let key = r.string()?;
        let stem = r.string()?;
        let row_struct = r.string()?;
        let n = r.count()?;
        let mut rows = Vec::with_capacity(n.min(256));
        for _ in 0..n {
            rows.push((r.string()?, r.value(0)?));
        }
        tables.insert(
            key,
            DataTable {
                stem,
                row_struct,
                rows,
            },
        );
    }
    let mut failures = vec![];
    for _ in 0..r.count()? {
        failures.push((r.string()?, r.string()?));
    }
    ensure!(r.at == body.len(), "保存データの末尾が合いません");
    Ok((tables, failures))
}

#[cfg(test)]
mod bounds {
    use super::*;
    fn input(b: &[u8]) -> In<'_> {
        In {
            b,
            at: 0,
            strings: vec![],
            budget: 4096,
        }
    }
    #[test]
    fn unsigned_numbers_survive_json_and_the_table_cache() {
        for n in [0, i64::MAX as u64, i64::MAX as u64 + 1, u64::MAX] {
            let value = Value::unsigned(n);
            assert_eq!(value.display(), n.to_string());
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), value);
            let mut w = Out {
                buf: vec![],
                strings: HashMap::new(),
                order: vec![],
            };
            w.value(&value);
            assert_eq!(input(&w.buf).value(0).unwrap(), value);
        }
    }
    #[test]
    fn broken_counts_and_overflowing_integers_stop_before_allocation() {
        assert!(input(&[6, 2, 1]).value(0).is_err());
        assert!(
            input(&[255, 255, 255, 255, 255, 255, 255, 255, 255, 2])
                .uint()
                .is_err()
        );
        let mut data = vec![6, 100];
        data.extend([0; 100]);
        assert!(input(&data).value(0).is_err());
    }
}
