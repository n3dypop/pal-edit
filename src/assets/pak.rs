//! Read only the supplied base Pak. No filesystem paths come from the archive.
use super::reader::Reader;
use anyhow::{Context, Result, anyhow, ensure};
use sha1::{Digest, Sha1};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Mutex,
};

// 8192 x 8192 BC1 map, plus its cooked texture header and footer.
const LIMIT: u64 = (32 << 20) + 1024;
const TABLES: &str = "pal/content/pal/datatable/";
const L10N: &str = "pal/content/l10n/";

/// The languages Palworld ships, by the culture code of its L10N folders,
/// each named in itself. Japanese is the game's own data, with no folder.
pub const LANGUAGES: [(&str, &str); 17] = [
    ("ja", "日本語"),
    ("en", "English"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("es-MX", "Español (México)"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("ko", "한국어"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("ru", "Русский"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("vi", "Tiếng Việt"),
    ("id", "Bahasa Indonesia"),
    ("zh-Hans", "简体中文"),
    ("zh-Hant", "繁體中文"),
];

static LANGUAGE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Sets the language game text is read in from now on ("ja" or a code
/// from [`LANGUAGES`]). Names already read keep theirs until the game is
/// opened again.
pub fn set_language(code: &str) {
    let code = if LANGUAGES.iter().any(|(c, _)| *c == code) {
        code
    } else {
        "ja"
    };
    *LANGUAGE.write().unwrap_or_else(|e| e.into_inner()) = code.to_owned();
    // The editor's own words follow the same setting.
    crate::i18n::set(code);
}

/// The language game text is read in.
pub fn language() -> String {
    let code = LANGUAGE.read().unwrap_or_else(|e| e.into_inner()).clone();
    if code.is_empty() { "ja".into() } else { code }
}
// Breeding item effects use the same name pool / export package format.
const BREEDING_DATA: &str = "pal/content/pal/dataasset/mapobject/breeding/";
const BOSS_REWARDS: &str = "pal/content/pal/blueprint/system/bp_palbossbattlemanager.uasset";
const NPC_ACTIONS: &str = "pal/content/pal/blueprint/character/npc/bp_npcweapongenerator.uasset";
const WHALE_CAPTURE: [&str; 2] = [
    "pal/content/pal/blueprint/controller/monster/bp_aicombatmodule_kingwhale_wild.uasset",
    "pal/content/pal/blueprint/controller/monster/bp_aicombatmodule_kingwhale_wild_hard.uasset",
];

/// See [`Pak::table_maps`].
pub(super) type TableMaps<'a> = (
    &'a HashMap<String, String>,
    &'a HashMap<(String, String), String>,
);

pub(super) struct Pak {
    pub(super) language: String,
    issues: Mutex<BTreeSet<String>>,
    source: Source,
    tables: HashMap<String, String>,
    /// Translated tables by (lower-case culture, stem).
    l10n: HashMap<(String, String), String>,
    /// What was read from the game, outside work whose result is kept on
    /// its own (art, map spots, timings): the files the kept copy holds.
    seen: Mutex<BTreeSet<String>>,
    /// Files whose size alone was asked.
    sized: Mutex<BTreeMap<String, u64>>,
    listed: Mutex<BTreeMap<(String, String), Vec<String>>>,
}

/// What a kept copy holds: files read, sizes asked, folders listed.
pub(super) struct Reads {
    pub seen: Vec<String>,
    pub sized: BTreeMap<String, u64>,
    pub listed: BTreeMap<(String, String), Vec<String>>,
}

/// Where the files come from: the game's own PAK, or the copy of what the
/// editor reads, kept when the game was prepared.
enum Source {
    Game(GameFile),
    Kept(super::kept::Kept),
}

struct GameFile {
    file: Mutex<File>,
    index_offset: u64,
    encoded: Vec<u8>,
    files: HashMap<String, u32>,
}

thread_local! {
    static UNKEPT: Cell<u32> = const { Cell::new(0) };
}

/// Runs `f` without noting what it reads for the kept copy: for work whose
/// result is kept by itself, such as art and the map's spots.
pub(super) fn unkept<T>(f: impl FnOnce() -> T) -> T {
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            UNKEPT.with(|u| u.set(u.get().saturating_sub(1)));
        }
    }
    UNKEPT.with(|u| u.set(u.get() + 1));
    let _back = Back;
    f()
}

fn keeping() -> bool {
    UNKEPT.with(|u| u.get() == 0)
}

fn read_at(file: &mut File, pos: u64, size: u64) -> Result<Vec<u8>> {
    read_at_with_limit(file, pos, size, LIMIT)
}

const LARGE_LIMIT: u64 = 512 << 20;

fn read_at_with_limit(file: &mut File, pos: u64, size: u64, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        size <= limit.min(LARGE_LIMIT),
        "PAK の読み込みサイズが上限を超えました"
    );
    file.seek(SeekFrom::Start(pos))?;
    let mut data = vec![0; size as usize];
    file.read_exact(&mut data)?;
    Ok(data)
}

fn check_hash(data: &[u8], hash: &[u8]) -> Result<()> {
    ensure!(
        &Sha1::digest(data)[..] == hash,
        "PAK のチェックサムが一致しません"
    );
    Ok(())
}

fn index(file: &mut File, r: &mut Reader, end: u64) -> Result<Vec<u8>> {
    let (pos, len) = (r.u64()?, r.u64()?);
    ensure!(pos < end && len <= end - pos, "PAK の索引が範囲外です");
    let data = read_at(file, pos, len)?;
    check_hash(&data, r.take(20)?)?;
    Ok(data)
}

fn table_mount(mount: &str, extra: bool) -> Option<&str> {
    let rest = mount.strip_prefix("../../../")?;
    if rest.is_empty() {
        return Some(rest);
    }
    (extra
        && rest.ends_with('/')
        && rest.to_ascii_lowercase().starts_with("pal/content/")
        && rest
            .split_terminator('/')
            .all(|part| !matches!(part, "" | "." | "..") && !part.contains([':', char::from(92)])))
    .then_some(rest)
}

impl Pak {
    pub fn open(path: &Path, language: String) -> Result<Self> {
        ensure!(
            path.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Pal-Windows.pak")),
            "ゲーム本体の Pal-Windows.pak を選んでください"
        );
        Self::indexed(path, language, false)
    }

    // Extra packs may be untrusted. Return names from the directory index
    // only. Never ask them for cooked objects, DLLs, fonts or decompression.
    pub(super) fn extra_tables(path: &Path) -> Result<Vec<(String, String)>> {
        let pack = Self::indexed(path, String::new(), true)?;
        Ok(pack.tables.into_iter().collect())
    }
    fn indexed(path: &Path, language: String, extra: bool) -> Result<Self> {
        let mut file = File::open(path)?;
        let end = file
            .metadata()?
            .len()
            .checked_sub(205)
            .context("PAK が短すぎます")?;
        let footer = read_at(&mut file, end, 205)?;
        let mut r = Reader::new(&footer);
        // UE Pak v11, unencrypted index, first compression method Oodle.
        r.expect(&[0])?;
        ensure!(
            r.u32()? == 0x5a6f12e1 && r.u32()? == 11,
            "未対応の PAK 形式です"
        );
        let index_offset = u64::from_le_bytes(footer[9..17].try_into()?);
        let main = index(&mut file, &mut r, end)?;
        r.expect(b"Oodle\0")?;
        let mut r = Reader::new(&main);
        let mount = r.string()?;
        let prefix = table_mount(&mount, extra).context("本体 PAK のマウント先が一致しません")?;
        let count = r.u32()? as usize;
        ensure!(count <= 500_000, "PAK の登録件数が上限を超えました");
        r.take(8)?; // PathHashSeed
        ensure!(r.u32()? == 1, "パス索引がありません");
        index(&mut file, &mut r, end)?;
        ensure!(r.u32()? == 1, "ディレクトリ索引がありません");
        let directory = index(&mut file, &mut r, end)?;
        let length = r.u32()? as usize;
        let encoded = r.take(length)?.to_vec();
        ensure!(r.u32()? == 0, "未対応の PAK エントリです");

        let mut files = HashMap::with_capacity(count);
        let mut tables = HashMap::new();
        let mut l10n = HashMap::new();
        let mut r = Reader::new(&directory);
        let mut total = 0;
        let mut path_bytes = 0usize;
        for _ in 0..r.u32()? {
            let dir = r.string()?;
            for _ in 0..r.u32()? {
                let file = r.string()?;
                path_bytes += prefix.len() + dir.len() + file.len();
                total += 1;
                ensure!(
                    total <= count && path_bytes <= 96 << 20,
                    "不正な PAK ファイル一覧です"
                );
                let offset = r.u32()?;
                ensure!(
                    (offset as usize) < encoded.len(),
                    "PAK の位置情報が範囲外です"
                );
                let dir = if prefix.is_empty() {
                    dir.as_str()
                } else {
                    dir.trim_start_matches('/')
                };
                let path = format!("{prefix}{dir}{file}").to_ascii_lowercase();
                if let Some(rest) = path.strip_prefix(L10N)
                    && let Some((culture, inner)) = rest.split_once('/')
                    && inner.starts_with("pal/datatable/")
                    && let Some(base) = path.strip_suffix(".uasset")
                    && let Some(stem) = base.rsplit('/').next()
                {
                    l10n.insert((culture.to_owned(), stem.to_owned()), base.to_owned());
                }
                if (path.starts_with(TABLES)
                    || path.starts_with(BREEDING_DATA)
                    || path == BOSS_REWARDS
                    || path == NPC_ACTIONS
                    || WHALE_CAPTURE.contains(&path.as_str()))
                    && let Some(base) = path.strip_suffix(".uasset")
                {
                    let stem = base.rsplit('/').next().context("テーブル名がありません")?;
                    ensure!(
                        tables.insert(stem.to_owned(), base.to_owned()).is_none(),
                        "ゲーム内に同名のデータテーブルがあります"
                    );
                }
                ensure!(
                    files.insert(path, offset).is_none(),
                    "PAK 内のパスが重複しています"
                );
            }
        }
        ensure!(
            total == count && r.pos == directory.len(),
            "ディレクトリ件数が一致しません"
        );
        Ok(Self {
            source: Source::Game(GameFile {
                file: Mutex::new(file),
                index_offset,
                encoded,
                files,
            }),
            tables,
            l10n,
            language,
            issues: Default::default(),
            seen: Default::default(),
            sized: Default::default(),
            listed: Default::default(),
        })
    }

    /// The kept copy at `path`, read instead of the game.
    pub fn kept(path: &Path, language: String) -> Result<Self> {
        let (kept, (tables, l10n)) = super::kept::Kept::open(path)?;
        Ok(Self {
            source: Source::Kept(kept),
            tables,
            l10n,
            language,
            issues: Default::default(),
            seen: Default::default(),
            sized: Default::default(),
            listed: Default::default(),
        })
    }

    /// Whether files come from the kept copy, not the game.
    pub fn is_kept(&self) -> bool {
        matches!(self.source, Source::Kept(_))
    }

    pub(super) fn kept_copy(&self) -> Option<&super::kept::Kept> {
        match &self.source {
            Source::Kept(k) => Some(k),
            Source::Game(_) => None,
        }
    }

    /// Every file path (lower case) under `dir` that ends in `suffix`.
    pub fn files_in(&self, dir: &str, suffix: &str) -> Vec<&str> {
        let dir = dir.to_ascii_lowercase();
        let suffix = suffix.to_ascii_lowercase();
        match &self.source {
            Source::Game(g) => {
                let found: Vec<&str> = g
                    .files
                    .keys()
                    .filter(|p| p.starts_with(&dir) && p.ends_with(&suffix))
                    .map(String::as_str)
                    .collect();
                if keeping() {
                    let mut l = self.listed.lock().unwrap_or_else(|e| e.into_inner());
                    l.insert(
                        (dir, suffix),
                        found.iter().map(|s| (*s).to_owned()).collect(),
                    );
                }
                found
            }
            Source::Kept(k) => k.listing(&dir, &suffix),
        }
    }

    /// What the kept copy must hold: the files read and the folders listed.
    pub(super) fn reads(&self) -> Reads {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        Reads {
            seen: seen.iter().cloned().collect(),
            sized: self
                .sized
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|(p, _)| !seen.contains(*p))
                .map(|(p, n)| (p.clone(), *n))
                .collect(),
            listed: self
                .listed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }

    /// The table paths by stem, and the localized table paths by stem and
    /// language.
    pub(super) fn table_maps(&self) -> TableMaps<'_> {
        (&self.tables, &self.l10n)
    }

    /// Notes a file read from the game for the kept copy.
    pub(super) fn issue(&self, problem: String) {
        self.issues
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(problem);
    }

    pub(super) fn issues(&self) -> Vec<String> {
        self.issues
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn note(&self, path: &str) {
        if matches!(self.source, Source::Game(_)) && keeping() {
            self.seen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(path.to_ascii_lowercase());
        }
    }

    pub fn table_stems(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .tables
            .iter()
            .filter(|(_, path)| path.starts_with(TABLES))
            .map(|(stem, _)| stem.clone())
            .collect();
        v.sort();
        v
    }

    /// The translated table `stem` for the chosen language, if the game
    /// ships one.
    pub fn l10n_path(&self, stem: &str) -> Option<&str> {
        let culture = self.language.to_ascii_lowercase();
        if culture == "ja" {
            return None;
        }
        self.l10n
            .get(&(culture, stem.to_ascii_lowercase()))
            .map(String::as_str)
    }

    pub fn table_path(&self, stem: &str) -> Result<&str> {
        let stem = stem.to_ascii_lowercase();
        let culture = self.language.to_ascii_lowercase();
        if culture != "ja"
            && let Some(path) = self.l10n.get(&(culture, stem.clone()))
        {
            return Ok(path);
        }
        self.tables
            .get(&stem)
            .map(String::as_str)
            .with_context(|| format!("本体 PAK に {stem} がありません"))
    }

    fn location(g: &GameFile, path: &str) -> Result<(u64, u64, u32)> {
        let off = *g
            .files
            .get(&path.to_ascii_lowercase())
            .context("本体 PAK にファイルがありません")?;
        let mut r = Reader::new(&g.encoded[off as usize..]);
        let flags = r.u32()?;
        ensure!(flags & (1 << 22) == 0, "暗号化されたファイルは非対応です");
        if flags & 63 == 63 {
            r.take(4)?; // Explicit compression block size
        }
        let pos = if flags & (1 << 31) != 0 {
            r.u32()? as u64
        } else {
            r.u64()?
        };
        let raw = if flags & (1 << 30) != 0 {
            r.u32()? as u64
        } else {
            r.u64()?
        };
        Ok((pos, raw, flags))
    }

    pub fn raw_size(&self, path: &str) -> Result<u64> {
        let size = match &self.source {
            Source::Game(g) => {
                let size = Self::location(g, path)?.1;
                ensure!(size <= LIMIT, "PAK の展開サイズが上限を超えました");
                if keeping() {
                    self.sized
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(path.to_ascii_lowercase(), size);
                }
                size
            }
            Source::Kept(k) => k.size(path)?,
        };
        ensure!(size <= LIMIT, "PAK の展開サイズが上限を超えました");
        Ok(size)
    }

    pub fn load(&self, path: &str) -> Result<Vec<u8>> {
        self.read(path, None, LIMIT)
    }

    /// A file larger than the usual limit, such as a level's header.
    pub fn load_large(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
        self.read(path, None, limit)
    }

    /// `len` bytes of a file from `start`, decompressing only the blocks
    /// that hold them. The file's checksum covers all of it, so a part is
    /// not checked; callers read only display data this way.
    pub fn load_range(&self, path: &str, start: u64, len: u64) -> Result<Vec<u8>> {
        ensure!(len <= LIMIT, "PAK の読み込みサイズが上限を超えました");
        self.read(path, Some((start, len)), LARGE_LIMIT)
    }

    fn read(&self, path: &str, range: Option<(u64, u64)>, limit: u64) -> Result<Vec<u8>> {
        let g = match &self.source {
            Source::Game(g) => g,
            Source::Kept(k) => {
                let data = k.read(path, limit)?;
                return match range {
                    None => Ok(data),
                    Some((start, len)) => {
                        let end = start
                            .checked_add(len)
                            .filter(|&e| e <= data.len() as u64)
                            .context("PAK の読み込み範囲がファイルの外です")?;
                        Ok(data[start as usize..end as usize].to_vec())
                    }
                };
            }
        };
        let data = Self::read_game(g, path, range, limit).inspect_err(|e| {
            if keeping() {
                self.issue(format!("{path}: {e}"));
            }
        })?;
        self.note(path);
        Ok(data)
    }

    /// The whole file, from the game, for the kept copy.
    pub(super) fn game_bytes(&self, path: &str) -> Result<Vec<u8>> {
        match &self.source {
            Source::Game(g) => Self::read_game(g, path, None, LARGE_LIMIT),
            Source::Kept(k) => k.read(path, LARGE_LIMIT),
        }
    }

    fn read_game(
        g: &GameFile,
        path: &str,
        range: Option<(u64, u64)>,
        limit: u64,
    ) -> Result<Vec<u8>> {
        let (pos, raw, flags) = Self::location(g, path)?;
        if let Some((start, len)) = range {
            ensure!(
                start.checked_add(len).is_some_and(|end| end <= raw),
                "PAK の読み込み範囲がファイルの外です"
            );
        }
        let method = (flags >> 23) & 63;
        let blocks = (flags >> 6) & 0xffff;
        ensure!(
            method <= 1 && (method == 0) == (blocks == 0),
            "未対応の PAK 圧縮形式です"
        );
        let header_len = if method == 0 {
            53
        } else {
            57 + 16 * u64::from(blocks)
        };
        ensure!(
            (range.is_some() || raw <= limit)
                && pos <= g.index_offset
                && header_len <= g.index_offset - pos,
            "PAK ファイルの位置またはサイズが範囲外です"
        );
        let mut file = g.file.lock().map_err(|_| anyhow!("PAK が使用できません"))?;
        let header = read_at(&mut file, pos, header_len)?;
        let mut r = Reader::new(&header);
        r.take(8)?;
        let size = r.u64()?;
        ensure!(
            size <= g.index_offset - pos - header_len && r.u64()? == raw && r.u32()? == method,
            "PAK 索引とファイルヘッダが一致しません"
        );
        let hash = r.take(20)?;
        check_sizes(method, size, raw, range.is_some(), limit)?;
        let mut lengths = Vec::new();
        if method != 0 {
            ensure!(r.u32()? == blocks, "PAK 圧縮ブロック数が一致しません");
            let mut cursor = header_len;
            for _ in 0..blocks {
                let (start, end) = (r.u64()?, r.u64()?);
                ensure!(
                    start == cursor && start < end && end <= header_len + size,
                    "PAK 圧縮ブロックの位置が不正です"
                );
                lengths.push((end - start) as usize);
                cursor = end;
            }
            ensure!(cursor == header_len + size, "PAK 圧縮サイズが一致しません");
        }
        r.expect(&[0])?;
        let chunk = r.u32()? as usize;
        if let Some((start, len)) = range {
            if len == 0 {
                return Ok(Vec::new());
            }
            ensure!(chunk as u64 <= LIMIT, "PAK の展開サイズが上限を超えました");
            if method == 0 {
                return read_at(&mut file, pos + header_len + start, len);
            }
            ensure!(
                chunk > 0 && (raw as usize).div_ceil(chunk) == lengths.len(),
                "PAK の展開サイズが一致しません"
            );
            let first = (start / chunk as u64) as usize;
            let last = ((start + len).max(start + 1) - 1) / chunk as u64;
            let last = (last as usize).min(lengths.len() - 1);
            let skip: u64 = lengths[..first].iter().map(|&n| n as u64).sum();
            let take: u64 = lengths[first..=last].iter().map(|&n| n as u64).sum();
            let data = read_at(&mut file, pos + header_len + skip, take)?;
            drop(file);
            let mut plain = Vec::with_capacity((last + 1 - first) * chunk);
            let mut packed = Reader::new(&data);
            for (b, &length) in lengths.iter().enumerate().take(last + 1).skip(first) {
                let size = chunk.min(raw as usize - b * chunk);
                let mut dst = vec![0; size];
                let src = packed.take(length)?;
                let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    oozextract::Extractor::new().read_from_slice(src, &mut dst)
                }))
                .map_err(|_| anyhow!("PAK 圧縮ブロックが不正です"))?
                .map_err(|_| anyhow!("PAK 圧縮ブロックを展開できません"))?;
                ensure!(written == size, "PAK の展開サイズが一致しません");
                plain.extend_from_slice(&dst);
            }
            let at = (start - first as u64 * chunk as u64) as usize;
            return Ok(plain[at..at + len as usize].to_vec());
        }
        let data = read_at_with_limit(&mut file, pos + header_len, size, limit)?;
        drop(file);
        check_hash(&data, hash)?;
        if method == 0 {
            return Ok(data);
        }
        ensure!(
            chunk > 0 && (raw as usize).div_ceil(chunk) == lengths.len(),
            "PAK の展開サイズが一致しません"
        );
        let mut plain = vec![0; raw as usize];
        let mut packed = Reader::new(&data);
        for (dst, len) in plain.chunks_mut(chunk).zip(lengths) {
            let src = packed.take(len)?;
            let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                oozextract::Extractor::new().read_from_slice(src, dst)
            }))
            .map_err(|_| anyhow!("PAK 圧縮ブロックが不正です"))?
            .map_err(|_| anyhow!("PAK 圧縮ブロックを展開できません"))?;
            ensure!(written == dst.len(), "PAK の展開サイズが一致しません");
        }
        Ok(plain)
    }
}

