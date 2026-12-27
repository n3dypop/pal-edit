//! The game files the editor reads, copied once when a game build is
//! prepared and kept in the editor's data folder (GameData). Later starts
//! read this copy instead of the game: the game's PAK and executable are
//! only looked at for their size and change time, to see that the game is
//! still the build the copy was made from. Made on the user's PC from the
//! user's own game; the editor ships none of it.
use super::pak::Pak;
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAGIC: &[u8; 8] = b"PALKEEP\0";
/// Raised whenever the layout, or what a start needs from the game,
/// changes: an older copy is then made again.
const FORMAT: u32 = 16;

/// What tells whether a copy fits the game, read before the rest.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Head {
    pub version: String,
    pub pak_len: u64,
    pub pak_time: u64,
    /// Languages whose game text the copy holds.
    pub languages: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    path: String,
    at: u64,
    packed: u64,
    size: u64,
    /// False for a file whose size alone is kept.
    #[serde(default = "yes")]
    data: bool,
}

fn yes() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    tables: Vec<(String, String)>,
    l10n: Vec<(String, String, String)>,
    listed: Vec<(String, String, Vec<String>)>,
    /// Results worked out from the game (JSON), by name.
    results: BTreeMap<String, String>,
    files: Vec<Entry>,
}

pub(super) struct Kept {
    head: Head,
    file: Mutex<File>,
    misses: Mutex<std::collections::BTreeSet<String>>,
    base: u64,
    files: HashMap<String, Entry>,
    listed: HashMap<(String, String), Vec<String>>,
    results: BTreeMap<String, String>,
}

type Maps = (HashMap<String, String>, HashMap<(String, String), String>);
pub(crate) fn valid_version(s: &str) -> bool {
    s.len() <= 64
        && s.split('.').count() == 4
        && s.split('.')
            .all(|n| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok())
}

pub(crate) fn older(candidate: &str, version: &str) -> bool {
    let numbers = |s: &str| {
        s.split('.')
            .filter_map(|v| v.parse::<u32>().ok())
            .collect::<Vec<_>>()
    };
    valid_version(candidate) && valid_version(version) && numbers(candidate) < numbers(version)
}

const TMP_PREFIX: &str = ".pal-edit-cache-";

pub(crate) fn temporary(dir: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(TMP_PREFIX)
        .rand_bytes(12)
        .tempfile_in(dir)
}

pub(crate) fn expired_temp(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .and_then(|s| s.strip_prefix(TMP_PREFIX))
        .is_some_and(|id| id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        && entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() > 7 * 86400)
}

fn matches_name(path: &Path, version: &str) -> bool {
    valid_version(version)
        && path
            .file_name()
            .is_some_and(|f| f == std::ffi::OsStr::new(&format!("source-{version}.bin")))
}

/// A cheap, opaque cache key, shared by extracted tables, pictures and
/// timings. Installers can preserve the old mtime on replacement. Include
/// file identity and filesystem change time without scanning a 40 GB PAK.
pub fn stamp(pak: &Path) -> Option<(u64, u64)> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let file = File::open(pak).ok()?;
    let meta = file.metadata().ok()?;
    let mut key = DefaultHasher::new();
    meta.modified().ok()?.hash(&mut key);
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
            GetFileInformationByHandleEx,
        };
        let mut basic = FILE_BASIC_INFO::default();
        let mut id = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: both calls use the open file's handle and the documented
        // output structure for that query. No pointer escapes either call.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut basic).cast(),
                std::mem::size_of_val(&basic) as u32,
            ) != 0
                && GetFileInformationByHandle(file.as_raw_handle(), &mut id) != 0
        };
        if ok {
            (
                basic.ChangeTime,
                id.dwVolumeSerialNumber,
                id.nFileIndexHigh,
                id.nFileIndexLow,
            )
                .hash(&mut key);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()).hash(&mut key);
    }
    Some((meta.len(), key.finish()))
}

#[test]
fn same_size_and_restored_mtime_do_not_reuse_the_previous_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("example.pak");
    std::fs::write(&path, b"old")?;
    let mtime = path.metadata()?.modified()?;
    let before = stamp(&path).unwrap();
    assert_eq!(stamp(&path), Some(before));
    let replacement = dir.path().join("update");
    std::fs::write(&replacement, b"new")?;
    File::options()
        .write(true)
        .open(&replacement)?
        .set_modified(mtime)?;
    std::fs::rename(&replacement, &path)?;
    assert_eq!(mtime, path.metadata()?.modified()?);
    assert_ne!(Some(before), stamp(&path));
    let current = stamp(&path).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, b"two")?;
    File::options()
        .write(true)
        .open(&path)?
        .set_modified(mtime)?;
    assert_ne!(Some(current), stamp(&path));
    Ok(())
}

