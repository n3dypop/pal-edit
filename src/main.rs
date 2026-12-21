#![cfg_attr(windows, windows_subsystem = "windows")]
mod preferences;
mod search;
mod theme;
mod ui;
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use pal_edit::gate::{SUPPORTED_GAME, SkillChoice, SkillSlot};
use pal_edit::{Change, Detail, JournalEntry};
use pal_edit::{
    gate::{CopyRequest, Game, Mode, Report, Variation, WORK_LABELS, cheat_only, gender_name},
    save::{FEMALE, Location, MALE, MAX_NAME, Pal, Stats, Training, World},
};
use preferences::{Locations, Motion, Preferences};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use theme::{Palette, Theme};

fn pak(path: &Path) -> PathBuf {
    if path.is_file() {
        return path.to_owned();
    }
    let file = "Pal-Windows.pak";
    if path.join(file).is_file() {
        return path.join(file);
    }
    path.join("Pal/Content/Paks").join(file)
}

fn read_game(path: &Path) -> Result<Arc<Game>> {
    let file = pak(path);
    ensure!(
        file.file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Pal-Windows.pak"))
            && file.is_file(),
        "Palworld フォルダ内に Pal-Windows.pak が見つかりません"
    );
    Game::open(&file).map(Arc::new).map_err(|e| {
        // An unsupported version may fail to read: keep what failed.
        match pal_edit::prepare::log_failure(&file, &e) {
            Some(log) => e.context(format!("記録: {}", log.display())),
            None => e,
        }
    })
}

/// Asks before reading a game version Pal Edit was not made for. False
/// when the user declines.
fn accept_version(path: &Path) -> bool {
    match pal_edit::assets::Assets::version_of(&pak(path)) {
        Ok(v) if v != SUPPORTED_GAME => {
            let logs = pal_edit::home::sub("Logs")
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            confirm(&format!(
                "検出した Palworld の版は v{v} です。Pal Edit が対応しているのは v{SUPPORTED_GAME} だけです。\n続けると読み込みと解析を行い、読めなかった値や対応版と違っていた値を画面と記録（{logs}）に出します。この版での編集と保存はセーブを壊すおそれがあります。\n続けますか？"
            ))
        }
        _ => true,
    }
}

type Changes = BTreeMap<usize, Stats>;
struct Session {
    // Drag handlers must not retain even a Weak<World>. Staging and undoing
    // copies require exclusive access to the world in the current frame.
    generation: Arc<()>,
    world: Arc<World>,
    initial: Arc<[Pal]>,
    dir: PathBuf,
    icons: Vec<Option<Arc<RenderImage>>>,
    labels: Vec<String>,
    original_issues: BTreeMap<usize, Vec<String>>,
    issues: BTreeMap<usize, Vec<String>>,
    edits: Changes,
    written: Changes,
    batches: Vec<std::ops::Range<usize>>,
    multi: bool,
    marked: BTreeSet<usize>,
    journal: Vec<JournalEntry>,
    rollback: Option<Box<Session>>,
    committed: bool,
    needs_cheat: bool,
    selected: usize,
    player: usize,
    camps: Vec<usize>,
    grid: ui::Grid,
    search_index: Vec<String>,
}

