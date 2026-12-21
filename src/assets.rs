//! Local game metadata and on-demand texture decoding. No asset export or mod loading.
#[path = "assets/art_cache.rs"]
mod art_cache;
#[path = "assets/atlas.rs"]
pub(crate) mod atlas;
#[path = "assets/datatable.rs"]
pub mod datatable;
pub mod exe;
#[path = "assets/icon_art.rs"]
pub mod icon_art;
#[path = "assets/kept.rs"]
pub mod kept;
#[path = "assets/package.rs"]
mod package;
#[path = "assets/pak.rs"]
mod pak;
#[path = "assets/places.rs"]
pub mod places;
pub use pak::{LANGUAGES, language, set_language};
#[path = "assets/pal_icons.rs"]
mod pal_icons;
#[path = "assets/partner_icons.rs"]
mod partner_icons;
#[path = "assets/portraits.rs"]
mod portraits;
#[path = "assets/reader.rs"]
mod reader;
#[path = "assets/reflect.rs"]
pub mod reflect;
#[path = "assets/shops.rs"]
pub mod shops;
#[path = "assets/skill_art.rs"]
mod skill_art;
#[path = "assets/tables.rs"]
mod tables;
#[path = "assets/traits.rs"]
mod traits;
#[path = "assets/ui_glyphs.rs"]
pub mod ui_glyphs;
#[path = "assets/uprops.rs"]
mod uprops;

pub use package::{
    BASELINE, Boss, BossLevel, BreedingItem, GameSettings, Montage, WorkRanks, baseline,
    baseline_int,
};
pub use pal_icons::PalIcon;
pub use skill_art::{Keys, NoneFlameArt, PrismArt, SkillArt, UpdateArt, WorldTreeArt};

use anyhow::{Context, Result};
use image::RgbaImage;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pak::Pak;
use portraits::Portraits;
use tables::{Names, Table};

/// A named character defined by the loaded game, with the original FName
/// spelling. A dialogue identity belongs to one specific human class.
#[derive(Clone, Debug)]
pub struct Character {
    pub id: String,
    pub npc: Option<String>,
    pub name: String,
    pub human: bool,
}

pub struct Assets {
    path: PathBuf,
    pak: Pak,
    version: String,
    names: Names,
    portraits: Portraits,
    pal_icons: BTreeMap<PalIcon, RgbaImage>,
    glyphs: BTreeMap<&'static str, RgbaImage>,
    art: art_cache::ArtCache,
    pub(crate) skill_palette: skill_art::SkillPalette,
    shops: std::sync::OnceLock<Result<shops::Catalog, String>>,
    reflection: std::sync::OnceLock<Result<reflect::Reflection, String>>,
    balance: std::sync::OnceLock<Result<GameSettings, String>>,
    /// Each species' partner skill icon: texture and diamond frame.
    partner_icons: std::sync::OnceLock<partner_icons::IconMap>,
    /// The decoded data tables while a start needs them, shared by the
    /// preparation, the acquisition routes and the guide.
    tables: std::sync::Mutex<Option<std::sync::Arc<crate::dex::dump::Kept>>>,
}

impl Assets {
    pub(crate) fn display_requests(&self) -> Result<(Vec<String>, Vec<u8>)> {
        let table = Table::package(&self.pak, "Pal/Content/Pal/DataAsset/NPC/DA_PalDisplay")?;
        Ok((table.names, table.data))
    }
    pub(crate) fn game_settings(&self) -> Result<(Vec<String>, Vec<u8>)> {
        let table = Table::package(
            &self.pak,
            "Pal/Content/Pal/Blueprint/System/BP_PalGameSetting",
        )?;
        Ok((table.names, table.data))
    }
    pub fn open(path: &Path) -> Result<Self> {
        Self::load(path, true)
    }

    /// The game's item rarity colours, common (0) to legendary (4), as
    /// sRGB: the inventory slot's rarity animation keys one colour per
    /// rarity, a second apart, on its first colour track.
    pub fn rarity_colors(&self) -> Option<[u32; 5]> {
        let table = Table::package(
            &self.pak,
            "Pal/Content/Pal/Blueprint/UI/Thumbnails/Item/WBP_PalInGameMenuItemSlotButton",
        )
        .ok()?;
        rarity_keys(&table.data)
    }

