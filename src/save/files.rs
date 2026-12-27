//! File-set snapshots, a write-once export to a sibling staging directory and
//! an in-place overwrite that swaps each checked file in whole.
//! Never open the source or an existing destination for writing.
use super::codec::FILE_LIMIT;
#[path = "backup.rs"]
pub mod backup;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};

type Hash = [u8; 32];

#[cfg(any(windows, test))]
fn game_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "palworld.exe"
            | "palworld-win64-shipping.exe"
            | "palworld-wingdk-shipping.exe"
            | "palserver.exe"
            | "palserver-win64-shipping.exe"
            | "palserver-win64-shipping-cmd.exe"
            | "palworld-win64-test.exe"
    )
}

/// Only inspect the executable names in the local process list.
pub fn check_running() -> Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
            System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
        };
        // SAFETY: the snapshot is private to this block. The API writes a
        // sized, initialized entry, and the handle is closed on every path.
        let running = unsafe {
            let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if h == INVALID_HANDLE_VALUE {
                return Err(std::io::Error::last_os_error().into());
            }
            let mut e = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(h, &mut e);
            let result = loop {
                if ok == 0 {
                    let err = std::io::Error::last_os_error();
                    break if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                        Ok(false)
                    } else {
                        Err(err)
                    };
                }
                let n = e
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(e.szExeFile.len());
                if game_process(&String::from_utf16_lossy(&e.szExeFile[..n])) {
                    break Ok(true);
                }
                ok = Process32NextW(h, &mut e);
            };
            CloseHandle(h);
            result?
        };
        ensure!(!running, "ゲームとサーバーを終了してください");
    }
    Ok(())
}

#[test]
fn process_guard_uses_exact_game_names() {
    for name in [
        "PALWORLD.exe",
        "PalServer-Win64-Shipping-Cmd.exe",
        "Palworld-Win64-Shipping.exe",
    ] {
        assert!(game_process(name));
    }
    for name in ["pal-edit.exe", "palworld.exe.log", "PalServerTools.exe"] {
        assert!(!game_process(name));
    }
}

/// The global pal box chosen in the editor settings, for every world.
static GLOBAL_FILE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Preferred global pal box for new sessions. Open worlds retain their choice.
pub fn set_global_file(path: Option<PathBuf>) {
    *GLOBAL_FILE.write().unwrap_or_else(|e| e.into_inner()) = path;
}

pub fn global_file() -> Option<PathBuf> {
    GLOBAL_FILE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
pub(super) const GLOBAL: &str = "GlobalPalStorage.sav";
pub(super) const LEVEL: &str = "Level.sav";
pub(super) const OPTIONS: &str = "UserOption.sav";
const PLAYERS: &str = "Players";

#[cfg(windows)]
fn cloud_tag(tag: u32) -> bool {
    use windows_sys::Win32::System::SystemServices::{
        IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK,
    };
    tag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD
}

#[cfg(windows)]
fn cloud_entry(path: &Path) -> std::io::Result<bool> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    // Ask the entry itself, without opening a redirect's destination.
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: the handle stays open, and both the output type and byte size
    // match FileAttributeTagInfo for the duration of this call.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(cloud_tag(info.ReparseTag))
}

#[cfg(all(windows, test))]
#[test]
fn only_cloud_placeholders_are_allowed() {
    use windows_sys::Win32::System::SystemServices::*;
    for variant in 0..16 {
        assert!(cloud_tag(IO_REPARSE_TAG_CLOUD | variant << 12));
    }
    for tag in [
        0,
        IO_REPARSE_TAG_SYMLINK,
        IO_REPARSE_TAG_MOUNT_POINT,
        IO_REPARSE_TAG_CLOUD ^ 1,
    ] {
        assert!(!cloud_tag(tag));
    }
}

fn check_kind(path: &Path, directory: bool) -> Result<()> {
    let info = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            info.file_attributes() & 0x400 == 0 || cloud_entry(path)?,
            "再解析ポイントを含むセーブは扱えません"
        );
    }
    ensure!(
        if directory {
            info.is_dir()
        } else {
            info.is_file()
        },
        "ファイルの種類が不正です"
    );
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    check_kind(path, false)?;
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    ensure!(len <= FILE_LIMIT as u64, "セーブがサイズ上限を超えています");
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == len,
        "読み込み中にファイルが変更されました"
    );
    Ok(bytes)
}

fn hash(b: &[u8]) -> Hash {
    Sha256::digest(b).into()
}

/// Resolved once per open, including for rebuilds and subsequent saves.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum GlobalSource {
    #[default]
    Nearby,
    Specified(PathBuf),
    Unresolved(PathBuf),
}

impl GlobalSource {
    /// Resolve a preference without ever substituting a different file for
    /// an unavailable one. A caller without a user choice leaves both alone.
    pub fn choose(
        input: &Path,
        preference: Option<PathBuf>,
        decide: impl FnOnce(&Path, &Path) -> Option<bool>,
    ) -> Self {
        let Some(path) = preference else {
            return Self::Nearby;
        };
        let world = if input.is_dir() {
            Some(input)
        } else if input
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(GLOBAL))
        {
            return Self::Nearby;
        } else if input
            .file_stem()
            .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().ends_with("_dps"))
        {
            input.parent().and_then(Path::parent)
        } else {
            input.parent()
        };
        if path.is_file()
            && let Some(local) = world.and_then(Path::parent).map(|d| d.join(GLOBAL))
            && local.try_exists().unwrap_or(true)
        {
            if let (Ok(a), Ok(b)) = (local.canonicalize(), path.canonicalize())
                && a == b
            {
                return Self::Nearby;
            }
            return match decide(&local, &path) {
                Some(true) => Self::Nearby,
                Some(false) => Self::Specified(path),
                None => Self::Unresolved(path),
            };
        }
        Self::Specified(path)
    }
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub pending: BTreeMap<PathBuf, std::sync::Arc<Vec<u8>>>,
    options: Option<(PathBuf, Hash)>,
    pub source: GlobalSource,
    dir: PathBuf,
    hashes: BTreeMap<PathBuf, Hash>,
    spelling: SaveNames,
}

