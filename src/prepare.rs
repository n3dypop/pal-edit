//! Everything Pal Edit takes from the user's own game, made once per game
//! build on the first start, or again from 設定 › ゲームデータ:
//!
//! 1. faces and icons, decoded from the PAK and kept as PNG;
//! 2. every data table, kept as one compact file;
//! 3. the spots and people the map places;
//! 4. the checks of the executable's logic (breeding, mutation, alphas,
//!    passive pools);
//! 5. the animation timings the damage calculator uses;
//! 6. the icon of every item and building;
//! 7. a copy of every other game file the editor reads (see
//!    `assets::kept`).
//!
//! Once all of it is kept, later starts read nothing from the game: its
//! PAK is only looked at for its size and change time.
//!
//! Results go under the editor's data folder (see `home`); nothing is bundled. Every step
//! carries on after a failure and says what failed; the report is written
//! to its Logs folder as well.
use crate::assets::{Assets, exe};
use crate::gate::Game;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use crate::assets::exe::Check;

/// Raise when a check or measurement changes, so kept results are redone.
const RECIPE: u32 = 1;

/// The executable checks and animation timings of one game build.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Measured {
    pub recipe: u32,
    pub version: String,
    /// The PAK's length, telling apart builds of one version.
    pub pak: u64,
    /// Executable checks by ledger key.
    pub exe: BTreeMap<String, Check>,
    /// Timings by ledger key, as the ledger writes them.
    pub timing: BTreeMap<String, Check>,
}

/// The steps, in order, for progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Art,
    Tables,
    Map,
    Exe,
    Timing,
    Icons,
    Keep,
}

impl Stage {
    pub const ALL: [Self; 7] = [
        Self::Art,
        Self::Tables,
        Self::Map,
        Self::Exe,
        Self::Timing,
        Self::Icons,
        Self::Keep,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Art => "ゲームのデータからパルの絵を作っています",
            Self::Tables => "ゲーム内の数値を保存しています",
            Self::Map => "地図の地点と人物を読んでいます",
            Self::Exe => "実行ファイルの処理を確かめています",
            Self::Timing => "アニメーションの時間を測っています",
            Self::Icons => "アイテムと建築物のアイコンを作っています",
            Self::Keep => "読み込んだゲームのデータを保存しています",
        }
    }
}

/// What preparing found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub version: String,
    pub supported: bool,
    /// Every problem, in words.
    pub problems: Vec<String>,
    /// Tables that could not be read, for the record.
    pub unread: Vec<String>,
    /// Every ledger entry against its baseline.
    pub facts: Vec<crate::dex::facts::Status>,
    /// Where the full report was written.
    pub log: Option<PathBuf>,
}

impl Report {
    /// One line for the status bar, already in the editor's language
    /// (its pieces are translated one by one).
    pub fn summary(&self) -> Option<String> {
        use crate::i18n::text;
        if self.supported && self.problems.is_empty() {
            return None;
        }
        let mut parts = vec![];
        if !self.supported {
            parts.push(text(&format!(
                "未対応の Palworld v{}（対応版 v{}）で読み込みました。",
                self.version,
                crate::gate::SUPPORTED_GAME
            )));
        }
        if let Some(first) = self.problems.first() {
            parts.push(text(&format!(
                "{} 件の問題があります（{}）",
                self.problems.len(),
                text(first)
            )));
        }
        if let Some(log) = &self.log {
            parts.push(text(&format!("記録: {}", log.display())));
        }
        Some(parts.join("　"))
    }
}

fn root() -> Option<PathBuf> {
    crate::home::dir()
}

fn measured_path(version: &str) -> Option<PathBuf> {
    Some(crate::dex::snapshot_dir()?.join(format!("measured-{version}.json")))
}

