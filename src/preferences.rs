//! Editor-only settings. No registry writes and no settings in the save tree.
use super::{Mode, Theme, pak};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Locations {
    pub game: Option<PathBuf>,
    pub saves: Option<PathBuf>,
    pub startup: Option<PathBuf>,
    pub backups: Option<PathBuf>,
    /// The global pal box, when it is not beside the world folder.
    pub global: Option<PathBuf>,
}

/// Multipliers are applied to logical font sizes, after Windows DPI scaling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextSize {
    #[default]
    Auto,
    Small,
    Standard,
    Large,
    Largest,
}

impl TextSize {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Small,
        Self::Standard,
        Self::Large,
        Self::Largest,
    ];

    fn fixed(self) -> Option<u8> {
        match self {
            Self::Auto => None,
            Self::Small => Some(90),
            Self::Standard => Some(100),
            Self::Large => Some(110),
            Self::Largest => Some(120),
        }
    }

    pub fn percent(self, width: f32, height: f32) -> u8 {
        self.fixed().unwrap_or_else(|| {
            // Relative to the initial 1200 x 790 window. Both dimensions must
            // have room. Quantize so a resize doesn't reflow every pixel.
            let steps = ((width - 1200.) / 320.).min((height - 790.) / 150.);
            (100. + 5. * steps.round().clamp(-1., 4.)) as u8
        })
    }
}

/// Motion of the opening screen, transitions, hints, and game effects.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Motion {
    /// Follow Windows' "Animation effects" setting.
    #[default]
    System,
    On,
    Off,
}

impl Motion {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "システム",
            Self::On => "動かす",
            Self::Off => "止める",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::On => "on",
            Self::Off => "off",
        }
    }
    /// Whether effects move now.
    pub fn moving(self) -> bool {
        match self {
            Self::System => system_animates(),
            Self::On => true,
            Self::Off => false,
        }
    }
}

#[cfg(windows)]
fn system_animates() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut on: i32 = 1;
    // SAFETY: the call writes one BOOL into `on`, which outlives it.
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    ok == 0 || on != 0
}

#[cfg(not(windows))]
fn system_animates() -> bool {
    true
}

#[derive(Clone, PartialEq, Eq)]
pub struct Preferences {
    pub paths: Locations,
    pub theme: Theme,
    pub mode: Mode,
    pub motion: Motion,
    pub text_size: TextSize,
    /// The language of game text: a code from `assets::LANGUAGES`.
    pub language: String,
    /// The window's size and place at the last close.
    pub window: Option<Placement>,
}

/// The window's restored size and place in logical pixels, and whether it
/// was maximized: `window=X Y W H normal|maximized` in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Placement {
    fn parse(s: &str) -> Option<Self> {
        let f: Vec<&str> = s.split(' ').collect();
        let [x, y, w, h, state] = f[..] else {
            return None;
        };
        let n = |s: &str| {
            s.parse::<i32>()
                .ok()
                .filter(|v| (-100_000..=100_000).contains(v))
        };
        Some(Self {
            x: n(x)?,
            y: n(y)?,
            width: n(w).filter(|v| *v > 0)?,
            height: n(h).filter(|v| *v > 0)?,
            maximized: match state {
                "normal" => false,
                "maximized" => true,
                _ => return None,
            },
        })
    }
    fn text(self) -> String {
        format!(
            "{} {} {} {} {}",
            self.x,
            self.y,
            self.width,
            self.height,
            if self.maximized {
                "maximized"
            } else {
                "normal"
            }
        )
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            paths: Locations::default(),
            theme: Theme::System,
            mode: Mode::Normal,
            motion: Motion::System,
            text_size: TextSize::Auto,
            language: "ja".into(),
            window: None,
        }
    }
}