    /// Tables and names only, without the UI art: for reading another
    /// installation, such as a kept older version, without preparing and
    /// storing its pictures.
    pub fn open_tables(path: &Path) -> Result<Self> {
        Self::load(path, false)
    }

    /// The game version a PAK belongs to: from the kept copy of that game
    /// when there is one, else read from the game's config.
    pub fn version_of(path: &Path) -> Result<String> {
        if let Some((_, head)) = kept::find(path, &pak::language()) {
            return Ok(head.version);
        }
        Self::version_in(&Pak::open(path)?)
    }

    /// Whether files come from the copy kept when the game was prepared,
    /// not from the game itself.
    pub fn is_kept(&self) -> bool {
        self.pak.is_kept()
    }

    /// Keeps a copy of every game file read so far, with the results
    /// worked out from the game, so later starts need nothing from it.
    pub fn keep(&self) -> Result<PathBuf> {
        anyhow::ensure!(!self.is_kept(), "保存したゲームデータから読み込み中です");
        let mut results = BTreeMap::new();
        if let Ok(b) = self.balance() {
            results.insert("balance".to_owned(), serde_json::to_string(&b)?);
        }
        kept::write(
            &self.pak,
            &self.path,
            &self.version,
            &pak::language(),
            results,
        )
    }

    fn version_in(pak: &Pak) -> Result<String> {
        let config = pak.load("Pal/Config/DefaultGame.ini")?;
        Ok(std::str::from_utf8(&config)?
            .lines()
            .find_map(|line| line.strip_prefix("ProjectVersion="))
            .map(str::trim)
            .filter(|v| {
                !v.is_empty() && v.len() <= 64 && v.split('.').all(|n| n.parse::<u32>().is_ok())
            })
            .context("ゲームのバージョンを取得できません")?
            .to_owned())
    }

    /// Lets go of the prepared art (faces, icons, map spots) of the game
    /// build at `path`, so the next open makes it again.
    pub fn forget_art(path: &Path, version: &str) -> std::io::Result<()> {
        art_cache::ArtCache::forget(version, path)
    }