/// The kept checks and timings of this game build, if they are current.
pub fn measured(a: &Assets) -> Option<Measured> {
    let path = measured_path(a.version())?;
    let m: Measured = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let len = std::fs::metadata(a.path()).ok()?.len();
    (m.recipe == RECIPE && m.version == a.version() && m.pak == len).then_some(m)
}

/// Removes everything prepared for the game build at `pak`: art, tables,
/// checks. The next open makes them again.
pub fn forget(pak: &Path) -> anyhow::Result<()> {
    use anyhow::Context;
    let version = Assets::version_of(pak)?;
    Assets::forget_art(pak, &version).context("準備済みの絵を削除できません")?;
    crate::dex::dump::forget(&version).context("保存済みの数値を削除できません")?;
    crate::assets::kept::forget(&version).context("保存したゲームデータを削除できません")?;
    if let Some(p) = measured_path(&version)
        && p.is_file()
    {
        std::fs::remove_file(p).context("保存済みの確認結果を削除できません")?;
    }
    Ok(())
}

/// The animation timings the ledger lists, by key, as it writes them.
pub fn timings(a: &Assets) -> BTreeMap<String, Check> {
    let n = |x: f64| format!("{}", x as f32);
    let m = |name: &str| a.montage(name).map_err(|e| format!("{e:#}"));
    let mut out = BTreeMap::new();
    for (key, name) in [
        ("reload-ar", "AM_Player_Male_Reload_AssaultRifle"),
        ("reload-handgun", "AM_Player_Male_Reload_Handgun"),
        ("reload-gatling", "AM_Player_Female_Reload_LaserGatlingGun"),
    ] {
        out.insert(key.into(), m(name).map(|x| format!("{} s", n(x.played()))));
    }
    let last = |x: &crate::assets::Montage, notify: &str| {
        x.notifies
            .iter()
            .filter(|(k, _)| k == notify)
            .map(|v| v.1)
            .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.max(t))))
            .ok_or_else(|| format!("{notify} がありません"))
    };
    out.insert(
        "bow".into(),
        m("AM_Player_Female_FireCharge_Bow").and_then(|charge| {
            let fire = m("AM_Player_Female_Fire_Bow")?;
            Ok(format!(
                "{} + {} s",
                n(last(&charge, "PalWeaponNotify")?),
                n(last(&fire, "PalWeaponNotify")?)
            ))
        }),
    );
    out.insert(
        "melee".into(),
        m("AM_Player_Female_Attack_Melee_Combo").and_then(|x| {
            let lp = x
                .sections
                .iter()
                .find(|s| s.0 == "Loop")
                .ok_or("Loop の区間がありません")?;
            Ok(format!("({} − {}) ÷ 2 s", n(x.length), n(lp.1)))
        }),
    );
    out.insert(
        "spear".into(),
        m("AM_Player_Female_Attack_Spear").map(|x| format!("{} s", n(x.played()))),
    );
    // Each weapon's reload time against its own reload animation, where
    // one is named after it.
    let (mut same, mut found, mut differ) = (0, 0, vec![]);
    for (id, held) in crate::dex::reference::reload_times() {
        let Ok(x) = a
            .montage(&format!("AM_Player_Male_Reload_{id}"))
            .or_else(|_| a.montage(&format!("AM_Player_Female_Reload_{id}")))
        else {
            continue;
        };
        found += 1;
        if (x.played() as f32 - held as f32).abs() < 1e-5 {
            same += 1;
        } else {
            differ.push(format!("{id} {} から {}", n(held), n(x.played())));
        }
    }
    let mut s = format!("{same} / {found}");
    if !differ.is_empty() {
        s.push_str(&format!("（{}）", differ.join("、")));
    }
    out.insert("reloads".into(), Ok(s));
    out
}