fn local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn default_saves() -> Option<PathBuf> {
    local().map(|p| p.join("Pal/Saved/SaveGames"))
}
impl Locations {
    pub fn save_dir(&self) -> Option<PathBuf> {
        self.saves.clone().or_else(default_saves)
    }
    pub fn backup_dir(&self) -> Result<PathBuf> {
        if let Some(dir) = &self.backups {
            Ok(dir.clone())
        } else {
            pal_edit::save::backup::directory()
        }
    }
    pub fn game_path(&self) -> Option<PathBuf> {
        self.game.clone().or_else(detect)
    }
    pub fn check_changes(&self, old: &Self) -> Result<()> {
        if self.saves != old.saves
            && let Some(dir) = &self.saves
        {
            ensure!(dir.is_dir(), "セーブの初期フォルダを確認できません");
        }
        if self.backups != old.backups
            && let Some(dir) = &self.backups
        {
            ensure!(dir.is_dir(), "バックアップ先のフォルダを確認できません");
        }
        if self.startup != old.startup
            && let Some(path) = &self.startup
        {
            validate_save(path)?;
        }
        if self.global != old.global
            && let Some(path) = &self.global
        {
            ensure!(
                path.is_file()
                    && path
                        .file_name()
                        .is_some_and(|s| s.eq_ignore_ascii_case("GlobalPalStorage.sav")),
                "GlobalPalStorage.sav を選んでください"
            );
        }
        Ok(())
    }
}

pub fn validate_save(path: &Path) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        path.is_file()
            && (matches!(name.as_str(), "level.sav" | "globalpalstorage.sav")
                || (name.ends_with("_dps.sav")
                    && path
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|s| s.eq_ignore_ascii_case("Players")))),
        "Level.sav、GlobalPalStorage.sav または Players 内の *_dps.sav を選んでください"
    );
    Ok(())
}

fn location(s: &str) -> Result<Option<PathBuf>> {
    if s.is_empty() {
        return Ok(None);
    }
    ensure!(
        Path::new(s).is_absolute() && !s.chars().any(char::is_control),
        "設定ファイルのパスが不正です"
    );
    Ok(Some(PathBuf::from(s)))
}

const HEADER: &str = "PalEdit/1";
const LIMIT: u64 = 512 * 1024;

impl Preferences {
    fn file() -> Result<PathBuf> {
        Ok(pal_edit::home::dir()
            .context("設定の保存先が見つかりません")?
            .join("settings.txt"))
    }
    /// A file of the editor's own in its data folder (see `home`), the
    /// folder made if missing.
    pub fn data_file(name: &str) -> Result<PathBuf> {
        let dir = pal_edit::home::dir().context("エディタのデータの保存先が見つかりません")?;
        std::fs::create_dir_all(&dir)?;
        Ok(dir.join(name))
    }
    pub fn templates() -> Result<PathBuf> {
        let path =
            pal_edit::home::sub("Templates").context("エディタのデータの保存先が見つかりません")?;
        std::fs::create_dir_all(&path)?;
        Ok(path)
    }
    fn parse(text: &str) -> Result<Self> {
        let mut lines = text.lines();
        ensure!(
            lines.next() == Some(HEADER),
            "設定ファイルの形式が未対応です"
        );
        let mut field = |prefix: &str| {
            lines
                .next()
                .and_then(|s| s.strip_prefix(prefix))
                .context("設定ファイルの項目が不足しています")
        };
        let paths = Locations {
            game: location(field("game=")?)?,
            saves: location(field("saves=")?)?,
            startup: location(field("startup=")?)?,
            backups: location(field("backups=")?)?,
            global: None,
        };
        let mut paths = paths;
        let theme = match field("theme=")? {
            "system" => Theme::System,
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => anyhow::bail!("テーマ設定が不正です"),
        };
        let mode = match field("mode=")? {
            "normal" => Mode::Normal,
            "cheat" => Mode::Cheat,
            _ => anyhow::bail!("編集モードの設定が不正です"),
        };
        // Files written before the motion setting end after the mode.
        let motion = match lines.next().map(|s| s.strip_prefix("motion=")) {
            None => Motion::System,
            Some(Some("system")) => Motion::System,
            Some(Some("on")) => Motion::On,
            Some(Some("off")) => Motion::Off,
            Some(_) => anyhow::bail!("動きの設定が不正です"),
        };
        // Files written before the language setting end after the motion.
        let language = match lines.next().map(|s| s.strip_prefix("language=")) {
            None => "ja".to_owned(),
            Some(Some(code)) if pal_edit::assets::LANGUAGES.iter().any(|(c, _)| *c == code) => {
                code.to_owned()
            }
            Some(_) => anyhow::bail!("言語の設定が不正です"),
        };
        // Then, each when set, the global pal box and the window; files
        // written before them end here.
        let mut next = lines.next();
        if let Some(s) = next.and_then(|s| s.strip_prefix("global=")) {
            paths.global = location(s)?;
            next = lines.next();
        }
        let mut window = None;
        if let Some(s) = next.and_then(|s| s.strip_prefix("window=")) {
            window = Placement::parse(s);
            next = lines.next();
        }
        // Earlier settings and automatic sizing have no override.
        let text_size = match next {
            None => TextSize::Auto,
            Some(line) => line
                .strip_prefix("text_size=")
                .and_then(|s| s.parse::<u8>().ok())
                .and_then(|value| {
                    TextSize::ALL
                        .into_iter()
                        .find(|size| size.fixed() == Some(value))
                })
                .context("設定ファイルの項目が不正です")?,
        };
        ensure!(
            lines.next().is_none(),
            "設定ファイルの末尾に余分な記録があります"
        );
        Ok(Self {
            paths,
            theme,
            mode,
            motion,
            text_size,
            language,
            window,
        })
    }