impl Session {
    fn read(game: Option<&Game>, path: &Path) -> Result<Self> {
        let dimension = path.is_file()
            && path.file_stem().is_some_and(|stem| {
                stem.to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with("_dps")
            });
        let input = if dimension {
            path.parent()
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("Players"))
                })
                .and_then(Path::parent)
                .context("次元保管はワールド内の Players から選択してください")?
        } else {
            path
        };
        Self::from_world(game, path, World::open_with_storage(input)?, dimension)
    }
    fn from_world(
        game: Option<&Game>,
        path: &Path,
        mut world: World,
        dimension: bool,
    ) -> Result<Self> {
        if game.is_none() {
            for p in &mut world.pals {
                p.editable = false;
            }
        }
        let world = Arc::new(world);
        ensure!(
            !world.pals.is_empty() || !world.stores().is_empty() || !world.players.is_empty(),
            "表示できる個体がありません"
        );
        let mut cache = BTreeMap::new();
        let mut labels = vec![];
        let mut icons = vec![];
        let mut camps = BTreeSet::new();
        for p in &world.pals {
            if let Location::Camp(i) = p.location {
                camps.insert(i);
            }
            labels.push(
                game.and_then(|g| g.assets.character(&p.id, p.npc.as_deref()))
                    .unwrap_or_else(|| p.id.clone()),
            );
            let icon = cache.entry((&p.id, &p.skin)).or_insert_with(|| {
                game?
                    .assets
                    .portrait(&p.id, p.skin.as_deref())
                    .ok()
                    .map(image_source)
            });
            icons.push(icon.clone());
        }
        drop(cache);
        let requested = if dimension {
            let store = world
                .stores()
                .iter()
                .find(|s| s.matches_path(path))
                .context("選んだ次元保管を照合できません")?;
            if let Some(msg) = &store.problem {
                anyhow::bail!("{msg}");
            }
            Some(store.player.context("次元保管の所有者が不明です")?)
        } else {
            None
        };
        let player = requested
            .or_else(|| world.pals.first().and_then(|p| p.player))
            .unwrap_or_default();
        let location = if world.global_only() {
            Location::Global
        } else if dimension {
            Location::Dimension
        } else if world
            .pals
            .iter()
            .any(|p| p.location == Location::Box && p.player == Some(player))
        {
            Location::Box
        } else if let Some(&n) = camps.first() {
            Location::Camp(n)
        } else if world.pals.iter().any(|p| p.location == Location::Other) {
            Location::Other
        } else if world.storage(Location::Dimension, player).is_some() {
            Location::Dimension
        } else if world.storage(Location::Global, player).is_some() {
            Location::Global
        } else {
            Location::Box
        };
        let selected = if dimension {
            world
                .pals
                .iter()
                .position(|p| p.location == Location::Dimension && p.player == Some(player))
                .unwrap_or_default()
        } else {
            0
        };
        let search_index = world
            .pals
            .iter()
            .zip(&labels)
            .map(|(p, label)| ui::search_entry(game, p, label, &p.stats))
            .collect();
        let mut issues = BTreeMap::new();
        if let Some(g) = game {
            for (i, pal) in world.pals.iter().enumerate() {
                let problems = g.audit(pal, &pal.stats).issues;
                if !problems.is_empty() {
                    issues.insert(i, problems);
                }
            }
        }
        Ok(Self {
            generation: Arc::new(()),
            original_issues: issues.clone(),
            initial: Arc::default(),
            issues,
            world,
            player,
            dir: path.to_owned(),
            icons,
            labels,
            edits: Changes::new(),
            written: Changes::new(),
            batches: vec![],
            multi: false,
            marked: BTreeSet::new(),
            journal: vec![],
            rollback: None,
            committed: false,
            needs_cheat: false,
            selected,
            camps: camps.into_iter().collect(),
            grid: ui::Grid::new(location),
            search_index,
        })
    }
    fn visible(&self, p: &Pal) -> bool {
        p.player.is_none_or(|i| i == self.player)
    }
    fn pal(&self) -> &Pal {
        &self.world.pals[self.selected]
    }
    fn stats(&self, id: usize) -> &Stats {
        self.edits.get(&id).unwrap_or(&self.world.pals[id].stats)
    }
    fn current(&self) -> &Stats {
        self.stats(self.selected)
    }
    fn issue_counts(&self) -> (usize, usize) {
        let restricted = self
            .issues
            .keys()
            .filter(|&&i| cheat_only(&self.world.pals[i]))
            .count();
        (self.issues.len() - restricted, restricted)
    }
    fn dirty(&self) -> bool {
        (self.edits != self.written && !self.edits.is_empty())
            || (self.world.pending() && (!self.committed || self.edits != self.written))
    }
}

