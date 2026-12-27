//! Where Pal Edit keeps its own files: settings, labels, presets, backups,
//! the prepared art, the kept game tables and the logs.
//!
//! By default that is %LOCALAPPDATA%\PalEdit. Another folder can be chosen
//! in 設定; the choice is a one-line file, looked for first beside the
//! executable (`pal-edit.location`, for a portable copy) and then in
//! %LOCALAPPDATA%\PalEdit\location.txt. A relative path in it is taken from
//! the executable's folder, so a copy carried on a removable drive finds
//! its files wherever the drive is mounted.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The pointer beside the executable.
pub const BESIDE: &str = "pal-edit.location";
/// The pointer under %LOCALAPPDATA%\PalEdit.
const POINTER: &str = "location.txt";
/// The editor's own small files, carried to a newly chosen folder. The
/// rest (art, tables, logs) is made again there.
const CARRIED: [&str; 4] = [
    "settings.txt",
    "labels.json",
    "skill-presets.json",
    "theme.txt",
];

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Small profile files are cached by the UI. Bind each cached value to
/// the file it came from and compare it again under a per-file writer lock.
#[derive(Clone, Debug)]
pub struct ProfileFile {
    path: PathBuf,
    bytes: Option<std::sync::Arc<[u8]>>,
    limit: u64,
}

impl ProfileFile {
    pub fn read(path: &Path, limit: u64) -> Result<Self> {
        use std::io::Read;
        let bytes = match std::fs::File::open(path) {
            Ok(file) => {
                let mut data = Vec::new();
                file.take(limit + 1).read_to_end(&mut data)?;
                ensure!(data.len() as u64 <= limit, "設定ファイルが大きすぎます");
                Some(data.into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path: path.to_owned(),
            bytes,
            limit,
        })
    }

    pub fn data(&self) -> Option<&[u8]> {
        self.bytes.as_deref()
    }

    pub fn replace(&mut self, path: &Path, bytes: Vec<u8>, quarantine: bool) -> Result<()> {
        use std::io::Write;
        ensure!(
            self.path == path,
            "設定ファイルが変更されました。開き直してください"
        );
        ensure!(
            bytes.len() as u64 <= self.limit,
            "設定ファイルが大きすぎます"
        );
        let dir = path.parent().context("保存先がありません")?;
        std::fs::create_dir_all(dir)?;
        let lock = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .context("設定ファイルが変更されました。開き直してください")?;
        ensure!(
            Self::read(path, self.limit)?.bytes == self.bytes,
            "設定ファイルが変更されました。開き直してください"
        );
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if quarantine && let Some(previous) = self.data() {
            let mut backup = tempfile::Builder::new()
                .prefix("skill-presets.unreadable-")
                .suffix(".json")
                .tempfile_in(dir)?;
            backup.write_all(previous)?;
            backup.as_file().sync_all()?;
            backup.keep()?;
        }
        if self.bytes.is_some() {
            tmp.persist(path)?;
        } else {
            tmp.persist_noclobber(path)?;
        }
        self.bytes = Some(bytes.into());
        Ok(())
    }
}

#[test]
fn profile_cache_never_replaces_another_path_or_a_newer_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a.json");
    let b = dir.path().join("b.json");
    let mut left = ProfileFile::read(&a, 8)?;
    let mut right = left.clone();
    left.replace(&a, vec![1], false)?;
    assert!(right.replace(&a, vec![2], false).is_err());
    std::fs::write(&b, [1])?;
    assert!(left.replace(&b, vec![3], false).is_err());
    let mut right = ProfileFile::read(&a, 8)?;
    left.replace(&a, vec![4], false)?;
    assert!(right.replace(&a, vec![5], false).is_err());
    assert_eq!(std::fs::read(a)?, [4]);
    assert_eq!(std::fs::read(b)?, [1]);
    Ok(())
}

/// How the folder is chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// The folder as written: absolute, or relative to the executable's
    /// folder. None for the default.
    pub path: Option<PathBuf>,
}