fn dir() -> Option<PathBuf> {
    crate::home::sub("GameData")
}

fn file_for(version: &str) -> Option<PathBuf> {
    if !valid_version(version) {
        return None;
    }
    Some(dir()?.join(format!("source-{version}.bin")))
}

fn read_head(f: &mut File) -> Result<Head> {
    let mut magic = [0; 12];
    f.read_exact(&mut magic)?;
    ensure!(
        &magic[..8] == MAGIC && magic[8..] == FORMAT.to_le_bytes(),
        "保存したゲームデータの形式が違います"
    );
    let len = read_u64(f)?;
    ensure!(len <= 1 << 20, "保存したゲームデータが壊れています");
    let mut head = vec![0; len as usize];
    f.read_exact(&mut head)?;
    Ok(serde_json::from_slice(&head)?)
}

fn check_crc(f: &mut File) -> Result<()> {
    let len = f
        .metadata()?
        .len()
        .checked_sub(4)
        .context("保存したゲームデータが壊れています")?;
    let mut body = flate2::CrcReader::new(f.take(len));
    std::io::copy(&mut body, &mut std::io::sink())?;
    let crc = body.crc().sum();
    let mut trailer = [0; 4];
    f.read_exact(&mut trailer)?;
    ensure!(
        crc.to_le_bytes() == trailer,
        "保存したゲームデータが壊れています"
    );
    f.rewind()?;
    Ok(())
}

fn read_u64(f: &mut impl Read) -> Result<u64> {
    let mut b = [0; 8];
    f.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

/// The kept copy made from the game at `pak` as it is now, holding the
/// game text of `language`, if there is one.
pub fn find(pak: &Path, language: &str) -> Option<(PathBuf, Head)> {
    let (len, time) = stamp(pak)?;
    for e in std::fs::read_dir(dir()?).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("source-") && name.ends_with(".bin")) {
            continue;
        }
        let Ok(head) = File::open(e.path())
            .map_err(anyhow::Error::from)
            .and_then(|mut f| read_head(&mut f))
        else {
            continue;
        };
        if matches_name(&e.path(), &head.version)
            && head.pak_len == len
            && head.pak_time == time
            && head.languages.iter().any(|l| l == language)
        {
            return Some((e.path(), head));
        }
    }
    None
}

/// Removes the kept copy of one game version.
pub fn forget(version: &str) -> std::io::Result<()> {
    match file_for(version) {
        Some(p) if p.exists() => std::fs::remove_file(p),
        _ => Ok(()),
    }
}

pub(super) fn verify(path: &Path) -> Result<()> {
    Kept::open(path).map(|_| ())
}

impl Kept {
    pub(super) fn open(path: &Path) -> Result<(Self, Maps)> {
        let mut f = File::open(path).with_context(|| format!("{} を開けません", path.display()))?;
        check_crc(&mut f)?;
        let head = read_head(&mut f)?;
        ensure!(
            matches_name(path, &head.version),
            "保存したゲームデータの形式が違います"
        );
        let len = read_u64(&mut f)?;
        ensure!(len <= 256 << 20, "保存したゲームデータが壊れています");
        let mut body = vec![0; len as usize];
        f.read_exact(&mut body)?;
        let m: Manifest = serde_json::from_slice(&body)?;
        let base = f.stream_position()?;
        let tables = m.tables.into_iter().collect();
        let l10n = m.l10n.into_iter().map(|(c, s, p)| ((c, s), p)).collect();
        Ok((
            Self {
                head,
                file: Mutex::new(f),
                misses: Default::default(),
                base,
                files: m.files.into_iter().map(|e| (e.path.clone(), e)).collect(),
                listed: m.listed.into_iter().map(|(d, s, l)| ((d, s), l)).collect(),
                results: m.results,
            },
            (tables, l10n),
        ))
    }

    /// A result worked out from the game when the copy was made.
    pub(super) fn result(&self, key: &str) -> Option<&str> {
        self.results.get(key).map(String::as_str)
    }

    #[cfg(feature = "diagnostics")]
    pub(super) fn misses(&self) -> Vec<String> {
        self.misses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn entry(&self, path: &str) -> Result<&Entry> {
        let key = path.to_ascii_lowercase();
        match self.files.get(&key) {
            Some(e) if e.data => Ok(e),
            _ => {
                self.misses
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key.clone());
                bail!(
                    "保存したゲームデータに {key} がありません。設定の「ゲームデータ」の「読み込み直す」で作り直してください"
                )
            }
        }
    }