/// Prepares everything for `game`, kept results first. `progress` hears
/// the stage and (done, total).
pub fn run(game: &Game, progress: &(dyn Fn(Stage, usize, usize) + Sync)) -> Report {
    let a = &game.assets;
    let version = a.version().to_owned();
    let mut report = Report {
        supported: version == crate::gate::SUPPORTED_GAME,
        version: version.clone(),
        ..Default::default()
    };
    // Started from the kept copy, everything below is kept already and
    // only read back.
    let fresh = !a.is_kept();
    if fresh {
        progress(Stage::Art, 0, 0);
        a.prepare_portraits(|d, t| progress(Stage::Art, d, t));
    }
    progress(Stage::Tables, 0, 0);
    let kept = a.kept_tables_with(&|d, t| progress(Stage::Tables, d, t));
    let (tables, failures) = (&kept.tables, &kept.failures);
    // Some tables have rows defined in blueprints or a shape the decoder
    // does not know; in the supported version that is expected and only
    // recorded. In another version every table that fails is a problem.
    report.unread = failures
        .iter()
        .map(|(stem, why)| format!("表 {stem} を読めません: {why}"))
        .collect();
    if !report.supported {
        report.problems.extend(report.unread.iter().cloned());
    }
    progress(Stage::Map, 0, 0);
    if let Err(e) = a.map_spots() {
        report
            .problems
            .push(format!("地図の地点を読めません: {e:#}"));
    }
    let measured = match measured(a) {
        Some(m) => m,
        // The kept copy has no executable to check again.
        None if !fresh => {
            report.problems.push(
                "保存した確認結果がありません。設定の「ゲームデータ」の「読み込み直す」で作り直してください"
                    .to_owned(),
            );
            Measured::default()
        }
        None => {
            progress(Stage::Exe, 0, 0);
            let checks = match exe::beside(a.path()) {
                None => Err("実行ファイル（Pal/Binaries/Win64/Palworld-Win64-Shipping.exe）が見つかりません".to_owned()),
                Some(p) => exe::Exe::open(&p)
                    .map(|e| exe::checks(&e))
                    .map_err(|e| format!("{e:#}")),
            };
            progress(Stage::Timing, 0, 0);
            let m = Measured {
                recipe: RECIPE,
                version: version.clone(),
                pak: std::fs::metadata(a.path()).map_or(0, |m| m.len()),
                exe: match checks {
                    Ok(c) => c,
                    Err(e) => {
                        report.problems.push(e.clone());
                        BTreeMap::new()
                    }
                },
                timing: timings(a),
            };
            // Keeping it is an optimisation; a failure only costs time.
            if let Some(p) = measured_path(&version)
                && let Some(dir) = p.parent()
                && std::fs::create_dir_all(dir).is_ok()
                && let Ok(json) = serde_json::to_vec_pretty(&m)
            {
                let _ = std::fs::write(p, json);
            }
            m
        }
    };
    let acquire = game.acquisition();
    for t in &acquire.missing {
        report.problems.push(format!(
            "入手経路の表 {t} がないため、その経路を確認できません"
        ));
    }
    let statuses = crate::dex::facts::check(&crate::dex::facts::Read {
        settings: &game.settings,
        tables,
        measured: Some(&measured),
    });
    if fresh {
        progress(Stage::Icons, 0, 0);
        a.prepare_icons(|d, t| progress(Stage::Icons, d, t));
        progress(Stage::Keep, 0, 1);
        match keep(game) {
            // Only now may a start rely on the kept copy alone.
            Ok(_) => a.mark_art_complete(),
            Err(e) => report
                .problems
                .push(format!("読み込んだゲームのデータを保存できません: {e:#}")),
        }
        progress(Stage::Keep, 1, 1);
        drop_old_snapshots();
    }
    for s in &statuses {
        use crate::dex::facts::State;
        let f = &crate::dex::facts::FACTS[s.fact];
        match &s.state {
            State::Changed(now) => report.problems.push(format!(
                "{}（{}）が v{} と違います: {} から {now}",
                f.label,
                f.kind.label(),
                crate::dex::facts::READ_FROM,
                f.baseline
            )),
            State::Missing => {
                report
                    .problems
                    .push(format!("{}（{}）を読み取れません", f.label, f.kind.label()))
            }
            _ => {}
        }
    }
    report.log = write_log(&report, &statuses);
    report.facts = statuses;
    report
}