/// Marks the period during which the files might be a mix of old and new.
/// A locked marker can outlive the transaction. Only a completed operation
/// changes its first byte, using the same handle that created it.
const SAVING: &str = ".pal-edit-saving";
const OPTIONS_SAVING: &str = ".pal-edit-saving-options";
const FINISHED: &str = "+PalEdit\n";
const STARTED: &str = "-PalEdit\n";

#[derive(Debug)]
struct IncompleteRollback(String);

impl std::fmt::Display for IncompleteRollback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn check_marker(path: &Path) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    check_kind(path, false)?;
    let note = fs::read_to_string(path)
        .with_context(|| format!("保存の中断記録を確認できません　{}", path.display()))?;
    if note.starts_with(FINISHED) {
        return Ok(true);
    }
    // Also recognize the previous plain-text backup path as unfinished.
    anyhow::bail!(
        "前回の上書き保存が途中で止まった可能性があります。保存前のバックアップ {} から「バックアップと復元」で戻してください。問題がなければ、{} を削除してから開いてください",
        note.strip_prefix(STARTED).unwrap_or(&note).trim(),
        path.display()
    )
}

// Acquire only the affected domains, in a stable order. Unwind already
// acquired markers on contention. A partial rollback retains every marker.
fn while_saving<T>(
    markers: &[PathBuf],
    backup: &Path,
    run: impl FnOnce() -> Result<T>,
) -> Result<(T, Option<PathBuf>)> {
    let Some((path, rest)) = markers.split_first() else {
        return run().map(|value| (value, None));
    };
    if check_marker(path)? {
        fs::remove_file(path)
            .with_context(|| format!("前回の保存済みの印を削除できません　{}", path.display()))?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        // A process that saw a *previous* completed marker must not be
        // able to unlink our new transaction while cleaning up the old one.
        options.share_mode(FILE_SHARE_READ);
    }
    let mut note = options.open(path)?;
    if let Err(err) = write!(note, "{STARTED}{}", backup.display()).and_then(|_| note.sync_all()) {
        drop(note);
        let _ = fs::remove_file(path);
        return Err(err.into());
    }
    let result = match while_saving(rest, backup, run) {
        Err(e) if e.is::<IncompleteRollback>() => return Err(e),
        result => result,
    };
    // Mark completion before releasing the handle. A reader may keep the
    // marker open, but must not mistake a completed save for an interrupted one.
    let _ = note
        .rewind()
        .and_then(|_| note.write_all(b"+"))
        .and_then(|_| note.sync_all());
    drop(note);
    let retained = fs::remove_file(path).is_err().then(|| path.clone());
    result.map(|(v, other)| (v, retained.or(other)))
}

// Keep stable keys for the editing code, but always use the actual names
// for disk access, archive entries and exported copies.
#[derive(Clone, Default, PartialEq, Eq)]
struct SaveNames {
    level: PathBuf,
    players: Option<PathBuf>,
}
impl SaveNames {
    fn physical(&self, path: &Path) -> PathBuf {
        if path == Path::new(LEVEL) {
            return self.level.clone();
        }
        if let Some(dir) = &self.players
            && let Ok(leaf) = path.strip_prefix(PLAYERS)
        {
            return dir.join(leaf);
        }
        path.to_owned()
    }
}

impl Snapshot {
    pub fn scan(dir: &Path) -> Result<Self> {
        check_kind(dir, true)?;
        let dir = dir.canonicalize()?;
        check_marker(&dir.join(SAVING))?;
        Self::read_set(dir, true)
    }

