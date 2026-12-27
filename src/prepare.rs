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
const RECIPE: u32 = 2;

/// The executable checks and animation timings of one game build.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Measured {
    pub recipe: u32,
    pub version: String,
    /// Same PAK identity as the source cache, plus the executable checked.
    pub pak: u64,
    pub pak_time: u64,
    pub exe_stamp: Option<(u64, u64)>,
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
    /// Table failures beyond the known unsupported schemas.
    pub extra_tables: usize,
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
        if !self.problems.is_empty() {
            use crate::dex::facts::State;
            let changed = self
                .facts
                .iter()
                .filter(|s| matches!(s.state, State::Changed(_)))
                .count();
            let missing = self
                .facts
                .iter()
                .filter(|s| matches!(s.state, State::Missing))
                .count();
            let other = self
                .problems
                .len()
                .saturating_sub(self.extra_tables + changed + missing);
            parts.push(text(&format!(
                "{} 件の問題（表 {}・値の違い {}・不足 {}・その他 {}）",
                self.problems.len(),
                self.extra_tables,
                changed,
                missing,
                other
            )));
            if self
                .problems
                .iter()
                .any(|p| p.starts_with("地図の地点を読めません"))
            {
                parts.push(text("地図の地点を読めません。設定の「ゲームデータ」で「読み込み直す」を選んでください"));
            }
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
    read_measured(a.path(), a.version(), a.cache_dir()?)
}

pub(crate) fn measured_at(pak: &Path, version: &str) -> Option<Measured> {
    read_measured(pak, version, crate::dex::snapshot_dir()?)
}

fn exe_stamp(pak: &Path) -> Option<(u64, u64)> {
    exe::beside(pak).and_then(|path| crate::assets::kept::stamp(&path))
}

fn read_measured(pak: &Path, version: &str, dir: PathBuf) -> Option<Measured> {
    let path = dir.join(format!("measured-{version}.json"));
    let m: Measured = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (m.recipe == RECIPE
        && m.version == version
        && (m.pak, m.pak_time) == crate::assets::kept::stamp(pak)?
        && m.exe_stamp == exe_stamp(pak))
    .then_some(m)
}

#[test]
fn measured_rejects_a_replaced_pak_or_executable() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let pak = dir.path().join("Content/Paks/test.pak");
    let exe = dir
        .path()
        .join("Binaries/Win64/Palworld-Win64-Shipping.exe");
    std::fs::create_dir_all(pak.parent().unwrap())?;
    std::fs::create_dir_all(exe.parent().unwrap())?;
    let file = std::fs::File::create(&pak)?;
    let (len, time) = crate::assets::kept::stamp(&pak).unwrap();
    let cached = Measured {
        recipe: RECIPE,
        version: "1.2.3.4".into(),
        pak: len,
        pak_time: time,
        ..Default::default()
    };
    std::fs::write(
        dir.path().join("measured-1.2.3.4.json"),
        serde_json::to_vec(&cached)?,
    )?;
    let read = || read_measured(&pak, "1.2.3.4", dir.path().to_owned());
    assert!(read().is_some());
    std::fs::write(&exe, b"fixture")?;
    assert!(read().is_none());
    std::fs::remove_file(&exe)?;
    assert!(read().is_some());
    file.set_modified(file.metadata()?.modified()? + std::time::Duration::from_secs(10))?;
    assert!(read().is_none());
    Ok(())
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