    pub(super) fn size(&self, path: &str) -> Result<u64> {
        self.files
            .get(&path.to_ascii_lowercase())
            .map(|e| e.size)
            .context("保存したゲームデータにファイルがありません")
    }

    pub(super) fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
        let e = self.entry(path)?;
        ensure!(e.size <= limit, "PAK の展開サイズが上限を超えました");
        let packed = self.packed(e)?;
        let mut out = Vec::with_capacity(e.size as usize);
        DeflateDecoder::new(&packed[..])
            .take(e.size + 1)
            .read_to_end(&mut out)?;
        ensure!(
            out.len() as u64 == e.size,
            "保存したゲームデータが壊れています"
        );
        Ok(out)
    }

    fn packed(&self, e: &Entry) -> Result<Vec<u8>> {
        ensure!(e.packed <= 1 << 30, "保存したゲームデータが壊れています");
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let start = self
            .base
            .checked_add(e.at)
            .context("保存したゲームデータが壊れています")?;
        let len = f.metadata()?.len();
        ensure!(
            start
                .checked_add(e.packed)
                .is_some_and(|end| end <= len.saturating_sub(4)),
            "保存したゲームデータが壊れています"
        );
        f.seek(SeekFrom::Start(start))?;
        let mut packed = vec![0; e.packed as usize];
        f.read_exact(&mut packed)?;
        Ok(packed)
    }

    pub(super) fn listing(&self, dir: &str, suffix: &str) -> Vec<&str> {
        if let Some(l) = self.listed.get(&(dir.to_owned(), suffix.to_owned())) {
            return l.iter().map(String::as_str).collect();
        }
        self.files
            .keys()
            .filter(|p| p.starts_with(dir) && p.ends_with(suffix))
            .map(String::as_str)
            .collect()
    }
}

/// Writes the copy of what `pak` (the game) has been read for, adding what
/// an earlier copy of the same build holds, with `results` worked out from
/// the game. Files are packed on several threads.
pub(super) fn write(
    pak: &Pak,
    game: &Path,
    version: &str,
    language: &str,
    results: BTreeMap<String, String>,
    dir: PathBuf,
) -> Result<PathBuf> {
    ensure!(valid_version(version), "ゲームのバージョンを取得できません");
    let out = dir.join(format!("source-{version}.bin"));
    let (pak_len, pak_time) = stamp(game).context("ゲーム本体の PAK が見つかりません")?;
    let super::pak::Reads {
        seen,
        sized,
        listed,
    } = pak.reads();
    // An earlier copy of this very build keeps what it holds, such as the
    // text of other languages.
    let earlier = std::fs::metadata(&out)
        .is_ok()
        .then(|| Kept::open(&out).ok())
        .flatten()
        .filter(|(k, _)| k.head.pak_len == pak_len && k.head.pak_time == pak_time);
    let mut languages = vec![language.to_owned()];
    let mut carried = vec![];
    let mut listed = listed;
    let mut all_results = BTreeMap::new();
    if let Some((k, _)) = &earlier {
        languages.extend(k.head.languages.iter().filter(|l| *l != language).cloned());
        let fresh: std::collections::HashSet<&str> = seen.iter().map(String::as_str).collect();
        for e in k.files.values() {
            if !fresh.contains(e.path.as_str()) && (e.data || !sized.contains_key(&e.path)) {
                let data = if e.data { k.packed(e)? } else { vec![] };
                carried.push((e.clone(), data));
            }
        }
        for (key, l) in &k.listed {
            listed.entry(key.clone()).or_insert_with(|| l.clone());
        }
        all_results.extend(k.results.clone());
    }
    all_results.extend(results);
    languages.sort();
    let packed = pack(pak, &seen)?;
    let (tables, l10n) = pak.table_maps();
    let mut files = vec![];
    let mut blobs: Vec<Vec<u8>> = vec![];
    let mut at = 0u64;
    for ((path, size), data) in seen.iter().zip(packed.0).zip(packed.1) {
        files.push(Entry {
            path: path.clone(),
            at,
            packed: data.len() as u64,
            size,
            data: true,
        });
        at += data.len() as u64;
        blobs.push(data);
    }
    for (e, data) in carried {
        files.push(Entry {
            at,
            packed: data.len() as u64,
            ..e
        });
        at += data.len() as u64;
        blobs.push(data);
    }
    let held: std::collections::HashSet<String> = files.iter().map(|e| e.path.clone()).collect();
    for (path, size) in sized {
        if held.contains(&path) {
            continue;
        }
        files.push(Entry {
            path,
            at,
            packed: 0,
            size,
            data: false,
        });
    }
    let mut tables: Vec<_> = tables.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
    tables.sort();
    let mut l10n: Vec<_> = l10n
        .iter()
        .map(|((c, s), p)| (c.clone(), s.clone(), p.clone()))
        .collect();
    l10n.sort();
    let manifest = serde_json::to_vec(&Manifest {
        tables,
        l10n,
        listed: listed.into_iter().map(|((d, s), l)| (d, s, l)).collect(),
        results: all_results,
        files,
    })?;
    let head = serde_json::to_vec(&Head {
        version: version.to_owned(),
        pak_len,
        pak_time,
        languages,
    })?;
    let dir = out.parent().context("保存先のフォルダを決められません")?;
    std::fs::create_dir_all(dir)?;
    let tmp = crate::assets::kept::temporary(dir)?;
    {
        let mut w = flate2::CrcWriter::new(BufWriter::with_capacity(1 << 20, tmp.as_file()));
        w.write_all(MAGIC)?;
        w.write_all(&FORMAT.to_le_bytes())?;
        w.write_all(&(head.len() as u64).to_le_bytes())?;
        w.write_all(&head)?;
        w.write_all(&(manifest.len() as u64).to_le_bytes())?;
        w.write_all(&manifest)?;
        for b in &blobs {
            w.write_all(b)?;
        }
        let crc = w.crc().sum();
        w.get_mut().write_all(&crc.to_le_bytes())?;
        w.flush()?;
    }
    // Closed before the rename, which Windows needs. The copy the open
    // screens still read from may hold the old file: the standard rename
    // replaces it with POSIX semantics, so the readers keep the old data
    // until they let it go, where a plain replace is refused (os error 5).
    tmp.as_file().sync_all()?;
    drop(earlier);
    let tmp = tmp.into_temp_path();
    std::fs::rename(&tmp, &out).context(
        "読み込んだゲームデータを更新できません。アプリを再起動してから、もう一度お試しください",
    )?;
    // Renamed away: nothing is left for the guard to remove.
    let _ = tmp.keep();
    Ok(out)
}