fn check_sizes(method: u32, stored: u64, raw: u64, partial: bool, limit: u64) -> Result<()> {
    ensure!(method != 0 || stored == raw, "非圧縮サイズが一致しません");
    if !partial {
        ensure!(
            raw <= limit.min(LARGE_LIMIT),
            "PAK の展開サイズが上限を超えました"
        );
        ensure!(
            stored <= limit.min(LARGE_LIMIT),
            "PAK の読み込みサイズが上限を超えました"
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn pak_sizes_match_the_callers_limit_and_storage_method() {
    for max in [LIMIT, 96 << 20, LARGE_LIMIT] {
        for method in [0, 1] {
            for size in [max - 1, max, max + 1] {
                assert_eq!(
                    check_sizes(method, size, size, false, max).is_ok(),
                    size <= max
                );
            }
        }
        for partial in [false, true] {
            assert_eq!(
                check_sizes(0, max - 1, max, partial, max)
                    .unwrap_err()
                    .to_string(),
                "非圧縮サイズが一致しません"
            );
        }
    }
}

#[test]
fn extra_mounts_are_virtual_and_cannot_replace_the_game_root() {
    for prefix in [
        "../../../Pal/Content/Pal/",
        "../../../Pal/Content/Mods/Test/",
    ] {
        assert!(table_mount(prefix, true).is_some());
        assert!(table_mount(prefix, false).is_none());
    }
    for bad in [
        "../../../Pal/Content/../",
        "../../../Pal/Content//",
        "../../../../",
        "file:///",
    ] {
        assert!(table_mount(bad, true).is_none())
    }
    assert_eq!(table_mount("../../../", false), Some(""));
}