fn image_source(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

/// Item icons ready to draw, kept for the game they came from: pages that
/// show many items (the player's bag, shops, the create page) open without
/// decoding the same art again.
type Pictures = std::collections::HashMap<String, Option<Arc<RenderImage>>>;
static ITEM_PICTURES: std::sync::LazyLock<std::sync::Mutex<(usize, Pictures)>> =
    std::sync::LazyLock::new(Default::default);

/// The icons of `ids` that the game has, decoding only those not seen yet.
fn item_pictures<'a>(
    g: &Game,
    ids: impl Iterator<Item = &'a str>,
) -> std::collections::HashMap<String, Arc<RenderImage>> {
    let game = std::ptr::from_ref(g) as usize;
    let ids: Vec<&str> = {
        let mut seen = std::collections::HashSet::new();
        ids.filter(|v| seen.insert(*v)).collect()
    };
    let missing: Vec<&str> = {
        let kept = ITEM_PICTURES.lock().unwrap_or_else(|e| e.into_inner());
        ids.iter()
            .copied()
            .filter(|v| kept.0 != game || !kept.1.contains_key(*v))
            .collect()
    };
    // In batches of what one call takes (2048), so a long list (an
    // inventory with every outfit) is not cut short and kept as missing.
    let mut found = std::collections::HashMap::new();
    for batch in missing.chunks(2048) {
        found.extend(
            pal_edit::save::atlas::Atlas::item_icons(g, batch.iter().copied()).unwrap_or_default(),
        );
    }
    let mut kept = ITEM_PICTURES.lock().unwrap_or_else(|e| e.into_inner());
    if kept.0 != game {
        *kept = (game, Pictures::new());
    }
    for id in missing {
        let pic = found.remove(id).map(image_source);
        kept.1.insert(id.to_owned(), pic);
    }
    ids.iter()
        .filter_map(|v| Some(((*v).to_owned(), kept.1.get(*v)?.clone()?)))
        .collect()
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Field {
    Passive,
    Equipped,
    Learned,
}
impl Field {
    fn slot(self) -> SkillSlot {
        match self {
            Self::Passive => SkillSlot::Passive,
            Self::Equipped => SkillSlot::Equipped,
            Self::Learned => SkillSlot::Learned,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Passive => "パッシブ",
            Self::Equipped => "装備技",
            Self::Learned => "習得技",
        }
    }
    fn limit(self) -> usize {
        match self {
            Self::Passive => 4,
            Self::Equipped => 3,
            Self::Learned => 4096,
        }
    }
    fn values(self, s: &Stats) -> &[String] {
        match self {
            Self::Passive => &s.passives,
            Self::Equipped => &s.equipped,
            Self::Learned => &s.learned,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Basic,
    Work,
    Rename,
    Experience,
}
enum Panel {
    Labels,
    Parents(Box<ui::Parents>),
    Transform(Box<ui::Transform>),
    Compare(ui::Comparison),
    Create(Box<ui::Create>),
    Shops(Box<ui::ShopPage>),
    Dex(Box<ui::DexPage>),
    Preferences(Box<ui::PreferencesPage>),
    Backups(Box<ui::Backups>),
    Arrange(ui::Arrange),
    Settings(Box<ui::Console>),
    Duplicate(ui::Draft),
    Training(Page),
    Roster,
    Proof,
    Review,
    Summary,
    Impact(usize, usize),
    Picker(Field, Option<usize>, Vec<SkillChoice>),
}
struct Editor {
    paths: Locations,
    refresh_theme: bool,
    /// A theme change under way: the colours it started from and when.
    /// A theme change under way: the colours it started from, those it
    /// goes to, and when. `colors` holds this frame's blend meanwhile.
    theme_fade: Option<(theme::Palette, theme::Palette, std::time::Instant)>,
    /// The fixes 「要確認を一括で解消」 proposes, while its list is open.
    resolve: Option<Vec<ui::review_ui::Fix>>,
    /// Passive and move sets, read when first needed.
    preset_store: std::cell::RefCell<Option<ui::skill_preset_ui::Store>>,
    /// The open preset list under a skill heading.
    preset_view: Option<ui::skill_preset_ui::View>,
    theme: Theme,
    colors: Palette,
    game: Option<Arc<Game>>,
    atlas: Option<Arc<ui::Artwork>>,
    /// The player and world fields last gathered, kept while the world,
    /// its pending edits, the player and the mode stay the same.
    settings_cache: Option<ui::SettingsCache>,
    /// The map sheets for the camps' hover cards, read once per game.
    sheets: Option<ui::Sheets>,
    sheets_loading: bool,
    /// Set when a page wants the map sheets without a world open.
    sheets_wanted: std::cell::Cell<bool>,
    /// The guide's habitat maps, made once per species.
    habitat_art: ui::HabitatArt,
    data: Option<Session>,
    mode: Mode,
    report: Report,
    panel: Panel,
    grid_focus: FocusHandle,
    /// The focus when the last frame was built; see `keep_keys`.
    last_focus: Option<FocusHandle>,
    /// The kind of screen shown when the last frame was built, and whether
    /// it changed since the focus last settled; see `keep_keys`.
    screen: Option<std::mem::Discriminant<Panel>>,
    new_screen: bool,
    /// Device pixels per logical pixel in the last frame. Pictures are
    /// resampled to the size they are drawn at.
    scale: f32,
    /// Whether the game's looping effects move, as set and as resolved for
    /// the frame being built; see `ui::effect_ms`.
    motion: Motion,
    /// The language of game text, as in the settings.
    language: String,
    /// The language drop-down that is open, by its id.
    language_open: Option<&'static str>,
    /// The skill preset being named in the editor settings.
    preset_rename: Option<(ui::skill_preset_ui::Group, usize)>,
    animate: bool,
    /// When the effects' loops started.
    epoch: std::time::Instant,
    /// A moving effect was drawn in this frame, so another frame is due.
    moving: std::cell::Cell<bool>,
    /// The next effect frame is already scheduled.
    tick_pending: bool,
    /// When the last effect frame was asked for.
    effect_drawn: std::time::Instant,
    /// When the pending effect frame was scheduled; see `effect_watch`.
    tick_asked: std::time::Instant,
    /// Entrances of a new screen or tab, a new page of the grid and another
    /// Pal's details.
    screen_shift: ui::Transition,
    grid_shift: std::cell::Cell<ui::Transition>,
    /// The place and page the grid last showed.
    grid_page: std::cell::Cell<Option<(u64, usize)>>,
    detail_shift: std::cell::Cell<ui::Transition>,
    /// The opening screen, while it shows.
    splash: Option<ui::Splash>,
    /// How far the first start's preparation of the faces has come.
    art_progress: Arc<ArtProgress>,
    /// What preparing the loaded game found, for 設定 › ゲームデータ.
    prepared: Option<pal_edit::prepare::Report>,
    /// The app's icon as last drawn, by its side in pixels.
    app_icon: std::cell::RefCell<Option<(u32, Arc<RenderImage>)>>,
    /// Small pieces of the game's own interface art, by texture path.
    game_ui: std::cell::RefCell<std::collections::HashMap<&'static str, Option<Arc<RenderImage>>>>,
    /// Partner skill badges by lowercase species.
    partner_badges: std::cell::RefCell<std::collections::HashMap<String, Option<Arc<RenderImage>>>>,
    /// The open menu of a pal's card.
    menu: Option<ui::CardMenu>,
    /// The keys held at the last press on a card, for Ctrl+click.
    click_mods: Modifiers,
    detail_scroll: ScrollHandle,
    /// The player page, scrolled while an item is dragged near its edges.
    bag_scroll: ScrollHandle,
    skill_filter: Option<String>,
    labels: pal_edit::labels::Book,
    skill_images: ui::SkillImages,
    filter: search::Filter,
    roster_filter: search::Filter,
    busy: bool,
    notice: String,
    warning: bool,
    pending_world: Option<PathBuf>,
    dex: Option<Arc<pal_edit::dex::Dex>>,
    /// The guide is being built in the background.
    dex_loading: bool,
    /// Game version and error of a failed background build, so it is not
    /// retried every frame for the same installation.
    dex_failed: Option<(String, String)>,
    /// Guide icons by `pal:`/`item:` key, decoded on demand.
    dex_pics: std::collections::HashMap<String, Arc<RenderImage>>,
    /// Keys drawn this frame without an icon yet; loaded after the frame.
    dex_wanted: std::cell::RefCell<BTreeSet<String>>,
    /// Keys being decoded or without art, so they are not retried.
    dex_pending: std::collections::HashSet<String>,
    /// Guide pictures the game has no art for.
    dex_missing: std::collections::HashSet<String>,
}

/// The file to open a save written to `dir` by: its Level.sav, or the
/// global storage when only that was written.
fn saved_entry(dir: &Path) -> Option<PathBuf> {
    let mut queue = vec![(dir.to_path_buf(), 0)];
    let mut global = None;
    while let Some((d, depth)) = queue.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if p.is_dir() && depth < 4 {
                queue.push((p, depth + 1));
            } else if name == "level.sav" {
                return Some(p);
            } else if name == "globalpalstorage.sav" {
                global = Some(p);
            }
        }
    }
    global
}

/// A line on the files that grew much in saving: the game packs what it
/// writes, and changed parts are written unpacked. Empty when none did.
fn grown(
    files: &[std::path::PathBuf],
    before: &std::collections::HashMap<std::path::PathBuf, u64>,
    after: &[u64],
) -> String {
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1_048_576.);
    let lines: Vec<String> = files
        .iter()
        .zip(after)
        .filter_map(|(f, &now)| {
            let was = *before.get(f)?;
            let name = f.file_name()?.to_string_lossy();
            (now > was.saturating_mul(3) / 2 && now > 1 << 20)
                .then(|| format!("{name}　{} から {}", mb(was), mb(now)))
        })
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!(
            "\n変更した部分は圧縮せずに書くため、ファイルが大きくなりました　{}",
            lines.join("・")
        )
    }
}