impl Choice {
    /// The folder this choice names.
    pub fn resolve(&self) -> Option<PathBuf> {
        match &self.path {
            None => default_dir(),
            Some(p) if p.is_absolute() => Some(p.clone()),
            Some(p) => Some(exe_dir()?.join(p)),
        }
    }
    pub fn relative(&self) -> bool {
        self.path.as_ref().is_some_and(|p| p.is_relative())
    }
}

/// %LOCALAPPDATA%\PalEdit.
pub fn default_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("PalEdit"))
}

/// The folder holding the running executable.
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_owned)
}

fn read_pointer(file: &Path) -> Option<Choice> {
    let text = std::fs::read_to_string(file).ok()?;
    let line = text
        .trim_start_matches('\u{feff}')
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    Some(Choice {
        path: (!line.is_empty()).then(|| PathBuf::from(line)),
    })
}

/// The choice in force: the pointer beside the executable, else the one
/// under %LOCALAPPDATA%, else the default.
pub fn choice() -> Choice {
    exe_dir()
        .and_then(|d| read_pointer(&d.join(BESIDE)))
        .or_else(|| default_dir().and_then(|d| read_pointer(&d.join(POINTER))))
        .unwrap_or_default()
}

/// The editor's folder. Read once, then kept until [`choose`] changes it.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = DIR.read().ok().and_then(|d| d.clone()) {
        return Some(d);
    }
    let d = choice().resolve()?;
    if let Ok(mut slot) = DIR.write() {
        *slot = Some(d.clone());
    }
    Some(d)
}

/// A folder under the editor's folder, e.g. `Art` or `GameData`.
pub fn sub(name: &str) -> Option<PathBuf> {
    dir().map(|d| d.join(name))
}

fn check(path: &Path) -> Result<()> {
    let s = path
        .to_str()
        .context("保存先のパスに使えない文字があります")?;
    ensure!(
        !s.is_empty() && !s.chars().any(char::is_control),
        "保存先のパスが不正です"
    );
    Ok(())
}

fn check_target(target: &Path) -> Result<()> {
    ensure!(target.is_absolute(), "保存先のパスが不正です");
    if target.is_dir() {
        let resolved = target.canonicalize()?;
        let players = resolved
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("Players"));
        ensure!(
            !players
                || !resolved
                    .parent()
                    .is_some_and(|dir| dir.join("Level.sav").is_file()),
            "エディタのデータはセーブとは別のフォルダに保存してください"
        );
        for item in std::fs::read_dir(target)? {
            let name = item?.file_name();
            ensure!(
                !([
                    "Level.sav",
                    "LevelMeta.sav",
                    "GlobalPalStorage.sav",
                    "UserOption.sav"
                ]
                .iter()
                .any(|file| name.eq_ignore_ascii_case(file))
                    || (players
                        && Path::new(&name)
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("sav")))),
                "エディタのデータはセーブとは別のフォルダに保存してください"
            );
        }
    }
    Ok(())
}