    // The caller doing the final comparison holds the transaction marker.
    fn read_set(dir: PathBuf, check_shared: bool) -> Result<Self> {
        let mut hashes = BTreeMap::new();
        let mut spelling = SaveNames::default();
        let mut total = 0usize;
        for relative in ["", PLAYERS] {
            let folder = if relative == PLAYERS {
                let Some(name) = &spelling.players else {
                    continue;
                };
                dir.join(name)
            } else {
                dir.clone()
            };
            check_kind(&folder, true)?;
            for item in fs::read_dir(&folder)? {
                let item = item?;
                let path = item.path();
                if relative.is_empty() && item.file_type()?.is_dir() {
                    if item.file_name().eq_ignore_ascii_case(PLAYERS) {
                        ensure!(
                            spelling.players.is_none(),
                            "Players フォルダが重複しています"
                        );
                        spelling.players = Some(item.file_name().into());
                    }
                    // Backups and other directories are not part of the live save.
                    continue;
                }
                // A file an interrupted save of this editor left behind.
                if item.file_name().to_string_lossy().starts_with(".pal-edit-") {
                    continue;
                }
                if !path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("sav"))
                {
                    continue;
                }
                let leaf = if relative.is_empty() && item.file_name().eq_ignore_ascii_case(LEVEL) {
                    ensure!(
                        spelling.level.as_os_str().is_empty(),
                        "Level.sav が重複しています"
                    );
                    spelling.level = item.file_name().into();
                    std::ffi::OsString::from(LEVEL)
                } else {
                    item.file_name()
                };
                ensure!(hashes.len() < 4096, "セーブファイルが多すぎます");
                let b = read(&path)?;
                total += b.len();
                ensure!(
                    total <= 2usize << 30,
                    "セーブ一式がサイズ上限を超えています"
                );
                hashes.insert(Path::new(relative).join(leaf), hash(&b));
            }
        }
        ensure!(
            hashes.contains_key(Path::new(LEVEL)),
            "Level.sav のあるワールドフォルダを選択してください"
        );
        let shared = dir.parent().and_then(Path::parent).filter(|p| {
            p.file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("SaveGames"))
                && !hashes.contains_key(Path::new(OPTIONS))
        });
        if check_shared && let Some(root) = shared {
            // A missing or unreadable file can itself be the result of
            // an interruption. Inspect the marker before the optional read.
            check_marker(&root.join(OPTIONS_SAVING))?;
        }
        let options = shared.and_then(|p| {
            let path = p.join(OPTIONS);
            let data = read(&path).ok()?;
            data.starts_with(b"GVAS").then(|| (path, hash(&data)))
        });
        Ok(Self {
            options,
            source: GlobalSource::Nearby,
            pending: BTreeMap::new(),
            dir,
            hashes,
            spelling,
        })
    }

    pub fn players(&self) -> impl Iterator<Item = &Path> {
        self.hashes.keys().map(PathBuf::as_path).filter(|p| {
            p.starts_with(PLAYERS)
                && !p
                    .file_stem()
                    .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().ends_with("_dps"))
        })
    }

    pub fn read(&self, relative: &Path) -> Result<Vec<u8>> {
        let original = self.read_original(relative)?;
        Ok(self
            .pending
            .get(relative)
            .map_or(original, |v| (**v).clone()))
    }

    /// Hash-checked opening state, without any staged edits.
    pub(super) fn read_original(&self, relative: &Path) -> Result<Vec<u8>> {
        if relative == Path::new(OPTIONS)
            && let Some((path, expected)) = &self.options
        {
            let data = read(path)?;
            ensure!(&hash(&data) == expected, "UserOption.sav が変更されました");
            return Ok(data);
        }
        let expected = self
            .hashes
            .get(relative)
            .context("セーブ一覧にないファイルです")?;
        if relative.starts_with(PLAYERS) {
            check_kind(
                &self.dir.join(
                    self.spelling
                        .players
                        .as_ref()
                        .context("Players フォルダがありません")?,
                ),
                true,
            )?;
        }
        let b = read(&self.dir.join(self.spelling.physical(relative)))?;
        ensure!(
            &hash(&b) == expected,
            "開いた後に元のセーブが変更されました。開き直してください"
        );
        Ok(b)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// The size of each opened file on disk now, by its full path.
    pub fn sizes(&self) -> std::collections::HashMap<PathBuf, u64> {
        self.hashes
            .keys()
            .map(|r| self.dir.join(self.spelling.physical(r)))
            .chain(self.options.as_ref().map(|(p, _)| p.clone()))
            .filter_map(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.len())))
            .collect()
    }
    pub fn has_options(&self) -> bool {
        self.options.is_some()
    }
    pub fn contains(&self, path: &Path) -> bool {
        self.hashes.contains_key(path)
    }
    pub fn global_path(&self) -> Option<PathBuf> {
        match &self.source {
            GlobalSource::Nearby => self.dir.parent().map(|d| d.join(GLOBAL)),
            GlobalSource::Specified(path) => Some(path.clone()),
            GlobalSource::Unresolved(_) => None,
        }
    }

    pub fn dimensions(&self) -> impl Iterator<Item = &Path> {
        self.hashes.keys().map(PathBuf::as_path).filter(|p| {
            p.starts_with(PLAYERS)
                && p.file_stem()
                    .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().ends_with("_dps"))
        })
    }
}

#[derive(Clone)]
pub(super) struct Account {
    pub pending: Option<std::sync::Arc<Vec<u8>>>,
    pub(super) path: PathBuf,
    expected: Hash,
}

/// A global opened on its own and a raw backup of an unreadable companion
/// must both respect the same account's interrupted transaction.
pub(super) fn check_global_marker(path: &Path) -> Result<()> {
    check_marker(&path.with_file_name(SAVING))?;
    Ok(())
}

impl Account {
    pub fn open(path: &Path) -> Result<(Self, Vec<u8>)> {
        ensure!(
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(GLOBAL)),
            "グローバルのファイル名が異なります"
        );
        let canonical = path.canonicalize()?;
        check_global_marker(&canonical)?;
        let bytes = read(path)?;
        Ok((
            Self {
                pending: None,
                path: canonical,
                expected: hash(&bytes),
            },
            bytes,
        ))
    }
    pub fn read(&self) -> Result<Vec<u8>> {
        let b = read(&self.path)?;
        ensure!(
            hash(&b) == self.expected,
            "グローバルパルボックスが変更されました。開き直してください"
        );
        Ok(self.pending.as_ref().map_or(b, |v| (**v).clone()))
    }
}