// Unsupported row schemas in the supported build. Keep the full list
// in the log, but do not count the same failures as regressions.
fn known_schema(stem: &str) -> bool {
    matches!(
        stem,
        "c_pickinggamekeyturn_normal"
            | "c_pickinggamekeyturn_veryeasy"
            | "c_pickinggamekeyturn_veryhard"
            | "c_pickinggamelimitpressure_normal"
            | "c_pickinggamelimitpressure_veryeasy"
            | "c_pickinggamelimitpressure_veryhard"
            | "dt_biomeeffect"
            | "dt_gift_presentnpc_01"
            | "dt_giftbakedmushroom"
            | "dt_giftchromium"
            | "dt_giftcloth"
            | "dt_giftcloth2"
            | "dt_giftpalcrystal"
            | "dt_giftpan"
            | "dt_giftrainbowcrystal"
            | "dt_giftskyislandore"
            | "dt_giftsulfur"
            | "dt_giftvegetable"
            | "dt_partnerskillicondatatable"
            | "dt_technologyicondata"
            | "dt_visitornpcpresentlottery_ambassador01"
            | "dt_visitornpcpresentlottery_blacksmith01"
            | "dt_visitornpcpresentlottery_epicure01"
            | "fpalpartnerskillicondata"
            | "fpalpresentlotterydatatablerow"
            | "fpaltechnologyicondata"
            | "fpassiveskillcollectitemlotterydata"
            | "t_mainworld5_combined_221005"
    )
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
    for (stem, why) in failures {
        let line = format!("表 {stem} を読めません: {why}");
        if !known_schema(stem) {
            report.extra_tables += 1;
            report.problems.push(line.clone());
        }
        report.unread.push(line);
    }
    progress(Stage::Map, 0, 0);
    if let Err(e) = a.map_spots() {
        let reason = format!("{e:#}");
        let message = if reason.starts_with("地図の地点を読めません") {
            reason
        } else {
            format!("地図の地点を読めません: {reason}")
        };
        report.problems.push(message);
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
            let (pak, pak_time) = crate::assets::kept::stamp(a.path()).unwrap_or_default();
            let exe_stamp = exe_stamp(a.path());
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
                pak,
                pak_time,
                exe_stamp,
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
            if let Some(p) = a
                .cache_dir()
                .map(|dir| dir.join(format!("measured-{version}.json")))
                && let Some(dir) = p.parent()
                && std::fs::create_dir_all(dir).is_ok()
                && let Ok(json) = serde_json::to_vec_pretty(&m)
            {
                let save = || -> std::io::Result<()> {
                    use std::io::Write;
                    let mut tmp = crate::assets::kept::temporary(dir)?;
                    tmp.write_all(&json)?;
                    tmp.as_file().sync_all()?;
                    tmp.persist(&p)?;
                    Ok(())
                };
                if let Err(e) = save() {
                    report
                        .problems
                        .push(format!("確認結果を保存できません: {e}"))
                }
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
            Ok(_) if !a.mark_art_complete() => report.problems.push("画像の保存を確認できません。設定の「ゲームデータ」で「読み込み直す」を選んでください".to_owned()),
            Ok(_) => (),
            Err(e) => report
                .problems
                .push(format!("読み込んだゲームのデータを保存できません: {e:#}")),
        }
        progress(Stage::Keep, 1, 1);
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
    report.problems.extend(a.preparation_issues());
    if fresh
        && a.staged_dir().is_none()
        && report.problems.is_empty()
        && crate::dex::dump::ready(a)
        && measured_at(a.path(), &version).is_some()
    {
        drop_old_snapshots(&version);
        a.retire_old_art();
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
fn stale_snapshot(name: &str, current: &str) -> bool {
    let old = |v: &str| crate::assets::kept::older(v, current);
    if let Some(v) = name.strip_suffix(".json.gz") {
        return crate::assets::kept::valid_version(v);
    }
    if let Some(v) = name
        .strip_prefix("source-")
        .and_then(|v| v.strip_suffix(".bin"))
    {
        return old(v);
    }
    if let Some(v) = name
        .strip_prefix("measured-")
        .and_then(|v| v.strip_suffix(".json"))
    {
        return old(v);
    }
    name.strip_prefix("tables-")
        .and_then(|v| v.strip_suffix(".bin"))
        .and_then(|v| v.split_once('-'))
        .is_some_and(|(v, lang)| old(v) && crate::assets::LANGUAGES.iter().any(|(l, _)| *l == lang))
}

fn drop_old_snapshots(current: &str) {
    let Some(dir) = crate::dex::snapshot_dir() else {
        return;
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_file())
            && (crate::assets::kept::expired_temp(&e)
                || e.file_name()
                    .to_str()
                    .is_some_and(|s| stale_snapshot(s, current)))
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
#[test]
fn cleanup_only_considers_known_older_versions() {
    for name in [
        "backup.json.gz",
        "1.2.3.json.gz",
        "source-1.2.3.11.bin",
        "tables-1.2.3.4-backup.bin",
        "measured-1.2.3.10.json",
    ] {
        assert!(!stale_snapshot(name, "1.2.3.10"));
    }
    for name in [
        "1.2.3.4.json.gz",
        "tables-1.2.3.4-pt-BR.bin",
        "measured-1.2.3.9.json",
        "source-1.2.3.4.bin",
    ] {
        assert!(stale_snapshot(name, "1.2.3.10"));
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
        assert!(!s.contains("表 x"));
        assert!(known_schema("dt_biomeeffect"));
        assert!(!known_schema("new_table"));
    }
}

/// Prepare on the same volume as the active cache. The old game and its
/// files remain available until all four outputs pass their read checks.
pub fn reload(
    pak: &Path,
    progress: &(dyn Fn(Stage, usize, usize) + Sync),
) -> anyhow::Result<(Game, Report)> {
    use anyhow::Context;
    let root = root().context("エディタのデータの保存先がありません")?;
    std::fs::create_dir_all(&root)?;
    let stamp = crate::assets::kept::stamp(pak).context("ゲーム本体の PAK が見つかりません")?;
    let stage = tempfile::tempdir_in(&root)?;
    let mut game = Game::load(Assets::staged(pak, stage.path())?)?;
    let report = run(&game, progress);
    anyhow::ensure!(
        crate::assets::kept::stamp(pak) == Some(stamp),
        "読み込み中にゲーム本体が変更されました。もう一度お試しください"
    );
    game.assets.finish_reload(&root)?;
    if report.problems.is_empty() {
        drop_old_snapshots(&report.version);
        game.assets.retire_old_art();
    }
    Ok((game, report))
}

pub(crate) fn install(root: &Path, parts: &[&Path]) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use std::fs;
    let lock = fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join("prepare.lock"))?;
    lock.try_lock()
        .context("別のウィンドウでゲームデータを更新中です")?;
    let backup = tempfile::tempdir_in(root)?;
    let mut moves = Vec::<(PathBuf, PathBuf)>::new();
    let mut replace = || -> anyhow::Result<()> {
        for (i, part) in parts.iter().enumerate() {
            let dir = root.join(if part.is_dir() { "Art" } else { "GameData" });
            fs::create_dir_all(&dir)?;
            let target = dir.join(
                part.file_name()
                    .context("保存先のフォルダを決められません")?,
            );
            if target.try_exists()? {
                ensure!(
                    target.is_file() == part.is_file() && !target.is_symlink(),
                    "保存先の形式が違います"
                );
                let old = backup.path().join(i.to_string());
                fs::rename(&target, &old)?;
                moves.push((old, target.clone()));
            }
            fs::rename(part, &target)?;
            moves.push((target, part.to_path_buf()));
        }
        Ok(())
    };
    if let Err(err) = replace() {
        let mut failed = false;
        for (from, to) in moves.into_iter().rev() {
            failed |= fs::rename(from, to).is_err();
        }
        if failed {
            let dir = backup.keep();
            return Err(err.context(format!("元のゲームデータの退避先　{}", dir.display())));
        }
        return Err(err.context("ゲームデータを更新できません。元のデータを維持しました"));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn cache_activation_rolls_back_earlier_replacements() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("GameData");
    std::fs::create_dir(&dir)?;
    let tmp = tempfile::tempdir_in(root.path())?;
    let part = tmp.path().join("source.bin");
    std::fs::write(&part, b"new")?;
    std::fs::write(dir.join("source.bin"), b"old")?;
    assert!(install(root.path(), &[&part, &tmp.path().join("absent.bin")]).is_err());
    assert_eq!(std::fs::read(dir.join("source.bin"))?, b"old");
    install(root.path(), &[&part])?;
    assert_eq!(std::fs::read(dir.join("source.bin"))?, b"new");
    Ok(())
}