    pub fn load() -> Result<Self> {
        let file = Self::file()?;
        if !file.try_exists()? {
            return Ok(Self {
                theme: Theme::load(),
                ..Self::default()
            });
        }
        let mut text = String::new();
        fs::File::open(file)?
            .take(LIMIT + 1)
            .read_to_string(&mut text)?;
        ensure!(text.len() as u64 <= LIMIT, "設定ファイルが大きすぎます");
        Self::parse(&text)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::file()?;
        let dir = path.parent().context("設定の保存先が不正です")?;
        let mut text = format!("{HEADER}\n");
        for (key, value) in [
            ("game", &self.paths.game),
            ("saves", &self.paths.saves),
            ("startup", &self.paths.startup),
            ("backups", &self.paths.backups),
        ] {
            let s = match value {
                Some(v) => v.to_str().context("設定先の文字を保存できません")?,
                None => "",
            };
            text.push_str(&format!("{key}={s}\n"));
        }
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let mode = if self.mode == Mode::Cheat {
            "cheat"
        } else {
            "normal"
        };
        text.push_str(&format!(
            "theme={theme}\nmode={mode}\nmotion={}\nlanguage={}\n",
            self.motion.key(),
            self.language
        ));
        if let Some(g) = &self.paths.global {
            let g = g.to_str().context("設定先の文字を保存できません")?;
            text.push_str(&format!("global={g}\n"));
        }
        if let Some(w) = self.window {
            text.push_str(&format!("window={}\n", w.text()));
        }
        if let Some(percent) = self.text_size.fixed() {
            text.push_str(&format!("text_size={percent}\n"));
        }
        ensure!(
            text.len() as u64 <= LIMIT && Self::parse(&text)? == *self,
            "設定値を保存できません"
        );
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(text.as_bytes())?;
        tmp.as_file().sync_all()?;
        // A copy beside the original is durable before replacing it.
        // If the replacement fails the original has never moved.
        if path.try_exists()? && Self::load().is_err() {
            let mut source = fs::File::open(&path)?;
            ensure!(source.metadata()?.is_file(), "設定の保存先が不正です");
            let mut backup = tempfile::Builder::new()
                .prefix("settings.unreadable-")
                .suffix(".txt")
                .tempfile_in(dir)?;
            std::io::copy(&mut source, &mut backup)?;
            backup.as_file().sync_all()?;
            backup.keep()?;
        }
        tmp.persist(path)?;
        Ok(())
    }
}

#[cfg(windows)]
fn registry_roots() -> Vec<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ]
    .into_iter()
    .filter_map(|(root, key, name)| {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut buf = vec![0u16; 32768];
        let mut n = (buf.len() * 2) as u32;
        // SAFETY: key and value are NUL-terminated for this call, n is the writable byte capacity.
        let rc = unsafe {
            RegGetValueW(
                root,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut n,
            )
        };
        if rc != 0 || n < 4 || !n.is_multiple_of(2) {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(
            buf.get(..n as usize / 2 - 1)?,
        )))
    })
    .collect()
}