// A draft must stand on its own even when only one storage domain
// changed. Stage unchanged companions alongside the edited files without
// adding them to the live snapshot's pending changes or to normal exports.
pub(super) fn export_draft(
    world: Option<&Snapshot>,
    account: Option<&Account>,
    changed_global: Option<&[u8]>,
    dest: &Path,
    updates: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<()> {
    let mut snapshot = world.cloned();
    if let Some(w) = &mut snapshot
        && w.has_options()
    {
        let options = w.read(Path::new(OPTIONS))?;
        w.pending.insert(OPTIONS.into(), options.into());
    }
    let original;
    let global = match (account, changed_global) {
        (Some(a), Some(data)) => Some((a, data)),
        (Some(a), None) => {
            original = a.read()?;
            Some((a, original.as_slice()))
        }
        (None, None) => None,
        (None, Some(_)) => anyhow::bail!("グローバルパルボックスの更新先がありません"),
    };
    export_snapshot(snapshot.as_ref(), global, dest, updates, true)
}

// The caller has validated every replacement by decoding and parsing it.
// Verify the exact bytes again on disk before publishing the whole batch.
pub(super) fn export(
    world: Option<&Snapshot>,
    global: Option<(&Account, &[u8])>,
    dest: &Path,
    updates: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<()> {
    export_snapshot(world, global, dest, updates, false)
}
fn export_snapshot(
    world: Option<&Snapshot>,
    global: Option<(&Account, &[u8])>,
    dest: &Path,
    updates: &BTreeMap<PathBuf, Vec<u8>>,
    draft: bool,
) -> Result<()> {
    let parent = dest.parent().context("出力先の親フォルダがありません")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    check_kind(parent, true)?;
    let parent = parent.canonicalize()?;
    if let Some(s) = world {
        ensure!(
            !parent.starts_with(&s.dir),
            "元のワールドの外に出力してください"
        );
        ensure!(
            updates.keys().all(|path| s.hashes.contains_key(path)),
            "更新先がセーブ一覧にありません"
        );
    }
    let name = dest.file_name().context("出力先のフォルダ名が必要です")?;
    let target = parent.join(name);
    ensure!(
        !target.try_exists()?,
        "出力先が既に存在します。別名で保存してください"
    );
    let temp = tempfile::Builder::new()
        .prefix(".pal-edit-")
        .tempdir_in(&parent)?;
    let stage = temp.path();
    let options = world.and_then(|w| w.pending.get(Path::new(OPTIONS)));
    // A common settings file only belongs to a world in SaveGames/account.
    // Include the world even for an options-only edit so the copy can be
    // reopened without consulting the source account.
    let copy_world = !updates.is_empty() || world.is_some_and(|w| draft || !w.pending.is_empty());
    // A flat copy under another account would otherwise acquire that
    // account's live companions the moment it was opened.
    let inside_account = parent
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n.eq_ignore_ascii_case("SaveGames"));
    let folder = if copy_world
        && (global.is_some()
            || options.is_some()
            || inside_account
            || parent.join(GLOBAL).try_exists()?)
    {
        let source = world.context("ワールドがありません")?.dir();
        let account = source.parent().context("ワールド名を取得できません")?;
        stage
            .join("SaveGames")
            .join(backup::account_name(account))
            .join(source.file_name().context("ワールド名を取得できません")?)
    } else {
        stage.to_owned()
    };
    fs::create_dir_all(&folder)?;
    if let Some(b) = options {
        let out = stage.join("SaveGames").join(OPTIONS);
        write_new(&out, b)?;
        ensure!(read(&out)? == **b, "共通設定の書き込みが一致しません");
    }
    if let Some((_, b)) = global {
        let out = if copy_world {
            folder.parent().context("ワールド名を取得できません")?
        } else {
            stage
        }
        .join(GLOBAL);
        write_new(&out, b)?;
        ensure!(read(&out)? == b, "グローバルの出力内容が一致しません");
    }
    if let Some(s) = world
        && copy_world
    {
        if let Some(dir) = &s.spelling.players {
            fs::create_dir(folder.join(dir))?;
        }
        let mut expected = s.hashes.clone();
        for (path, checksum) in &mut expected {
            let destination = folder.join(s.spelling.physical(path));
            if let Some(b) = updates.get(path) {
                write_new(&destination, b)?;
                *checksum = hash(b);
            } else if let Some(b) = s.pending.get(path) {
                write_new(&destination, b)?;
                *checksum = hash(b);
            } else {
                write_new(&destination, &s.read(path)?)?;
            }
        }
        let copy = Snapshot::scan(&folder)?;
        ensure!(
            copy.hashes == expected
                && copy.spelling == s.spelling
                && options.is_none_or(|b| copy.options.as_ref().map(|v| v.1) == Some(hash(b))),
            "出力先と元セーブの構成が一致しません"
        );
        let source = Snapshot::scan(&s.dir)?;
        ensure!(
            source.hashes == s.hashes && source.spelling == s.spelling,
            "処理中に元のセーブが変更されました"
        );
    }
    if options.is_some() {
        world
            .context("共通設定の取得元がありません")?
            .read(Path::new(OPTIONS))?;
    }
    if let Some((account, _)) = global {
        account.read()?;
    }
    ensure!(!target.try_exists()?, "出力先が既に存在します");
    fs::rename(stage, &target)?;
    let _ = temp.keep();
    Ok(())
}

/// Replaces the changed files of the opened save in place. Every file is
/// first checked to be exactly as it was opened, written beside itself,
/// read back and only then swapped in, so a failure leaves each file either
/// whole and old or whole and new. The caller keeps a backup of the
/// originals before this runs. Returns the files replaced.
pub(super) fn overwrite(
    world: Option<&Snapshot>,
    global: Option<(&Account, &[u8])>,
    updates: &BTreeMap<PathBuf, Vec<u8>>,
    backup: &Path,
) -> Result<(Vec<PathBuf>, Option<PathBuf>)> {
    // (target, new bytes, hash it must still have)
    let mut plan: Vec<(PathBuf, &[u8], Hash)> = vec![];
    let mut markers = Vec::with_capacity(3);
    if let Some(s) = world {
        let mut changed: BTreeMap<&Path, &[u8]> = s
            .pending
            .iter()
            .map(|(p, b)| (p.as_path(), b.as_slice()))
            .collect();
        for (p, b) in updates {
            changed.insert(p.as_path(), b.as_slice());
        }
        let mut writes_world = false;
        for (path, bytes) in changed {
            if path == Path::new(OPTIONS)
                && let Some((target, expected)) = &s.options
            {
                markers.push(target.with_file_name(OPTIONS_SAVING));
                plan.push((target.clone(), bytes, *expected));
                continue;
            }
            let expected = *s
                .hashes
                .get(path)
                .context("更新先がセーブ一覧にありません")?;
            writes_world = true;
            plan.push((s.dir.join(s.spelling.physical(path)), bytes, expected));
        }
        if writes_world {
            markers.push(s.dir.join(SAVING));
        }
    } else {
        ensure!(updates.is_empty(), "ワールドがありません");
    }
    if let Some((account, bytes)) = global {
        markers.push(account.path.with_file_name(SAVING));
        plan.push((account.path.clone(), bytes, account.expected));
    }
    markers.sort();
    markers.dedup();
    ensure!(!plan.is_empty(), "変更がありません");
    let unchanged = |plan: &[(PathBuf, &[u8], Hash)]| -> Result<()> {
        for (target, _, expected) in plan {
            ensure!(
                hash(&read(target)?) == *expected,
                "セーブを開いた後に {} が変更されました。ゲームを終了し、セーブを開き直してください",
                target.file_name().unwrap_or_default().to_string_lossy()
            );
        }
        Ok(())
    };
    unchanged(&plan)?;
    // Write every new file beside its target before replacing any.
    let mut staged = vec![];
    for (target, bytes, _) in &plan {
        staged.push(stage(target, bytes)?);
    }
    // The files as they are now, checked once more, to put back if a later
    // file cannot be replaced.
    let mut originals = vec![];
    for (target, _, expected) in &plan {
        let now = read(target)?;
        ensure!(
            hash(&now) == *expected,
            "セーブを開いた後に {} が変更されました。ゲームを終了し、セーブを開き直してください",
            target.file_name().unwrap_or_default().to_string_lossy()
        );
        originals.push(now);
    }
    let targets: Vec<(&Path, &[u8])> = plan.iter().map(|(t, b, _)| (t.as_path(), *b)).collect();
    let verify = || -> Result<()> {
        if let Some(s) = world {
            let disk = Snapshot::read_set(s.dir.clone(), false)?;
            let mut expected = s.hashes.clone();
            for (key, value) in &mut expected {
                if let Some(b) = updates.get(key) {
                    *value = hash(b);
                } else if let Some(b) = s.pending.get(key) {
                    *value = hash(b);
                }
            }
            let options = s.options.as_ref().map(|(p, h)| {
                (
                    p.clone(),
                    s.pending.get(Path::new(OPTIONS)).map_or(*h, |b| hash(b)),
                )
            });
            ensure!(
                disk.hashes == expected && disk.spelling == s.spelling && disk.options == options,
                "出力先と元セーブの構成が一致しません"
            );
        }
        if let Some((account, b)) = global {
            ensure!(
                hash(&read(&account.path)?) == hash(b),
                "グローバルパルボックスが変更されました"
            );
        }
        Ok(())
    };
    while_saving(&markers, backup, || {
        check_running()?;
        replace_checked(staged, &targets, &originals, verify)
    })
}

/// A new file written and read back beside `target`, not yet in its place.
fn stage(target: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let dir = target.parent().context("保存先のフォルダがありません")?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".pal-edit-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    tmp.as_file_mut().write_all(bytes)?;
    tmp.as_file().sync_all()?;
    ensure!(read(tmp.path())? == *bytes, "書き込んだ内容が一致しません");
    Ok(tmp)
}

/// Puts each staged file in place of its target. When one fails, the
/// earlier files are restored. Report any incomplete rollback explicitly
/// so the outer transaction keeps the recovery marker.
#[cfg(test)]
fn replace_all(
    staged: Vec<tempfile::NamedTempFile>,
    targets: &[(&Path, &[u8])],
    originals: &[Vec<u8>],
) -> Result<Vec<PathBuf>> {
    replace_checked(staged, targets, originals, || Ok(()))
}

fn replace_checked(
    staged: Vec<tempfile::NamedTempFile>,
    targets: &[(&Path, &[u8])],
    originals: &[Vec<u8>],
    verify: impl Fn() -> Result<()>,
) -> Result<Vec<PathBuf>> {
    let mut done = vec![];
    for (tmp, &(target, bytes)) in staged.into_iter().zip(targets) {
        let mut installed = false;
        let placed = (|| -> Result<()> {
            // A different process may have finished while other files were
            // being staged or replaced. Never roll back a file we didn't place.
            check_kind(target.parent().context("保存先がありません")?, true)?;
            ensure!(
                read(target)? == originals[done.len()],
                "保存中に {} が変更されました。開き直してください",
                target.display()
            );
            tmp.persist(target).map_err(|e| {
                if e.error.kind() == std::io::ErrorKind::PermissionDenied
                    && fs::metadata(target).is_ok_and(|m| m.permissions().readonly())
                {
                    return anyhow::anyhow!(
                        "{} の読み取り専用属性を解除してください",
                        target.display()
                    );
                }
                anyhow::anyhow!(
                    "{} を置き換えられません（{}）。ゲームが起動中なら終了してください",
                    target.display(),
                    e.error
                )
            })?;
            installed = true;
            ensure!(
                hash(&read(target)?) == hash(bytes),
                "{} の保存結果が一致しません",
                target.display()
            );
            if done.len() + 1 == targets.len() {
                verify()?;
            }
            Ok(())
        })();
        if let Err(e) = placed {
            let replaced = done.len() + usize::from(installed);
            if replaced == 0 {
                return Err(e);
            }
            let mut lost = vec![];
            for (&(t, written), original) in targets.iter().zip(originals).take(replaced) {
                if restore_if_ours(t, written, original).is_err() {
                    lost.push(
                        t.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
            return Err(if lost.is_empty() {
                anyhow::anyhow!("{e:#}\n置き換えたファイルは元に戻しました")
            } else {
                e.context(IncompleteRollback(format!(
                    "元に戻せなかったファイルがあります（{}）。バックアップから戻してください",
                    lost.join("、")
                )))
            });
        }
        done.push(target.to_path_buf());
    }
    Ok(done)
}

// A competing writer may have taken over a target during this batch.
fn restore_if_ours(target: &Path, written: &[u8], original: &[u8]) -> Result<()> {
    let current = read(target)?;
    if current == original {
        return Ok(());
    }
    ensure!(current == written, "外部の変更を検出しました");
    let tmp = stage(target, original)?;
    ensure!(read(target)? == written, "外部の変更を検出しました");
    tmp.persist(target)?;
    ensure!(read(target)? == original, "復旧結果が一致しません");
    Ok(())
}

fn write_new(path: &Path, b: &[u8]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod replace_tests {
    use super::*;

    #[test]
    fn opening_player_record_ignores_pending_but_rejects_external_updates() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let player = Path::new("Players/one.sav");
        fs::create_dir(dir.join(PLAYERS))?;
        fs::write(dir.join(LEVEL), b"world")?;
        fs::write(dir.join(player), b"original")?;
        let mut snapshot = Snapshot::scan(dir)?;
        snapshot
            .pending
            .insert(player.into(), b"staged".to_vec().into());
        assert_eq!(snapshot.read(player)?, b"staged");
        assert_eq!(snapshot.read_original(player)?, b"original");
        fs::write(dir.join(player), b"external")?;
        assert!(snapshot.read_original(player).is_err());
        assert!(snapshot.read(player).is_err());
        Ok(())
    }

    #[test]
    fn copies_preserve_save_names_and_leave_unrelated_files_alone() -> Result<()> {
        for folder in ["Players", "players", "PLAYERS"] {
            let tmp = tempfile::tempdir()?;
            let src = tmp.path().join("source");
            let dst = tmp.path().join("copy");
            fs::create_dir_all(src.join(folder))?;
            fs::write(src.join("LEVEL.SAV"), b"world")?;
            fs::write(src.join(folder).join("one.sav"), b"person")?;
            fs::write(src.join(folder).join("one_dps.sav"), b"store")?;
            for other in ["desktop.ini", "Level.sav.bak"] {
                fs::write(src.join(other), b"other")?;
            }
            let input = Snapshot::scan(&src)?;
            assert_eq!(input.players().count(), 1);
            assert_eq!(input.dimensions().count(), 1);
            assert_eq!(input.read(Path::new(LEVEL))?, b"world");
            let changes = BTreeMap::from([(PathBuf::from(LEVEL), b"edited".to_vec())]);
            export(Some(&input), None, &dst, &changes)?;
            let copy = Snapshot::scan(&dst)?;
            assert_eq!(copy.spelling.level, Path::new("LEVEL.SAV"));
            assert_eq!(copy.spelling.players.as_deref(), Some(Path::new(folder)));
            assert_eq!(copy.read(Path::new(LEVEL))?, b"edited");
            assert_eq!(copy.read(Path::new("Players/one.sav"))?, b"person");
            assert_eq!(copy.read(Path::new("Players/one_dps.sav"))?, b"store");
            assert_eq!(fs::read(src.join("LEVEL.SAV"))?, b"world");
            for other in ["desktop.ini", "Level.sav.bak"] {
                assert_eq!(fs::read(src.join(other))?, b"other");
                assert!(!dst.join(other).exists());
            }
        }
        Ok(())
    }

    #[test]
    fn draft_includes_both_sides_even_if_only_one_changed() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("SaveGames");
        let input = root.join("account/world");
        fs::create_dir_all(&input)?;
        fs::write(input.join(LEVEL), b"level")?;
        let global = root.join("account").join(GLOBAL);
        fs::write(&global, b"global")?;
        let (account, _) = Account::open(&global)?;
        let mut files = Snapshot::scan(&input)?;
        let first = tmp.path().join("global-draft");
        export_draft(
            Some(&files),
            Some(&account),
            Some(b"edited"),
            &first,
            &BTreeMap::new(),
        )?;
        let out = first.join("SaveGames/account");
        assert_eq!(fs::read(out.join("world").join(LEVEL))?, b"level");
        assert_eq!(fs::read(out.join(GLOBAL))?, b"edited");
        fs::write(root.join(OPTIONS), b"GVAS old")?;
        files = Snapshot::scan(&input)?;
        let second = tmp.path().join("world-draft");
        let edits = BTreeMap::from([(PathBuf::from(LEVEL), b"updated".to_vec())]);
        export_draft(Some(&files), Some(&account), None, &second, &edits)?;
        let out = second.join("SaveGames/account");
        assert_eq!(fs::read(out.join("world").join(LEVEL))?, b"updated");
        assert_eq!(fs::read(out.join(GLOBAL))?, b"global");
        assert_eq!(
            fs::read(second.join("SaveGames").join(OPTIONS))?,
            b"GVAS old"
        );
        assert!(files.pending.is_empty());
        assert_eq!(fs::read(input.join(LEVEL))?, b"level");
        assert_eq!(fs::read(&global)?, b"global");
        fs::write(&global, b"new version")?;
        let rejected = tmp.path().join("stale");
        assert!(export_draft(Some(&files), Some(&account), None, &rejected, &edits).is_err());
        assert!(!rejected.exists());
        Ok(())
    }

    #[test]
    fn exported_settings_belong_only_to_the_new_world() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("SaveGames");
        let input = root.join("account/world");
        fs::create_dir_all(&input)?;
        fs::write(root.join(OPTIONS), b"GVAS old")?;
        fs::write(input.join(LEVEL), b"level")?;
        let global = root.join("account").join(GLOBAL);
        fs::write(&global, b"global")?;
        let (account, _) = Account::open(&global)?;
        let mut files = Snapshot::scan(&input)?;
        files
            .pending
            .insert(OPTIONS.into(), b"GVAS new".to_vec().into());
        for (i, with_global) in [false, true].into_iter().enumerate() {
            let dest = root.join(format!("copy{i}"));
            export(
                Some(&files),
                with_global.then_some((&account, b"updated")),
                &dest,
                &BTreeMap::new(),
            )?;
            let mut reopened = Snapshot::scan(&dest.join("SaveGames/account/world"))?;
            assert_eq!(reopened.read(Path::new(OPTIONS))?, b"GVAS new");
            assert_eq!(reopened.read(Path::new(LEVEL))?, b"level");
            if with_global {
                assert_eq!(fs::read(reopened.global_path().unwrap())?, b"updated");
            }
            reopened
                .pending
                .insert(OPTIONS.into(), b"GVAS third".to_vec().into());
            overwrite(
                Some(&reopened),
                None,
                &BTreeMap::new(),
                &tmp.path().join("backup.zip"),
            )?;
            assert_eq!(
                fs::read(dest.join("SaveGames").join(OPTIONS))?,
                b"GVAS third"
            );
            assert_eq!(fs::read(root.join(OPTIONS))?, b"GVAS old");
            assert_eq!(fs::read(&global)?, b"global");
        }
        Ok(())
    }

    #[test]
    fn world_only_copy_inside_an_account_does_not_adopt_live_companions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("SaveGames");
        let home = root.join("account");
        let input = home.join("world");
        fs::create_dir_all(&input)?;
        fs::write(root.join(OPTIONS), b"GVAS live")?;
        fs::write(home.join(GLOBAL), b"live")?;
        fs::write(input.join(LEVEL), b"original")?;
        let files = Snapshot::scan(&input)?;
        let dest = home.join("copy");
        let changed = BTreeMap::from([(PathBuf::from(LEVEL), b"changed".to_vec())]);
        export(Some(&files), None, &dest, &changed)?;
        let copy = Snapshot::scan(&dest.join("SaveGames/account/world"))?;
        assert_eq!(copy.read(Path::new(LEVEL))?, b"changed");
        assert!(!copy.has_options());
        assert!(!copy.global_path().unwrap().try_exists()?);
        Ok(())
    }

    #[test]
    fn global_choice_never_silently_substitutes_another_file() -> Result<()> {
        use GlobalSource::*;
        let tmp = tempfile::tempdir()?;
        let world = tmp.path().join("a/world");
        fs::create_dir_all(world.join(PLAYERS))?;
        let local = tmp.path().join("a").join(GLOBAL);
        let far = tmp.path().join(GLOBAL);
        let level = world.join(LEVEL);
        fs::write(&local, b"near")?;
        let choose = |p: &Path, answer| {
            GlobalSource::choose(p, Some(far.clone()), |a, b| {
                assert_eq!(a, local);
                assert_eq!(b, far);
                answer
            })
        };
        assert_eq!(
            GlobalSource::choose(&level, None, |_, _| unreachable!()),
            Nearby
        );
        assert_eq!(choose(&level, Some(true)), Specified(far.clone()));
        fs::write(&far, b"far")?;
        assert_eq!(choose(&world, None), Unresolved(far.clone()));
        assert_eq!(choose(&level, Some(true)), Nearby);
        assert_eq!(
            choose(&world.join("Players/1_dps.sav"), Some(false)),
            Specified(far.clone())
        );
        assert_eq!(
            GlobalSource::choose(&level, Some(local.clone()), |_, _| unreachable!()),
            Nearby
        );
        fs::remove_file(&local)?;
        assert_eq!(choose(&level, None), Specified(far));
        Ok(())
    }

    #[test]
    fn completed_rollback_clears_marker_but_lost_files_block_both_entry_points() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let markers = [dir.join(SAVING)];
        let backup = dir.join("backup.zip");
        let global = dir.join(GLOBAL);
        fs::write(&global, b"global")?;
        fs::write(dir.join(LEVEL), b"level")?;
        let fail = || -> Result<()> { anyhow::bail!("reverted") };
        assert!(while_saving(&markers, &backup, fail).is_err());
        assert!(!dir.join(SAVING).exists());
        assert!(
            while_saving(&markers, &backup, || fail()
                .context(IncompleteRollback("lost".into())))
            .is_err()
        );
        assert!(dir.join(SAVING).exists());
        assert!(
            Snapshot::scan(dir)
                .err()
                .unwrap()
                .to_string()
                .contains("backup.zip")
        );
        assert!(Account::open(&global).is_err());
        assert!(while_saving(&markers, &backup, || Ok(())).is_err());
        Ok(())
    }

    #[test]
    fn mixed_save_protects_the_world_global_and_shared_options() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let saves = tmp.path().join("SaveGames");
        let a = saves.join("account/a");
        let b = saves.join("account/b");
        for dir in [&a, &b] {
            fs::create_dir_all(dir)?;
            fs::write(dir.join(LEVEL), b"world")?;
        }
        let backup = tmp.path().join("backup.zip");
        let global = saves.join("account").join(GLOBAL);
        let options = saves.join(OPTIONS);
        fs::write(&global, b"global")?;
        fs::write(&options, b"GVAS old")?;
        let snapshot = Snapshot::scan(&a)?;
        let (account, _) = Account::open(&global)?;
        let updates = BTreeMap::from([(PathBuf::from(LEVEL), b"new".to_vec())]);
        let global_marker = global.with_file_name(SAVING);
        let options_marker = saves.join(OPTIONS_SAVING);
        while_saving(std::slice::from_ref(&global_marker), &backup, || {
            // Another world can still commit a world-only change.
            let other = Snapshot::scan(&b)?;
            overwrite(Some(&other), None, &updates, &backup)?;
            assert!(
                overwrite(Some(&snapshot), Some((&account, b"new")), &updates, &backup).is_err()
            );
            assert!(!a.join(SAVING).exists());
            assert_eq!(fs::read(a.join(LEVEL))?, b"world");
            assert_eq!(fs::read(&global)?, b"global");
            Ok(())
        })?;
        let mut snapshot = snapshot;
        snapshot
            .pending
            .insert(OPTIONS.into(), b"GVAS new".to_vec().into());
        while_saving(std::slice::from_ref(&options_marker), &backup, || {
            assert!(overwrite(Some(&snapshot), None, &updates, &backup).is_err());
            assert_eq!(fs::read(&options)?, b"GVAS old");
            Ok(())
        })?;
        let markers = [a.join(SAVING), global_marker, options_marker];
        let interrupted = while_saving(&markers, &backup, || {
            Err::<(), _>(anyhow::anyhow!("lost").context(IncompleteRollback("failed".into())))
        });
        assert!(interrupted.is_err());
        assert!(markers.iter().all(|p| p.is_file()));
        assert!(check_global_marker(&global).is_err());
        assert!(Account::open(&global).is_err());
        assert!(Snapshot::scan(&a).is_err());
        assert!(Snapshot::scan(&b).is_err());
        fs::remove_file(&options)?;
        assert!(Snapshot::scan(&b).is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn locked_marker_reports_saved_and_permits_reopen() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let marker = dir.join(SAVING);
        let global = dir.join(GLOBAL);
        let backup = dir.join("backup.zip");
        let markers = [marker.clone()];
        let (lock, left) = while_saving(&markers, &backup, || {
            assert!(fs::remove_file(&marker).is_err());
            fs::write(&global, b"saved")?;
            Ok(fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .open(&marker)?)
        })?;
        assert_eq!(left.as_ref(), Some(&marker));
        assert_eq!(Account::open(&global)?.1, b"saved");
        drop(lock);
        assert_eq!(while_saving(&markers, &backup, || Ok(()))?.1, None);
        assert!(!marker.exists());
        Ok(())
    }

    #[test]
    fn rollback_never_replaces_an_external_edit() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join(LEVEL);
        fs::write(&path, b"external")?;
        assert!(restore_if_ours(&path, b"ours", b"before").is_err());
        assert_eq!(fs::read(&path)?, b"external");
        Ok(())
    }

    #[test]
    fn late_change_rolls_back_only_the_files_already_placed() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let a = tmp.path().join(LEVEL);
        let b = tmp.path().join(GLOBAL);
        for external in [&b"external"[..], &b"new b"[..]] {
            fs::write(&a, b"old a")?;
            fs::write(&b, b"old b")?;
            let staged = vec![stage(&a, b"new a")?, stage(&b, b"new b")?];
            let originals = [read(&a)?, read(&b)?];
            fs::write(&b, external)?;
            let err =
                replace_all(staged, &[(&a, b"new a"), (&b, b"new b")], &originals).unwrap_err();
            assert!(!err.is::<IncompleteRollback>());
            assert_eq!(read(&a)?, b"old a");
            assert_eq!(read(&b)?, external);
        }
        Ok(())
    }

    #[test]
    fn rolls_back_when_a_later_file_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.sav"), dir.path().join("b.sav"));
        std::fs::write(&a, b"old a").unwrap();
        std::fs::write(&b, b"old b").unwrap();
        let staged = vec![stage(&a, b"new a").unwrap(), stage(&b, b"new b").unwrap()];
        // A read-only target cannot be replaced.
        let mut perm = std::fs::metadata(&b).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&b, perm.clone()).unwrap();
        let targets = [(a.as_path(), &b"new a"[..]), (b.as_path(), &b"new b"[..])];
        let originals = vec![b"old a".to_vec(), b"old b".to_vec()];
        let e = replace_all(staged, &targets, &originals).unwrap_err();
        assert!(format!("{e:#}").contains("元に戻しました"), "{e:#}");
        assert_eq!(std::fs::read(&a).unwrap(), b"old a");
        assert_eq!(std::fs::read(&b).unwrap(), b"old b");
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&b, perm).unwrap();
        let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 2);
    }

    #[test]
    fn post_save_audit_rolls_back_the_complete_write_set() -> Result<()> {
        let root = tempfile::tempdir()?;
        let a = root.path().join("a");
        let b = root.path().join("b");
        fs::write(&a, b"1")?;
        fs::write(&b, b"2")?;
        assert!(
            replace_checked(
                vec![stage(&a, b"3")?, stage(&b, b"4")?],
                &[(&a, b"3"), (&b, b"4")],
                &[vec![b'1'], vec![b'2']],
                || anyhow::bail!("audit")
            )
            .is_err()
        );
        assert_eq!(fs::read(a)?, b"1");
        assert_eq!(fs::read(b)?, b"2");
        Ok(())
    }

    #[test]
    fn replaces_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.sav"), dir.path().join("b.sav"));
        std::fs::write(&a, b"old a").unwrap();
        std::fs::write(&b, b"old b").unwrap();
        let staged = vec![stage(&a, b"new a").unwrap(), stage(&b, b"new b").unwrap()];
        let targets = [(a.as_path(), &b"new a"[..]), (b.as_path(), &b"new b"[..])];
        let originals = vec![b"old a".to_vec(), b"old b".to_vec()];
        assert_eq!(replace_all(staged, &targets, &originals).unwrap().len(), 2);
        assert_eq!(std::fs::read(&b).unwrap(), b"new b");
    }
}