fn confirm(text: &str) -> bool {
    MessageDialog::new()
        .set_title("Pal Edit")
        .set_level(MessageLevel::Warning)
        .set_description(pal_edit::i18n::text(text))
        .set_buttons(MessageButtons::YesNo)
        .show()
        == MessageDialogResult::Yes
}
thread_local! {
    /// The editor's window, for tasks that update the editor; see `settle`.
    static MAIN: std::cell::Cell<Option<AnyWindowHandle>> = const { std::cell::Cell::new(None) };
}

/// Update the editor from a task once the app is free. A native dialog
/// shown from a handler (choosing a save, confirming) keeps the app
/// borrowed while Windows goes on running the window's messages and so
/// its tasks; a task that touched the editor then would abort the app.
/// This tries through the window, which refuses rather than panics while
/// the app is busy, and tries again shortly. None once the editor is gone.
pub(crate) async fn settle<R>(
    this: &WeakEntity<Editor>,
    cx: &mut AsyncApp,
    update: impl FnOnce(&mut Editor, &mut Context<Editor>) -> R,
) -> Option<R> {
    let mut update = Some(update);
    loop {
        this.upgrade()?;
        if let Some(window) = MAIN.with(std::cell::Cell::get)
            && let Ok(done) = cx.update_window(window, |_, _, app| {
                this.update(app, |e, cx| (update.take().expect("runs once"))(e, cx))
            })
        {
            return done.ok();
        }
        cx.background_executor()
            .timer(std::time::Duration::from_millis(30))
            .await;
    }
}

/// The app's icon, the one `build.rs` gives the exe (`icon/pal-edit.ico`).
const APP_ICON: &[u8] = include_bytes!("../icon/pal-edit.ico");

/// The icon `side` pixels square: the smallest of its drawings at least
/// that large, scaled down to it. The drawings at 32 px and below are
/// the simplified ones.
fn app_icon_pixels(side: u32) -> Option<image::RgbaImage> {
    let count = usize::from(u16::from_le_bytes(APP_ICON.get(4..6)?.try_into().ok()?));
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let at = 6 + 16 * i;
        let entry = APP_ICON.get(at..at + 16)?;
        let size = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let data = APP_ICON.get(offset..offset + len)?;
        let better = match best {
            None => true,
            Some((b, _)) => (size >= side && (b < side || size < b)) || (b < side && size > b),
        };
        if better {
            best = Some((size, data));
        }
    }
    let (size, data) = best?;
    let pic = image::load_from_memory_with_format(data, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(if size == side {
        pic
    } else {
        image::imageops::resize(&pic, side, side, image::imageops::FilterType::Lanczos3)
    })
}