fn libraries(steam: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![steam.to_owned()];
    let file = steam.join("steamapps/libraryfolders.vdf");
    let mut text = String::new();
    if fs::File::open(file)
        .and_then(|f| f.take(2 << 20).read_to_string(&mut text))
        .is_ok()
    {
        for line in text.lines() {
            if let Some(path) = line
                .trim_start()
                .strip_prefix("\"path\"")
                .and_then(|s| s.trim().strip_prefix('"'))
                .and_then(|s| s.strip_suffix('"'))
            {
                let dir = PathBuf::from(path.replace("\\\\", "\\"));
                if dir.is_absolute() && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    }
    dirs
}

pub fn detect() -> Option<PathBuf> {
    #[cfg(windows)]
    let mut roots = registry_roots();
    #[cfg(not(windows))]
    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(var) {
            roots.push(PathBuf::from(dir).join("Steam"));
        }
    }
    roots
        .into_iter()
        .filter(|p| p.is_absolute())
        .flat_map(|p| libraries(&p))
        .map(|root| root.join("steamapps/common/Palworld"))
        .find(|dir| pak(dir).is_file())
}

#[cfg(test)]
mod tests {
    use super::{Placement, Preferences, TextSize};

    #[test]
    fn automatic_text_size_uses_both_window_dimensions() {
        for (w, h, p) in [
            (1000., 600., 95),
            (1200., 790., 100),
            (1440., 900., 105),
            (1920., 1080., 110),
            (1920., 620., 95),
            (1200., 1440., 100),
            (2560., 1440., 120),
            (3840., 2160., 120),
        ] {
            assert_eq!(TextSize::Auto.percent(w, h), p);
        }
    }

    #[test]
    fn fixed_text_size_survives_resize_and_legacy_settings() {
        let base = "PalEdit/1\ngame=\nsaves=\nstartup=\nbackups=\ntheme=dark\nmode=normal\nmotion=system\nlanguage=ja\n";
        for suffix in ["", "window=0 0 1200 800 normal\n"] {
            let saved = format!("{base}{suffix}");
            let old = Preferences::parse(&saved).unwrap();
            assert_eq!(old.text_size, TextSize::Auto);
            for p in [90, 100, 110, 120] {
                let prefs = Preferences::parse(&format!("{saved}text_size={p}\n")).unwrap();
                assert_eq!(prefs.window, old.window);
                assert_eq!(prefs.text_size.fixed(), Some(p));
                assert_eq!(prefs.text_size.percent(1000., 600.), p);
                assert_eq!(prefs.text_size.percent(2560., 1440.), p);
            }
            for bad in ["0", "95", "300", "abc", "110\ntext_size=110"] {
                assert!(Preferences::parse(&format!("{saved}text_size={bad}\n")).is_err());
            }
        }
    }

    #[test]
    fn window_place_round_trips() {
        let base = "PalEdit/1\ngame=\nsaves=\nstartup=\nbackups=\ntheme=dark\nmode=normal\nmotion=system\nlanguage=ja\n";
        let old = Preferences::parse(base).unwrap();
        assert_eq!(old.window, None);
        let text = format!("{base}window=-8 12 1400 900 maximized\n");
        let p = Preferences::parse(&text).unwrap();
        assert_eq!(
            p.window,
            Some(Placement {
                x: -8,
                y: 12,
                width: 1400,
                height: 900,
                maximized: true
            })
        );
        assert!(Preferences::parse(&format!("{base}window=1 2 3\n")).unwrap() == old);
        for bad in [i32::MIN, -100001, 100001] {
            for i in 0..4 {
                let mut parts = [1, 2, 1200, 800];
                parts[i] = bad;
                let [x, y, w, h] = parts;
                let text = format!("{base}window={x} {y} {w} {h} normal");
                assert!(Preferences::parse(&text).unwrap() == old);
            }
        }
        assert!(Placement::parse("-100000 100000 100000 100000 normal").is_some());
        assert!(Preferences::parse(&format!("{base}other=1")).is_err());
    }
}