    fn load(path: &Path, art: bool) -> Result<Self> {
        // The copy kept for this very game build, when there is one: the
        // game itself is then only looked at for its size and time.
        // Its art and decoded tables must be kept too.
        let kept = art
            .then(|| kept::find(path, &pak::language()))
            .flatten()
            .filter(|(_, head)| {
                art_cache::ArtCache::open(&head.version, path).complete()
                    && crate::dex::dump::ready_at(path, &head.version)
            })
            .and_then(|(p, head)| Some((Pak::kept(&p).ok()?, head.version)));
        let (pak, version) = match kept {
            Some(found) => found,
            None => {
                let pak = Pak::open(path)?;
                let version = Self::version_in(&pak)?;
                (pak, version)
            }
        };
        let names = Names::load(&pak).context("本体 PAK の表示名テーブルを読めません")?;
        let portraits = Portraits::load(&pak).context("本体 PAK のアイコン表を読めません")?;
        // Reading tables only leaves the art out, and faces unprepared on
        // disk: they are made again in memory when asked for.
        let (art, skill_palette, pal_icons, glyphs) = if art {
            let art = art_cache::ArtCache::open(&version, path);
            let palette = skill_art::SkillPalette::load(&pak, &art);
            let icons = pal_icons::load(&pak, &art);
            let glyphs = ui_glyphs::load(&pak, &art);
            (art, palette, icons, glyphs)
        } else {
            (
                art_cache::ArtCache::none(),
                Default::default(),
                Default::default(),
                Default::default(),
            )
        };
        Ok(Self {
            shops: Default::default(),
            reflection: Default::default(),
            balance: Default::default(),
            partner_icons: Default::default(),
            tables: Default::default(),
            skill_palette,
            pal_icons,
            glyphs,
            path: path.to_owned(),
            pak,
            version,
            names,
            portraits,
            art,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    /// Read a table by stem (e.g. DT_PalMonsterParameter). Returns its FName
    /// pool and the complete uncompressed .uexp, including the package tag.
    pub fn table(&self, stem: &str) -> Result<(Vec<String>, Vec<u8>)> {
        let table = Table::load(&self.pak, stem)?;
        Ok((table.names, table.data))
    }

    /// Read quest class defaults referenced by the game's own data tables.
    /// This only decodes package bytes, never instantiates Blueprint objects.
    pub(crate) fn quest_package(&self, path: &str) -> Result<(Vec<String>, Vec<u8>)> {
        let sub = path
            .strip_prefix("/Game/Pal/Blueprint/")
            .filter(|s| allowed_package(s))
            .context("クエストの参照先を確認できません")?;
        let table = Table::package(&self.pak, &format!("Pal/Content/Pal/Blueprint/{sub}"))?;
        Ok((table.names, table.data))
    }

    /// Any package's FName pool and .uexp, for private checks only.
    #[doc(hidden)]
    pub fn package_for_qa(&self, path: &str) -> Result<(Vec<String>, Vec<u8>)> {
        let table = Table::package(&self.pak, path)?;
        Ok((table.names, table.data))
    }
    /// Any file's size and `len` bytes of it from `start`, read from the
    /// game's PAK, for private checks only.
    #[doc(hidden)]
    pub fn file_for_qa(&self, path: &str, start: u64, len: u64) -> Result<(u64, Vec<u8>)> {
        let size = self.pak.game_size(path)?;
        let len = len.min(size.saturating_sub(start));
        Ok((size, self.pak.load_range(path, start, len)?))
    }
    /// Paths in the PAK under `dir` ending in `suffix`, for private checks only.
    #[doc(hidden)]
    pub fn files_for_qa(&self, dir: &str, suffix: &str) -> Vec<String> {
        self.pak
            .files_in(dir, suffix)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    pub fn character(&self, id: &str, npc: Option<&str>) -> Option<String> {
        self.names.character(id, npc)
    }
    pub fn characters(&self) -> &[Character] {
        &self.names.catalog
    }

    /// Resolve an alternate Pal (including a boss) by its actual name key.
    pub fn species_id(&self, id: &str) -> Option<String> {
        self.names.species_id(id)
    }

    pub fn passive(&self, id: &str) -> Option<String> {
        self.names.skill(&format!("PASSIVE_{id}"))
    }

    pub(crate) fn skill_template(&self, id: &str, passive: bool) -> Option<&str> {
        self.names.description(id, passive)
    }

    pub fn action(&self, id: &str) -> Option<String> {
        let id = id.strip_prefix("EPalWazaID::").unwrap_or(id);
        self.names.skill(&format!("ACTION_SKILL_{id}"))
    }

    pub fn item(&self, id: &str) -> Option<String> {
        self.names.item(id)
    }

    /// A text table's rows by key, in the language game text is read in.
    pub fn texts(&self, stem: &str) -> Result<std::collections::HashMap<String, String>> {
        tables::labels(&self.pak, stem)
    }

    /// A Pal's face, prepared as the UI marks are: colour carried under
    /// the transparent texels, then upscaled to a 192-pixel master and
    /// sharpened. Made once per game build and kept with the other art.
    pub fn portrait(&self, id: &str, skin: Option<&str>) -> Result<RgbaImage> {
        let species = self.species_id(id);
        let mut error = None;
        for path in self.portraits.paths_for(id, skin, species.as_deref()) {
            if let Some(face) = self.face(path, &mut error) {
                return Ok(face);
            }
        }
        Err(error.unwrap_or_else(|| anyhow::anyhow!("顔画像がありません")))
    }

    /// One face texture, made once and kept with the other art by its path.
    fn face(&self, path: &str, error: &mut Option<anyhow::Error>) -> Option<RgbaImage> {
        self.art.image(&face_key(path), || {
            match portraits::texture(&self.pak, path) {
                Ok(raw) => Some(icon_art::master_at(raw, 192)),
                Err(e) => {
                    *error = Some(e);
                    None
                }
            }
        })
    }

    /// Prepares, on the first start with a game build, every face texture
    /// the game has (pals, skins, people, bosses) and keeps it with the
    /// other art, so pages later read them from disk instead of the PAK.
    /// Faces already on disk are skipped. Work is spread over the
    /// processor's cores. `progress` hears how many of the missing faces
    /// are done, and of how many.
    pub fn prepare_portraits(&self, progress: impl Fn(usize, usize) + Sync) {
        if !self.art.stores() {
            return;
        }
        // Faces kept by character in earlier versions of the editor.
        self.art.remove_prefixed("portrait-");
        let missing = self
            .portraits
            .paths()
            .into_iter()
            .filter(|p| !self.art.has(&face_key(p)))
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return;
        }
        progress(0, missing.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get().saturating_sub(1))
            .clamp(1, 8)
            .min(missing.len());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    use std::sync::atomic::Ordering::Relaxed;
                    while let Some(path) = missing.get(next.fetch_add(1, Relaxed)) {
                        // A texture that does not decode is not recorded.
                        let _ = self.face(path, &mut None);
                        progress(done.fetch_add(1, Relaxed) + 1, missing.len());
                    }
                });
            }
        });
    }

    /// Reads every package the save pages may ask for (quests, spawner
    /// rules, talk flows), so the kept copy holds them all.
    pub fn read_packages(&self) {
        const ROOT: &str = "pal/content/pal/blueprint/";
        let paths: Vec<String> = ["quest/", "spawner/spawnerrule/", "flowgraph/npctalkflow/"]
            .iter()
            .flat_map(|d| self.pak.files_in(&format!("{ROOT}{d}"), ".uasset"))
            .filter_map(|p| p.strip_suffix(".uasset"))
            .filter(|p| p.strip_prefix(ROOT).is_some_and(allowed_package))
            .map(str::to_owned)
            .collect();
        for p in paths {
            let _ = Table::package(&self.pak, &p);
        }
    }

    /// Prepares the icon of every item and building, so no page decodes
    /// one from the game later. `progress` hears (done, total).
    pub fn prepare_icons(&self, progress: impl Fn(usize, usize) + Sync) {
        let mut paths: Vec<String> = ["DT_ItemIconDataTable", "DT_BuildObjectIconDataTable"]
            .iter()
            .filter_map(|t| self.icon_paths(t).ok())
            .flat_map(|m| m.into_values())
            .chain(
                UI_ART
                    .iter()
                    .copied()
                    .chain(crate::save::atlas::lab::art_paths())
                    .map(|p| format!("Pal/Content/Pal/Texture/UI/{p}")),
            )
            .collect();
        paths.sort();
        paths.dedup();
        if !self.art.stores() || paths.is_empty() {
            return;
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get().saturating_sub(1))
            .clamp(1, 8);
        progress(0, paths.len());
        self.prepare_partner_badges();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    use std::sync::atomic::Ordering::Relaxed;
                    while let Some(p) = paths.get(next.fetch_add(1, Relaxed)) {
                        let _ = self.ui_art(p);
                        progress(done.fetch_add(1, Relaxed) + 1, paths.len());
                    }
                });
            }
        });
    }

    /// Notes that every image of this build is prepared: with the kept
    /// copy, later starts read nothing from the game.
    pub fn mark_art_complete(&self) {
        self.art.mark_complete();
    }

    /// Optional UI textures, prepared once per game build and kept under
    /// the editor's data folder (Art). An absent entry means the caller
    /// should use its text or symbol fallback.
    pub fn pal_icons(&self) -> &BTreeMap<PalIcon, RgbaImage> {
        &self.pal_icons
    }

    /// The game's UI symbols as white masks, by their path in
    /// `ui_glyphs::TEXTURES`.
    pub fn glyphs(&self) -> &BTreeMap<&'static str, RgbaImage> {
        &self.glyphs
    }
}