impl Editor {
    /// The app's icon, `size` points square, drawn for the window's scale.
    /// Decorative: the name beside it says what it is.
    fn app_icon(&self, size: f32) -> Option<Img> {
        let side = ((size * self.scale).round() as u32).clamp(16, 256);
        let mut cached = self.app_icon.borrow_mut();
        if cached.as_ref().is_none_or(|(s, _)| *s != side) {
            *cached = Some((side, image_source(app_icon_pixels(side)?)));
        }
        let (_, pic) = cached.as_ref()?;
        Some(img(pic.clone()).size(px(size)).flex_none())
    }
}

/// How many faces the first start has prepared, of how many.
#[derive(Default)]
pub(crate) struct ArtProgress {
    done: std::sync::atomic::AtomicUsize,
    total: std::sync::atomic::AtomicUsize,
    /// The `prepare::Stage` being made, as its index.
    stage: std::sync::atomic::AtomicUsize,
}

impl ArtProgress {
    fn tell(&self, done: usize, total: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        self.total.store(total, Relaxed);
        self.done.store(done, Relaxed);
    }
    fn stage(&self, stage: usize) {
        self.stage
            .store(stage, std::sync::atomic::Ordering::Relaxed);
    }
}

fn select_save(dir: Option<&Path>) -> Option<PathBuf> {
    let mut dlg = FileDialog::new()
        .set_title(pal_edit::i18n::text(
            "Level.sav、Players 内の *_dps.sav、GlobalPalStorage.sav を選択",
        ))
        .add_filter(pal_edit::i18n::text("セーブデータ"), &["sav"]);
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        dlg = dlg.set_directory(dir);
    }
    dlg.pick_file()
}
impl Editor {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = Preferences::load().unwrap_or_default();
        pal_edit::assets::set_language(&prefs.language);
        pal_edit::save::set_global_file(prefs.paths.global.clone());
        let theme = prefs.theme;
        cx.observe_window_appearance(window, |_, window, cx| {
            // Windows reapplies its title bar at the end of this event.
            // Reconcile a manual override on the next frame.
            cx.on_next_frame(window, |e, window, cx| {
                e.recolor(window);
                cx.notify();
            });
        })
        .detach();
        MAIN.with(|m| m.set(Some(window.window_handle())));
        // Effect frames lost while the app was busy: see `effect_watch`. The
        // update goes through the window, which refuses while it is busy.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let Some(this) = this.upgrade() else { break };
                let _ = cx.update(|_, app| this.update(app, |e, cx| e.effect_watch(cx)));
            }
        })
        .detach();
        Self {
            paths: prefs.paths,
            refresh_theme: false,
            theme_fade: None,
            resolve: None,
            preset_store: Default::default(),
            preset_view: None,
            theme,
            colors: theme.apply(window),
            game: None,
            atlas: None,
            settings_cache: None,
            sheets: None,
            sheets_loading: false,
            sheets_wanted: Default::default(),
            habitat_art: Default::default(),
            data: None,
            mode: prefs.mode,
            report: Report::default(),
            panel: Panel::Roster,
            detail_scroll: ScrollHandle::new(),
            bag_scroll: ScrollHandle::new(),
            skill_filter: None,
            labels: pal_edit::labels::Book::load().unwrap_or_default(),
            skill_images: Default::default(),
            grid_focus: cx.focus_handle(),
            last_focus: None,
            screen: None,
            new_screen: false,
            scale: 1.,
            motion: prefs.motion,
            language: prefs.language.clone(),
            language_open: None,
            preset_rename: None,
            animate: false,
            epoch: std::time::Instant::now(),
            moving: Default::default(),
            tick_pending: false,
            effect_drawn: std::time::Instant::now(),
            tick_asked: std::time::Instant::now(),
            app_icon: Default::default(),
            game_ui: Default::default(),
            partner_badges: Default::default(),
            splash: None,
            screen_shift: Default::default(),
            grid_shift: Default::default(),
            grid_page: Default::default(),
            detail_shift: Default::default(),
            art_progress: Default::default(),
            prepared: None,
            menu: None,
            click_mods: Modifiers::default(),
            filter: search::Filter::new(cx),
            roster_filter: search::Filter::new(cx),
            busy: false,
            notice: "ゲーム本体のフォルダを選択してください".into(),
            warning: false,
            pending_world: None,
            dex: None,
            dex_loading: false,
            dex_failed: None,
            dex_pics: Default::default(),
            dex_wanted: Default::default(),
            dex_pending: Default::default(),
            dex_missing: Default::default(),
        }
    }

    fn run<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        status: &str,
        job: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.warning = false;
        self.notice = status.into();
        cx.notify();
        let task = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            settle(&this, cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(v) => {
                        let world = |e: &Self| e.data.as_ref().map(|s| Arc::as_ptr(&s.world));
                        let before = world(this);
                        done(this, v);
                        // A save just opened: read its player and world
                        // page while the user looks at the list.
                        if world(this).is_some() && world(this) != before {
                            this.warm_settings(cx);
                        }
                        if this.game.is_some()
                            && let Some(path) = this.pending_world.take()
                        {
                            this.load_world(path, cx);
                        }
                    }
                    Err(e) => {
                        this.pending_world = None;
                        this.warn(format!("{e:#}"))
                    }
                }
                cx.notify();
            })
            .await;
        })
        .detach();
    }
    fn warn(&mut self, text: String) {
        self.notice = text;
        self.warning = true;
    }
    fn discard_ok(&self) -> bool {
        // The guide keeps the screen it was opened from underneath.
        let panel = match &self.panel {
            Panel::Dex(p) => p.origin().unwrap_or(&self.panel),
            p => p,
        };
        !(self.data.as_ref().is_some_and(Session::dirty)
            || matches!(panel, Panel::Settings(c) if !c.changes.is_empty() || self.filter.naming))
            || confirm("未保存の編集を破棄しますか？")
    }
    fn load_game(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_game(path, false, cx);
    }
    /// 設定 › ゲームデータ: everything prepared from the game is made again.
    pub(crate) fn reload_game_data(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .game
            .as_ref()
            .map(|g| g.assets.path().to_owned())
            .or_else(|| self.paths.game_path())
        else {
            return self.warn("先にゲーム本体のフォルダを指定してください".into());
        };
        if !self.discard_ok() {
            return;
        }
        self.open_game(path, true, cx);
    }
    fn open_game(&mut self, path: PathBuf, fresh: bool, cx: &mut Context<Self>) {
        if !accept_version(&path) {
            self.pending_world = None;
            return self.warn(format!(
                "対応版 v{SUPPORTED_GAME} ではないため、ゲーム本体を読み込みませんでした"
            ));
        }
        let progress = self.art_progress.clone();
        self.run(
            cx,
            "ゲーム本体から名前・スキル・配合表を読み込んでいます…",
            move || {
                if fresh {
                    pal_edit::prepare::forget(&pak(&path))?;
                }
                let game = read_game(&path)?;
                // Faces, tables, map, executable checks and timings, kept
                // once per game build so later starts open at once.
                let report = pal_edit::prepare::run(&game, &|stage, done, total| {
                    progress.stage(stage as usize);
                    progress.tell(done, total);
                });
                progress.tell(0, 0);
                Ok((game, report))
            },
            move |this, (g, report)| {
                this.skill_images = ui::SkillImages::load(Some(&g));
                this.forget_guide();
                ui::create_ui::warm(g.clone());
                this.game = Some(g);
                this.atlas = None;
                this.sheets = None;
                this.data = None;
                this.panel = Panel::Roster;
                this.notice = if fresh {
                    "ゲームデータを読み込み直しました"
                } else {
                    "Level.sav、次元保管またはグローバル保管を選択してください"
                }
                .into();
                if let Some(s) = report.summary() {
                    this.warn(s);
                }
                this.prepared = Some(report);
            },
        );
    }
    fn load_world(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let game = self.game.clone();
        let startup = self.paths.startup.as_ref() == Some(&path);
        self.run(
            cx,
            "ワールド・次元・グローバルの個体を照合しています…",
            move || {
                if startup {
                    preferences::validate_save(&path)
                        .context("設定で起動時のセーブを確認してください")?;
                }
                Session::read(game.as_deref(), &path)
            },
            Self::accept_world,
        );
    }
    fn accept_world(&mut self, mut data: Session) {
        let world = &data.world;
        data.initial = Arc::from(world.pals.as_slice());
        // What the player named is never taken for a phrase to translate.
        pal_edit::i18n::keep(
            world
                .pals
                .iter()
                .map(|p| p.stats.training.nickname.clone())
                .chain(world.players.iter().cloned())
                .chain(world.title.clone()),
        );
        let problems = world
            .stores()
            .iter()
            .filter_map(|s| s.problem.as_deref())
            .collect::<Vec<_>>();
        self.warning = !problems.is_empty();
        self.notice = if self.warning {
            format!("一部の保管データを開けません　{}", problems.join(" / "))
        } else if world.global_only() && world.pals.is_empty() {
            "グローバルパルボックスは空です".into()
        } else if self.game.is_none() {
            "ゲーム本体未選択のため ID のみ表示中です。「設定」で対応版を指定してください".into()
        } else if !world.pals.iter().any(|p| p.editable) {
            "読み取り専用　対応版と保管情報の照合が必要です".into()
        } else {
            format!(
                "{} 体を読み込みました　・　保存すると、その前に元のファイルをバックアップします",
                world.pals.len()
            )
        };
        let selected = (!world.pals.is_empty()).then_some(data.selected);
        self.data = Some(data);

        self.roster_filter.clear();
        self.filter.clear();
        self.panel = Panel::Roster;
        self.report = Report::default();
        if let Some(i) = selected {
            self.select(i);
        }
        self.first_page();
    }
    /// Ctrl+S: write the edits over the opened save, after keeping a ZIP
    /// of the files as they were, then open the saved files again.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.data else { return };
        if s.edits.is_empty() && !s.world.pending() {
            return;
        }
        if self.mode == Mode::Cheat
            && !confirm(
                "Extended mode で上書き保存します。通常の取得経路を確認できないスキルを含む可能性があります。続けますか？",
            )
        {
            return;
        }
        if !confirm(
            "開いているセーブに上書き保存します。保存前のファイルは自動で ZIP にバックアップします。\nゲームを起動している場合は、先にタイトル画面へ戻るか終了してください。続けますか？",
        ) {
            return;
        }
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let (selected, player) = (s.selected, s.player);
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let backup_dir = self.paths.backup_dir();
        self.run(
            cx,
            "保存前のファイルを ZIP にバックアップし、検査後に上書き保存しています…",
            move || {
                let sizes = |files: &[std::path::PathBuf]| -> Vec<u64> {
                    files
                        .iter()
                        .map(|f| std::fs::metadata(f).map_or(0, |m| m.len()))
                        .collect()
                };
                let before = world.file_sizes();
                let (archive, files) =
                    g.overwrite_with_backup(&world, &edits, mode, &backup_dir?)?;
                let grown = grown(&files, &before, &sizes(&files));
                // The saved files are read again, so what is shown is what
                // the game will load.
                let next = Session::read(Some(&g), &dir).with_context(|| {
                    format!(
                        "上書き保存しましたが、開き直せませんでした。バックアップ　{}",
                        archive.path().display()
                    )
                })?;
                Ok((archive, files, next, grown))
            },
            move |this, (archive, files, mut next, grown)| {
                if selected < next.world.pals.len() {
                    next.selected = selected;
                    next.player = player;
                }
                this.accept_world(next);
                this.notice = format!(
                    "{} ファイルを上書き保存しました\n保存前のバックアップ（{} ファイル）　{}{grown}",
                    files.len(),
                    archive.files().len(),
                    archive.path().display()
                );
            },
        );
    }

    /// Ctrl+Shift+S: the edited save as a new folder; the opened files stay.
    fn save_as(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.data else { return };
        if s.edits.is_empty() && !s.world.pending() {
            return;
        }
        if self.mode == Mode::Cheat
            && !confirm(
                "Extended mode で書き出します。通常の取得経路を確認できないスキルを含む可能性があります。続けますか？",
            )
        {
            return;
        }
        let account = s
            .edits
            .keys()
            .filter(|&&i| s.world.pals[i].location == Location::Global)
            .count();
        let global_pending = s
            .world
            .pending_files()
            .any(|p| p == Path::new("GlobalPalStorage.sav"));
        let level_pending = s
            .world
            .pending_files()
            .any(|p| p != Path::new("GlobalPalStorage.sav"));
        let has_options = s
            .world
            .pending_files()
            .any(|p| p == Path::new("UserOption.sav"));
        if has_options
            && !confirm(
                "共通設定の UserOption.sav には非公開の接続履歴も含まれます。共有しない場所へ別名保存しますか？",
            )
        {
            return;
        }
        let layout = if has_options {
            "共通設定を含む変更"
        } else if account == 0 && !global_pending {
            "ワールド一式"
        } else if account == s.edits.len() && !level_pending {
            "グローバルのみ"
        } else {
            "グローバルとワールド一式"
        };
        let Some(dir) = FileDialog::new()
            .set_title(pal_edit::i18n::text(
                "新規フォルダを作成する場所を選択（元のワールドの外）",
            ))
            .pick_folder()
        else {
            return;
        };
        let world = s.world.clone();
        let edits = s.edits.clone();
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let backup_dir = self.paths.backup_dir();
        self.run(
            cx,
            "元データを ZIP に退避し、検査後に別名保存しています…",
            move || {
                let dest = dir.join(format!(
                    "PalEdit-{}",
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
                ));
                let archive = g.export_with_backup(&world, &dest, &edits, mode, &backup_dir?)?;
                Ok((dest, archive))
            },
            move |this, (dest, archive)| {
                let s = this.data.as_mut().unwrap();
                s.written = s.edits.clone();
                s.committed = true;
                this.notice = format!(
                    "{layout}を別名保存しました　{}\n自動バックアップ（{} ファイル）　{}",
                    dest.display(),
                    archive.files().len(),
                    archive.path().display()
                );
                this.panel = Panel::Roster;
                // The opened save keeps its edits; the copy can be opened
                // at once to go on from it instead.
                if let Some(saved) = saved_entry(&dest)
                    && confirm(
                        "別名保存したセーブを開きますか？\n「いいえ」を選ぶと、元のセーブを開いたまま編集を続けます。",
                    )
                {
                    this.pending_world = Some(saved);
                }
            },
        );
    }
    fn select(&mut self, i: usize) {
        let s = self.data.as_mut().unwrap();
        if i != s.selected {
            self.detail_scroll = ScrollHandle::new();
        }
        s.selected = i;
        if let Some(player) = s.pal().player {
            s.player = player;
        }
        self.report = self
            .game
            .as_ref()
            .map(|g| g.audit(s.pal(), s.current()))
            .unwrap_or_else(|| Report {
                evidence: vec![],
                issues: vec!["本体を読み込むと取得経路を確認できます".into()],
            });
        self.panel = Panel::Roster;
        self.filter.clear();
    }
    fn change(&mut self, stats: Stats) {
        let s = self.data.as_mut().unwrap();
        if !s.world.may_edit(s.player, s.pal()) {
            return self
                .warn("この個体は読み取り専用です。所属と操作権限を確認してください".into());
        }
        let g = self.game.as_ref().unwrap();
        match g.validate_change(&s.world, s.selected, &stats, self.mode) {
            Err(e) => self.warn(e.to_string()),
            Ok(report) => {
                if stats == s.pal().stats && s.selected < s.world.original_count() {
                    s.edits.remove(&s.selected);
                } else {
                    s.edits.insert(s.selected, stats);
                }
                if report.issues.is_empty() {
                    s.issues.remove(&s.selected);
                } else {
                    s.issues.insert(s.selected, report.issues.clone());
                }
                self.report = report;
                self.warning = !self.report.issues.is_empty();
                self.notice = if self.warning {
                    "要確認の項目があります。「判定を見る」で取得経路を確認できます".into()
                } else {
                    "変更を反映しました。保存するまでファイルには書き込みません".into()
                };
                if matches!(self.panel, Panel::Picker(..)) {
                    self.panel = Panel::Roster;
                }
            }
        }
    }
    fn rename(&mut self) {
        if self.preset_rename.is_some() {
            return self.keep_preset_name();
        }
        if matches!(self.panel, Panel::Training(Page::Experience)) {
            if self.filter.composing() || self.busy {
                return;
            }
            match self.experience_input() {
                Ok(next) => {
                    let exp = next.exp;
                    self.change(next);
                    if self.data.as_ref().unwrap().current().exp == exp {
                        self.filter.clear();
                        self.panel = Panel::Training(Page::Basic);
                    }
                }
                Err(err) => self.warn(err.to_string()),
            }
            return;
        }
        if !matches!(self.panel, Panel::Training(Page::Rename))
            || self.filter.composing()
            || self.busy
        {
            return;
        }
        let mut stats = self.data.as_ref().unwrap().current().clone();
        stats.training.nickname = self.filter.text.trim().to_string();
        pal_edit::i18n::keep_one(&stats.training.nickname);
        let desired = stats.training.nickname.clone();
        self.change(stats);
        if self.data.as_ref().unwrap().current().training.nickname == desired {
            self.filter.clear();
            self.panel = Panel::Training(Page::Basic);
        }
    }
    fn experience_input(&self) -> Result<Stats> {
        let s = self.data.as_ref().context("個体を選択してください")?;
        let g = self.game.as_ref().context("本体を指定してください")?;
        let exp = self
            .filter
            .text
            .trim()
            .parse::<i64>()
            .context("累積経験値を半角の整数で入力してください")?;
        let next = g.at_experience(s.pal(), s.current(), exp, self.mode)?;
        g.validate_change(&s.world, s.selected, &next, self.mode)?;
        Ok(next)
    }
    fn choices(&mut self, field: Field, at: Option<usize>) {
        let s = self.data.as_ref().unwrap();
        let g = self.game.as_ref().unwrap();
        let list = g.skill_choices(s.pal(), s.current(), field.slot(), at, self.mode);
        self.filter.clear();
        self.skill_filter = None;
        self.panel = Panel::Picker(field, at, list);
    }
    fn choose_skill(&mut self, field: Field, at: Option<usize>, id: &str) {
        let (Some(s), Some(g)) = (&self.data, &self.game) else {
            return;
        };
        let choice = g.skill_choice(s.pal(), s.current(), field.slot(), at, id, self.mode);
        if !choice.valid {
            self.warn(choice.source);
            return;
        }
        let mut st = s.current().clone();
        if let Err(err) = g.apply_skill(&mut st, field.slot(), at, Some(&choice.id)) {
            return self.warn(err.to_string());
        }
        self.change(st);
    }
}

