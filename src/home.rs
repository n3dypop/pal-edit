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
    std::fs::create_dir_all(&target)
        .with_context(|| format!("{} を作成できません", target.display()))?;
    let from = dir();
    if let Some(from) = from.as_ref().filter(|f| **f != target) {
        for name in CARRIED {
            let (a, b) = (from.join(name), target.join(name));
            if a.is_file() && !b.exists() {
                std::fs::copy(&a, &b)
                    .with_context(|| format!("{name} を新しい保存先へ写せません"))?;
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
    if use_beside {
        let b = beside.context("実行ファイルの場所が分かりません")?;
        std::fs::write(&b, format!("{line}\r\n")).with_context(|| {
            format!(
                "{} に書き込めません。相対パスは実行ファイルのフォルダに書き込めるときだけ使えます",
                b.display()
            )
        })?;
    } else if let Some(l) = local {
        if line.is_empty() {
            if l.is_file() {
                std::fs::remove_file(&l)?;
            }
        } else {
            std::fs::create_dir_all(l.parent().context("保存先が不正です")?)?;
            std::fs::write(&l, format!("{line}\r\n"))?;
        }
    }
    if let Ok(mut slot) = DIR.write() {
        *slot = Some(target.clone());
    }
    Ok(target)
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
            if anc.parent().is_none() && ups > 0 {
                // Only the drive root is shared: keep it absolute.
                return None;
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
    fn relative_choice_follows_the_executable() {
        let c = Choice {
            path: Some(PathBuf::from("PalEditData")),
        };
        assert!(c.relative());
        assert_eq!(c.resolve(), exe_dir().map(|d| d.join("PalEditData")));
        let d = Choice::default();
        assert!(!d.relative());
        assert_eq!(d.resolve(), default_dir());
    }
}