/// One file's packing: its size and packed bytes, once done.
type Packed = Mutex<Option<Result<(u64, Vec<u8>)>>>;

/// Each file read from the game and packed, with its size, in order.
fn pack(pak: &Pak, paths: &[String]) -> Result<(Vec<u64>, Vec<Vec<u8>>)> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<Packed> = paths.iter().map(|_| Mutex::new(None)).collect();
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(i) = Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    .filter(|&i| i < paths.len())
                {
                    let done = pak.game_bytes(&paths[i]).and_then(|data| {
                        let mut enc = DeflateEncoder::new(
                            Vec::with_capacity(data.len() / 3),
                            Compression::fast(),
                        );
                        enc.write_all(&data)?;
                        Ok((data.len() as u64, enc.finish()?))
                    });
                    *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
                }
            });
        }
    });
    let mut sizes = vec![];
    let mut blobs = vec![];
    for (slot, path) in slots.into_iter().zip(paths) {
        let (size, data) = slot
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .context("保存できなかったファイルがあります")?
            .with_context(|| format!("{path} を保存できません"))?;
        sizes.push(size);
        blobs.push(data);
    }
    Ok((sizes, blobs))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksum_covers_the_whole_copy() {
        let mut f = tempfile::tempfile().unwrap();
        let mut w = flate2::CrcWriter::new(&mut f);
        w.write_all(b"head-manifest-and-data").unwrap();
        let sum = w.crc().sum();
        f.write_all(&sum.to_le_bytes()).unwrap();
        f.rewind().unwrap();
        check_crc(&mut f).unwrap();
        for at in [0, 6, 19, 25] {
            f.seek(SeekFrom::Start(at)).unwrap();
            let mut b = [0];
            f.read_exact(&mut b).unwrap();
            for byte in [b[0] ^ 1, b[0]] {
                f.seek(SeekFrom::Start(at)).unwrap();
                f.write_all(&[byte]).unwrap();
                f.rewind().unwrap();
                assert_eq!(check_crc(&mut f).is_ok(), byte == b[0]);
            }
        }
        f.set_len(22).unwrap();
        assert!(check_crc(&mut f).is_err());
    }
}

#[cfg(test)]
#[test]
fn source_filename_and_header_must_agree() {
    let path = Path::new("source-1.1.1.12.bin");
    assert!(matches_name(path, "1.1.1.12"));
    for version in ["", "1.1.1.+12", "a.2.3.4", "1.1.1.11", "../1.1.1.12"] {
        assert!(!matches_name(path, version));
    }
}