fn main() {
    let arg = |name: &str| {
        std::env::args_os()
            .skip_while(|s| s != name)
            .nth(1)
            .map(PathBuf::from)
    };
    let game = arg("--game");
    let world = arg("--world");
    gpui_platform::application().run(move |cx| {
        use std::borrow::Cow;
        let _ = cx.text_system().add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/Geist-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/Geist-SemiBold.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/GeistMono-Regular.ttf")),
        ]);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.), px(790.)),
                cx,
            ))),
            window_min_size: Some(size(px(1000.), px(600.))),
            ..Default::default()
        };
        let task = cx.open_window(options, move |window, cx| {
            window.set_window_title("Pal Edit");
            let entity = cx.new(|cx| {
                let mut view = Editor::new(window, cx);
                view.splash = Some(ui::Splash::new(!view.motion.moving()));
                view.pending_world = world.or_else(|| view.paths.startup.clone());
                if let Some(path) = game.or_else(|| view.paths.game_path()) {
                    view.load_game(path, cx);
                } else if let Some(path) = view.pending_world.take() {
                    view.load_world(path, cx);
                } else if let Err(err) = Preferences::load() {
                    view.warn(format!(
                        "設定を読み込めないため Standard mode で起動しました　{err}"
                    ));
                }
                view
            });
            let weak = entity.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                weak.upgrade().is_none_or(|e| {
                    let s = e.read(cx);
                    !s.busy && s.discard_ok()
                })
            });
            entity
        });
        task.detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