/// Reads, while the game is open, everything later starts take from the
/// kept copy instead, and keeps it.
fn keep(game: &Game) -> anyhow::Result<PathBuf> {
    let a = &game.assets;
    // Every data table as stored (the save pages read some directly), in
    // the chosen language.
    for stem in a.table_stems() {
        let _ = a.table(&stem);
    }
    a.read_packages();
    // Pages that read the game when first shown.
    let _ = a.shop("", None);
    let _ = a.display_requests();
    let _ = a.game_settings();
    let _ = a.rarity_colors();
    let _ = crate::save::atlas::Atlas::load(game);
    a.keep()
}

/// Removes the per-build value snapshots older versions kept for a page
/// comparing builds (`<version>.json.gz`); nothing reads them now.
fn drop_old_snapshots() {
    let Some(dir) = crate::dex::snapshot_dir() else {
        return;
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".json.gz"))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Writes the report, with every ledger entry, under Logs.
fn write_log(report: &Report, statuses: &[crate::dex::facts::Status]) -> Option<PathBuf> {
    let dir = root()?.join("Logs");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("prepare-v{}.txt", report.version));
    let mut s = format!(
        "Pal Edit {} / Palworld v{}（対応版 v{}）\n\n",
        env!("CARGO_PKG_VERSION"),
        report.version,
        crate::gate::SUPPORTED_GAME
    );
    s.push_str(&format!("問題 {} 件\n", report.problems.len()));
    for p in &report.problems {
        s.push_str(&format!("- {p}\n"));
    }
    s.push_str(&format!("\n読めない表 {} 件\n", report.unread.len()));
    for p in &report.unread {
        s.push_str(&format!("- {p}\n"));
    }
    s.push_str("\nエディタが使うゲームの値\n");
    for st in statuses {
        use crate::dex::facts::State;
        let f = &crate::dex::facts::FACTS[st.fact];
        let state = match &st.state {
            State::Same => "一致".to_owned(),
            State::Changed(now) => format!("変更: {now}"),
            State::Missing => "読み取れません".to_owned(),
            State::ByHand => "手で確認".to_owned(),
        };
        s.push_str(&format!(
            "- [{}] {}: {}（{}）\n    {}\n",
            f.kind.label(),
            f.label,
            state,
            f.source,
            f.baseline
        ));
    }
    std::fs::write(&path, s.replace('\n', "\r\n")).ok()?;
    Some(path)
}

/// Records a failure to open the game at all, for the status bar.
pub fn log_failure(pak: &Path, error: &anyhow::Error) -> Option<PathBuf> {
    let dir = root()?.join("Logs");
    std::fs::create_dir_all(&dir).ok()?;
    let version = Assets::version_of(pak).unwrap_or_else(|_| "unknown".into());
    let path = dir.join(format!("prepare-v{version}.txt"));
    let s = format!(
        "Pal Edit {} / Palworld v{version}（対応版 v{}）\n\n読み込みに失敗しました\n{error:?}\n",
        env!("CARGO_PKG_VERSION"),
        crate::gate::SUPPORTED_GAME
    );
    std::fs::write(&path, s.replace('\n', "\r\n")).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_says_version_and_problems() {
        let ok = Report {
            version: crate::gate::SUPPORTED_GAME.into(),
            supported: true,
            ..Default::default()
        };
        assert_eq!(ok.summary(), None);
        let other = Report {
            version: "9.9.9".into(),
            supported: false,
            problems: vec!["表 x を読めません: y".into()],
            ..Default::default()
        };
        let s = other.summary().unwrap();
        assert!(s.contains("v9.9.9"), "{s}");
        assert!(s.contains("1 件の問題"), "{s}");
    }
}
