//! Admissibility is assessed from the candidate's whole skill set. Edits
//! unrelated to an existing anomaly can leave the original bytes intact.
#[path = "gate_acquire.rs"]
pub mod acquire;
#[path = "gate_copy.rs"]
mod copies;
#[path = "gate_growth.rs"]
mod growth;
#[path = "gate_skills.rs"]
mod skills;
#[path = "gate_stats.rs"]
mod stats;
pub use crate::breed::odds;
pub use crate::breed::{
    Birth, InheritanceIndex, MatchingParents, Origin, ParentPair, RouteStep, SkillPlan, SkillRoute,
};
use crate::{
    assets::Assets,
    breed::Breeding,
    learn::Learn,
    save::{Pal, Stats, World},
};
use anyhow::{Context, Result, ensure};
pub use copies::{CopyRequest, Variation};
pub use growth::{PAL_LEVEL_LIMIT, WORK_LABELS, gender_name};
pub use skills::{SkillChoice, SkillSlot, Tone};
pub(crate) use stats::scaled_stat;
pub use stats::{CRAFT_STAR, STAT_NAMES, StatPart, StatSheet};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub struct Game {
    pub assets: Assets,
    pub learn: Learn,
    pub(crate) recipes: Breeding,
    /// The game's balance settings; empty when they cannot be read.
    pub settings: crate::assets::GameSettings,
    /// Which forms an egg can hatch, and how.
    pub hatch: crate::dex::hatch::Hatch,
    /// Where each character is had in normal play, read on first use.
    acquire: std::sync::OnceLock<acquire::Acquire>,
    routes: skills::Routes,
    pub(crate) quests: crate::save::QuestCache,
    camp_caps: std::sync::OnceLock<Option<Vec<usize>>>,
    rarity: std::sync::OnceLock<Option<[u32; 5]>>,
    blueprints: std::sync::OnceLock<std::collections::HashMap<String, Made>>,
    /// Species whose partner skill the game lets the player turn off
    /// (`bIsFunnelPal_ForUI`), lowercase; read on first use.
    funnels: std::sync::OnceLock<std::collections::BTreeSet<String>>,
    /// DT_UI_Common_Text by lowercase key, read the first time asked.
    ui_texts: std::sync::OnceLock<std::collections::HashMap<String, String>>,
    /// Each item's weight (`DT_ItemDataTable` Weight) by lowercase id,
    /// read the first time asked.
    weights: std::sync::OnceLock<std::collections::HashMap<String, f64>>,
    /// The player experience table, read the first time asked.
    player_xp: std::sync::OnceLock<Vec<i64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Cheat,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Validation {
    Edit,
    Earned,
    Generation,
}

impl Validation {
    // Only the form's appearance in normal play is optional. The generated
    // starting skills and training must still pass their full checks.
    fn require_form_route(self, mode: Mode) -> bool {
        self != Self::Generation || mode != Mode::Cheat
    }
}

enum Acquisition {
    Ordinary(String),
    Fixed(&'static str),
    /// The route in words and as breeding steps.
    Inherited(String, Vec<RouteStep>),
}
/// How a lucky wild pal comes by its one extra move.
pub const LUCKY_MOVE: &str = "ラッキー個体の追加技（出現時に 1 つ）";

impl std::fmt::Display for Acquisition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ordinary(s) => f.write_str(s),
            Self::Fixed(reason) => f.write_str(reason),
            Self::Inherited(s, _) => write!(f, "配合 · {s}"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Issue indices with one unambiguous row in the current skill list.
    /// Aggregate constraints are deliberately left without a link.
    pub skill_rows: Vec<(usize, SkillSlot, usize)>,
    pub evidence: Vec<String>,
    pub issues: Vec<String>,
}

fn duplicates(ids: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    ids.iter().any(|v| !seen.insert(v.to_ascii_lowercase()))
}

fn matches_level(exp: &BTreeMap<u8, i64>, level: u8, value: i64) -> bool {
    (1..=limits::LEVEL).contains(&level)
        && exp.get(&level).is_some_and(|floor| value >= *floor)
        && (level == limits::LEVEL || exp.get(&(level + 1)).is_some_and(|next| value < *next))
}

fn includes(set: &[String], id: &str) -> bool {
    set.iter().any(|s| s.eq_ignore_ascii_case(id))
}

/// Keeps the first of each id, compared without case, in order.
fn first_of_each(ids: &mut Vec<String>) {
    let mut seen: Vec<String> = vec![];
    ids.retain(|id| {
        let new = !seen.iter().any(|x| x.eq_ignore_ascii_case(id));
        if new {
            seen.push(id.clone());
        }
        new
    });
}

fn excess_moves(ids: &mut Vec<String>, limit: usize) -> &[String] {
    first_of_each(ids);
    &ids[limit.min(ids.len())..]
}

// The quest egg and repeat quest yield a distinct companion row. The
// shared display name does not transfer its fixed passive to other forms.
const QUEST_FORM: &str = "boss_worldtreedragon_otomo";
const UNCONFIRMED_FORM: &str = "WorldTreeDragon";
const HOMEOSTASIS: &str = "WorldTreeDragon";

/// Restrict by character row, never by the translated name or current moves.
/// The passive has the same internal spelling as the non-companion character.
pub fn cheat_only(pal: &Pal) -> bool {
    pal.id.eq_ignore_ascii_case(UNCONFIRMED_FORM)
}

const MUTATION_BIRTH: &str = "突然変異で生まれた個体";

impl Acquisition {
    fn mutation_birth(&self) -> bool {
        matches!(self, Self::Ordinary(k) if k == MUTATION_BIRTH)
    }

    fn conditional(&self) -> bool {
        matches!(self, Self::Fixed(_) | Self::Inherited(..)) || self.mutation_birth()
    }
}

fn exceeds_birth_slots(born: &[&str], mut can_inherit: impl FnMut(&str) -> bool) -> bool {
    born.len() > 1 && born.iter().filter(|id| !can_inherit(id)).nth(1).is_some()
}

pub(crate) fn check_capture_level(id: &str, level: u8) -> Result<()> {
    ensure!(
        !id.eq_ignore_ascii_case("boss_kingwhale_otomo") || level >= 70,
        "グランジーラの仲間版は通常戦のLv.70 以上が必要です"
    );
    Ok(())
}

pub(crate) mod limits {
    pub const LEVEL: u8 = 80;
    pub const RANK: u8 = 5;
    pub const SOUL: u8 = 20;
    pub const IV: u8 = 100;
    pub const PASSIVES: usize = 4;
    pub const EQUIPPED: usize = 3;
    pub const LEARNED: usize = 4096;
}

pub const SUPPORTED_GAME: &str = crate::dex::facts::READ_FROM;

/// Earlier versions whose IDs, limits and rules are the same, so presets,
/// item sets and world rules saved with them still load.
const SAME_RULES: [&str; 1] = ["1.1.0.106683"];

/// Whether a file saved for game version `game` still applies.
pub fn accepts(game: &str) -> bool {
    game == SUPPORTED_GAME || SAME_RULES.contains(&game)
}

/// The hatch routes, from the character rows, the breeding recipes and
/// the mutation and boss-birth settings.
fn hatching(
    assets: &Assets,
    recipes: &Breeding,
    settings: &crate::assets::GameSettings,
) -> Result<crate::dex::hatch::Hatch> {
    use crate::dex::{Pairing, hatch::Hatch, mutation::Mutation, reference::MutationRules};
    let table = assets
        .data_table("DT_PalMonsterParameter")
        .context("パルの基礎データを読み取れません")?;
    let traits = crate::dex::traits_of(&table.rows);
    let pairs: Vec<Pairing> = recipes
        .recipes()
        .into_iter()
        .map(|(a, b, gender, special, child)| Pairing {
            a,
            b,
            gender,
            special,
            child,
        })
        .collect();
    let mut mutation = Mutation::new(&pairs, &traits);
    mutation.set_rules(MutationRules::from_settings(settings));
    let mut bred: Vec<&str> = pairs.iter().map(|p| p.child.as_str()).collect();
    bred.sort_unstable();
    bred.dedup();
    let cake = settings
        .breeding_items
        .iter()
        .map(|c| c.mutation)
        .fold(0., f64::max);
    let boost = if mutation.rules.rate <= 0. {
        assets
            .data_table("DT_PassiveSkill_Main")?
            .rows
            .iter()
            .flat_map(|(_, row)| {
                (1..=4).filter_map(move |n| {
                    let effect = row.get(&format!("EffectType{n}"))?.text()?;
                    if effect != "MutationRate" {
                        return None;
                    }
                    row.get(&format!("EffectValue{n}"))?.number()
                })
            })
            .fold(0., f64::max)
    } else {
        0.
    };
    Ok(Hatch::with_bonus(
        Hatch::forms(&table.rows),
        bred.into_iter(),
        &mutation,
        settings
            .get("Combi_BossPalRate")
            .unwrap_or(crate::dex::facts::BOSS_PAL_RATE),
        cake + boost,
    ))
}

/// What a blueprint item makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    /// An item, by its ID.
    Item(String),
    /// A building, by its map object ID.
    Build(String),
}

impl Game {
    /// Working Pals each base camp level allows, index 0 unused.
    pub fn camp_caps(&self) -> Option<&[usize]> {
        self.camp_caps
            .get_or_init(|| crate::save::camp_workers(self))
            .as_deref()
    }

    /// The item rarity colours, common to legendary, read on first use.
    pub fn rarity_colors(&self) -> Option<[u32; 5]> {
        *self.rarity.get_or_init(|| self.assets.rarity_colors())
    }

    /// What a blueprint item makes, by its lowercase ID, as the game's
    /// item icon shows it (its picture drawn over the blueprint's): the
    /// recipe the blueprint unlocks, or the building of the same name.
    pub fn blueprint_made(&self, id: &str) -> Option<&Made> {
        self.blueprints
            .get_or_init(|| {
                let mut out = std::collections::HashMap::new();
                if let Ok(t) = self.assets.data_table("DT_ItemRecipeDataTable") {
                    for (_, r) in &t.rows {
                        if let (Some(unlock), Some(product)) = (
                            r.get("UnlockItemID").and_then(|v| v.text()),
                            r.get("Product_Id").and_then(|v| v.text()),
                        ) && unlock.starts_with("Blueprint_")
                        {
                            out.insert(unlock.to_ascii_lowercase(), Made::Item(product.to_owned()));
                        }
                    }
                }
                // A building's blueprint is named after the building.
                if let Ok(builds) = self.assets.icon_paths("DT_BuildObjectIconDataTable")
                    && let Ok(items) = crate::save::item_ids(self)
                {
                    for id in items {
                        let low = id.to_ascii_lowercase();
                        if let Some(b) = low.strip_prefix("blueprint_")
                            && !out.contains_key(&low)
                            && builds.contains_key(b)
                        {
                            out.insert(low.clone(), Made::Build(id[10..].to_owned()));
                        }
                    }
                }
                out
            })
            .get(&id.to_ascii_lowercase())
    }

    pub fn open(path: &Path) -> Result<Self> {
        // Any version opens; the editor warns first when it is not the
        // supported one, and reports what fails to read.
        let retry = || {
            Assets::from_installation(path).and_then(Self::load).context(
            "ゲームデータを読み込めません。設定の「ゲームデータ」で「読み込み直す」を選んでください"
        )
        };
        let assets = match Assets::open(path) {
            Ok(a) => a,
            Err(_) if crate::assets::kept::find(path, &crate::assets::language()).is_some() => {
                return retry();
            }
            Err(e) => return Err(e),
        };
        let kept = assets.is_kept();
        match Self::load(assets) {
            Err(_) if kept => retry(),
            result => result,
        }
    }

    pub(crate) fn load(assets: Assets) -> Result<Self> {
        // The skill rules and the decoded tables are read side by side;
        // the hatch routes need the tables.
        let warm = assets.is_kept() || crate::dex::dump::ready(&assets);
        let (learn, recipes) = std::thread::scope(|s| {
            let tables = warm.then(|| s.spawn(|| drop(assets.kept_tables())));
            let learn = s.spawn(|| Learn::load(&assets));
            let recipes = Breeding::load(&assets);
            if let Some(t) = tables {
                let _ = t.join();
            }
            let learn = learn
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("技の表を読めません")));
            (learn, recipes)
        });
        let help = "ゲーム本体のバージョンを確認し、ゲームファイルの整合性を確認してから読み込み直してください";
        let (learn, recipes) = (learn.context(help)?, recipes.context(help)?);
        let settings = if assets.is_kept() {
            if let Some((_, why)) = assets
                .kept_tables()
                .failures
                .iter()
                .find(|(id, _)| id == "*")
            {
                anyhow::bail!("{why}");
            }
            assets.balance()?
        } else {
            assets.balance().unwrap_or_default()
        };
        let hatch = hatching(&assets, &recipes, &settings)?;
        Ok(Self {
            assets,
            learn,
            recipes,
            settings,
            hatch,
            acquire: Default::default(),
            routes: Default::default(),
            quests: Default::default(),
            camp_caps: Default::default(),
            rarity: Default::default(),
            blueprints: Default::default(),
            funnels: Default::default(),
            ui_texts: Default::default(),
            weights: Default::default(),
            player_xp: Default::default(),
        })
    }
    /// A player's total experience at the start of each level, from
    /// level 1 at index 1; empty when the table cannot be read.
    pub fn player_xp(&self) -> &[i64] {
        self.player_xp
            .get_or_init(|| crate::save::player_xp(self).unwrap_or_default())
    }
    /// An item's weight as the inventory counts it, or None when the
    /// item table does not list it.
    pub fn item_weight(&self, id: &str) -> Option<f64> {
        self.weights
            .get_or_init(|| {
                let Ok(t) = self.assets.data_table("DT_ItemDataTable") else {
                    return Default::default();
                };
                t.rows
                    .iter()
                    .filter_map(|(k, r)| {
                        let w = r.get("Weight")?.number()?;
                        Some((k.to_ascii_lowercase(), w))
                    })
                    .collect()
            })
            .get(&id.to_ascii_lowercase())
            .copied()
    }
    /// Whether the item table's weights could be read at all.
    pub fn item_weights_known(&self) -> bool {
        self.item_weight("");
        self.weights.get().is_some_and(|w| !w.is_empty())
    }
    /// Whether this is the game version Pal Edit was made for.
    pub fn supported(&self) -> bool {
        self.assets.version() == SUPPORTED_GAME
    }

    /// Where each character is had in normal play: the kept game tables,
    /// the map's placed people and the hatch routes.
    pub fn acquisition(&self) -> &acquire::Acquire {
        self.acquire.get_or_init(|| {
            let kept = self.assets.kept_tables();
            let spots = self.assets.map_spots().unwrap_or_default();
            let mut acquire = acquire::Acquire::build(&kept.tables, &self.hatch, &spots);
            for (npc, companion) in crate::save::join_characters(self) {
                acquire.add_pair(npc, companion);
            }
            acquire
        })
    }

    pub fn name(&self, id: &str, passive: bool) -> String {
        if passive {
            self.assets.passive(id)
        } else {
            self.assets.action(id)
        }
        .unwrap_or_else(|| id.trim_start_matches("EPalWazaID::").to_owned())
    }

    /// Exact base IDs only. A boss, encounter or companion row never
    /// becomes hatchable merely because it shares a species name.
    pub(crate) fn hatchable(&self, id: &str) -> bool {
        self.recipes.self_pair(&id.to_ascii_lowercase())
    }

    pub fn parents(&self, id: &str) -> Vec<ParentPair> {
        self.recipes.parents(&self.breeding_id(id))
    }

    /// All direct donors, including other individuals of the same species and sex.
    pub fn inheritance_index(
        &self,
        id: &str,
        world: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> InheritanceIndex {
        self.recipes
            .inheritance_index(self, &self.breeding_id(id), world, player, edits)
    }

    /// A plan ends with a new birth even when the target is already owned.
    /// An empty route means no verified chain for this particular final pair.
    pub fn breeding_plans(
        &self,
        id: &str,
        world: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Vec<(ParentPair, Vec<Birth>)> {
        self.recipes
            .plans(&self.breeding_id(id), self, world, player, edits)
    }

    pub(crate) fn owned_pair(
        &self,
        pair: &ParentPair,
        w: &World,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Option<(usize, usize)> {
        self.recipes.owned_pair(pair, self, w, player, edits)
    }

    pub(crate) fn breeding_id(&self, id: &str) -> String {
        if let Some(base) = id.to_ascii_lowercase().strip_prefix("boss_")
            && self
                .assets
                .species_id(id)
                .is_some_and(|v| v.eq_ignore_ascii_case(base))
            && !self.recipes.has(&id.to_ascii_lowercase())
        {
            return base.to_string();
        }
        id.to_ascii_lowercase()
    }
    pub fn has_parents(&self, p: &Pal) -> bool {
        self.recipes.has(&self.species(p))
    }

    fn species(&self, pal: &Pal) -> String {
        self.breeding_id(&pal.id)
    }

    pub fn native(&self, pal: &Pal) -> &[(u8, String)] {
        self.learn
            .levels
            .get(&pal.id.to_ascii_lowercase())
            .or_else(|| self.learn.levels.get(&self.species(pal)))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The moves met on the way from level `from` up to `to`: each is
    /// learned, and equipped while an equip slot is free, as the game does
    /// on a level up. Nothing changes going down.
    pub fn learn_up(&self, pal: &Pal, stats: &mut Stats, from: u8, to: u8) {
        for (lv, id) in self.native(pal) {
            if from < *lv
                && *lv <= to
                && self.learn.actions.contains(id)
                && !includes(&stats.learned, id)
                && !includes(&stats.equipped, id)
            {
                stats.learned.push(id.clone());
                if stats.equipped.len() < limits::EQUIPPED {
                    stats.equipped.push(id.clone());
                }
            }
        }
    }

    pub(crate) fn high_origin(&self, raw: &str, id: &str) -> Result<String, String> {
        self.high_source(raw, limits::LEVEL, id)
            .map(|a| a.to_string())
    }

    pub(crate) fn story_passive(&self, raw: &str, id: &str) -> Option<&'static str> {
        let fixed = |form: &str| self.learn.fixed.get(form).is_some_and(|v| includes(v, id));
        if raw == QUEST_FORM && id.eq_ignore_ascii_case(HOMEOSTASIS) && fixed(raw) {
            Some("ミッションのタマゴから孵化したゼロヴァースの固定パッシブ")
        } else if raw == "boss_kingwhale_otomo"
            && ["boss_kingwhale", "boss_kingwhale_2"]
                .into_iter()
                .all(fixed)
        {
            Some("捕獲したグランジーラの固定パッシブ")
        } else {
            None
        }
    }

    pub fn source(&self, pal: &Pal, level: u8, id: &str, passive: bool) -> Result<String, String> {
        self.acquire(pal, level, id, passive).map(|r| r.to_string())
    }
    fn acquire(
        &self,
        pal: &Pal,
        level: u8,
        id: &str,
        passive: bool,
    ) -> Result<Acquisition, String> {
        let l = &self.learn;
        let raw = pal.id.to_ascii_lowercase();
        if !passive && id.ends_with("_Ultra") {
            return self.high_source(&raw, level, id);
        }
        if passive && let Some(how) = self.story_passive(&raw, id) {
            return Ok(Acquisition::Fixed(how));
        }
        if passive && id.eq_ignore_ascii_case(HOMEOSTASIS) {
            return Err(if raw==QUEST_FORM {"本体の固定枠を確認できません"} else {"通常取得不可　孵化した仲間用ゼロヴァース専用です。抽選・手術台・配合からは取得できません"}.into());
        }
        if l.is_human(&raw) {
            return l
                .human_source(&raw, level, id, passive)
                .map(Acquisition::Ordinary);
        }
        let key = self.species(pal);
        let obtainable = self.acquisition().available(&raw, pal.npc.as_deref());
        let companion = acquire::STORY_FORMS.contains(&raw.as_str());
        if passive {
            if !l.passives.contains(id) {
                return Err("本体のパッシブ表にない ID".into());
            }
            // A lucky wild capture is a direct source. The same passive on
            // an ordinary offspring still needs a separate breeding route.
            if pal.rare && raw.strip_prefix("boss_") == Some(&key) && l.wild.contains(&key) {
                if l.rare_passives.contains(id) {
                    return Ok(Acquisition::Fixed("野生の希少個体"));
                }
                if l.fixed.get(&raw).is_some_and(|v| includes(v, id)) {
                    return Ok(Acquisition::Fixed("希少個体の種族固定パッシブ"));
                }
            }
            // A surgery option never consumes a mutation-only birth slot.
            if obtainable && l.surgery.contains(id) {
                return Ok(Acquisition::Ordinary("手術台".into()));
            }
            if l.mutation_passives.contains(id) && !pal.rare && self.hatch.mutation_born(&raw) {
                return Ok(Acquisition::Ordinary(MUTATION_BIRTH.into()));
            }
            if obtainable && !companion && l.random_passives.contains(id) {
                return Ok(Acquisition::Ordinary("通常抽選".into()));
            }
            if l.blocked_passives.contains(id) {
                return Err("継承不可".into());
            }
            if let Some(route) = self.inheritance(&key, id, true) {
                return Ok(Acquisition::Inherited(route.0, route.1));
            }
            if l.fixed.get(&raw).is_some_and(|v| includes(v, id)) {
                return Ok(Acquisition::Fixed("固定個体のみ"));
            }
            return Err("取得経路を確認できません".into());
        }
        if !l.actions.contains(id) {
            return Err("本体の有効技にない ID".into());
        }
        let native = self
            .native(pal)
            .iter()
            .find(|(_, s)| s == id)
            .map(|(lv, _)| *lv);
        if let Some(lv) = native
            && lv <= level
        {
            return Ok(Acquisition::Ordinary(format!("Lv.{lv} で習得")));
        }
        if obtainable && l.boss_fruits.contains(id) {
            return Ok(Acquisition::Ordinary(
                "技の実 · 世界樹の塔のクリア報酬".into(),
            ));
        }
        if obtainable && l.farm_fruits.contains(id) {
            return Ok(Acquisition::Ordinary(
                "技の実 · 同じ属性の実を植えたスキルの実農園".into(),
            ));
        }
        if obtainable && l.obtainable_fruits.contains(id) {
            return Ok(Acquisition::Ordinary("技の実".into()));
        }
        // A lucky wild pal appears with one move drawn from its form's row
        // of DT_WazaMasterTamago (UPalWazaDatabase::GetMasterableWaza_Tamago).
        if pal.rare
            && raw.strip_prefix("boss_") == Some(&key)
            && l.wild.contains(&key)
            && l.eggs.get(&raw).is_some_and(|v| v.contains(id))
        {
            return Ok(Acquisition::Fixed(LUCKY_MOVE));
        }
        if id == "EPalWazaID::Human_Punch" {
            return Err("人間の初期技です。この種の習得表に該当せず、継承もできません".into());
        }
        if l.blocked.contains(id) {
            return Err(native
                .map(|lv| format!("Lv.{lv} が必要・継承不可"))
                .unwrap_or_else(|| "対象種の習得表にない継承不可技".into()));
        }
        if let Some(route) = self.inheritance(&key, id, false) {
            return Ok(Acquisition::Inherited(route.0, route.1));
        }
        if l.eggs.get(&raw).is_some_and(|v| v.contains(id)) {
            return Err(
                "ラッキー個体として出現したときにだけ付く技です。ラッキー個体ではないため付きません"
                    .into(),
            );
        }
        Err("親から到達できる経路が未確認".into())
    }

    pub(crate) fn conditional_source(&self, p: &Pal, s: &Stats) -> bool {
        self.source_set(p, s)
            .any(|a| a.is_ok_and(|source| source.conditional()))
    }
    pub(crate) fn unresolved_source(&self, p: &Pal, s: &Stats) -> bool {
        self.source_set(p, s).any(|a| a.is_err())
    }
    fn source_set<'a>(
        &'a self,
        p: &'a Pal,
        s: &'a Stats,
    ) -> impl Iterator<Item = Result<Acquisition, String>> + 'a {
        s.passives
            .iter()
            .map(|v| (v, true))
            .chain(s.learned.iter().chain(&s.equipped).map(|v| (v, false)))
            .map(move |(id, passive)| self.acquire(p, s.level.unwrap_or(1), id, passive))
    }
    pub fn audit(&self, pal: &Pal, s: &Stats) -> Report {
        let mut report = self.assessment(pal, s, true).0.with_progress(&s.training);
        self.note_experience(s, &mut report);
        report
    }

    // Legacy progress is carried through unchanged. Only edits to level
    // or XP require a fresh value in the current table.
    fn note_experience(&self, s: &Stats, out: &mut Report) {
        if !matches_level(&self.learn.exp, s.level.unwrap_or(1), s.exp.unwrap_or(0)) {
            out.issues.push(
                "レベルと累計経験値が一致しません。複製・取り込みでは元の値を維持します".into(),
            );
        }
    }

    fn assessment(
        &self,
        pal: &Pal,
        s: &Stats,
        require_form_route: bool,
    ) -> (Report, Option<String>) {
        let mut out = Report::default();
        if require_form_route && cheat_only(pal) {
            out.issues.push("個体の形態　孵化した仲間用（BOSS_WorldTreeDragon_otomo）と異なる ID です。入手経路が不明なため、編集は Extended mode 限定です".into());
        } else if require_form_route && !self.acquisition().available(&pal.id, pal.npc.as_deref()) {
            out.issues.push(
                "この形態の入手経路を確認できません。スキルの一括解消では形態は変わりません".into(),
            );
        }
        if let Err(reason) = check_capture_level(&pal.id, s.level.unwrap_or(1)) {
            out.issues.push(reason.to_string());
        }
        self.audit_training(pal, &s.training, &mut out);
        if [&s.passives, &s.learned, &s.equipped]
            .iter()
            .any(|ids| duplicates(ids))
        {
            out.issues.push("同じスキルを重複して指定できません".into());
        }
        let mut lucky_moves = 0;
        let mut acts = vec![];
        let mut born = vec![];
        let mut fixed = pal.rare;
        let mut inherited = false;
        let mut seen = BTreeSet::new();
        for (slot, ids) in [
            (SkillSlot::Passive, &s.passives),
            (SkillSlot::Learned, &s.learned),
            (SkillSlot::Equipped, &s.equipped),
        ] {
            let passive = slot == SkillSlot::Passive;
            for (index, id) in ids.iter().enumerate() {
                if !seen.insert((passive, id)) {
                    continue;
                }
                let name = self.name(id, passive);
                match self.acquire(pal, s.level.unwrap_or(1), id, passive) {
                    Ok(path) => {
                        if passive && path.mutation_birth() {
                            born.push(id.as_str());
                        }
                        fixed |= matches!(path, Acquisition::Fixed(_));
                        if matches!(path, Acquisition::Fixed(LUCKY_MOVE)) {
                            lucky_moves += 1;
                        }
                        if matches!(path, Acquisition::Inherited(..)) {
                            inherited = true;
                            if !passive {
                                acts.push(name.clone())
                            }
                        }
                        out.evidence
                            .push(format!("{name}　{}", crate::i18n::text(&path.to_string())));
                    }
                    Err(reason) => {
                        let target = if slot == SkillSlot::Learned
                            && let Some(j) = s.equipped.iter().position(|v| v == id)
                        {
                            (SkillSlot::Equipped, j)
                        } else {
                            (slot, index)
                        };
                        out.skill_rows.push((out.issues.len(), target.0, target.1));
                        out.issues
                            .push(format!("{name}　{}", crate::i18n::text(&reason)));
                    }
                }
            }
        }
        let constraints = out.issues.len();
        // A mutation gives one of its passives at birth; any more must come
        // from a parent.
        let key = self.species(pal);
        if exceeds_birth_slots(&born, |id| self.inheritance(&key, id, true).is_some()) {
            out.issues.push(
                "突然変異でだけ付くパッシブは、生まれたときに 1 つだけです。2 つ目からは親から受け継ぐ経路が必要です"
                    .into(),
            );
        }
        if lucky_moves > 1 {
            out.issues
                .push("ラッキー個体の出現時にだけ付く追加技は 1 つまでです".into());
        }
        if let Err(reason) = self.high_set(s) {
            out.issues.push(reason.into());
        }
        // Each path produces a carrier of the target species. Combine carriers
        // by repeated same-species births, at most three transmitted moves
        // per branch. Stack the inherited passives on the first branch (<=4).
        // A final ordinary birth transmits one move; special cake combines both
        // equipped sets. No foreign parents can be used for the final merge.
        if fixed && inherited {
            out.issues
                .push("固定個体と配合限定の組み合わせは未確認です".into());
        }
        let limit = if self.learn.special_cake { 6 } else { 1 };
        if acts.len() > limit {
            out.issues.push(format!(
                "配合限定の技が {} 個あります。親から継承できるのは最大 {} 個です",
                acts.len(),
                limit
            ));
        } else if acts.len() > 1 {
            let (left, right) = acts.split_at(acts.len().div_ceil(2));
            let sides = format!("親A  {} ／ 親B  {}", left.join("・"), right.join("・"));
            out.evidence
                .insert(0, format!("同種配合＋スペシャルケーキ　{sides}"));
        }
        let conflict = out.issues.get(constraints).cloned();
        if s.passives.len() > limits::PASSIVES || s.equipped.len() > limits::EQUIPPED {
            out.issues.push("スキルの枠数を超えています".into());
        }
        (out, conflict)
    }

    /// A way to clear a flagged pal: its stats without the skills whose
    /// way of being obtained is not confirmed, keeping as many inherited
    /// moves as a parent can pass on, within the slot limits. Returns the
    /// stats and the names of what it took away; the caller validates the
    /// result, which may still have issues this cannot settle (training,
    /// ranks and the like).
    pub fn repair(&self, pal: &Pal, s: &Stats) -> (Stats, Vec<String>) {
        let mut out = s.clone();
        let mut removed = vec![];
        let level = s.level.unwrap_or(1);
        let mut inherited = vec![];
        let mut lucky = None;
        let mut fixed = pal.rare;
        for passive in [true, false] {
            let lists: Vec<&mut Vec<String>> = if passive {
                vec![&mut out.passives]
            } else {
                vec![&mut out.equipped, &mut out.learned]
            };
            for list in lists {
                let mut kept = BTreeSet::new();
                list.retain(|id| {
                    if kept.insert(id.to_ascii_lowercase()) {
                        true
                    } else {
                        removed.push(self.name(id, passive));
                        false
                    }
                });
                list.retain(|id| match self.acquire(pal, level, id, passive) {
                    Ok(Acquisition::Fixed(LUCKY_MOVE)) => {
                        if lucky.get_or_insert_with(|| id.clone()) == id {
                            true
                        } else {
                            removed.push(self.name(id, false));
                            false
                        }
                    }
                    Ok(path) => {
                        fixed |= matches!(path, Acquisition::Fixed(_));
                        if !passive && matches!(path, Acquisition::Inherited(..)) {
                            inherited.push(id.clone());
                        }
                        true
                    }
                    Err(_) => {
                        removed.push(self.name(id, passive));
                        false
                    }
                });
            }
        }
        // Inherited moves beyond what the parents can pass on, or any next
        // to a fixed individual's, go; the first ones are kept.
        if fixed {
            out.passives.retain(|id| {
                if matches!(
                    self.acquire(pal, level, id, true),
                    Ok(Acquisition::Inherited(..))
                ) {
                    removed.push(self.name(id, true));
                    return false;
                }
                true
            });
        }
        let limit = if fixed {
            0
        } else if self.learn.special_cake {
            6
        } else {
            1
        };
        // One entry per move, in first-seen order: a move both equipped
        // and learned counts once.
        for id in excess_moves(&mut inherited, limit) {
            removed.push(self.name(id, false));
            out.equipped.retain(|x| !x.eq_ignore_ascii_case(id));
            out.learned.retain(|x| !x.eq_ignore_ascii_case(id));
        }
        if self.high_set(&out).is_err() {
            for id in &self.learn.high_moves {
                if includes(&out.learned, id) || includes(&out.equipped, id) {
                    removed.push(self.name(id, false));
                }
                out.equipped.retain(|x| !x.eq_ignore_ascii_case(id));
                out.learned.retain(|x| !x.eq_ignore_ascii_case(id));
            }
        }
        for (list, max, passive) in [
            (&mut out.passives, limits::PASSIVES, true),
            (&mut out.equipped, limits::EQUIPPED, false),
        ] {
            while list.len() > max {
                let id = list.pop().unwrap();
                removed.push(self.name(&id, passive));
            }
        }
        removed.dedup();
        (out, removed)
    }

    pub fn validate(&self, pal: &Pal, s: &Stats, mode: Mode) -> Result<Report> {
        self.validate_stats(pal, s, mode, Validation::Edit)
    }

    pub(crate) fn validate_generation(&self, pal: &Pal, mode: Mode) -> Result<Report> {
        self.validate_stats(pal, &pal.stats, mode, Validation::Generation)
    }

    /// Translate cumulative experience using the installed curve. Crossing a
    /// threshold teaches the native moves met on the way, equipping them
    /// while a slot is free (see [`Game::learn_up`]).
    pub fn at_experience(&self, pal: &Pal, current: &Stats, exp: i64, mode: Mode) -> Result<Stats> {
        let mut target = None;
        let mut previous = None;
        for lv in 1..=limits::LEVEL {
            let &threshold = self
                .learn
                .exp
                .get(&lv)
                .context("経験値表を確認できません")?;
            ensure!(
                previous.is_none_or(|v| threshold > v),
                "経験値表の順序を確認できません"
            );
            previous = Some(threshold);
            if exp >= threshold {
                target = Some(lv);
            }
        }
        let max = previous.context("経験値表がありません")?;
        ensure!(exp <= max, "累積経験値の上限は {max} です");
        let level = target.context("累積経験値が範囲外です")?;
        let mut next = current.clone();
        next.level = Some(level);
        next.exp = Some(exp);
        self.learn_up(pal, &mut next, current.level.unwrap_or(1), level);
        self.validate(pal, &next, mode)?;
        Ok(next)
    }

    /// An earned reward may leave progress toward the next level.
    pub(crate) fn validate_growth(&self, pal: &Pal, s: &Stats) -> Result<Report> {
        self.validate_stats(pal, s, Mode::Normal, Validation::Earned)
    }

    fn validate_stats(
        &self,
        pal: &Pal,
        s: &Stats,
        mode: Mode,
        validation: Validation,
    ) -> Result<Report> {
        ensure!(pal.editable, "この個体は読み取り専用です");
        let old = &pal.stats;
        ensure!(
            mode == Mode::Cheat || !cheat_only(pal) || s == old,
            "仲間用とは異なるゼロヴァースです。編集には Extended mode が必要です"
        );
        self.validate_training(pal, &s.training, mode)?;
        for (a, b) in old.iv.iter().zip(s.iv) {
            ensure!(
                *a == b || b.is_some_and(|v| v <= limits::IV),
                "個体値の範囲は 0〜100 です"
            );
        }
        if s.level != old.level || s.exp != old.exp {
            let level = s
                .level
                .filter(|n| (1..=limits::LEVEL).contains(n))
                .context("レベルの範囲は 1〜80 です")?;
            if level < old.level.unwrap_or(1) {
                check_capture_level(&pal.id, level)?;
            }
            let floor = *self
                .learn
                .exp
                .get(&level)
                .context("レベルの経験値がありません")?;
            let valid = if level < limits::LEVEL {
                let next = *self
                    .learn
                    .exp
                    .get(&(level + 1))
                    .context("次のレベルの経験値がありません")?;
                s.exp.is_some_and(|n| {
                    (floor..next).contains(&n)
                        && (validation != Validation::Earned || n >= old.exp.unwrap_or(0))
                })
            } else {
                s.exp == Some(floor)
            };
            ensure!(valid, "レベルと経験値が一致しません");
        }
        let mut added = false;
        let mut new_lineage = false;
        for (before, after, allowed, max, passive) in [
            (
                &old.passives,
                &s.passives,
                &self.learn.passives,
                limits::PASSIVES,
                true,
            ),
            (
                &old.learned,
                &s.learned,
                &self.learn.actions,
                limits::LEARNED,
                false,
            ),
            (
                &old.equipped,
                &s.equipped,
                &self.learn.actions,
                limits::EQUIPPED,
                false,
            ),
        ] {
            if before == after {
                continue;
            }
            ensure!(
                after.len() <= max,
                "空き枠がありません。先に外すか交換してください"
            );
            let mut seen = BTreeSet::new();
            for id in after {
                ensure!(
                    seen.insert(id.to_ascii_lowercase()),
                    "同じスキルを重複して指定できません"
                );
                if !before.contains(id) {
                    ensure!(
                        allowed.contains(id),
                        "この ID は本体の有効な候補にありません"
                    );
                    added = true;
                    if mode == Mode::Cheat {
                        // Cheat mode preserves anomalous existing values, but
                        // a new selection still needs a positive source.
                        let path = self
                            .acquire(pal, s.level.unwrap_or(1), id, passive)
                            .map_err(|reason| {
                                anyhow::anyhow!("{}　{reason}", self.name(id, passive))
                            })?;
                        new_lineage |= path.conditional();
                    }
                }
            }
        }
        for id in &s.equipped {
            ensure!(s.permits_equipped(old, id), "未習得の技は装備できません");
        }
        // Imports can remove only part of a capture set, unlike the picker.
        // A legacy incomplete set may be left untouched or removed as a unit.
        if let Err(reason) = self.high_set(s) {
            for id in &self.learn.high_moves {
                ensure!(
                    includes(&old.learned, id) == includes(&s.learned, id)
                        && includes(&old.equipped, id) == includes(&s.equipped, id),
                    "{reason}"
                );
            }
        }
        // Lowering a level may turn a native move into an inherited one or
        // remove its last possible route even when no skill ID changed.
        if s.level.unwrap_or(1) < old.level.unwrap_or(1) {
            for id in s.learned.iter().chain(&s.equipped) {
                if self.acquire(pal, old.level.unwrap_or(1), id, false).is_ok() {
                    self.acquire(pal, s.level.unwrap_or(1), id, false)
                        .map_err(|reason| {
                            anyhow::anyhow!(
                                "{}　{reason}。先に装備と習得技から外すか、レベルを戻してください",
                                self.name(id, false)
                            )
                        })?;
                }
            }
            new_lineage = true;
        }
        let (report, conflict) = self.assessment(pal, s, validation.require_form_route(mode));
        if new_lineage && let Some(reason) = conflict {
            anyhow::bail!(reason);
        }
        if mode == Mode::Normal && (added || s.level != old.level) && !report.issues.is_empty() {
            anyhow::bail!("Standard mode で保留　{}", report.issues.join(" ／ "));
        }
        Ok(report.with_progress(&s.training))
    }

    fn validate_export(
        &self,
        world: &World,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
    ) -> Result<()> {
        ensure!(!edits.is_empty() || world.pending(), "変更がありません");
        crate::save::check_running()?;
        for (&index, s) in edits {
            self.validate_change(world, index, s, mode)?;
        }
        Ok(())
    }

    pub fn export_with_backup(
        &self,
        world: &World,
        dest: &Path,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
        backups: &Path,
    ) -> Result<crate::save::backup::Archive> {
        self.validate_export(world, edits, mode)?;
        ensure!(!dest.try_exists()?, "出力先が既に存在します");
        world.check_backup_parent(dest.parent().context("出力先が不正です")?)?;
        let archive = world
            .backup(backups)
            .context("自動バックアップを作成できないため、別名保存を中止しました")?;
        world
            .export(dest, edits, &self.hp_caps(world, edits))
            .with_context(|| {
                format!(
                    "別名保存に失敗しました。元データのバックアップ　{}",
                    archive.path().display()
                )
            })?;
        Ok(archive)
    }

    /// Keep a backup of the opened files, then write the edits over them.
    pub fn overwrite_with_backup(
        &self,
        world: &World,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
        backups: &Path,
    ) -> Result<(crate::save::backup::Archive, Vec<std::path::PathBuf>)> {
        self.save_with_progress(world, edits, mode, backups, |_| {})
    }
    /// Reports only phase boundaries actually reached by the worker.
    pub fn save_with_progress(
        &self,
        world: &World,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
        backups: &Path,
        progress: impl Fn(SavePhase),
    ) -> Result<(crate::save::backup::Archive, Vec<std::path::PathBuf>)> {
        self.validate_export(world, edits, mode)?;
        progress(SavePhase::Backup);
        let mut archive = world
            .backup(backups)
            .context("自動バックアップを作成できないため、上書き保存を中止しました")?;
        let caps = self.hp_caps(world, edits);
        progress(SavePhase::Write);
        let (files, marker) = world
            .overwrite(edits, &caps, archive.path())
            .with_context(|| {
                format!(
                    "上書き保存に失敗しました。保存前のバックアップ　{}",
                    archive.path().display()
                )
            })?;
        archive.retained_marker = marker;
        Ok((archive, files))
    }

    /// Create a self-contained workspace snapshot without touching the open save.
    pub fn export_draft(
        &self,
        world: &World,
        dest: &Path,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
    ) -> Result<()> {
        self.validate_export(world, edits, mode)?;
        world.export_draft(dest, edits, &self.hp_caps(world, edits))
    }

    /// For offline verification of disposable fixtures only. This skips
    /// backup creation. Use export_with_backup for user-facing exports.
    #[doc(hidden)]
    pub fn export(
        &self,
        world: &World,
        dest: &Path,
        edits: &BTreeMap<usize, Stats>,
        mode: Mode,
    ) -> Result<()> {
        self.validate_export(world, edits, mode)?;
        world.export(dest, edits, &self.hp_caps(world, edits))
    }

    /// A copied Pal starts with the source's current HP. Only reduce it
    /// when the source's saved HP agrees with the model and the cap fell.
    pub(crate) fn limit_copy_hp(&self, source: &Pal, copy: &mut Pal) {
        if let Some(limit) = self.lowered_cap(source, copy) {
            copy.vitals.hp = Some(limit);
        }
    }

    fn lowered_cap(&self, source: &Pal, after: &Pal) -> Option<i64> {
        let hp = source.vitals.hp?;
        let before = self.estimated_hp(source)?;
        let max = self.estimated_hp(after)?;
        reduced_hp(hp, before, max)
    }

    /// Max HP after each edit that lowers it (level, talent, stars, souls,
    /// awakening, passives), so the saved current HP is never above it.
    pub(crate) fn hp_caps(
        &self,
        world: &World,
        edits: &BTreeMap<usize, Stats>,
    ) -> crate::save::HpCaps {
        let mut caps = crate::save::HpCaps::new();
        for (&i, stats) in edits {
            let Some(pal) = world.pals.get(i) else {
                continue;
            };
            let mut after = pal.clone();
            after.stats = stats.clone();
            if let Some(max) = self.lowered_cap(pal, &after) {
                caps.insert(i, max);
            }
        }
        caps
    }
}