/// Makes `next` the editor's folder: creates it, carries the small files
/// there when it has none of its own, writes the pointer and switches at
/// once. A relative path is written beside the executable; an absolute
/// one there too when a pointer already lives there, otherwise under
/// %LOCALAPPDATA%. Returns the folder now in use.
pub fn choose(next: &Choice) -> Result<PathBuf> {
    if let Some(p) = &next.path {
        check(p)?;
    }
    let target = next.resolve().context("保存先のフォルダを決められません")?;
    check_target(&target)?;
    std::fs::create_dir_all(&target)
        .with_context(|| format!("{} を作成できません", target.display()))?;
    // Stage all small files before installing any of them. An existing
    // destination file always belongs to the user and is never overwritten.
    let mut pending = Vec::new();
    if let Some(from) = dir().filter(|f| *f != target) {
        for name in CARRIED {
            let (source, dest) = (from.join(name), target.join(name));
            if source.try_exists()? && !dest.try_exists()? {
                let copy = || -> Result<_> {
                    let mut tmp = tempfile::NamedTempFile::new_in(&target)?;
                    let mut file = std::fs::File::open(&source)?;
                    std::io::copy(&mut file, &mut tmp)?;
                    tmp.as_file().sync_all()?;
                    Ok((tmp, dest))
                };
                pending.push(copy().with_context(|| format!("{name} を新しい保存先へ写せません"))?);
            }
        }
    }
    let line = next
        .path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = exe_dir().map(|d| d.join(BESIDE));
    let local = default_dir().map(|d| d.join(POINTER));
    let use_beside = next.relative() || beside.as_ref().is_some_and(|b| b.is_file());
    let pointer = if use_beside {
        beside.context("実行ファイルの場所が分かりません")?
    } else {
        local.context("保存先を記録するフォルダがありません")?
    };
    let mut installed = Vec::new();
    let apply = || -> Result<()> {
        for (tmp, dest) in pending {
            let file = tmp.persist_noclobber(&dest).map_err(|e| e.error)?;
            installed.push((dest, file));
        }
        if !use_beside && line.is_empty() {
            if pointer.is_file() {
                std::fs::remove_file(&pointer)?;
            }
            return Ok(());
        }
        let parent = pointer.parent().context("保存先が不正です")?;
        std::fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        use std::io::Write;
        write!(tmp, "{line}\r\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(&pointer).map_err(|e| e.error)?;
        Ok(())
    };
    if let Err(error) = apply() {
        for (path, file) in installed {
            // Delete only a file installed by this attempt.
            drop(file);
            let _ = std::fs::remove_file(path);
        }
        return Err(error).with_context(||if next.relative(){
            format!("{} に書き込めません。相対パスは実行ファイルのフォルダに書き込めるときだけ使えます",pointer.display())
        }else{format!("{} に書き込めません",pointer.display())});
    }
    if let Ok(mut slot) = DIR.write() {
        *slot = Some(target.clone());
    }
    Ok(target)
}

/// Resolve the dot segments introduced by a portable folder choice,
/// including paths to folders that have not yet been created.
pub fn normal_path(path: &Path) -> PathBuf {
    if !path.is_absolute() {
        return path.to_owned();
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            _ => out.push(c.as_os_str()),
        }
    }
    out
}

/// `path` written relative to the executable's folder (with `..` where it
/// lies beside it), for a portable copy. None on another drive.
pub fn relative_to_exe(path: &Path) -> Option<PathBuf> {
    let base = exe_dir()?;
    for (ups, anc) in base.ancestors().enumerate() {
        if let Ok(rest) = path.strip_prefix(anc) {
            if ups == 0 && rest.as_os_str().is_empty() {
                return Some(PathBuf::from("."));
            }
            let mut out = PathBuf::new();
            for _ in 0..ups {
                out.push("..");
            }
            out.push(rest);
            return Some(out);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_folders_are_rejected_before_creating_editor_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let players = root.path().join("players");
        std::fs::create_dir(&players)?;
        std::fs::write(root.path().join("Level.sav"), b"save")?;
        for target in [root.path(), players.as_path()] {
            assert!(
                check_target(target)
                    .unwrap_err()
                    .to_string()
                    .contains("セーブとは別のフォルダ")
            );
        }
        assert_eq!(std::fs::read_dir(players)?.count(), 0);
        assert_eq!(std::fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn relative_choice_follows_the_executable() {
        let c = Choice {
            path: Some(PathBuf::from("PalEditData")),
        };
        let dir = exe_dir().unwrap();
        assert_eq!(normal_path(&dir.join("x/../data")), dir.join("data"));
        assert!(c.relative());
        assert_eq!(c.resolve(), exe_dir().map(|d| d.join("PalEditData")));
        let d = Choice::default();
        assert!(!d.relative());
        assert_eq!(d.resolve(), default_dir());
    }
}