/// The menu textures pages draw by path (below `Texture/UI/`), prepared
/// with the item icons.
pub const UI_ART: [&str; 12] = [
    "Main_Menu/T_icon_tech_point_0",
    "Main_Menu/T_icon_tech_point_1",
    "Main_Menu/T_Icon_foodamount_on",
    "Main_Menu/T_Icon_foodamount_off",
    "Main_Menu/T_icon_unknown",
    "Arena/T_icon_arena_rank_00",
    "Arena/T_icon_arena_rank_01",
    "Arena/T_icon_arena_rank_02",
    "Arena/T_icon_arena_rank_03",
    "Arena/T_icon_arena_rank_04",
    "Arena/T_icon_arena_rank_05",
    "Arena/T_icon_arena_rank_06",
];

/// Whether pages may draw `path` (below `Texture/UI/`): prepared with
/// the item icons, so no page decodes it from the game later.
pub fn ui_art_listed(path: &str) -> bool {
    UI_ART.contains(&path) || crate::save::atlas::lab::art_paths().any(|p| p == path)
}

/// The technology point marks: the ordinary points', then the ancient.
pub const TECH_POINTS: [&str; 2] = [
    "Main_Menu/T_icon_tech_point_0",
    "Main_Menu/T_icon_tech_point_1",
];