fn reduced_hp(hp: i64, before: i64, after: i64) -> Option<i64> {
    (hp <= before && hp > after).then_some(after)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_lower_cap_only_reduces_known_overflow() {
        assert_eq!(super::reduced_hp(100_000, 100_000, 85_000), Some(85_000));
        assert_eq!(super::reduced_hp(75_000, 100_000, 85_000), None);
        assert_eq!(super::reduced_hp(105_000, 100_000, 85_000), None);
        assert_eq!(super::reduced_hp(100_000, 100_000, 110_000), None);
    }

    use super::*;

    #[test]
    fn mutation_birth_is_a_lineage_constraint_even_in_extended_mode() {
        assert!(Acquisition::Ordinary(MUTATION_BIRTH.into()).conditional());
        assert!(!Acquisition::Ordinary("手術台".into()).conditional());
        assert!(!exceeds_birth_slots(&["A"], |_| false));
        assert!(exceeds_birth_slots(&["A", "B"], |_| false));
        assert!(!exceeds_birth_slots(&["A", "B"], |id| id == "B"));
        assert!(exceeds_birth_slots(&["A", "B", "C"], |id| id == "B"));
    }

    #[test]
    fn only_extended_generation_may_skip_the_form_route() {
        for context in [Validation::Edit, Validation::Earned, Validation::Generation] {
            assert!(context.require_form_route(Mode::Normal));
            assert_eq!(
                context.require_form_route(Mode::Cheat),
                context != Validation::Generation
            );
        }
    }

    #[test]
    fn companion_capture_floor_does_not_depend_on_having_high_moves() {
        assert!(check_capture_level("BOSS_KingWhale_otomo", 69).is_err());
        assert!(check_capture_level("boss_kingwhale_otomo", 70).is_ok());
        assert!(check_capture_level("BOSS_WorldTreeDragon_otomo", 1).is_ok());
    }

    #[test]
    fn files_of_versions_with_the_same_rules_load() {
        assert!(accepts(SUPPORTED_GAME) && accepts("1.1.0.106683"));
        assert!(!accepts("1.0.0.100000") && !accepts(""));
    }

    #[test]
    fn overflow_removes_only_the_seventh_distinct_move() {
        let mut moves = ["A", "B", "C", "a", "B", "c", "D", "E", "F", "G"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(excess_moves(&mut moves, 6), ["G"]);
    }

    #[test]
    fn a_move_equipped_and_learned_counts_once() {
        let mut ids: Vec<String> = ["Fire_Ball", "Ice_Missile", "fire_ball", "Thunder"]
            .map(str::to_owned)
            .into();
        first_of_each(&mut ids);
        assert_eq!(ids, ["Fire_Ball", "Ice_Missile", "Thunder"]);
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    #[test]
    fn existing_progress_has_a_floor_but_no_ceiling_at_the_cap() {
        let table = BTreeMap::from([(1, 0), (2, 10), (limits::LEVEL, 500)]);
        assert!(matches_level(&table, 1, 0));
        assert!(matches_level(&table, 1, 9));
        for value in [-1, 10, 500] {
            assert!(!matches_level(&table, 1, value));
        }
        assert!(!matches_level(&table, limits::LEVEL, 499));
        assert!(matches_level(&table, limits::LEVEL, 501));
        assert!(!matches_level(&table, 255, 501));
        assert!(duplicates(&["Move".into(), "move".into()]));
        assert!(!duplicates(&["Move".into(), "Other".into()]));
    }
}

#[derive(Clone, Copy)]
pub enum SavePhase {
    Check,
    Backup,
    Write,
    Reload,
}
