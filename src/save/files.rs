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
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

type Hash = [u8; 32];

/// The global pal box chosen in the editor settings, for every world.
static GLOBAL_FILE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Uses `path` as the global pal box of every world opened from now on;
/// None finds it beside each world again.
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

fn check_kind(path: &Path, directory: bool) -> Result<()> {
    let info = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            info.file_attributes() & 0x400 == 0,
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
        "読込中にファイルが変更されました"
    );
    Ok(bytes)
}

fn hash(b: &[u8]) -> Hash {
    Sha256::digest(b).into()
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub pending: BTreeMap<PathBuf, std::sync::Arc<Vec<u8>>>,
    options: Option<(PathBuf, Hash)>,
    dir: PathBuf,
    hashes: BTreeMap<PathBuf, Hash>,
    has_players: bool,
}

/// Left in the world folder while an overwrite replaces its files, with
/// the backup taken just before.
pub const SAVING: &str = ".pal-edit-saving";

impl Snapshot {
    pub fn scan(dir: &Path) -> Result<Self> {
        check_kind(dir, true)?;
        let dir = dir.canonicalize()?;
        if let Ok(note) = fs::read_to_string(dir.join(SAVING)) {
            anyhow::bail!(
                "前回の上書き保存が途中で止まった可能性があります。保存前のバックアップ {} から「バックアップと復元」で戻してください。問題がなければ、ワールドのフォルダの {SAVING} を削除してから開いてください",
                note.trim()
            );
        }
        let mut hashes = BTreeMap::new();
        let mut has_players = false;
        let mut total = 0usize;
        for relative in ["", PLAYERS] {
            if relative == PLAYERS && !has_players {
                continue;
            }
            let folder = dir.join(relative);
            check_kind(&folder, true)?;
            for item in fs::read_dir(&folder)? {
                let item = item?;
                let path = item.path();
                if relative.is_empty() && item.file_type()?.is_dir() {
                    if item.file_name() == PLAYERS {
                        has_players = true;
                    }
                    // Backups and other directories are not part of the live save.
                    continue;
                }
                // A file an interrupted save of this editor left behind.
                if item.file_name().to_string_lossy().starts_with(".pal-edit-") {
                    continue;
                }
                ensure!(
                    path.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("sav")),
                    "ワールドにセーブ以外のファイルがあります。セーブのコピーを選択してください"
                );
                ensure!(hashes.len() < 4096, "セーブファイルが多すぎます");
                let b = read(&path)?;
                total += b.len();
                ensure!(
                    total <= 2usize << 30,
                    "セーブ一式がサイズ上限を超えています"
                );
                hashes.insert(Path::new(relative).join(item.file_name()), hash(&b));
            }
        }
        ensure!(
            hashes.contains_key(Path::new(LEVEL)),
            "Level.sav のあるワールドフォルダを選択してください"
        );
        let options = dir
            .parent()
            .and_then(Path::parent)
            .filter(|p| {
                p.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case("SaveGames"))
                    && !hashes.contains_key(Path::new(OPTIONS))
            })
            .and_then(|p| {
                let path = p.join(OPTIONS);
                let data = read(&path).ok()?;
                data.starts_with(b"GVAS").then(|| (path, hash(&data)))
            });
        Ok(Self {
            options,
            pending: BTreeMap::new(),
            dir,
            hashes,
            has_players,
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
        if relative == Path::new(OPTIONS)
            && let Some((path, expected)) = &self.options
        {
            let data = read(path)?;
            ensure!(&hash(&data) == expected, "UserOption.sav が変更されました");
            return Ok(self.pending.get(relative).map_or(data, |v| (**v).clone()));
        }
        let expected = self
            .hashes
            .get(relative)
            .context("セーブ一覧にないファイルです")?;
        if relative.starts_with(PLAYERS) {
            check_kind(&self.dir.join(PLAYERS), true)?;
        }
        let b = read(&self.dir.join(relative))?;
        ensure!(
            &hash(&b) == expected,
            "開いた後に元のセーブが変更されました。開き直してください"
        );
        Ok(self.pending.get(relative).map_or(b, |v| (**v).clone()))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// The size of each opened file on disk now, by its full path.
    pub fn sizes(&self) -> std::collections::HashMap<PathBuf, u64> {
        self.hashes
            .keys()
            .map(|r| self.dir.join(r))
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
    /// The account's global pal box: the file chosen in the editor
    /// settings, or the one beside the world folder, where the game keeps
    /// it.
    pub fn global_path(&self) -> Option<PathBuf> {
        global_file()
            .filter(|p| p.is_file())
            .or_else(|| self.dir.parent().map(|d| d.join(GLOBAL)))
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
    path: PathBuf,
    expected: Hash,
}
impl Account {
    pub fn open(path: &Path) -> Result<(Self, Vec<u8>)> {
        ensure!(
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(GLOBAL)),
            "グローバルのファイル名が異なります"
        );
        let bytes = read(path)?;
        Ok((
            Self {
                pending: None,
                path: path.canonicalize()?,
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

// The caller has validated every replacement by decoding and parsing it.
// Verify the exact bytes again on disk before publishing the whole batch.
pub(super) fn export(
    world: Option<&Snapshot>,
    global: Option<(&Account, &[u8])>,
    dest: &Path,
    updates: &BTreeMap<PathBuf, Vec<u8>>,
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
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let stage = parent.join(format!(".pal-edit-{}-{nonce}.tmp", std::process::id()));
    let options = world.and_then(|w| w.pending.get(Path::new(OPTIONS)));
    let copy_world = !updates.is_empty()
        || world.is_some_and(|w| w.pending.keys().any(|k| k != Path::new(OPTIONS)));
    let folder = if copy_world && (global.is_some() || options.is_some()) {
        stage.join(
            world
                .and_then(|s| s.dir.file_name())
                .context("ワールド名を取得できません")?,
        )
    } else {
        stage.clone()
    };
    fs::create_dir(&stage)?;
    let result = (|| -> Result<()> {
        if let Some(b) = options {
            let out = stage.join(OPTIONS);
            write_new(&out, b)?;
            ensure!(read(&out)? == **b, "共通設定の書き込みが一致しません");
        }
        if let Some((_, b)) = global {
            let out = stage.join(GLOBAL);
            write_new(&out, b)?;
            ensure!(read(&out)? == b, "グローバルの出力内容が一致しません");
        }
        if let Some(s) = world
            && copy_world
        {
            if folder != stage {
                fs::create_dir(&folder)?;
            }
            if s.has_players {
                fs::create_dir(folder.join(PLAYERS))?;
            }
            let mut expected = s.hashes.clone();
            for (path, checksum) in &mut expected {
                if let Some(b) = updates.get(path) {
                    write_new(&folder.join(path), b)?;
                    *checksum = hash(b);
                } else if let Some(b) = s.pending.get(path) {
                    write_new(&folder.join(path), b)?;
                    *checksum = hash(b);
                } else {
                    write_new(&folder.join(path), &s.read(path)?)?;
                }
            }
            let copy = Snapshot::scan(&folder)?;
            ensure!(
                copy.hashes == expected && copy.has_players == s.has_players,
                "出力先と元セーブの構成が一致しません"
            );
            let source = Snapshot::scan(&s.dir)?;
            ensure!(
                source.hashes == s.hashes && source.has_players == s.has_players,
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
        fs::rename(&stage, &target)?;
        Ok(())
    })();
    if result.is_err() && check_kind(&stage, true).is_ok() {
        if let Some(s) = world
            && copy_world
            && check_kind(&folder, true).is_ok()
        {
            let players = folder.join(PLAYERS);
            let clean = s.has_players && check_kind(&players, true).is_ok();
            for path in s.hashes.keys() {
                if !path.starts_with(PLAYERS) || clean {
                    let _ = fs::remove_file(folder.join(path));
                }
            }
            if clean {
                let _ = fs::remove_dir(players);
            }
            if folder != stage {
                let _ = fs::remove_dir(&folder);
            }
        }
        if options.is_some() {
            let _ = fs::remove_file(stage.join(OPTIONS));
        }
        if global.is_some() {
            let _ = fs::remove_file(stage.join(GLOBAL));
        }
        let _ = fs::remove_dir(&stage);
    }
    result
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
) -> Result<Vec<PathBuf>> {
    // (target, new bytes, hash it must still have)
    let mut plan: Vec<(PathBuf, &[u8], Hash)> = vec![];
    if let Some(s) = world {
        let mut changed: BTreeMap<&Path, &[u8]> = s
            .pending
            .iter()
            .map(|(p, b)| (p.as_path(), b.as_slice()))
            .collect();
        for (p, b) in updates {
            changed.insert(p.as_path(), b.as_slice());
        }
        for (path, bytes) in changed {
            if path == Path::new(OPTIONS)
                && let Some((target, expected)) = &s.options
            {
                plan.push((target.clone(), bytes, *expected));
                continue;
            }
            let expected = *s
                .hashes
                .get(path)
                .context("更新先がセーブ一覧にありません")?;
            plan.push((s.dir.join(path), bytes, expected));
        }
    } else {
        ensure!(updates.is_empty(), "ワールドがありません");
    }
    if let Some((account, bytes)) = global {
        plan.push((account.path.clone(), bytes, account.expected));
    }
    ensure!(!plan.is_empty(), "変更がありません");
    let unchanged = |plan: &[(PathBuf, &[u8], Hash)]| -> Result<()> {
        for (target, _, expected) in plan {
            ensure!(
                hash(&read(target)?) == *expected,
                "開いた後に {} が変更されました。ゲームを終了して開き直してください",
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
            "開いた後に {} が変更されました。ゲームを終了して開き直してください",
            target.file_name().unwrap_or_default().to_string_lossy()
        );
        originals.push(now);
    }
    let targets: Vec<(&Path, &[u8])> = plan.iter().map(|(t, b, _)| (t.as_path(), *b)).collect();
    replace_all(staged, &targets, &originals)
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
/// targets already replaced get their original bytes back, so the save is
/// never left half old and half new.
fn replace_all(
    staged: Vec<tempfile::NamedTempFile>,
    targets: &[(&Path, &[u8])],
    originals: &[Vec<u8>],
) -> Result<Vec<PathBuf>> {
    let mut done = vec![];
    for (tmp, &(target, bytes)) in staged.into_iter().zip(targets) {
        let placed = tmp
            .persist(target)
            .map_err(|e| {
                anyhow::anyhow!(
                    "{} を置き換えられません（{}）。ゲームが起動中なら終了してください",
                    target.display(),
                    e.error
                )
            })
            .and_then(|_| {
                ensure!(
                    hash(&read(target)?) == hash(bytes),
                    "{} の保存結果が一致しません",
                    target.display()
                );
                Ok(())
            });
        if let Err(e) = placed {
            // The failed target may already hold the new bytes.
            let mut lost = vec![];
            for (&(t, _), original) in targets.iter().zip(originals).take(done.len() + 1) {
                let same = read(t).is_ok_and(|now| now == *original);
                if !same && stage(t, original).and_then(|f| Ok(f.persist(t)?)).is_err() {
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
                anyhow::anyhow!(
                    "{e:#}\n元に戻せなかったファイルがあります（{}）。バックアップから戻してください",
                    lost.join("、")
                )
            });
        }
        done.push(target.to_path_buf());
    }
    Ok(done)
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