/// The arena rank emblems, lowest rank first.
pub const ARENA_EMBLEMS: [&str; 7] = [
    "Arena/T_icon_arena_rank_00",
    "Arena/T_icon_arena_rank_01",
    "Arena/T_icon_arena_rank_02",
    "Arena/T_icon_arena_rank_03",
    "Arena/T_icon_arena_rank_04",
    "Arena/T_icon_arena_rank_05",
    "Arena/T_icon_arena_rank_06",
];

/// Whether a blueprint package (below `/Game/Pal/Blueprint/`) is one the
/// save pages may read: quests, spawner rules and the listed talk flows.
fn allowed_package(sub: &str) -> bool {
    const FLOWS: [&str; 12] = [
        "FlowGraph/NPCTalkFlow/Graph/FABP_GrassBoss01",
        "FlowGraph/NPCTalkFlow/Graph/FABP_U_Female_WorldTreePeople01",
        "FlowGraph/NPCTalkFlow/Graph/FABP_AmaterasuWolf_Dark_Quest_Friend_1",
        "FlowGraph/NPCTalkFlow/Graph/FABP_AmaterasuWolf_Dark_Quest_Friend_2",
        "FlowGraph/NPCTalkFlow/Graph/FABP_LomeWolf1_Bag",
        "FlowGraph/NPCTalkFlow/Graph/FABP_LomeWolf3_Police",
        "FlowGraph/NPCTalkFlow/Graph/FABP_Quest_StrongOldMan01",
        "FlowGraph/NPCTalkFlow/Graph/FABP_Quest_StrongOldMan02",
        "FlowGraph/NPCTalkFlow/Graph/FABP_Quest_StrongOldMan03",
        "FlowGraph/NPCTalkFlow/Graph/FABP_U_SurveyGirl01",
        "FlowGraph/NPCTalkFlow/Graph/FABP_U_SurveyGirl02",
        "FlowGraph/NPCTalkFlow/Graph/FABP_U_SurveyGirl03",
    ];
    let low = sub.to_ascii_lowercase();
    let starts = |p: &str| low.starts_with(&p.to_ascii_lowercase());
    (starts("Quest/")
        || starts("Spawner/SpawnerRule/BP_SpawnerRule_")
        || starts("FlowGraph/NPCTalkFlow/Graph/FABP_CommonPalDisplay_")
        || low.eq_ignore_ascii_case("FlowGraph/NPCTalkFlow/CustomNode/FNBP_CheckPalDisplay")
        || FLOWS.iter().any(|f| low.eq_ignore_ascii_case(f)))
        && sub
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_/".contains(&b))
}

/// Where a face is kept among the prepared art.
fn face_key(path: &str) -> String {
    let path = path.to_ascii_lowercase();
    let name = path
        .split_once("/palicon/")
        .map_or(path.as_str(), |(_, n)| n);
    format!("face-{}", art_cache::file_key(name))
}

/// The first three float channels keyed at the five rarity frames, one
/// every 3000 ticks: red, green and blue, linear, turned into sRGB.
fn rarity_keys(d: &[u8]) -> Option<[u32; 5]> {
    const TIMES: [i32; 5] = [0, 3000, 6000, 9000, 12000];
    const VALUE: usize = 28;
    let int = |at: usize| Some(i32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    let float = |at: usize| Some(f32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    let mut channels: Vec<[f32; 5]> = vec![];
    let mut at = 0;
    while channels.len() < 3 && at + 4 * 8 < d.len() {
        let keyed = int(at) == Some(5)
            && (0..5).all(|k| int(at + 4 + 4 * k) == Some(TIMES[k]))
            && int(at + 24) == Some(VALUE as i32)
            && int(at + 28) == Some(5);
        if !keyed {
            at += 1;
            continue;
        }
        let start = at + 32;
        let mut keys = [0f32; 5];
        for (k, v) in keys.iter_mut().enumerate() {
            *v = float(start + VALUE * k)?;
        }
        channels.push(keys);
        at = start + VALUE * 5;
    }
    if channels.len() < 3 || channels.iter().flatten().any(|v| !(0. ..=1.).contains(v)) {
        return None;
    }
    let srgb = |v: f32| {
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (s * 255.).round().clamp(0., 255.) as u32
    };
    Some(std::array::from_fn(|k| {
        (srgb(channels[0][k]) << 16) | (srgb(channels[1][k]) << 8) | srgb(channels[2][k])
    }))
}
