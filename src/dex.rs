//! Read-only game guide built from the local installation: every DataTable
//! in the base PAK decoded with the executable's reflected layouts, plus
//! curated pages for Pals, items, skills, technologies and buildings.
//! Nothing here is used to authorize save edits.
use crate::assets::{
    Assets,
    datatable::{DataTable, Value},
};
use crate::gate::Game;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::PathBuf;

#[path = "dex_calc.rs"]
pub mod calc;
#[path = "dex_dump.rs"]
pub mod dump;
#[path = "dex_facts.rs"]
pub mod facts;
#[path = "dex_hatch.rs"]
pub mod hatch;
#[path = "dex_mutation.rs"]
pub mod mutation;
#[path = "dex_reference.rs"]
pub mod reference;
#[path = "dex_sources.rs"]
mod sources;
#[path = "dex_topics.rs"]
mod topics;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cat {
    Pal,
    Other,
    Item,
    Active,
    Passive,
    Tech,
    Research,
    Build,
    Topic,
}

impl Cat {
    pub const ALL: [Cat; 9] = [
        Cat::Pal,
        Cat::Item,
        Cat::Active,
        Cat::Passive,
        Cat::Tech,
        Cat::Research,
        Cat::Build,
        Cat::Other,
        Cat::Topic,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Cat::Pal => "パル",
            Cat::Other => "ボス・派生個体",
            Cat::Item => "アイテム",
            Cat::Active => "アクティブスキル",
            Cat::Passive => "パッシブスキル",
            Cat::Tech => "テクノロジー",
            Cat::Research => "研究",
            Cat::Build => "建築物・設備",
            Cat::Topic => "ゲームの仕組み",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Icon {
    Pal(String),
    Item(String),
    /// A building by its map object ID, drawn with the build menu's icon.
    Build(String),
    /// A row of the building or item icon tables, as a technology names
    /// its own icon.
    Art(String),
    /// A work suitability's glyph, by its index in the save's work list.
    Work(usize),
    /// The skill's own glyph (element or passive rank); true for passives.
    Skill(bool),
    None,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub label: String,
    pub value: String,
    pub link: Option<(Cat, String)>,
    /// How the line is drawn. `label` and `value` stay the full text for
    /// search, compact cards and assistive technology, so a visual never
    /// carries information the text lacks.
    pub vis: Option<Visual>,
}

/// A guide entry drawn as an icon tile.
#[derive(Clone, Debug)]
pub struct Tile {
    pub cat: Cat,
    pub id: String,
    pub name: String,
    /// Amount, level or another short figure drawn as a badge.
    pub badge: Option<String>,
    /// Drop chance in percent.
    pub rate: Option<f64>,
}

#[derive(Clone, Debug)]
pub enum Visual {
    /// One linked entry. A section of these is laid out as a grid.
    Tile(Tile),
    /// Entries needed together, such as the materials of a building.
    Set(Vec<Tile>),
    /// Inputs that become an output: materials and the product, seeds and
    /// the crop, a facility and what it produces.
    Make {
        inputs: Vec<Tile>,
        output: Tile,
        /// A short figure for the step, such as the work amount.
        note: Option<String>,
    },
    /// A breeding recipe. `a_male` as in [`Dex::children`].
    Pair {
        a: String,
        b: String,
        a_male: Option<bool>,
        child: String,
        special: bool,
    },
    /// A measured value against the highest of its kind.
    Bar { value: f64, max: f64 },
    /// Work suitability: index into the save's work list, and the level
    /// (0 when only the kind of work matters).
    Work { index: usize, level: u8 },
    /// Chance of a male, in percent.
    Sex(f64),
    /// Element numbers as the game orders them, with their names.
    Elements(Vec<(u8, String)>),
    /// A skill with the game's glyph. `level` when it is learnt by level.
    Skill {
        id: String,
        passive: bool,
        level: Option<i64>,
    },
    /// A partner skill's name with the species' badge from the game.
    Partner(String),
    /// What the status screen marks on a partner skill: riding, a base
    /// effect, fighting beside the player.
    Traits(Vec<Trait>),
    /// Whom a partner skill waits for in the party: species and elements.
    Waits {
        pals: Vec<Tile>,
        elements: Vec<(u8, String)>,
    },
    /// Shares of one draw side by side, such as how many IVs a child
    /// inherits: each part's name and its share (0–1).
    Split(Vec<(String, f64)>),
    /// Rules, one a row: a mark, a short lead and the point in bold.
    Points(Vec<Point>),
    /// What something gives, as chips of the same three parts.
    Effects(Vec<Point>),
    /// A calculation: each term with the operator before it (none for
    /// the first), the last after 「＝」 its result.
    Formula(Vec<(&'static str, Point)>),
    /// Entries beside what they do: tiles, then effect chips.
    Card {
        tiles: Vec<Tile>,
        points: Vec<Point>,
    },
    /// The element chart as the game's Pal screen draws it
    /// (WBP_MainMenu_Pal_ElementMatchup): each element where the game puts
    /// it (0–1 across and down), and an arrow from each element to every
    /// one its moves hit hard.
    Matchup {
        nodes: Vec<(u8, String, [f32; 2])>,
        edges: Vec<(u8, u8)>,
    },
    /// Shares (0–1) side by side, each named, with an optional second
    /// figure ticked on its bar, such as the share the reticle shows.
    Gauges(Vec<(String, f64, Option<f64>)>),
    /// Coloured spans of the value, from the game's rich text.
    Ink(Vec<(Range<usize>, Ink)>),
    /// Where the species lives, as the game's Paldex map draws it: world
    /// X and Y of each point, by day and by night (DT_PaldexDistributionData).
    /// Entries drawn side by side at their relative sizes, each with a
    /// caption under it: the eggs by rarity at the game's EggScale.
    Sizes(Vec<(Tile, f32, String)>),
    Habitat {
        day: Vec<[f32; 2]>,
        night: Vec<[f32; 2]>,
    },
    /// A spawner: level range and time of day (0 any, 1 day, 2 night).
    Spawn {
        min: f64,
        max: f64,
        time: u8,
        alpha: bool,
    },
}

/// A mark of a partner skill (bIsRideable_ForUI and the like).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
    Ride,
    BaseCamp,
    Funnel,
}

impl Trait {
    /// Its words, such as 「騎乗できる」.
    pub fn words(self) -> &'static str {
        match self {
            Trait::Ride => "騎乗できる",
            Trait::BaseCamp => "拠点で効果あり",
            Trait::Funnel => "そばで一緒に戦う",
        }
    }
}

/// One rule or effect on a topic page: `lead` in the label's ink, then
/// `strong`, the point itself, in bold. Each is translated on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub cue: Cue,
    pub lead: String,
    pub strong: String,
    /// A point that helps (blue) or hurts (red); its words say which too.
    pub ink: Option<Ink>,
}

impl Point {
    /// The point helps.
    pub fn up(mut self) -> Self {
        self.ink = Some(Ink::Up);
        self
    }
    /// The point hurts.
    pub fn down(mut self) -> Self {
        self.ink = Some(Ink::Down);
        self
    }
}

/// The mark before a [`Point`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// IVs as a whole.
    Iv,
    Hp,
    Passive,
    Skill,
    Egg,
    Mutation,
    Alpha,
    /// One of the two parents, either way.
    Parents,
    /// A random draw.
    Random,
    /// A plain fact.
    Info,
    Time,
    Level,
    Camp,
    Work,
    Sanity,
    Food,
    Attack,
    Defense,
    Heal,
    Person,
    Place,
    Lock,
    Aim,
    Warn,
    Check,
    Cross,
    /// A boost, such as a critical hit.
    Boost,
    /// What is shown, as on the reticle.
    Shown,
    Alarm,
    /// Gold coins.
    Money,
}

/// A [`Point`].
pub fn point(cue: Cue, lead: impl Into<String>, strong: impl Into<String>) -> Point {
    Point {
        cue,
        lead: lead.into(),
        strong: strong.into(),
        ink: None,
    }
}

/// How the game's rich text colours a span of a description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// A figure that helps (the game's blue).
    Up,
    /// A figure that hurts, or a warning (red).
    Down,
    /// A keyword the game highlights.
    Key,
}

impl Ink {
    /// The ink of a style row of DT_PalRichTextStyle, by its name.
    fn of_style(style: &str) -> Option<Ink> {
        if style.starts_with("NumBlue") || style.starts_with("Blue") || style == "Status_Up" {
            Some(Ink::Up)
        } else if style.starts_with("NumRed")
            || style.starts_with("Red")
            || style == "TitleDescription_Red"
            || style == "Warning"
        {
            Some(Ink::Down)
        } else if style.starts_with("Yellow")
            || style.starts_with("Elem_")
            || style.starts_with("Effect_")
            || style == "Status_Keyword"
        {
            Some(Ink::Key)
        } else {
            None
        }
    }
}

impl Line {
    fn with(mut self, v: Visual) -> Self {
        self.vis = Some(v);
        self
    }
}

/// `EPalWorkSuitability` names in the order of the save's work list.
const WORKS: [&str; 13] = [
    "EmitFlame",
    "Watering",
    "Seeding",
    "GenerateElectricity",
    "Handcraft",
    "Collection",
    "Deforest",
    "Mining",
    "OilExtraction",
    "ProductMedicine",
    "Cool",
    "Transport",
    "MonsterFarm",
];
/// `EPalElementType` names by number.
const ELEMENTS: [&str; 10] = [
    "None",
    "Normal",
    "Fire",
    "Water",
    "Leaf",
    "Electricity",
    "Ice",
    "Earth",
    "Dark",
    "Dragon",
];
fn bare(s: &str) -> &str {
    s.rsplit("::").next().unwrap_or(s)
}
fn work_index(w: &str) -> Option<usize> {
    WORKS.iter().position(|x| *x == bare(w))
}
pub(crate) fn element_index(e: &str) -> Option<u8> {
    ELEMENTS.iter().position(|x| *x == bare(e)).map(|i| i as u8)
}
/// Sort entries by the game's own order (inventory sort ID, build menu
/// order, element then power, rank), then by name.
fn in_game_order<K: Ord>(out: &mut Vec<Entry>, order: Vec<K>) {
    let mut both: Vec<(K, Entry)> = order.into_iter().zip(out.drain(..)).collect();
    both.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    out.extend(both.into_iter().map(|(_, e)| e));
}
/// The body type of a species, as the game names its enum.
fn genus(g: &str) -> &str {
    match bare(g) {
        "Humanoid" => "人型",
        "Bird" => "鳥型",
        "FourLegged" => "四足",
        "Fish" => "魚型",
        "Dragon" => "竜型",
        "Monster" => "モンスター",
        "Other" => "その他",
        other => other,
    }
}
fn tile(cat: Cat, id: &str, name: String, badge: Option<String>) -> Tile {
    Tile {
        cat,
        id: id.to_owned(),
        name,
        badge,
        rate: None,
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub lines: Vec<Line>,
    /// Raw table fields, shown collapsed.
    pub raw: bool,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub icon: Icon,
    pub search: String,
    pub sections: Vec<Section>,
    /// A Pal's partner skill effect at each level 1–5, with the values of
    /// that level filled in. Empty for other entries.
    pub partner_ranks: Vec<String>,
}

/// One decoded table, listed without its rows. Rows are decoded again on
/// demand (the whole PAK takes well under a second), which keeps the guide
/// small in memory.
pub struct TableInfo {
    pub stem: String,
    pub row_struct: String,
    pub rows: usize,
}

pub struct Dex {
    pub version: String,
    pub tables: Vec<TableInfo>,
    pub failures: Vec<(String, String)>,
    pub entries: BTreeMap<Cat, Vec<Entry>>,
    index: HashMap<(Cat, String), usize>,
    /// Every breeding recipe of this installation, lowercase IDs.
    pub pairs: Vec<Pairing>,
    /// Species that appear in the wild or by fishing (lowercase, without
    /// the boss prefix).
    pub spawns: std::collections::HashSet<String>,
    /// Breeding filters of each species, by lowercase ID.
    pub traits: HashMap<String, Traits>,
    /// What the damage calculators need.
    pub calc: calc::Data,
    /// Which Pals a breeding mutation gives.
    pub mutation: mutation::Mutation,
    /// Which forms an egg hatches, and how.
    pub hatch: hatch::Hatch,
    /// The game values the editor uses, against the version they were
    /// read from.
    pub facts: Vec<facts::Status>,
    /// Items that share their name with one of another rarity (a weapon
    /// and its rarer forms), by lowercase ID: their rarity, 0 to 4.
    pub rarity_marks: HashMap<String, u8>,
    /// Passives that act on the player or the party, by lowercase ID.
    pub party_rules: HashMap<String, PartyRule>,
    /// What raises each species' partner skill, by lowercase ID: other
    /// party members of these tribes (lowercase) or elements (as the save's
    /// element names).
    pub partner_waits: HashMap<String, (Vec<String>, Vec<String>)>,
    /// Each species' tribe (lowercase) and elements (enum names), by
    /// lowercase ID, for counting the party members a skill waits for.
    pub kinds: HashMap<String, (String, Vec<String>)>,
}

/// A passive's effect on the player or the party, as the party summary
/// lists it.
#[derive(Clone, Debug)]
pub struct PartyRule {
    pub name: String,
    /// The passive's rank, for its glyph.
    pub rank: i8,
    /// The effects that reach beyond the Pal itself, one by one.
    pub effects: Vec<PartyEffect>,
    /// When it applies, such as 「手持ちにいる間」 and 「夜だけ」.
    pub when: Vec<String>,
}

/// One effect of a passive on the player or the party.
#[derive(Clone, Debug)]
pub struct PartyEffect {
    /// Who it reaches, such as 「プレイヤー」.
    pub who: String,
    /// What it changes, such as 「HP 自然回復量」.
    pub what: String,
    /// By how much (0 for an effect that is on or off).
    pub value: f64,
    /// Whether a rise is bad, as for the stamina it costs.
    pub lower_better: bool,
}

impl PartyEffect {
    /// Its value as the game writes it, empty for an on-off effect.
    pub fn amount(&self) -> String {
        if self.value == 0. {
            String::new()
        } else {
            signed(self.value)
        }
    }
    /// Whether it helps: a rise, or a fall of what is better lower.
    pub fn helps(&self) -> bool {
        (self.value >= 0.) != self.lower_better
    }
}

impl PartyRule {
    /// Its effects in words, joined.
    pub fn effect(&self) -> String {
        self.effects
            .iter()
            .map(|e| effect_text(&format!("{}の{}", e.who, e.what), e.value))
            .collect::<Vec<_>>()
            .join("、")
    }
}

/// The passives that act on the player or the party, and the party
/// members that raise each partner skill.
#[allow(clippy::type_complexity)]
fn party_rules(
    cx: &Ctx,
) -> (
    HashMap<String, PartyRule>,
    HashMap<String, (Vec<String>, Vec<String>)>,
) {
    let x = &cx.x;
    let mut rules = HashMap::new();
    for (id, r) in cx.rows("DT_PassiveSkill_Main") {
        let mut parts = vec![];
        for n in 1..=4 {
            let Some(t) = text(r, &format!("EffectType{n}")).filter(|t| !t.starts_with("Dummy_"))
            else {
                continue;
            };
            let who = match text(r, &format!("TargetType{n}")).unwrap_or("") {
                "ToTrainer" => "プレイヤー",
                "ToSelfAndTrainer" => "自身とプレイヤー",
                "ToOtomo" => "手持ちのパル",
                "ToTrainerAndOtomo" => "プレイヤーと手持ち",
                "ToActiveOtomo" => "出しているパル",
                _ => continue,
            };
            let v = num(r, &format!("EffectValue{n}"));
            parts.push(PartyEffect {
                who: who.to_owned(),
                what: effect_name(t, x),
                value: v,
                lower_better: matches!(
                    t,
                    "EnemySightDetectionRate"
                        | "FallDamageRate"
                        | "PlayerSP_DecreaseRate"
                        | "EquipmentDurabilityRate"
                        | "ShopBuyPrice_Money_Increase"
                        | "OperatingTableCost_Increase"
                        | "PlayerShield_RecoverStartTimeRate"
                ),
            });
        }
        if parts.is_empty() {
            continue;
        }
        let on = |f: &str| field(r, f) == &Value::Bool(true);
        let mut when = vec![];
        for (f, label) in [
            ("InvokeInOtomo", "手持ちにいる間"),
            ("InvokeActiveOtomo", "出している間"),
            ("InvokeRiding", "騎乗中"),
            ("InvokeReserve", "控えにいる間"),
        ] {
            if on(f) {
                when.push(label);
            }
        }
        for f in ["AddInvokeTriggerType_1", "AddInvokeTriggerType_2"] {
            match text(r, f) {
                Some("Night") => when.push("夜だけ"),
                Some("NonBattle") => when.push("戦闘していない間"),
                Some("AllOtomoTribeDifferent") => when.push("手持ちの種族がすべて違うとき"),
                Some("ActiveOtomoBattle") => when.push("出したパルが戦っている間"),
                Some("Sprint") => when.push("ダッシュ中"),
                _ => {}
            }
        }
        if when.is_empty() {
            when.push("いつでも");
        }
        let name = x.passive(id).unwrap_or_else(|| id.clone());
        rules.insert(
            low(id),
            PartyRule {
                name,
                rank: num(r, "Rank") as i8,
                effects: parts,
                when: when.into_iter().map(str::to_owned).collect(),
            },
        );
    }
    let mut waits: HashMap<String, (BTreeSet<String>, BTreeSet<String>)> = HashMap::new();
    for (id, r) in cx.rows("DT_PartnerSkillParameter") {
        for set in field(r, "PassiveSkills").list() {
            for sk in field(set, "SkillAndParametersArray").list() {
                let cond = field(field(sk, "Parameters"), "OtherOtomoConditionParam");
                let e = waits.entry(low(id)).or_default();
                for t in field(cond, "PalTribeIds").list() {
                    if let Some(t) = t.text().or_else(|| key(t)) {
                        e.0.insert(low(bare(t)));
                    }
                }
                let mut elements: Vec<&Value> =
                    field(cond, "TargetElementTypes").list().iter().collect();
                elements.push(field(cond, "TargetElementType"));
                for el in elements {
                    if let Some(el) = el.text() {
                        e.1.insert(bare(el).to_owned());
                    }
                }
            }
        }
    }
    let waits = waits
        .into_iter()
        .filter(|(_, (a, b))| !a.is_empty() || !b.is_empty())
        .map(|(k, (a, b))| (k, (a.into_iter().collect(), b.into_iter().collect())))
        .collect();
    (rules, waits)
}

/// What the breeding filters ask of a species, from its parameter row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Traits {
    pub rarity: f64,
    pub raid: bool,
    /// A boss form (`IsBoss`): never born of breeding.
    pub boss: bool,
    /// Breeding rank; a smaller rank is a stronger Pal.
    pub rank: f64,
    /// Which of two Pals with one rank breeding gives: the higher.
    pub priority: f64,
    /// Kept out of rank breeding (legendary, tower boss and the like).
    pub ignore: bool,
    /// The row's place in the parameter table, which settles ties.
    pub order: usize,
}

impl Traits {
    /// Legendary Pals are rarity 20; raid bosses are marked as such.
    pub fn rare(&self) -> bool {
        self.rarity >= 20. || self.raid
    }
}

/// One breeding recipe. `gender` is 0 for either order, 1 when `a` must be
/// male and 2 when `a` must be female.
#[derive(Clone, Debug)]
pub struct Pairing {
    pub a: String,
    pub b: String,
    pub gender: u8,
    pub special: bool,
    pub child: String,
}

/// Lines that name an entry rather than group it; never a filter.
const NOT_FACETS: [&str; 9] = [
    "内部 ID",
    "組み合わせ",
    "図鑑番号",
    "名称",
    "効果",
    "説明",
    "ID",
    "行名",
    "名前",
];
/// Section whose line labels are the entry's values (its work kinds).
const LABEL_FACETS: [&str; 1] = ["作業適性"];
/// Lines holding several values joined by ・.
const SPLIT_FACETS: [&str; 1] = ["属性"];

/// The value of a line as a number, if it is one (`1,234`, `25%`).
fn as_number(v: &str) -> Option<f64> {
    let v = v.trim().replace(',', "");
    // A number and a short unit: `25%`, `12 秒`, `3.5kg`.
    let end = v
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (c == '-' && i == 0)))
        .map_or(v.len(), |(i, _)| i);
    let (n, unit) = v.split_at(end);
    let unit = unit.trim();
    if n.is_empty() || unit.chars().count() > 3 || unit.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    n.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// How a guide list can be narrowed and sorted, worked out from the lines
/// its entries show: a line with a few repeated words is a filter (an
/// element, a size, a rank), a line that is a number is a sort key.
#[derive(Clone, Debug, Default)]
pub struct Facets {
    /// Filters: the line label and its values with how many entries have
    /// each, in first-seen order.
    pub filters: Vec<(String, Vec<(String, usize)>)>,
    /// Sort keys: line labels whose values are numbers.
    pub numbers: Vec<String>,
    /// Game marks of filter values: (filter, value) to element or work.
    pub marks: HashMap<(String, String), Visual>,
}

/// The filter words a line gives, as (filter, value) pairs.
fn facet_pairs(section: &str, l: &Line) -> Vec<(String, String)> {
    if LABEL_FACETS.contains(&section) {
        return vec![(section.to_owned(), l.label.clone())];
    }
    if NOT_FACETS.contains(&l.label.as_str()) || as_number(&l.value).is_some() {
        return vec![];
    }
    let v = l.value.trim();
    if SPLIT_FACETS.contains(&l.label.as_str()) {
        return v
            .split('・')
            .map(|x| (l.label.clone(), x.trim().to_owned()))
            .collect();
    }
    // `大分類 / 小分類`, as items and buildings show their kind.
    if l.label == "種別"
        && let Some((a, b)) = v.split_once(" / ")
    {
        let _ = b;
        return vec![("分類".to_owned(), a.trim().to_owned())];
    }
    vec![(l.label.clone(), v.to_owned())]
}

impl Entry {
    /// The words this entry shows for filter `label`.
    pub fn facet(&self, label: &str) -> Vec<String> {
        self.sections
            .iter()
            .filter(|s| !s.raw)
            .flat_map(|s| s.lines.iter().flat_map(|l| facet_pairs(&s.title, l)))
            .filter(|(k, v)| k == label && !v.is_empty() && v != "—")
            .map(|(_, v)| v)
            .collect()
    }

    /// The number this entry shows for `label`, if any.
    pub fn number(&self, label: &str) -> Option<f64> {
        self.sections
            .iter()
            .filter(|s| !s.raw)
            .flat_map(|s| &s.lines)
            .find(|l| l.label == label)
            .and_then(|l| as_number(&l.value))
    }
}

impl Facets {
    pub fn of(entries: &[Entry]) -> Facets {
        let mut words: Vec<(String, Vec<(String, usize)>)> = vec![];
        // Entries that show each filter, for its coverage.
        let mut shown: HashMap<String, usize> = HashMap::new();
        let mut numbers: Vec<(String, usize)> = vec![];
        let mut bad: std::collections::HashSet<String> = Default::default();
        let mut marks: HashMap<(String, String), Visual> = HashMap::new();
        for e in entries {
            let mut seen: std::collections::HashSet<(String, String)> = Default::default();
            for s in e.sections.iter().filter(|s| !s.raw) {
                for l in &s.lines {
                    match &l.vis {
                        Some(Visual::Elements(list)) => {
                            for (k, name) in list {
                                marks
                                    .entry((l.label.clone(), name.clone()))
                                    .or_insert_with(|| Visual::Elements(vec![(*k, name.clone())]));
                            }
                        }
                        Some(Visual::Work { index, .. }) => {
                            marks.entry((s.title.clone(), l.label.clone())).or_insert(
                                Visual::Work {
                                    index: *index,
                                    level: 0,
                                },
                            );
                        }
                        _ => {}
                    }
                    if !LABEL_FACETS.contains(&s.title.as_str())
                        && !NOT_FACETS.contains(&l.label.as_str())
                        && !s.title.contains("素材")
                        && as_number(&l.value).is_some()
                    {
                        if seen.insert((l.label.clone(), "#".into())) {
                            match numbers.iter_mut().find(|(k, _)| *k == l.label) {
                                Some(n) => n.1 += 1,
                                None => numbers.push((l.label.clone(), 1)),
                            }
                        }
                        continue;
                    }
                    for (label, v) in facet_pairs(&s.title, l) {
                        if seen.insert((label.clone(), String::new())) {
                            *shown.entry(label.clone()).or_default() += 1;
                        }
                        if v.is_empty() || v == "—" || !seen.insert((label.clone(), v.clone())) {
                            continue;
                        }
                        // Long text, a range or an amount is no kind.
                        if v.chars().count() > 24
                            || v.contains('\n')
                            || v.chars().any(|c| c.is_ascii_digit())
                        {
                            bad.insert(label.clone());
                        }
                        let slot = match words.iter().position(|(k, _)| *k == label) {
                            Some(i) => i,
                            None => {
                                words.push((label.clone(), vec![]));
                                words.len() - 1
                            }
                        };
                        match words[slot].1.iter_mut().find(|(k, _)| *k == v) {
                            Some(c) => c.1 += 1,
                            None => words[slot].1.push((v, 1)),
                        }
                    }
                }
            }
        }
        let total = entries.len().max(1);
        let filters = words
            .into_iter()
            .filter(|(label, values)| {
                !bad.contains(label)
                    // Shown by most entries: a property, not a recipe line.
                    && shown.get(label).is_some_and(|n| n * 3 >= total)
                    && (2..=40).contains(&values.len())
                    // Most values shared by several entries: a grouping.
                    && values.iter().filter(|(_, n)| *n >= 2).count() * 2 >= values.len()
            })
            .collect();
        let numbers = numbers
            .into_iter()
            .filter(|(_, n)| n * 3 >= total)
            .map(|(k, _)| k)
            .collect();
        Facets {
            filters,
            numbers,
            marks,
        }
    }
}

/// Section titles shown in the compact card beside editor fields.
fn card_sections(cat: Cat) -> &'static [&'static str] {
    match cat {
        Cat::Pal | Cat::Other => &["作業適性", "パートナースキル"],
        Cat::Item => &["説明", "製作", "生産・栽培", "入手", "研究の素材"],
        Cat::Tech => &["基本情報", "解放内容と素材", "素材の合計"],
        Cat::Research => &["基本情報", "素材"],
        Cat::Build => &["生産", "栽培", "作業", "素材"],
        Cat::Active | Cat::Passive => &["基本情報"],
        Cat::Topic => &[],
    }
}

const D: Value = Value::Default;

fn field<'a>(row: &'a Value, name: &str) -> &'a Value {
    row.get(name).unwrap_or(&D)
}
fn num(row: &Value, name: &str) -> f64 {
    field(row, name).number().unwrap_or(0.)
}
fn text<'a>(row: &'a Value, name: &str) -> Option<&'a str> {
    field(row, name)
        .text()
        .filter(|s| !s.is_empty() && *s != "None")
}
/// `PalDataTableRowName_*` wrappers hold the key in a single field.
fn key(v: &Value) -> Option<&str> {
    match v {
        Value::Text(s) if !s.is_empty() && s != "None" => Some(s),
        Value::Fields(_) => text(v, "Key"),
        _ => None,
    }
}
/// A number with at most two decimals and no trailing zeros.
pub fn fmt_num(n: f64) -> String {
    if (n - n.round()).abs() < 1e-6 {
        format!("{}", n.round() as i64)
    } else {
        let s = format!("{n:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
fn line(label: impl Into<String>, value: impl Into<String>) -> Line {
    Line {
        label: label.into(),
        value: value.into(),
        link: None,
        vis: None,
    }
}
fn link(label: impl Into<String>, value: impl Into<String>, cat: Cat, id: &str) -> Line {
    Line {
        label: label.into(),
        value: value.into(),
        link: Some((cat, id.to_owned())),
        vis: None,
    }
}
/// A linked entry drawn as a tile; the label names it for the text forms.
/// A single reference drawn as a tile beside its label, such as the
/// technology that unlocks a recipe.
fn ref_line(label: impl Into<String>, value: impl Into<String>, t: Tile) -> Line {
    let (cat, id) = (t.cat, t.id.clone());
    link(label, value, cat, &id).with(Visual::Set(vec![t]))
}

fn tile_line(label: impl Into<String>, value: impl Into<String>, t: Tile) -> Line {
    let (cat, id) = (t.cat, t.id.clone());
    link(label, value, cat, &id).with(Visual::Tile(t))
}
/// The line that says how many a capped list leaves out.
fn more(lines: &mut Vec<Line>, total: usize, shown: usize) {
    if total > shown {
        lines.push(line("", format!("ほか {} 件", total - shown)));
    }
}
fn section(title: impl Into<String>, lines: Vec<Line>) -> Option<Section> {
    (!lines.is_empty()).then(|| Section {
        title: title.into(),
        lines,
        raw: false,
    })
}
fn raw(stem: &str, row: &Value) -> Section {
    let lines = match row {
        Value::Fields(f) => f
            .iter()
            .filter(|(_, v)| !v.is_default())
            .map(|(k, v)| line(k.to_string(), v.display()))
            .collect(),
        v => vec![line("値", v.display())],
    };
    Section {
        title: format!("全項目　{stem}"),
        lines,
        raw: true,
    }
}
fn low(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Where the decoded tables and the checks of each game build are kept.
pub fn snapshot_dir() -> Option<PathBuf> {
    crate::home::sub("GameData")
}

/// Every DataTable in the base PAK that decodes, and why the others did not.
pub fn decode_tables(assets: &Assets) -> (BTreeMap<String, DataTable>, Vec<(String, String)>) {
    let mut tables = BTreeMap::new();
    let mut failures = vec![];
    for stem in assets.table_stems() {
        match assets.decode_table(&stem) {
            Ok(t) => {
                tables.insert(stem, t);
            }
            Err(e) => failures.push((stem, format!("{e:#}"))),
        }
    }
    (tables, failures)
}

/// Where a Pal waits in a cage or bites on a line, with its share of
/// that place's draw and its levels.
fn caught(cx: &Ctx, id: &str) -> Vec<Line> {
    let mut out = vec![];
    let share = |stem: &str, group: &str, key: &str, pal: &str| -> Vec<(String, f64, f64, f64)> {
        let rows = cx.rows(stem);
        let mut totals: HashMap<String, f64> = HashMap::new();
        for (_, r) in rows {
            *totals
                .entry(text(r, group).unwrap_or_default().to_owned())
                .or_default() += num(r, "Weight");
        }
        rows.iter()
            .filter(|(_, r)| text(r, key).is_some_and(|p| p.eq_ignore_ascii_case(pal)))
            .map(|(_, r)| {
                let g = text(r, group).unwrap_or_default().to_owned();
                let total = totals.get(&g).copied().unwrap_or_default();
                let p = if total > 0. {
                    num(r, "Weight") / total * 100.
                } else {
                    0.
                };
                (g, p, 0., 0.)
            })
            .collect()
    };
    let levels = |r: &Value, lo: &str, hi: &str| range(num(r, lo), num(r, hi));
    for (_, r) in cx.rows("DT_CapturedCagePal") {
        if text(r, "PalID").is_some_and(|p| p.eq_ignore_ascii_case(id)) {
            let g = text(r, "FieldName").unwrap_or_default();
            let p = share("DT_CapturedCagePal", "FieldName", "PalID", id)
                .into_iter()
                .find(|x| x.0 == g)
                .map_or(0., |x| x.1);
            out.push(line(
                format!("檻（{g}）"),
                format!(
                    "Lv.{}　{}%",
                    levels(r, "MinLevel", "MaxLevel"),
                    fmt_num((p * 10.).round() / 10.)
                ),
            ));
        }
    }
    for (_, r) in cx.rows("DT_PalFishPondLotteryDataTable") {
        if text(r, "CharacterId").is_some_and(|p| p.eq_ignore_ascii_case(id)) {
            let g = text(r, "LotteryName").unwrap_or_default();
            let p = share(
                "DT_PalFishPondLotteryDataTable",
                "LotteryName",
                "CharacterId",
                id,
            )
            .into_iter()
            .find(|x| x.0 == g)
            .map_or(0., |x| x.1);
            out.push(line(
                format!("生け簀（{g}）"),
                format!(
                    "Lv.{}　{}%",
                    levels(r, "CharacterLevelMin", "CharacterLevelMax"),
                    fmt_num((p * 10.).round() / 10.)
                ),
            ));
        }
    }
    for (_, r) in cx.rows("DT_PalFishingSpotPalSpawnerDataTable") {
        if field(r, "PalName")
            .get("Key")
            .and_then(Value::text)
            .is_some_and(|p| p.eq_ignore_ascii_case(id))
        {
            out.push(line(
                "釣り場",
                format!("Lv.{}", levels(r, "LevelMin", "LevelMax")),
            ));
        }
    }
    out.dedup_by(|a, b| a.label == b.label && a.value == b.value);
    out
}

/// Each character row's breeding traits, by lowercase ID.
pub fn traits_of(rows: &[(String, Value)]) -> HashMap<String, Traits> {
    rows.iter()
        .enumerate()
        .map(|(order, (id, r))| {
            let on = |f: &str| field(r, f) == &Value::Bool(true);
            (
                low(id),
                Traits {
                    rarity: num(r, "Rarity"),
                    raid: on("IsRaidBoss"),
                    boss: on("IsBoss"),
                    rank: num(r, "CombiRank"),
                    priority: num(r, "CombiDuplicatePriority"),
                    ignore: on("IgnoreCombi"),
                    order,
                },
            )
        })
        .collect()
}

/// Localized names and rich-text resolution for one installation.
struct Texts {
    /// Name-like tables. Description tables reuse the same keys
    /// (e.g. ACTION_SKILL_*), so they are kept apart.
    text: HashMap<String, String>,
    descs: HashMap<String, String>,
}

impl Texts {
    fn get(&self, key: &str) -> Option<&str> {
        let k = low(key);
        self.text
            .get(&k)
            .or_else(|| self.descs.get(&k))
            .map(String::as_str)
    }
    fn name(&self, key: &str) -> Option<&str> {
        self.text.get(&low(key)).map(String::as_str)
    }
    fn desc(&self, key: &str) -> Option<&str> {
        let k = low(key);
        self.descs
            .get(&k)
            .or_else(|| self.text.get(&k))
            .map(String::as_str)
    }
    fn pal(&self, id: &str) -> Option<String> {
        self.get(&format!("PAL_NAME_{id}")).map(|s| self.rich(s))
    }
    fn item(&self, id: &str) -> Option<String> {
        self.get(&format!("ITEM_NAME_{id}")).map(|s| self.rich(s))
    }
    fn element(&self, e: &str) -> String {
        self.get(&format!("COMMON_ELEMENT_NAME_{e}"))
            .map(str::to_owned)
            .unwrap_or_else(|| e.to_owned())
    }
    fn work(&self, w: &str) -> String {
        self.get(&format!("COMMON_WORK_SUITABILITY_{w}"))
            .map(str::to_owned)
            .unwrap_or_else(|| w.to_owned())
    }
    fn skill(&self, id: &str) -> Option<String> {
        self.name(&format!("ACTION_SKILL_{id}"))
            .map(|s| self.rich(s))
    }
    fn passive(&self, id: &str) -> Option<String> {
        self.name(&format!("PASSIVE_{id}")).map(|s| self.rich(s))
    }
    fn map_object(&self, id: &str) -> Option<String> {
        self.get(&format!("MAPOBJECT_NAME_{id}"))
            .map(|s| self.rich(s))
    }

    /// A description line, its coloured spans kept for drawing.
    fn ink_line(&self, label: &str, d: &str) -> Line {
        let (text, inks) = self.inked(d);
        let l = line(label, text);
        if inks.is_empty() {
            l
        } else {
            l.with(Visual::Ink(inks))
        }
    }

    /// Resolve the game's inline references; drop images and styling.
    fn rich(&self, s: &str) -> String {
        self.inked(s).0
    }

    /// The game's rich text as plain text, with the spans its styles colour:
    /// figures that help (blue), figures that hurt (red) and keywords.
    /// Element pictures and money read as words.
    fn inked(&self, s: &str) -> (String, Vec<(Range<usize>, Ink)>) {
        let mut out = String::with_capacity(s.len());
        let mut inks = vec![];
        // Open style tags: the ink and where its text began.
        let mut open: Vec<(Option<Ink>, usize)> = vec![];
        let mut rest = s;
        while let Some(i) = rest.find('<') {
            out.push_str(&rest[..i]);
            let tail = &rest[i..];
            let Some(end) = tail.find('>') else {
                out.push_str(tail);
                rest = "";
                break;
            };
            let tag = &tail[1..end];
            rest = &tail[end + 1..];
            if tag == "/" {
                if let Some((Some(ink), from)) = open.pop()
                    && from < out.len()
                {
                    inks.push((from..out.len(), ink));
                }
                continue;
            }
            let field = |name: &str| {
                tag.split(&format!("{name}=|"))
                    .nth(1)
                    .and_then(|s| s.split('|').next())
                    .unwrap_or("")
            };
            let kind = tag.split_whitespace().next().unwrap_or("");
            if !tag.ends_with('/') {
                // A style tag such as <NumBlue_13>, closed by </>. Text
                // placeholders such as <{RoleName}> stay as written.
                if kind.starts_with('{') {
                    out.push('<');
                    out.push_str(tag);
                    out.push('>');
                } else {
                    open.push((Ink::of_style(kind), out.len()));
                }
                continue;
            }
            let id = field("id");
            let resolved = match kind.to_ascii_lowercase().as_str() {
                "charactername" => self
                    .pal(id)
                    .or_else(|| self.get(&format!("NAME_{id}")).map(str::to_owned))
                    .or_else(|| Some(id.to_owned())),
                "itemname" => self.item(id).or_else(|| Some(id.to_owned())),
                "uicommon" => self
                    .get(id)
                    .map(str::to_owned)
                    .or_else(|| Some(id.to_owned())),
                "mapobjectname" => self.map_object(id).or_else(|| Some(id.to_owned())),
                "skillname" => self
                    .skill(id)
                    .or_else(|| self.passive(id))
                    .or_else(|| Some(id.to_owned())),
                "activeskillname" => self.skill(id).or_else(|| Some(id.to_owned())),
                "itemdescription" => self.desc(&format!("ITEM_DESC_{id}")).map(|d| self.rich(d)),
                // The element pictures always stand beside the element's
                // name, so only money reads as a word.
                "img" => (id == "Money").then(|| "金貨".to_owned()),
                "keyguideicon" => Some("［キー］".to_owned()),
                _ => None,
            };
            let Some(r) = resolved else { continue };
            let from = out.len();
            out.push_str(&r);
            let style = field("style");
            if let Some(ink) = Ink::of_style(style) {
                inks.push((from..out.len(), ink));
            }
        }
        out.push_str(rest);
        // Trim and normalise line ends, keeping the spans on the same text.
        let lead = out.len() - out.trim_start().len();
        let mut text = String::with_capacity(out.len());
        let mut map = vec![0usize; out.len() + 1];
        let mut k = lead;
        let bytes = out.as_bytes();
        while k < out.len() {
            map[k] = text.len();
            if bytes[k] == b'\r' && bytes.get(k + 1) == Some(&b'\n') {
                k += 1;
                continue;
            }
            let c = out[k..].chars().next().unwrap_or(' ');
            text.push(c);
            for m in 1..c.len_utf8() {
                map[k + m] = text.len();
            }
            k += c.len_utf8();
        }
        map[out.len()] = text.len();
        let keep = text.trim_end().len();
        text.truncate(keep);
        let inks = inks
            .into_iter()
            .filter_map(|(r, ink)| {
                let a = map[r.start].min(keep);
                let b = map[r.end].min(keep);
                (a < b).then_some((a..b, ink))
            })
            .collect();
        (text, inks)
    }
}

struct Ctx<'a> {
    t: &'a BTreeMap<String, DataTable>,
    x: Texts,
    /// Breeding pairs by child, so each Pal page finds its own at once.
    born: HashMap<&'a str, Vec<&'a Pairing>>,
}

impl Ctx<'_> {
    /// Prefer the merged `_common` table when the game has one.
    fn table(&self, stem: &str) -> Option<&DataTable> {
        let s = low(stem);
        self.t
            .get(&format!("{s}_common"))
            .or_else(|| self.t.get(&s))
    }
    fn rows(&self, stem: &str) -> &[(String, Value)] {
        self.table(stem).map(|t| t.rows.as_slice()).unwrap_or(&[])
    }
    fn item_name(&self, id: &str) -> String {
        self.x.item(id).unwrap_or_else(|| id.to_owned())
    }
    /// `Material{n}_Id` / `Material{n}_Count` pairs of a row.
    fn materials(&self, r: &Value, max: usize) -> Vec<(String, f64)> {
        (1..=max)
            .filter_map(|n| {
                let m = text(r, &format!("Material{n}_Id"))?;
                Some((m.to_owned(), num(r, &format!("Material{n}_Count"))))
            })
            .collect()
    }
    fn material_text(&self, list: &[(String, f64)]) -> String {
        list.iter()
            .map(|(m, n)| format!("{} {} 個", self.item_name(m), fmt_num(*n)))
            .collect::<Vec<_>>()
            .join("、")
    }
    fn material_tiles(&self, list: &[(String, f64)]) -> Vec<Tile> {
        list.iter()
            .map(|(m, n)| tile(Cat::Item, m, self.item_name(m), Some(fmt_num(*n))))
            .collect()
    }
    fn build_name(&self, id: &str) -> String {
        self.x.map_object(id).unwrap_or_else(|| id.to_owned())
    }
    /// Name plus the internal id when it is a boss or other variant, so
    /// lists that mix forms stay distinguishable.
    fn pal_label(&self, id: &str) -> String {
        let name = self.pal_name(id);
        if (strip_variant(id) != id || self.x.pal(id).is_none()) && !name.contains(id) {
            format!("{name}（{id}）")
        } else {
            name
        }
    }
    fn pal_name(&self, id: &str) -> String {
        let base = strip_variant(id);
        self.x
            .pal(id)
            .or_else(|| self.x.pal(base))
            .or_else(|| {
                // A colour variant with no name of its own (ChickenPal_Gold)
                // shows its species' name and its ID.
                let (species, _) = base.rsplit_once('_')?;
                self.x.pal(species).map(|n| format!("{n}（{base}）"))
            })
            .unwrap_or_else(|| id.to_owned())
    }
}

/// `BOSS_Anubis` → `Anubis`. Other prefixes keep their form name.
/// Where a mount carries its rider.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ride {
    Land,
    Air,
    Water,
}

impl Ride {
    fn column(self) -> &'static str {
        match self {
            Ride::Water => "SwimDashSpeed",
            _ => "RideSprintSpeed",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Ride::Land => "陸のライド速度",
            Ride::Air => "空のライド速度",
            Ride::Water => "水上のライド速度",
        }
    }
}

/// The guide's line labels for each kind of mount's speed, for sorting.
pub const RIDE_SPEEDS: [&str; 3] = ["陸のライド速度", "空のライド速度", "水上のライド速度"];

/// The species a variant ID (a boss, tower or raid form) is drawn from.
pub fn base_species(id: &str) -> &str {
    strip_variant(id)
}

fn strip_variant(id: &str) -> &str {
    for p in [
        "BOSS_",
        "Boss_",
        "boss_",
        "GYM_",
        "RAID_",
        "PREDATOR_",
        "SUMMON_",
        "Quest_Farmer03_",
    ] {
        if let Some(r) = id.strip_prefix(p) {
            return r;
        }
    }
    id
}

impl Dex {
    pub fn build(game: &Game) -> Result<Self> {
        let assets = &game.assets;
        // The guide is the last to need the decoded tables at a start.
        let kept = assets.take_tables();
        let (tables, failures) = (&kept.tables, kept.failures.clone());
        anyhow::ensure!(
            tables.contains_key("dt_palmonsterparameter"),
            "パルのデータを解析できませんでした"
        );
        let pairs = game
            .recipes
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
        // Without the balance settings the calculators say so and use none.
        let settings = game.settings.clone();
        let measured = crate::prepare::measured(assets);
        let facts = facts::check(&facts::Read {
            settings: &settings,
            tables,
            measured: measured.as_ref(),
        });
        let mut dex = Self::from_tables(
            assets.version().to_owned(),
            tables,
            failures,
            pairs,
            &settings,
        );
        dex.mutation
            .set_rules(reference::MutationRules::from_settings(&settings));
        dex.calc.settings = settings;
        dex.hatch = game.hatch.clone();
        dex.facts = facts;
        dex.add_hatch_sections();
        dex.name_shops(&assets.shop_sellers());
        dex.mark_default_techs(&game.settings.default_techs);
        Ok(dex)
    }

    /// A shop line names its merchants in place of the stock table's ID,
    /// which stays only when no merchant is known to sell from it.
    /// The technologies every player starts with say so first.
    fn mark_default_techs(&mut self, ids: &[String]) {
        for e in self.entries.get_mut(&Cat::Tech).into_iter().flatten() {
            if !ids.iter().any(|i| i.eq_ignore_ascii_case(&e.id)) {
                continue;
            }
            if let Some(s) = e.sections.iter_mut().find(|s| !s.raw) {
                s.lines.insert(0, line("解放条件", "最初から解放"));
            }
        }
    }

    fn name_shops(&mut self, sellers: &HashMap<String, Vec<String>>) {
        for e in self.entries.get_mut(&Cat::Item).into_iter().flatten() {
            for s in &mut e.sections {
                for l in &mut s.lines {
                    if l.label != "ショップ" {
                        continue;
                    }
                    let (table, rest) = l.value.split_once('　').unwrap_or((&l.value, ""));
                    if let Some(names) = sellers.get(&low(table)) {
                        let names = names.join("・");
                        l.value = if rest.is_empty() {
                            names
                        } else {
                            format!("{names}　{rest}")
                        };
                    }
                }
            }
        }
    }

    pub fn from_tables(
        version: String,
        tables: &BTreeMap<String, DataTable>,
        failures: Vec<(String, String)>,
        pairs: Vec<Pairing>,
        settings: &crate::assets::GameSettings,
    ) -> Self {
        let mut text = HashMap::new();
        let mut descs = HashMap::new();
        // `_Common` tables first: in another language they are the
        // translated ones, and the first text found for a key wins.
        let mut ordered: Vec<&DataTable> = tables.values().collect();
        ordered.sort_by_key(|t| !t.stem.to_ascii_lowercase().ends_with("_common"));
        for t in ordered {
            if t.row_struct != "PalLocalizedTextData" {
                continue;
            }
            let target = if t.stem.contains("desc") {
                &mut descs
            } else {
                &mut text
            };
            for (k, v) in &t.rows {
                if let Some(s) = text_of(v)
                    && !matches!(s.trim(), "" | "-")
                {
                    target.entry(low(k)).or_insert_with(|| s.to_owned());
                }
            }
        }
        let cx = Ctx {
            t: tables,
            x: Texts { text, descs },
            born: pairs.iter().fold(HashMap::new(), |mut m, p| {
                m.entry(p.child.as_str()).or_insert_with(Vec::new).push(p);
                m
            }),
        };
        let mut entries = BTreeMap::new();
        let (pals, others) = pals(&cx);
        entries.insert(Cat::Pal, pals);
        entries.insert(Cat::Other, others);
        entries.insert(Cat::Item, items(&cx));
        entries.insert(Cat::Active, actives(&cx));
        entries.insert(Cat::Passive, passives(&cx));
        entries.insert(Cat::Tech, techs(&cx));
        entries.insert(Cat::Research, research(&cx));
        entries.insert(Cat::Build, builds(&cx));
        let (topics, fishing) = topics::topics(&cx, settings);
        entries.insert(Cat::Topic, topics);
        // Each Pal's page lists the fishing spots it bites at.
        for e in entries.get_mut(&Cat::Pal).into_iter().flatten() {
            for (title, l) in fishing.get(&low(&e.id)).into_iter().flatten() {
                if let Some(sec) = e.sections.iter_mut().find(|s| s.title == *title) {
                    sec.lines.push(l.clone());
                    continue;
                }
                let at = e
                    .sections
                    .iter()
                    .position(|s| s.raw)
                    .unwrap_or(e.sections.len());
                if let Some(sec) = section(*title, vec![l.clone()]) {
                    e.sections.insert(at, sec);
                }
            }
        }
        let spawns = spawns(&cx);
        let rarity_marks = rarity_marks(&cx, &entries[&Cat::Item]);
        let (party_rules, partner_waits) = party_rules(&cx);
        let kinds = cx
            .rows("DT_PalMonsterParameter")
            .iter()
            .map(|(k, r)| {
                let tribe = low(bare(self::text(r, "Tribe").unwrap_or_default()));
                let elements = ["ElementType1", "ElementType2"]
                    .iter()
                    .filter_map(|f| self::text(r, f))
                    .map(|e| bare(e).to_owned())
                    .filter(|e| e != "None")
                    .collect();
                (low(k), (tribe, elements))
            })
            .collect();
        let calc = calc::Data::build(&cx, &entries[&Cat::Pal]);
        let traits = traits_of(cx.rows("DT_PalMonsterParameter"));
        let mut index = HashMap::new();
        for (cat, list) in &entries {
            for (i, e) in list.iter().enumerate() {
                index.insert((*cat, low(&e.id)), i);
            }
        }
        drop(cx);
        let tables = tables
            .iter()
            .map(|(stem, t)| TableInfo {
                stem: stem.clone(),
                row_struct: t.row_struct.clone(),
                rows: t.rows.len(),
            })
            .collect();
        Self {
            version,
            tables,
            failures,
            entries,
            index,
            spawns,
            mutation: mutation::Mutation::new(&pairs, &traits),
            hatch: Default::default(),
            facts: vec![],
            rarity_marks,
            party_rules,
            partner_waits,
            kinds,
            pairs,
            traits,
            calc,
        }
    }

    /// The few sections worth showing next to an editor field.
    pub fn summary(&self, cat: Cat, i: usize) -> Vec<&Section> {
        let Some(e) = self.entries.get(&cat).and_then(|l| l.get(i)) else {
            return vec![];
        };
        card_sections(cat)
            .iter()
            .filter_map(|t| e.sections.iter().find(|s| !s.raw && s.title.starts_with(t)))
            .collect()
    }

    /// Children of two species in either order, with the sex each parent
    /// needs when the recipe is sex-specific (`Some(true)` = `a` is male).
    pub fn children(&self, a: &str, b: &str) -> Vec<(&Pairing, Option<bool>)> {
        let (a, b) = (low(a), low(b));
        let mut out = vec![];
        for p in &self.pairs {
            let a_male = match p.gender {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            };
            if p.a == a && p.b == b {
                out.push((p, a_male));
            } else if p.a == b && p.b == a {
                out.push((p, a_male.map(|m| !m)));
            }
        }
        out
    }

    pub fn parents_of(&self, child: &str) -> Vec<&Pairing> {
        let c = low(child);
        self.pairs.iter().filter(|p| p.child == c).collect()
    }

    /// Species that take part in breeding, in guide order.
    pub fn breedable(&self) -> Vec<(Cat, usize)> {
        let ids: std::collections::HashSet<&str> = self
            .pairs
            .iter()
            .flat_map(|p| [p.a.as_str(), p.b.as_str()])
            .collect();
        [Cat::Pal, Cat::Other]
            .into_iter()
            .flat_map(|c| {
                self.entries[&c]
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| ids.contains(low(&e.id).as_str()))
                    .map(move |(i, _)| (c, i))
            })
            .collect()
    }

    pub fn find(&self, cat: Cat, id: &str) -> Option<usize> {
        self.index.get(&(cat, low(id))).copied().or_else(|| {
            // Links to a boss form fall back to the base Pal page.
            (cat == Cat::Pal)
                .then(|| self.index.get(&(Cat::Other, low(id))).copied())
                .flatten()
        })
    }

    /// Each Pal page's way out of an egg: which route hatches that very
    /// form, from which species, as the game's rules have it.
    fn add_hatch_sections(&mut self) {
        let name = |d: &Dex, id: &str| {
            d.resolve(Cat::Pal, id)
                .map(|(c, i)| d.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let draw: HashMap<String, f64> = self
            .mutation
            .special_draw()
            .into_iter()
            .map(|(id, p)| (id.to_owned(), p))
            .collect();
        let rate = fmt_num(self.hatch.boss_rate * 100.);
        let mut add = vec![];
        for cat in [Cat::Pal, Cat::Other] {
            for (i, e) in self.entries[&cat].iter().enumerate() {
                let mut lines = vec![];
                for (route, from) in self.hatch.routes(&e.id) {
                    let who = name(self, from);
                    let value = match route {
                        hatch::Route::Breeding => "配合で生まれます".to_owned(),
                        hatch::Route::BossBirth => {
                            format!("{who} が配合で生まれるとき、{rate}% でこの形態になります")
                        }
                        hatch::Route::Mutation => {
                            format!("突然変異で {who} になるときは、必ずこの形態で生まれます")
                        }
                        hatch::Route::SpecialMutation => format!(
                            "{who} が選ばれたとき（特別な突然変異の {}%）",
                            fmt_num(draw.get(from).copied().unwrap_or_default() * 100.)
                        ),
                    };
                    lines.push(line(route.label(), value));
                }
                if lines.is_empty() {
                    let alpha = self.hatch.special_form(&e.id);
                    if alpha != low(&e.id) && self.hatch.can_hatch(&alpha) {
                        lines.push(line(
                            "タマゴから",
                            format!(
                                "この形態はタマゴから生まれません。タマゴから生まれるのはボス個体（{}）だけです",
                                name(self, &alpha)
                            ),
                        ));
                    }
                }
                if !lines.is_empty() {
                    add.push((cat, i, lines));
                }
            }
        }
        for (cat, i, lines) in add {
            let Some(list) = self.entries.get_mut(&cat) else {
                continue;
            };
            let e = &mut list[i];
            let at = e
                .sections
                .iter()
                .position(|s| s.raw)
                .unwrap_or(e.sections.len());
            if let Some(sec) = section("タマゴからの入手", lines) {
                e.sections.insert(at, sec);
            }
        }
    }

    /// The category an id resolves in, for cross-links between Pal lists.
    pub fn resolve(&self, cat: Cat, id: &str) -> Option<(Cat, usize)> {
        if let Some(i) = self.index.get(&(cat, low(id))) {
            return Some((cat, *i));
        }
        if matches!(cat, Cat::Pal | Cat::Other) {
            for c in [Cat::Pal, Cat::Other] {
                if let Some(i) = self.index.get(&(c, low(id))) {
                    return Some((c, *i));
                }
            }
            let base = strip_variant(id);
            if let Some(i) = self.index.get(&(Cat::Pal, low(base))) {
                return Some((Cat::Pal, *i));
            }
        }
        None
    }
}

fn text_of(v: &Value) -> Option<&str> {
    v.get("TextData").and_then(Value::text)
}

/// The Paldex map's points of each species, by lowercase ID: day, night.
#[allow(clippy::type_complexity)]
fn habitats(cx: &Ctx) -> HashMap<String, (Vec<[f32; 2]>, Vec<[f32; 2]>)> {
    let points = |r: &Value, f: &str| -> Vec<[f32; 2]> {
        field(field(r, f), "locations")
            .list()
            .iter()
            .filter_map(|v| match v {
                Value::List(xyz) => {
                    Some([xyz.first()?.number()? as f32, xyz.get(1)?.number()? as f32])
                }
                Value::Fields(_) => {
                    Some([v.get("X")?.number()? as f32, v.get("Y")?.number()? as f32])
                }
                _ => None,
            })
            .collect()
    };
    cx.rows("DT_PaldexDistributionData")
        .iter()
        .map(|(k, r)| {
            (
                low(k),
                (
                    points(r, "dayTimeLocations"),
                    points(r, "nightTimeLocations"),
                ),
            )
        })
        .filter(|(_, (d, n))| !d.is_empty() || !n.is_empty())
        .collect()
}

fn pals(cx: &Ctx) -> (Vec<Entry>, Vec<Entry>) {
    let x = &cx.x;
    let mut habitats = habitats(cx);
    // Reverse indexes.
    let mut learn: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for (_, r) in cx.rows("DT_WazaMasterLevel") {
        if let (Some(p), Some(w)) = (text(r, "PalID"), text(r, "WazaID")) {
            learn
                .entry(low(p))
                .or_default()
                .push((num(r, "Level") as i64, w.to_owned()));
        }
    }
    let mut eggs: HashMap<String, Vec<String>> = HashMap::new();
    for (_, r) in cx.rows("DT_WazaMasterTamago") {
        if let (Some(p), Some(w)) = (text(r, "PalID"), text(r, "WazaID")) {
            eggs.entry(low(p)).or_default().push(w.to_owned());
        }
    }
    let mut drops: HashMap<String, Vec<&Value>> = HashMap::new();
    for (_, r) in cx.rows("DT_PalDropItem") {
        if let Some(c) = text(r, "CharacterID") {
            drops.entry(low(c)).or_default().push(r);
        }
    }
    // Spawner text with its level range and time of day.
    let mut spawns: HashMap<String, Vec<(String, f64, f64, u8)>> = HashMap::new();
    for (_, r) in cx.rows("DT_PalWildSpawner") {
        let name = text(r, "SpawnerName").unwrap_or("");
        let kind = text(r, "SpawnerType").unwrap_or("");
        let (when, time) = match text(r, "OnlyTime").map(bare) {
            Some("Day") => ("　昼のみ", 1),
            Some("Night") => ("　夜のみ", 2),
            _ => ("", 0),
        };
        for n in 1..=3 {
            if let Some(p) = text(r, &format!("Pal_{n}")) {
                let (a, b) = (num(r, &format!("LvMin_{n}")), num(r, &format!("LvMax_{n}")));
                let lv = if a == b {
                    format!("Lv.{}", fmt_num(a))
                } else {
                    format!("Lv.{}〜{}", fmt_num(a), fmt_num(b))
                };
                spawns.entry(low(p)).or_default().push((
                    format!("{lv}　{name}　{kind}{when}"),
                    a,
                    b,
                    time,
                ));
            }
        }
    }
    let mut unique: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (_, r) in cx.rows("DT_PalCombiUnique") {
        if let (Some(a), Some(b), Some(c)) = (
            text(r, "ParentTribeA"),
            text(r, "ParentTribeB"),
            text(r, "ChildCharacterID"),
        ) {
            unique
                .entry(low(c))
                .or_default()
                .push((a.to_owned(), b.to_owned()));
        }
    }
    let waza: HashMap<String, &Value> = cx
        .rows("DT_WazaDataTable")
        .iter()
        .filter_map(|(_, r)| text(r, "WazaType").map(|w| (low(w), r)))
        .collect();
    let passive_rows: HashMap<String, &Value> = cx
        .rows("DT_PassiveSkill_Main")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();
    let partner: HashMap<String, &Value> = cx
        .rows("DT_PartnerSkillParameter")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();

    // The highest value of each stat among the main Pals, for bars.
    const STATS: [&str; 10] = [
        "HP",
        "ShotAttack",
        "MeleeAttack",
        "Defense",
        "CraftSpeed",
        "Support",
        "Stamina",
        "RideSprintSpeed",
        "TransportSpeed",
        "Rarity",
    ];
    let mut top: HashMap<&str, f64> = HashMap::new();
    for (id, r) in cx.rows("DT_PalMonsterParameter") {
        if field(r, "IsPal") == &Value::Bool(true)
            && num(r, "ZukanIndex") > 0.
            && x.pal(id).is_some()
        {
            for s in STATS {
                let v = top.entry(s).or_default();
                *v = v.max(num(r, s));
            }
        }
    }
    let bar = |r: &Value, s: &str, label: &str| {
        let v = num(r, s);
        line(label, fmt_num(v)).with(Visual::Bar {
            value: v,
            max: top.get(s).copied().unwrap_or(v).max(v),
        })
    };
    // Where a mount carries its rider, from the game's own first line of
    // the partner skill in the source (Japanese) table, whatever the
    // display language: on land, in the air or on water. A mount on water
    // moves at its swimming dash, the others at their riding sprint.
    let source_desc = cx.t.get("dt_palfirstactivatedinfotext");
    let ride = |id: &str, r: &Value| -> Option<Ride> {
        let table = source_desc?;
        let base = strip_variant(id);
        let first = [
            text(r, "OverridePartnerSkillDescTextID").map(str::to_owned),
            Some(format!("PAL_FIRST_SPAWN_DESC_{id}")),
            Some(format!("PAL_FIRST_SPAWN_DESC_{base}")),
        ]
        .into_iter()
        .flatten()
        .find_map(|k| text(table.row(&k)?, "TextData").map(str::to_owned))?;
        let first = first.lines().next()?.to_owned();
        if !first.contains("ライド") {
            return None;
        }
        Some(if first.contains("空") {
            Ride::Air
        } else if first.contains("水上") || first.contains("水中") {
            Ride::Water
        } else {
            Ride::Land
        })
    };
    let mut ride_top = [0f64; 3];
    for (id, r) in cx.rows("DT_PalMonsterParameter") {
        if field(r, "IsPal") == &Value::Bool(true)
            && num(r, "ZukanIndex") > 0.
            && x.pal(id).is_some()
            && let Some(kind) = ride(id, r)
        {
            let v = num(r, kind.column());
            ride_top[kind as usize] = ride_top[kind as usize].max(v);
        }
    }
    let ride_line = |id: &str, r: &Value| {
        let kind = ride(id, r)?;
        let v = num(r, kind.column());
        Some(line(kind.label(), fmt_num(v)).with(Visual::Bar {
            value: v,
            max: ride_top[kind as usize].max(v),
        }))
    };

    // Variants without their own Paldeck number sit with their base form.
    let numbers: HashMap<String, i64> = cx
        .rows("DT_PalMonsterParameter")
        .iter()
        .map(|(k, r)| (low(k), num(r, "ZukanIndex") as i64))
        .filter(|(_, n)| *n > 0)
        .collect();
    let mut main = vec![];
    let mut other = vec![];
    for (id, r) in cx.rows("DT_PalMonsterParameter") {
        let named = x.pal(id).is_some();
        let zukan = num(r, "ZukanIndex") as i64;
        let is_pal = field(r, "IsPal") == &Value::Bool(true);
        let primary = is_pal && zukan > 0 && named;
        let name = {
            let base = cx.pal_name(id);
            match text(r, "NamePrefixID").and_then(|k| x.get(k)) {
                Some(prefix) if !primary => format!("{} {base}", x.rich(prefix)),
                _ => base,
            }
        };
        let suffix = text(r, "ZukanIndexSuffix").unwrap_or("");
        let no = if zukan > 0 {
            format!("No.{zukan:03}{suffix}")
        } else {
            "—".into()
        };
        let raw_elements: Vec<&str> = ["ElementType1", "ElementType2"]
            .iter()
            .filter_map(|f| text(r, f))
            .collect();
        let elements: Vec<String> = raw_elements.iter().map(|e| x.element(e)).collect();
        let element_marks: Vec<(u8, String)> = raw_elements
            .iter()
            .zip(&elements)
            .filter_map(|(e, n)| Some((element_index(e)?, n.clone())))
            .collect();
        let male = num(r, "MaleProbability");
        let mut sections = vec![];
        let mut basic = vec![
            line("図鑑番号", no.clone()),
            line("属性", elements.join("・")).with(Visual::Elements(element_marks)),
            line("サイズ", text(r, "Size").unwrap_or("—")),
            bar(r, "Rarity", "レア度"),
            line("系統", genus(text(r, "GenusCategory").unwrap_or("—"))),
            line("食事量", fmt_num(num(r, "FoodAmount"))),
            line("最大満腹度", fmt_num(num(r, "MaxFullStomach"))),
            line(
                "売値（金貨）",
                format!(
                    "Lv.1 {} ／ Lv.{} {}",
                    fmt_num(pal_sell_price(num(r, "Price"), 1.) as f64),
                    fmt_num(crate::assets::baseline("CharacterMaxLevel")),
                    fmt_num(pal_sell_price(
                        num(r, "Price"),
                        crate::assets::baseline("CharacterMaxLevel")
                    ) as f64)
                ),
            ),
            line("捕獲率補正", fmt_num(num(r, "CaptureRateCorrect"))),
            line("配合ランク", fmt_num(num(r, "CombiRank"))),
            line(
                "オスの確率",
                format!("{}%（メス {}%）", fmt_num(male), fmt_num(100. - male)),
            )
            .with(Visual::Sex(male)),
            line("内部 ID", id.clone()),
        ];
        for (flag, label) in [
            ("Nocturnal", "夜行性"),
            ("IgnoreCombi", "配合不可"),
            ("IsBoss", "ボス"),
            ("IsTowerBoss", "塔のボス"),
            ("IsRaidBoss", "襲撃ボス"),
            ("IsUncapturable", "捕獲不可"),
            ("Predator", "捕食者"),
            ("Edible", "食用"),
        ] {
            if field(r, flag) == &Value::Bool(true) {
                basic.push(line(label, "はい"));
            }
        }
        sections.extend(section("基本情報", basic));

        // Partner skill: name, description with rank values.
        let mut ps = vec![];
        let base = strip_variant(id);
        let ps_name = text(r, "OverridePartnerSkillNameTextID")
            .and_then(|k| x.get(k).map(|s| x.rich(s)))
            .or_else(|| x.get(&format!("PARTNERSKILL_{id}")).map(|s| x.rich(s)))
            .or_else(|| x.get(&format!("PARTNERSKILL_{base}")).map(|s| x.rich(s)));
        if let Some(n) = ps_name {
            ps.push(line("名称", n).with(Visual::Partner(id.clone())));
        }
        // A variant's own row may carry no rank values (predators), and
        // some Pals keep theirs under another row (`BOSS_<id>_otomo`): each
        // tag takes its values from the first row that has them.
        let params: Vec<&Value> = [
            low(id),
            low(base),
            low(&format!("BOSS_{base}_otomo")),
            low(&format!("BOSS_{base}")),
        ]
        .iter()
        .filter_map(|k| partner.get(k).copied())
        .collect();
        let param = params
            .iter()
            .find(|p| !field(p, "TextReferencePassiveSkills").list().is_empty())
            .copied();
        let fill =
            |d: &str, rank: Option<usize>, append: &dyn Fn(&str, usize) -> Option<String>| {
                let mut d = d.to_owned();
                for p in &params {
                    d = reference_values(&d, Some(p), &passive_rows, rank);
                }
                for p in &params {
                    d = rank_values(&d, Some(p), &passive_rows, rank, append);
                }
                rank_values(&d, None, &passive_rows, rank, append)
            };
        let desc = text(r, "OverridePartnerSkillDescTextID")
            .and_then(|k| x.get(k))
            .or_else(|| x.get(&format!("PAL_FIRST_SPAWN_DESC_{id}")))
            .or_else(|| x.get(&format!("PAL_FIRST_SPAWN_DESC_{base}")));
        let mut partner_ranks = vec![];
        if let Some(d) = desc {
            let d = x.rich(d);
            let append = |key: &str, rank: usize| {
                cx.table("DT_PartnerSkillAppendText")?
                    .row(&format!("{key}_Rank_{rank}"))
                    .and_then(|r| text(r, "TextData"))
                    .map(|s| x.rich(s))
            };
            ps.push(line("効果", fill(&d, None, &append)));
            partner_ranks = (1..=5).map(|rank| fill(&d, Some(rank), &append)).collect();
        }
        // The marks the status screen shows, what the skill needs and whom
        // it waits for, from the first row that has each.
        let flag = |f: &str| params.iter().any(|p| field(p, f) == &Value::Bool(true));
        let marks: Vec<Trait> = [
            ("bIsRideable_ForUI", Trait::Ride),
            ("bHasBaseCampEffect_ForUI", Trait::BaseCamp),
            ("bIsFunnelPal_ForUI", Trait::Funnel),
        ]
        .into_iter()
        .filter(|(f, _)| flag(f))
        .map(|(_, m)| m)
        .collect();
        if !marks.is_empty() {
            ps.push(
                line(
                    "特徴",
                    marks
                        .iter()
                        .map(|m| m.words())
                        .collect::<Vec<_>>()
                        .join("・"),
                )
                .with(Visual::Traits(marks)),
            );
        }
        let needs: Vec<(String, String)> = params
            .iter()
            .flat_map(|p| field(p, "RestrictionItems").list())
            .filter_map(key)
            .map(|i| (i.to_owned(), x.item(i).unwrap_or_else(|| i.to_owned())))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !needs.is_empty() {
            let each = x
                .get("STATUS_REQUIRE_PARTNERSKILL_ITEM")
                .unwrap_or("「{LockItemName}」が必要");
            ps.push(
                line(
                    "必要なもの",
                    needs
                        .iter()
                        .map(|(_, n)| each.replace("{LockItemName}", n))
                        .collect::<Vec<_>>()
                        .join("・"),
                )
                .with(Visual::Set(
                    needs
                        .iter()
                        .map(|(i, n)| tile(Cat::Item, i, n.clone(), None))
                        .collect(),
                )),
            );
        }
        let mut waits = BTreeSet::new();
        let mut wait_pals: Vec<Tile> = vec![];
        let mut wait_elements: Vec<(u8, String)> = vec![];
        for p in &params {
            for set in field(p, "PassiveSkills").list() {
                for sk in field(set, "SkillAndParametersArray").list() {
                    let cond = field(field(sk, "Parameters"), "OtherOtomoConditionParam");
                    for t in field(cond, "PalTribeIds").list() {
                        if let Some(t) = t.text().or_else(|| key(t)) {
                            let t = bare(t);
                            let name = x.pal(t).unwrap_or_else(|| t.to_owned());
                            if waits.insert(name.clone()) {
                                wait_pals.push(tile(Cat::Pal, t, name, None));
                            }
                        }
                    }
                    let mut elements: Vec<&Value> =
                        field(cond, "TargetElementTypes").list().iter().collect();
                    elements.push(field(cond, "TargetElementType"));
                    for e in elements {
                        if let Some(e) = e.text() {
                            let name = x.element(bare(e));
                            if waits.insert(format!("{name}のパル"))
                                && let Some(k) = element_index(bare(e))
                            {
                                wait_elements.push((k, name));
                            }
                        }
                    }
                }
            }
        }
        if !waits.is_empty() {
            ps.push(
                line(
                    "条件",
                    format!(
                        "手持ちに{}がいると効果が上がる",
                        waits.into_iter().collect::<Vec<_>>().join("・")
                    ),
                )
                .with(Visual::Waits {
                    pals: wait_pals,
                    elements: wait_elements,
                }),
            );
        }
        if let Some(p) = param {
            for (rank, set) in field(p, "TextReferencePassiveSkills")
                .list()
                .iter()
                .enumerate()
            {
                let ids: Vec<String> = field(set, "PassiveSkillIds")
                    .list()
                    .iter()
                    .filter_map(key)
                    .filter(|k| !k.starts_with("Dummy_"))
                    .map(|k| {
                        let row = passive_rows.get(&low(k));
                        let fx = row.map(|r| effects(x, r)).unwrap_or_default();
                        if fx.is_empty() { k.to_owned() } else { fx }
                    })
                    .collect();
                if !ids.is_empty() {
                    ps.push(line(format!("ランク {}", rank + 1), ids.join("　")));
                }
            }
        }
        sections.extend(section("パートナースキル", ps));

        let mut work = vec![];
        for (index, w) in WORKS.iter().enumerate() {
            let lv = num(r, &format!("WorkSuitability_{w}"));
            if lv > 0. {
                work.push(
                    line(x.work(w), format!("Lv.{}", fmt_num(lv))).with(Visual::Work {
                        index,
                        level: lv as u8,
                    }),
                );
            }
        }
        sections.extend(section("作業適性", work));

        let (hp, atk, def) = (num(r, "HP"), num(r, "ShotAttack"), num(r, "Defense"));
        let n = crate::assets::baseline;
        let top = n("CharacterMaxLevel");
        let talent = |iv: f64| 1. + iv * n("StatusCalculate_Talent_PerAdd");
        // The game's level-scaled values at the top level, cut to whole
        // points, without stars, trust or passives.
        let hp_at = |iv: f64| {
            ((hp * talent(iv) + n("StatusCalculate_TribePlus_HP"))
                * n("StatusCalculate_LevelMultiply_HP")
                * top
                + n("StatusCalculate_ConstPlus_HP"))
            .trunc()
        };
        let other_at = |v: f64, scale: &str, add: &str, iv: f64| {
            (v * talent(iv) * n(scale) * top + n(add)).trunc()
        };
        let atk_at = |iv| {
            other_at(
                atk,
                "StatusCalculate_LevelMultiply_Attack",
                "StatusCalculate_ConstPlus_Attack",
                iv,
            )
        };
        let def_at = |iv| {
            other_at(
                def,
                "StatusCalculate_LevelMultiply_Defense",
                "StatusCalculate_ConstPlus_Defense",
                iv,
            )
        };
        // Work speed as the status screen shows it, from no star to four.
        let craft = (num(r, "CraftSpeed") * n("StatusCalculate_TribeMultiply_CraftSpeed")).trunc();
        let craft_top = (craft
            * (1. + f64::from(crate::gate::CRAFT_STAR) * (n("CharacterMaxRank") - 1.)))
            .trunc();
        let stats = vec![
            bar(r, "HP", "HP"),
            bar(r, "ShotAttack", "攻撃"),
            bar(r, "MeleeAttack", "近接攻撃"),
            bar(r, "Defense", "防御"),
            bar(r, "CraftSpeed", "作業速度"),
            bar(r, "Support", "サポート"),
            bar(r, "Stamina", "スタミナ"),
            line(
                format!("Lv.{top} の HP"),
                format!("{}〜{}", fmt_num(hp_at(0.)), fmt_num(hp_at(100.))),
            ),
            line(
                format!("Lv.{top} の攻撃"),
                format!("{}〜{}", fmt_num(atk_at(0.)), fmt_num(atk_at(100.))),
            ),
            line(
                format!("Lv.{top} の防御"),
                format!("{}〜{}", fmt_num(def_at(0.)), fmt_num(def_at(100.))),
            ),
            line(
                "ステータス画面の作業速度",
                format!("{}〜{}（★0〜★4）", fmt_num(craft), fmt_num(craft_top)),
            ),
            line(
                "歩行／走行速度",
                format!(
                    "{} / {}",
                    fmt_num(num(r, "WalkSpeed")),
                    fmt_num(num(r, "RunSpeed"))
                ),
            ),
            bar(r, "TransportSpeed", "運搬速度"),
            line(
                "泳ぎ／泳ぎダッシュ",
                format!(
                    "{} / {}",
                    fmt_num(num(r, "SwimSpeed")),
                    fmt_num(num(r, "SwimDashSpeed"))
                ),
            ),
        ];
        let mut stats = stats;
        if let Some(l) = ride_line(id, r) {
            // Beside the walking and running speeds.
            let at = stats
                .iter()
                .position(|l| l.label == "運搬速度")
                .unwrap_or(stats.len());
            stats.insert(at, l);
        }
        sections.extend(section(
            "ステータス（Lv.80 は個体値 0〜100、強化・パッシブなし）",
            stats,
        ));

        let fixed: Vec<Line> = (1..=4)
            .filter_map(|n| text(r, &format!("PassiveSkill{n}")))
            .map(|p| {
                let fx = passive_rows
                    .get(&low(p))
                    .map(|r| effects(x, r))
                    .unwrap_or_default();
                link(
                    x.passive(p).unwrap_or_else(|| p.to_owned()),
                    fx,
                    Cat::Passive,
                    p,
                )
                .with(Visual::Skill {
                    id: p.to_owned(),
                    passive: true,
                    level: None,
                })
            })
            .collect();
        sections.extend(section("固定パッシブ", fixed));

        let mut moves = learn.get(&low(id)).cloned().unwrap_or_default();
        moves.sort();
        let mut lm = vec![];
        for (lv, w) in moves {
            let id_w = w.rsplit("::").next().unwrap_or(&w).to_owned();
            let info = waza
                .get(&low(&id_w))
                .map(|r| waza_summary(x, r))
                .unwrap_or_default();
            lm.push(
                link(
                    format!(
                        "Lv.{lv}　{}",
                        x.skill(&id_w).unwrap_or_else(|| id_w.clone())
                    ),
                    info,
                    Cat::Active,
                    &id_w,
                )
                .with(Visual::Skill {
                    id: id_w.clone(),
                    passive: false,
                    level: Some(lv),
                }),
            );
        }
        sections.extend(section("レベルで覚えるスキル", lm));
        // The base species shows its lucky form's row.
        let egg: Vec<Line> = eggs
            .get(&low(id))
            .or_else(|| eggs.get(&format!("boss_{}", low(id))))
            .into_iter()
            .flatten()
            .map(|w| {
                let w = bare(w);
                link(
                    x.skill(w).unwrap_or_else(|| w.to_owned()),
                    "",
                    Cat::Active,
                    w,
                )
                .with(Visual::Skill {
                    id: w.to_owned(),
                    passive: false,
                    level: None,
                })
            })
            .collect();
        // DT_WazaMasterTamago: a lucky wild pal (0.1 %) appears with one
        // of these, drawn evenly; equipped, it is inherited.
        sections.extend(section("ラッキー個体の追加技（出現時に 1 つ）", egg));

        // Drops by source and level, so each grid shares one condition.
        let mut dl: Vec<(String, Vec<Line>)> = vec![];
        let mut drop_to = |title: String, l: Line| match dl.iter_mut().find(|(t, _)| *t == title) {
            Some((_, v)) => v.push(l),
            None => dl.push((title, vec![l])),
        };
        for (label, key) in [
            ("通常", low(id)),
            ("ボス個体", low(&format!("BOSS_{base}"))),
        ] {
            if label != "通常" && low(id) == key {
                continue;
            }
            for d in drops.get(&key).into_iter().flatten() {
                for n in 1..=10 {
                    if let Some(item) = text(d, &format!("ItemId{n}")) {
                        let rate = num(d, &format!("Rate{n}"));
                        if rate <= 0. {
                            continue;
                        }
                        let (a, b) = (num(d, &format!("min{n}")), num(d, &format!("Max{n}")));
                        let qty = range(a, b);
                        let lv = num(d, "Level");
                        let lv = if lv > 0. {
                            format!("　Lv.{} 以上", fmt_num(lv))
                        } else {
                            String::new()
                        };
                        let head = if label == "通常" { "" } else { label };
                        let mut t = tile(Cat::Item, item, cx.item_name(item), Some(qty.clone()));
                        t.rate = Some(rate);
                        drop_to(
                            format!(
                                "ドロップ{}{head}{lv}",
                                if head.is_empty() { "" } else { "　" }
                            ),
                            tile_line(
                                format!("{label}　{}", cx.item_name(item)),
                                format!("{qty} 個　{}%{lv}", fmt_num(rate)),
                                t,
                            ),
                        );
                    }
                }
                if let Some(area) = text(d, "AreaType") {
                    for n in 1..=10 {
                        if let Some(item) = text(d, &format!("AreaItemId{n}")) {
                            let rate = num(d, &format!("AreaRate{n}"));
                            if rate <= 0. {
                                continue;
                            }
                            let (a, b) = (
                                num(d, &format!("AreaMin{n}")),
                                num(d, &format!("AreaMax{n}")),
                            );
                            let mut t =
                                tile(Cat::Item, item, cx.item_name(item), Some(range(a, b)));
                            t.rate = Some(rate);
                            drop_to(
                                format!("ドロップ　{label}・{area}"),
                                tile_line(
                                    format!("{label}（{area}）　{}", cx.item_name(item)),
                                    format!("{} 個　{}%", range(a, b), fmt_num(rate)),
                                    t,
                                ),
                            );
                        }
                    }
                }
            }
        }
        for (title, lines) in dl {
            sections.extend(section(title, lines));
        }

        let mut sp: Vec<Line> = vec![];
        for k in [low(id), low(&format!("BOSS_{base}"))] {
            let alpha = k != low(id);
            for (s, a, b, time) in spawns.get(&k).into_iter().flatten() {
                let l =
                    line(if alpha { "ボス個体" } else { "野生" }, s.clone()).with(Visual::Spawn {
                        min: *a,
                        max: *b,
                        time: *time,
                        alpha,
                    });
                if !sp.iter().any(|o| o.value == l.value && o.label == l.label) {
                    sp.push(l);
                }
            }
        }
        sp.truncate(60);
        if let Some((day, night)) = habitats.remove(&low(id)) {
            let says = match (day.len(), night.len()) {
                (d, _) if day == night => format!("昼と夜で同じ {d} 地点"),
                (d, 0) => format!("昼だけ {d} 地点"),
                (0, n) => format!("夜だけ {n} 地点"),
                (d, n) => format!("昼 {d} 地点・夜 {n} 地点"),
            };
            sections.extend(section(
                "生息地",
                vec![line("分布図", says).with(Visual::Habitat { day, night })],
            ));
        }
        sections.extend(section("出現（スポナー）", sp));
        sections.extend(section("檻・釣り", caught(cx, id)));

        let uq: Vec<Line> = unique
            .get(&low(id))
            .into_iter()
            .flatten()
            .map(|(a, b)| {
                line(
                    "特殊配合",
                    format!("{} と {}", cx.pal_name(a), cx.pal_name(b)),
                )
                .with(Visual::Pair {
                    a: low(bare(a)),
                    b: low(bare(b)),
                    a_male: None,
                    child: low(id),
                    special: true,
                })
            })
            .collect();
        sections.extend(section("特殊配合", uq));
        let born: &[&Pairing] = cx.born.get(low(id).as_str()).map_or(&[], Vec::as_slice);
        let mut bl: Vec<Line> = born
            .iter()
            .take(40)
            .map(|p| {
                let (ga, gb, a_male) = match p.gender {
                    1 => ("（オス）", "（メス）", Some(true)),
                    2 => ("（メス）", "（オス）", Some(false)),
                    _ => ("", "", None),
                };
                line(
                    format!("{}{ga} と {}{gb}", cx.pal_name(&p.a), cx.pal_name(&p.b)),
                    if p.special { "特殊配合" } else { "" },
                )
                .with(Visual::Pair {
                    a: p.a.clone(),
                    b: p.b.clone(),
                    a_male,
                    child: p.child.clone(),
                    special: p.special,
                })
            })
            .collect();
        if born.len() > 40 {
            bl.push(line(
                "",
                format!(
                    "ほか {} 組。配合シミュレーターで親を指定して確認できます。",
                    born.len() - 40
                ),
            ));
        }
        if !born.is_empty() {
            bl.insert(0, line("組み合わせ", format!("{} 組", born.len())));
        }
        sections.extend(section("配合で生まれる組み合わせ", bl));

        if let Some(d) = x
            .desc(&format!("PAL_LONG_DESC_{id}"))
            .or_else(|| x.desc(&format!("PAL_LONG_DESC_{base}")))
        {
            let mut lines = vec![];
            if let Some(short) = x
                .desc(&format!("PAL_SHORT_DESC_{id}"))
                .or_else(|| x.desc(&format!("PAL_SHORT_DESC_{base}")))
            {
                lines.push(x.ink_line("ひとこと", short));
            }
            lines.push(x.ink_line("", d));
            sections.extend(section("図鑑の説明", lines));
        }
        sections.push(raw("DT_PalMonsterParameter", r));

        let entry = Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            name: name.clone(),
            subtitle: format!("{no}　{}", elements.join("・")),
            icon: Icon::Pal(id.clone()),
            search: low(&format!("{name} {id} {no} {}", elements.join(" "))),
            sections,
        };
        let entry = Entry {
            partner_ranks,
            ..entry
        };
        if primary {
            main.push((zukan, suffix.to_owned(), entry));
        } else {
            let n = if zukan > 0 {
                zukan
            } else {
                numbers
                    .get(&low(strip_variant(id)))
                    .copied()
                    .unwrap_or(i64::MAX)
            };
            other.push((n, suffix.to_owned(), entry));
        }
    }
    main.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    other.sort_by(|a, b| (a.0, &a.1, &a.2.id).cmp(&(b.0, &b.1, &b.2.id)));
    (
        main.into_iter().map(|(_, _, e)| e).collect(),
        other.into_iter().map(|(_, _, e)| e).collect(),
    )
}

/// `{ReferencePassive1_EffectValue1}` → the rank 1–5 values of that passive.
fn reference_values(
    desc: &str,
    param: Option<&Value>,
    passives: &HashMap<String, &Value>,
    rank: Option<usize>,
) -> String {
    let mut out = desc.to_owned();
    let Some(p) = param else {
        return out;
    };
    let ranks = field(p, "TextReferencePassiveSkills").list();
    for k in 1..=4 {
        for v in 1..=4 {
            let tag = format!("{{ReferencePassive{k}_EffectValue{v}}}");
            if !out.contains(&tag) {
                continue;
            }
            let values: Vec<f64> = ranks
                .iter()
                .filter_map(|set| {
                    let id = field(set, "PassiveSkillIds")
                        .list()
                        .get(k - 1)
                        .and_then(key)?;
                    Some(num(passives.get(&low(id))?, &format!("EffectValue{v}")))
                })
                .collect();
            let values = match rank {
                Some(r) => values.get(r - 1).copied().into_iter().collect(),
                None => values,
            };
            let shown = match (values.first(), values.last()) {
                (Some(a), Some(b)) if a != b => format!("{}〜{}", fmt_num(*a), fmt_num(*b)),
                (Some(a), _) => fmt_num(*a),
                _ => continue,
            };
            out = out.replace(&tag, &shown);
        }
    }
    out
}

/// Fill the rank tags of a partner skill text: `{PassiveK_EffectValueV}`
/// from the K-th passive of each rank, the active skill's values by rank
/// and `{ReferenceMsgId_X}` from the appended texts. With `rank`, that
/// level's values; without, the range over levels 1–5 and the appended
/// text of level 5. Lines left empty are dropped.
fn rank_values(
    desc: &str,
    param: Option<&Value>,
    passives: &HashMap<String, &Value>,
    rank: Option<usize>,
    append: &dyn Fn(&str, usize) -> Option<String>,
) -> String {
    let mut out = desc.to_owned();
    let shown = |values: Vec<f64>| -> Option<String> {
        let values: Vec<f64> = match rank {
            Some(r) => values.get(r - 1).copied().into_iter().collect(),
            None => values,
        };
        let (lo, hi) = (values.first()?, values.last()?);
        Some(if lo == hi {
            fmt_num(*lo)
        } else {
            format!("{}〜{}", fmt_num(*lo), fmt_num(*hi))
        })
    };
    if let Some(p) = param {
        let ranks = field(p, "PassiveSkills").list();
        for k in 1..=4 {
            for v in 1..=4 {
                let tag = format!("{{Passive{k}_EffectValue{v}}}");
                if !out.contains(&tag) {
                    continue;
                }
                let values = ranks
                    .iter()
                    .filter_map(|set| {
                        let id = field(set, "SkillAndParametersArray")
                            .list()
                            .get(k - 1)
                            .map(|s| field(s, "SkillName"))
                            .and_then(key)?;
                        Some(num(passives.get(&low(id))?, &format!("EffectValue{v}")))
                    })
                    .collect();
                if let Some(text) = shown(values) {
                    out = out.replace(&tag, &text);
                }
            }
        }
        let active = field(p, "ActiveSkill");
        for (tag, name) in [
            (
                "{ActiveSkillMainValueByRank}",
                "ActiveSkill_MainValueByRank",
            ),
            (
                "{ActiveSkillOverWriteEffectTime}",
                "ActiveSkill_OverWriteEffectTimeByRank",
            ),
        ] {
            if out.contains(tag) {
                let values = field(active, name)
                    .list()
                    .iter()
                    .filter_map(Value::number)
                    .collect();
                if let Some(text) = shown(values) {
                    out = out.replace(tag, &text);
                }
            }
        }
    }
    while let Some(i) = out.find("{ReferenceMsgId_") {
        let Some(end) = out[i..].find('}') else { break };
        let key = &out[i + "{ReferenceMsgId_".len()..i + end];
        let text = append(key, rank.unwrap_or(5))
            .map(|t| match rank {
                // Level 5's extra, said as such: （Lv.5 でダメージ増加：特大）.
                None if !t.is_empty() => {
                    let inner = t
                        .trim()
                        .trim_start_matches(['（', '('])
                        .trim_end_matches(['）', ')']);
                    format!("（Lv.5 で{inner}）")
                }
                _ => t,
            })
            .unwrap_or_default();
        out.replace_range(i..i + end + 1, &text);
    }
    // The game breaks some sentences mid-way (after 「、」) to fit its
    // panel: those join again; a sentence ends a line.
    let mut lines: Vec<String> = vec![];
    for l in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match lines.last_mut() {
            Some(last) if last.ends_with('、') => last.push_str(l),
            _ => lines.push(l.to_owned()),
        }
    }
    lines.join("\n")
}

fn effects(x: &Texts, r: &Value) -> String {
    let mut parts = vec![];
    for n in 1..=4 {
        if let Some(t) = text(r, &format!("EffectType{n}")).filter(|t| !t.starts_with("Dummy_")) {
            let v = num(r, &format!("EffectValue{n}"));
            let target = text(r, &format!("TargetType{n}")).unwrap_or("");
            let target = match target {
                "ToSelf" => "",
                "ToTrainer" => "（プレイヤー）",
                "ToSelfAndTrainer" => "（自身とプレイヤー）",
                "ToBuildObject" => "（建築物）",
                "ToBaseCampPal" => "（拠点のパル）",
                "ToOtomo" => "（手持ちのパル）",
                "ToActiveOtomo" => "（出しているパル）",
                "ToTrainerAndOtomo" => "（プレイヤーと手持ち）",
                o => o,
            };
            parts.push(format!("{}{target}", effect_text(&effect_name(t, x), v)));
        }
    }
    parts.join("、")
}

fn range(a: f64, b: f64) -> String {
    if a == b {
        fmt_num(a)
    } else {
        format!("{}〜{}", fmt_num(a), fmt_num(b))
    }
}

/// Japanese labels for the common passive effect types; others stay raw.
fn effect_name(t: &str, x: &Texts) -> String {
    let fixed = match t {
        "ShotAttack" => "攻撃",
        "MeleeAttack" => "近接攻撃",
        "Defense" => "防御",
        "MaxHP" => "最大HP",
        "CraftSpeed" => "作業速度",
        "MoveSpeed" => "移動速度",
        "Stamina" | "MaxSP" => "スタミナ",
        "FullStomach_Decrease" | "FullStomachDecreaseRate" => "満腹度減少",
        "Sanity_Decrease" | "SanityDecreaseRate" => "SAN 減少",
        "CollectItem" => "採集量",
        "LogSpeed" | "Deforest" => "伐採",
        "MiningSpeed" | "Mining" => "採掘",
        "FullStomatch_Decrease" => "満腹度減少",
        "AttackSpeedUp" => "攻撃速度",
        "AdditionalEffect_Poison" => "毒の付与",
        "DamageRateByEquippedWeapon" => "装備武器のダメージ",
        "Fishing_StartProgressAdd" => "釣りの開始時の進行度",
        "Fishing_SuccessAmountUp" => "釣りの獲得数",
        "GainItemDrop" => "ドロップ数",
        "LifeSteal" => "HP 吸収",
        "MeatCutAddItemDrop" => "解体時の追加ドロップ",
        "ActiveSkillCoolTime_Decrease" => "技のクールタイム短縮",
        "AirDash" => "空中ダッシュ",
        "AttackRateHPThreshold" => "HP が少ないときの攻撃",
        "AutoHPRegeneRate" => "HP 自然回復量",
        "AvoidDurationUp_EquipSkill" => "回避の無敵時間（技）",
        "AvoidDurationUp_PartnerSkill" => "回避の無敵時間（パートナースキル）",
        "BodyPartsWeakDamage" => "弱点部位へのダメージ",
        "BreedSpeed" | "BreedSpeed_InBaseCamp" => "配合速度",
        "BulletHit_StackBuff" => "命中ごとの強化",
        "CaptureBall" | "CaptureLevel" => "捕獲力",
        "CaptureLevel_SneakBonus" => "背後からの捕獲力",
        "ClimbMoveSpeedRate" => "登る速さ",
        "CollectItemDrop" => "採集量",
        "CollectItemDrop_NaturalObject" => "自然物の採集量",
        "CrimeDisable" => "犯罪にならない",
        "DamageRateByHighHP" => "HP が多いときのダメージ",
        "DamageRateToHuman" => "人間へのダメージ",
        "DamageRateToPal" => "パルへのダメージ",
        "DamageUpPartnerSkillAttack" => "パートナースキルのダメージ",
        "DamageUpToNonBattleEnemy" => "戦闘中でない敵へのダメージ",
        "DamageUp_LastBullet" => "最後の 1 発のダメージ",
        "Dance_StackBuff" => "ダンスごとの強化",
        "DefeatEnemy_DropMoney" => "敵を倒したときのお金",
        "DefeatEnemy_StackBuff" => "敵を倒すごとの強化",
        "Defuser_ExplosiveSpore" => "爆発胞子の解除",
        "EggAlphaConversion" => "孵化でボス個体になる",
        "EggObtainExtraEgg" => "タマゴの追加入手",
        "EnemySightDetectionRate" => "敵に見つかりやすさ",
        "EquipmentDurabilityRate" => "装備の耐久の減り",
        "ExplosionResist" => "爆発耐性",
        "FallDamageRate" => "落下ダメージ",
        "FishingSalvage_ItemDrop" => "釣りの引き揚げ品",
        "Fishing_EnemyAddDrop" => "釣った敵の追加ドロップ",
        "Fishing_FailedAmountDown" => "釣りの失敗の減り",
        "Fishing_GoodTalentPalProbability" => "釣りで個体値の高いパル",
        "Fishing_ItemAddDrop" => "釣りの追加アイテム",
        "Fishing_SearchProbabilityRateInNight" => "夜の釣り場の見つけやすさ",
        "ForYakushimaDefenceRate" => "桜島の敵からのダメージ",
        "FriendshipPoint_Increase" => "信頼度の上がり",
        "GainItemDrop_BountyProof" => "手配書の証の入手数",
        "HealTarget_AttackUp" => "回復した相手の攻撃",
        "InvalidToxicGas" => "毒ガス無効",
        "ItemWeightReduction" => "アイテムの重さ軽減",
        "JumpCount_Increase" => "ジャンプ回数",
        "KnockbackInvalid_ForPassiveSkill" => "ノックバック無効",
        "LabResearchSpeed" => "研究速度",
        "LavaDamageInvalid" => "溶岩ダメージ無効",
        "LeanBackInvalid_ForPassiveSkill" => "のけぞり無効",
        "LifeDrainPower_AttackUp" => "HP 吸収と攻撃",
        "LowGravity" => "低重力",
        "MaxInventoryWeight" => "所持重量",
        "MeleeAlwaysWeakPoint" => "近接攻撃が常に弱点",
        "MeleeAttackSpeedUp" => "近接攻撃の速さ",
        "MeleeDamageUp" => "近接攻撃のダメージ",
        "MeleeStaminaFree" => "近接攻撃でスタミナを使わない",
        "MutationRate" => "突然変異の確率",
        "NightOwl" => "夜型",
        "OperatingTableCost_Increase" => "手術の費用",
        "PalEggHatchingSpeed" => "孵化速度",
        "PalExp_Increase" => "パルの経験値",
        "PalGear" => "パルの装備",
        "PalSP_Increase" => "パルのスタミナ",
        "PartnerSkillCoolTime_Decrease" => "パートナースキルのクールタイム短縮",
        "PartnerSkillExecuting_AttackDefenseUp" => "パートナースキル中の攻撃・防御",
        "PlayerLowHealthBlast" => "HP が少ないときの爆発",
        "PlayerSP_DecreaseRate" => "スタミナ消費",
        "PlayerShield_RecoverStartTimeRate" => "シールド回復までの時間",
        "Player_ArrowExplosion" => "矢の爆発",
        "RecoverHPOnHPThreshold" => "HP が少ないときの回復",
        "Regene_HP" | "Regene_HP_Rate" => "HP 回復",
        "ReloadSpeedUp" => "リロード速度",
        "ResistAdditionalEffect_All" => "すべての状態異常の耐性",
        "RideDamageInvalid_ForTrainer" => "騎乗中のダメージ無効",
        "RideJumpCount_Increase" => "騎乗中のジャンプ回数",
        "Sanity_DecreaseInvalid" => "SAN 減少なし",
        "SelfDeathAddItemDrop" => "倒されたときの追加ドロップ",
        "ShieldDamageCutRate" => "シールドのダメージ軽減",
        "ShopBuyPrice_Money_Increase" => "店の買値",
        "ShopSellPrice_Money_Increase" => "店の売値",
        "SphereRecovery" => "スフィアの回収",
        "SwimSpeed" => "泳ぐ速さ",
        "SyncroPassiveWhenCapture" => "捕獲時のパッシブ継承",
        "TemperatureInvalid_Cold" => "寒さ無効",
        "TemperatureInvalid_Heat" => "暑さ無効",
        "TemperatureResist_Cold" => "寒さ耐性",
        "TemperatureResist_Heat" => "暑さ耐性",
        "WorkSuitabilityAddRank_MonsterFarm" => "牧場の作業適性",
        "WorldTreeDecayImmunity" => "世界樹の木・岩で消滅しない",
        "CurveType" => "スフィアの曲がり",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.into();
    }
    // Status ailments by the game's own names (ADDITIONAL_EFFECT_*).
    let status = |s: &str| {
        x.get(&format!("ADDITIONAL_EFFECT_{s}"))
            .map_or_else(|| s.to_owned(), str::to_owned)
    };
    for (prefix, pattern) in [
        ("AdditionalEffect_", "{}の付与"),
        ("ResistAdditionalEffect_", "{}の耐性"),
        ("AttackRateIfAttacker_", "{}のときの攻撃"),
        ("DamageRateIfDefender_", "{}の相手へのダメージ"),
        ("SlipDamageRate_", "{}のダメージ"),
        ("CaptureLevelUpIfTarget_", "{}の相手の捕獲力"),
    ] {
        if let Some(s) = t.strip_prefix(prefix) {
            return pattern.replace("{}", &status(s));
        }
    }
    if let Some(rest) = t.strip_prefix("PlayerInflictEffect_") {
        return match rest {
            "AttackBurning_ApplyExplosion" => format!("{}の相手に爆発", status("Burn")),
            "AttackBurning_ApplyFireVortex" => format!("{}の相手に炎の渦", status("Burn")),
            "AttackElectrified_ApplySpark" => format!("{}の相手に火花", status("Electrical")),
            "AttackIvyCling_ApplyExplosion" => format!("{}の相手に爆発", status("IvyCling")),
            "AttackMuddy_ApplyAttackDown" => format!("{}の相手の攻撃を下げる", status("Muddy")),
            "AttackPoisoned_ApplyAttackDown" => format!("{}の相手の攻撃を下げる", status("Poison")),
            "AttackWet_ApplyFreeze" => format!("{}の相手を凍らせる", status("Wetness")),
            "MeleeHitBarrier" => "近接攻撃でバリア".into(),
            "WeakPointHit_DamageUp" => "弱点に当てたときのダメージ".into(),
            _ => t.to_owned(),
        };
    }
    if let Some(e) = t.strip_prefix("PlayerElementStepAttack_") {
        return format!("{}の回避攻撃", x.element(e));
    }
    if let Some(kind) = t.strip_prefix("DamageUpIfEquipped_Yakushima") {
        let kind = match kind {
            "MagicWeapon" => "魔法武器",
            "MeleeWeapon" => "近接武器",
            "RangedWeapon" => "遠距離武器",
            "SummonWeapon" => "召喚武器",
            o => o,
        };
        return format!("桜島の{kind}を装備したときのダメージ");
    }
    if let Some(e) = t.strip_prefix("ElementBoostWeakness_") {
        return format!("{}が弱点の相手へのダメージ", x.element(e));
    }
    if let Some(e) = t.strip_prefix("Element").filter(|e| {
        [
            "Dark",
            "Dragon",
            "Earth",
            "Electricity",
            "Fire",
            "Ice",
            "Leaf",
            "Water",
        ]
        .contains(e)
    }) {
        return format!("{}への変化", x.element(e));
    }
    for (prefix, suffix) in [
        ("ElementBoost_", "属性ダメージ"),
        ("ElementResist_", "属性耐性"),
        ("ElementAddItemDrop_", "属性パルの追加ドロップ"),
    ] {
        if let Some(e) = t.strip_prefix(prefix) {
            let e = match e {
                "Aqua" => "Water",
                "Thunder" => "Electricity",
                "Earth" | "Ground" => "Earth",
                "Leaf" | "Grass" => "Leaf",
                o => o,
            };
            return format!("{}{suffix}", x.element(e).trim_end_matches("属性"));
        }
    }
    t.to_owned()
}

/// An effect and its value; an on-off effect (value 0) by its name alone.
fn effect_text(name: &str, v: f64) -> String {
    if v == 0. {
        name.to_owned()
    } else {
        format!("{name} {}", signed(v))
    }
}

fn signed(v: f64) -> String {
    if v > 0. {
        format!("+{}", fmt_num(v))
    } else {
        fmt_num(v)
    }
}

/// A move's element. The table leaves out the default, no element.
fn waza_element(r: &Value) -> &str {
    text(r, "Element").unwrap_or("EPalElementType::None")
}

/// The name of a move's element; the game names no element nowhere.
fn waza_element_name(x: &Texts, r: &Value) -> String {
    let e = waza_element(r);
    if bare(e) == "None" {
        x.get("COMMON_ELEMENT_NAME_None")
            .map_or_else(|| "属性なし".to_owned(), str::to_owned)
    } else {
        x.element(e)
    }
}

fn waza_summary(x: &Texts, r: &Value) -> String {
    let element = waza_element_name(x, r);
    format!(
        "{element}　威力 {}　CT {} 秒",
        fmt_num(num(r, "DisplayPower")),
        fmt_num(num(r, "CoolTime"))
    )
}

/// Each item named like another of a different rarity, with its rarity:
/// the same name, or the same but for a number at its end (a weapon's
/// blueprints, 1 to 4).
fn rarity_marks(cx: &Ctx, items: &[Entry]) -> HashMap<String, u8> {
    let rarity: HashMap<String, u8> = cx
        .rows("DT_ItemDataTable")
        .iter()
        .map(|(k, r)| (low(k), num(r, "Rarity").clamp(0., 4.) as u8))
        .collect();
    let mut by_name: HashMap<&str, Vec<(String, u8)>> = HashMap::new();
    for e in items {
        if let Some(&r) = rarity.get(&low(&e.id)) {
            let stem = e
                .name
                .trim_end_matches(|c: char| c.is_ascii_digit() || ('０'..='９').contains(&c))
                .trim_end();
            by_name.entry(stem).or_default().push((low(&e.id), r));
        }
    }
    let mut out = HashMap::new();
    for group in by_name.into_values() {
        let first = group[0].1;
        if group.iter().any(|(_, r)| *r != first) {
            out.extend(group);
        }
    }
    out
}

/// What a merchant pays for one of the item, without passive skills: the
/// table's price times SellItemRate, cut down (CalcItemSellPrice; the
/// game rounds the rate to millionths and the product with a 0.0001
/// allowance).
pub fn item_sell_price(price: f64) -> i64 {
    let rate = (crate::assets::baseline("SellItemRate") * 1e6 + 0.5).floor() * 1e-6;
    (price * rate + 0.0001).floor() as i64
}

/// What a merchant pays for a pal of `level` that was not imported, without
/// passive skills: the species price raised by PalPriceConstantValueA a
/// level and cut, at least 1 (CalcPalSellPrice, 0x1432F6180).
pub fn pal_sell_price(price: f64, level: f64) -> i64 {
    let a = crate::assets::baseline("PalPriceConstantValueA") as f32;
    let scaled = ((1. + (level as f32 - 1.) * a) * price as f32).trunc();
    (f64::from(scaled) + 0.0001).floor().max(1.) as i64
}

fn items(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let mut produced: HashMap<String, Vec<(String, &Value)>> = HashMap::new();
    for (k, r) in cx.rows("DT_MapObjectItemProductDataTable") {
        if let Some(p) = text(r, "Product_Id") {
            // Only facilities a player can build are linkable.
            if let Some(b) = build_for(cx, k) {
                produced.entry(low(p)).or_default().push((b, r));
            }
        }
    }
    let mut grown: HashMap<String, Vec<(String, &Value)>> = HashMap::new();
    let mut seeds: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (b, _) in cx.rows("DT_BuildObjectDataTable") {
        if let Some(c) = farm_crop(cx, b) {
            let crop = text(c, "CropItemId").unwrap_or("").to_owned();
            grown.entry(low(&crop)).or_default().push((b.clone(), c));
            for n in 1..=2 {
                if let Some(m) = text(c, &format!("MaterialItem{n}_Id")) {
                    seeds
                        .entry(low(m))
                        .or_default()
                        .push((b.clone(), crop.clone()));
                }
            }
        }
    }
    let mut researched: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    for (k, r) in cx.rows("DT_LabResearchDataTable") {
        for (m, n) in cx.materials(r, 4) {
            researched.entry(low(&m)).or_default().push((k.clone(), n));
        }
    }
    let mut recipes: HashMap<String, Vec<&Value>> = HashMap::new();
    let mut uses: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (_, r) in cx.rows("DT_ItemRecipeDataTable") {
        let Some(p) = text(r, "Product_Id") else {
            continue;
        };
        recipes.entry(low(p)).or_default().push(r);
        for n in 1..=5 {
            if let Some(m) = text(r, &format!("Material{n}_Id")) {
                uses.entry(low(m)).or_default().insert(p.to_owned());
            }
        }
    }
    for (_, r) in cx.rows("DT_BuildObjectDataTable") {
        let Some(b) = text(r, "MapObjectId") else {
            continue;
        };
        for n in 1..=4 {
            if let Some(m) = text(r, &format!("Material{n}_Id")) {
                uses.entry(low(m)).or_default().insert(format!("build:{b}"));
            }
        }
    }
    let mut drops: HashMap<String, Vec<String>> = HashMap::new();
    for (_, r) in cx.rows("DT_PalDropItem") {
        let Some(c) = text(r, "CharacterID") else {
            continue;
        };
        for n in 1..=10 {
            if let Some(i) = text(r, &format!("ItemId{n}")) {
                let list = drops.entry(low(i)).or_default();
                if !list.iter().any(|s| s == c) {
                    list.push(c.to_owned());
                }
            }
        }
    }
    // A shop's price is in its own currency (dog coins at the medal shop);
    // shops without one sell for gold.
    let currencies: HashMap<String, String> = cx
        .rows("DT_ItemShopSettingData")
        .iter()
        .filter_map(|(k, r)| Some((low(k), cx.item_name(text(r, "CurrencyItemID")?))))
        .collect();
    let mut shops: HashMap<String, Vec<(String, f64, String)>> = HashMap::new();
    for (shop, r) in cx.rows("DT_ItemShopCreateData") {
        let unit = currencies
            .get(&low(shop))
            .cloned()
            .unwrap_or_else(|| "金貨".into());
        for p in field(r, "productDataArray").list() {
            if let Some(i) = text(p, "StaticItemID") {
                shops.entry(low(i)).or_default().push((
                    shop.clone(),
                    num(p, "OverridePrice"),
                    unit.clone(),
                ));
            }
        }
    }
    let lottery = sources::lottery_sources(cx);
    // Fixed pickups on the map: the pickup's ID and how many it gives.
    let mut pickups: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    for (k, r) in cx.rows("DT_ItemPickupDataTable") {
        if k.starts_with("Test_") {
            continue;
        }
        for n in 1..=3 {
            if let Some(i) = text(r, &format!("Item_{n:02}_Id")) {
                pickups
                    .entry(low(i))
                    .or_default()
                    .push((k.clone(), num(r, &format!("Item_{n:02}_Num"))));
            }
        }
    }
    let mut tech: HashMap<String, (String, String)> = HashMap::new();
    for (k, r) in cx.rows("DT_TechnologyRecipeUnlock") {
        let name = text(r, "Name")
            .and_then(|n| x.get(n))
            .map(|s| x.rich(s))
            .unwrap_or_else(|| k.clone());
        for i in field(r, "UnlockItemRecipes").list() {
            if let Some(i) = i.text() {
                tech.entry(low(i)).or_insert((k.clone(), name.clone()));
            }
        }
    }
    let mut out = vec![];
    let mut order = vec![];
    for (id, r) in cx.rows("DT_ItemDataTable") {
        if field(r, "bLegalInGame") != &Value::Bool(true) {
            continue;
        }
        let name = text(r, "OverrideName")
            .and_then(|k| x.get(k).map(|s| x.rich(s)))
            .or_else(|| x.item(id));
        let Some(name) = name else { continue };
        let (ta, tb) = (
            text(r, "TypeA").unwrap_or("—"),
            text(r, "TypeB").unwrap_or("—"),
        );
        // The inventory's own name of the kind.
        let ta = x
            .get(&format!("COMMON_ITEMTYPE_A_{}", bare(ta)))
            .unwrap_or(ta);
        let mut basic = vec![
            // The game names an item's kind but not its sub-kind; that one
            // stays in the search and the raw fields.
            line("種別", ta.to_owned()),
            line("ランク", fmt_num(num(r, "Rank"))),
            line("レア度", fmt_num(num(r, "Rarity"))),
            line("重量", fmt_num(num(r, "Weight"))),
            line(
                "売値（金貨）",
                fmt_num(item_sell_price(num(r, "Price")) as f64),
            ),
            line("最大スタック", fmt_num(num(r, "MaxStackCount"))),
            line("内部 ID", id.clone()),
        ];
        for (f, label) in [
            ("Durability", "耐久値"),
            ("PhysicalAttackValue", "攻撃力"),
            ("PhysicalDefenseValue", "防御力"),
            ("HPValue", "HP"),
            ("ShieldValue", "シールド"),
            ("MagazineSize", "装弾数"),
            ("RestoreSatiety", "満腹度回復"),
            ("RestoreSanity", "SAN 回復"),
            ("RestoreHealth", "HP 回復"),
            ("RestoreConcentration", "集中力回復"),
            ("CorruptionFactor", "腐敗係数"),
        ] {
            let v = num(r, f);
            if v != 0. {
                basic.push(line(label, fmt_num(v)));
            }
        }
        for n in 1..=3 {
            if let Some(e) = text(r, &format!("GrantEffect{n}Id")) {
                basic.push(line(
                    "付与効果",
                    format!(
                        "{e}　{} 秒",
                        fmt_num(num(r, &format!("GrantEffect{n}Time")))
                    ),
                ));
            }
        }
        for f in [
            "PassiveSkillName",
            "PassiveSkillName2",
            "PassiveSkillName3",
            "PassiveSkillName4",
        ] {
            if let Some(p) = text(r, f) {
                basic.push(link(
                    "パッシブ",
                    x.passive(p).unwrap_or_else(|| p.to_owned()),
                    Cat::Passive,
                    p,
                ));
            }
        }
        if let Some(w) = text(r, "WazaID") {
            let w = w.rsplit("::").next().unwrap_or(w);
            basic.push(link(
                "習得スキル",
                x.skill(w).unwrap_or_else(|| w.to_owned()),
                Cat::Active,
                w,
            ));
        }
        let mut sections = vec![];
        sections.extend(section("基本情報", basic));
        let desc = text(r, "OverrideDescription")
            .and_then(|k| x.get(k))
            .or_else(|| x.desc(&format!("ITEM_DESC_{id}")));
        if let Some(d) = desc {
            sections.extend(section("説明", vec![x.ink_line("", d)]));
        }
        let mut craft = vec![];
        for rc in recipes.get(&low(id)).into_iter().flatten() {
            let mats = cx.materials(rc, 5);
            let count = fmt_num(num(rc, "Product_Count"));
            let work = fmt_num(num(rc, "WorkAmount"));
            craft.push(
                line(
                    format!("{count} 個を作る　作業量 {work}"),
                    format!("素材　{}", cx.material_text(&mats)),
                )
                .with(Visual::Make {
                    inputs: cx.material_tiles(&mats),
                    output: tile(Cat::Item, id, name.clone(), Some(count)),
                    note: Some(format!("作業量 {work}")),
                }),
            );
        }
        if let Some((k, n)) = tech.get(&low(id)) {
            craft.push(ref_line(
                "解放テクノロジー",
                n.clone(),
                tile(Cat::Tech, k, n.clone(), None),
            ));
        }
        // A recipe that also needs its blueprint read once.
        for rc in recipes.get(&low(id)).into_iter().flatten() {
            if let Some(b) = text(rc, "UnlockItemID") {
                let n = cx.item_name(b);
                craft.push(ref_line(
                    "必要な設計図",
                    format!("{n}（使うと作れるようになります）"),
                    tile(Cat::Item, b, n.clone(), None),
                ));
            }
        }
        sections.extend(section("製作", craft));
        let mut get = vec![];
        for (shop, price, unit) in shops.get(&low(id)).into_iter().flatten() {
            let p = if *price > 0. {
                format!("　{} {unit}", fmt_num(*price))
            } else {
                String::new()
            };
            get.push(line("ショップ", format!("{shop}{p}")));
        }
        let dropped = drops.get(&low(id)).map_or(0, Vec::len);
        for c in drops.get(&low(id)).into_iter().flatten().take(40) {
            get.push(tile_line(
                "ドロップ",
                cx.pal_label(c),
                tile(Cat::Pal, c, cx.pal_name(c), None),
            ));
        }
        more(&mut get, dropped, 40);
        for (place, n) in pickups.get(&low(id)).into_iter().flatten() {
            get.push(line(
                "決まった場所で拾える",
                format!("{place}　{} 個", fmt_num(*n)),
            ));
        }
        let sources = lottery.get(&low(id)).map_or(&[][..], Vec::as_slice);
        for s in sources.iter().take(30) {
            let count = if s.min == s.max {
                format!("{} 個", fmt_num(s.min))
            } else {
                format!("{}〜{} 個", fmt_num(s.min), fmt_num(s.max))
            };
            get.push(line(
                s.label.clone(),
                format!("{}%　{count}　（抽選表 {}）", fmt_num(s.chance), s.field),
            ));
        }
        more(&mut get, sources.len(), 30);
        sections.extend(section("入手", get));
        let mut made = vec![];
        for (facility, p) in produced.get(&low(id)).into_iter().flatten() {
            let work = fmt_num(num(p, "RequiredWorkAmount"));
            made.push(
                link(
                    cx.build_name(facility),
                    format!("作業量 {work} ごとに 1 回"),
                    Cat::Build,
                    facility,
                )
                .with(Visual::Make {
                    inputs: vec![tile(Cat::Build, facility, cx.build_name(facility), None)],
                    output: tile(Cat::Item, id, name.clone(), Some("1".into())),
                    note: Some(format!("作業量 {work}")),
                }),
            );
        }
        for (farm, c) in grown.get(&low(id)).into_iter().flatten() {
            let n = fmt_num(num(c, "CropItemNum"));
            let time = fmt_num(num(c, "GrowupTime"));
            made.push(
                link(
                    cx.build_name(farm),
                    format!("収穫 {n} 個　生育 {time} 秒"),
                    Cat::Build,
                    farm,
                )
                .with(Visual::Make {
                    inputs: vec![tile(Cat::Build, farm, cx.build_name(farm), None)],
                    output: tile(Cat::Item, id, name.clone(), Some(n)),
                    note: Some(format!("生育 {time} 秒")),
                }),
            );
        }
        for (farm, crop) in seeds.get(&low(id)).into_iter().flatten() {
            made.push(
                link(
                    format!("{} の植え付け", cx.build_name(farm)),
                    cx.item_name(crop),
                    Cat::Build,
                    farm,
                )
                .with(Visual::Make {
                    inputs: vec![
                        tile(Cat::Item, id, name.clone(), None),
                        tile(Cat::Build, farm, cx.build_name(farm), None),
                    ],
                    output: tile(Cat::Item, crop, cx.item_name(crop), None),
                    note: Some("植え付け".into()),
                }),
            );
        }
        sections.extend(section("生産・栽培", made));
        let lab: Vec<Line> = researched
            .get(&low(id))
            .into_iter()
            .flatten()
            .map(|(k, n)| {
                tile_line(
                    research_name(cx, k),
                    format!("{} 個", fmt_num(*n)),
                    tile(Cat::Research, k, research_name(cx, k), Some(fmt_num(*n))),
                )
            })
            .collect();
        sections.extend(section("研究の素材", lab));
        let used_total = uses.get(&low(id)).map_or(0, |u| u.len());
        let mut used: Vec<Line> = uses
            .get(&low(id))
            .into_iter()
            .flatten()
            .take(80)
            .map(|p| match p.strip_prefix("build:") {
                Some(b) => {
                    let n = x.map_object(b).unwrap_or_else(|| b.to_owned());
                    tile_line("建築", n.clone(), tile(Cat::Build, b, n, None))
                }
                None => tile_line(
                    "製作",
                    cx.item_name(p),
                    tile(Cat::Item, p, cx.item_name(p), None),
                ),
            })
            .collect();
        more(&mut used, used_total, 80);
        sections.extend(section("素材として使う", used));
        sections.push(raw("DT_ItemDataTable", r));
        order.push((num(r, "SortID") as i64, String::new()));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            subtitle: ta.to_owned(),
            icon: Icon::Item(id.clone()),
            search: low(&format!("{name} {id} {ta} {tb}")),
            name,
            sections,
        });
    }
    in_game_order(&mut out, order);
    out
}

fn actives(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let mut learners: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for (_, r) in cx.rows("DT_WazaMasterLevel") {
        if let (Some(p), Some(w)) = (text(r, "PalID"), text(r, "WazaID")) {
            learners
                .entry(low(w))
                .or_default()
                .push((num(r, "Level") as i64, p.to_owned()));
        }
    }
    let mut fruits: HashMap<String, String> = HashMap::new();
    for (k, r) in cx.rows("DT_ItemDataTable") {
        if let Some(w) = text(r, "WazaID") {
            fruits.insert(low(w.rsplit("::").next().unwrap_or(w)), k.clone());
        }
    }
    let monsters: HashMap<String, &Value> = cx
        .rows("DT_PalMonsterParameter")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();
    let top_power = cx
        .rows("DT_WazaDataTable")
        .iter()
        .filter(|(_, r)| field(r, "DisabledData").is_default())
        .map(|(_, r)| num(r, "DisplayPower"))
        .fold(0., f64::max);
    let mut out = vec![];
    let mut order = vec![];
    for (_, r) in cx.rows("DT_WazaDataTable") {
        let Some(id) = text(r, "WazaType") else {
            continue;
        };
        if !field(r, "DisabledData").is_default() {
            continue;
        }
        let Some(name) = x.skill(id) else { continue };
        let element = waza_element_name(x, r);
        let marks = element_index(waza_element(r))
            .map(|i| vec![(i, element.clone())])
            .unwrap_or_default();
        let power = num(r, "DisplayPower");
        let mut basic = vec![
            line("属性", element.clone()).with(Visual::Elements(marks)),
            line("分類", text(r, "Category").unwrap_or("—")),
            line("威力", fmt_num(power)).with(Visual::Bar {
                value: power,
                max: top_power.max(power),
            }),
            line(
                "クールタイム",
                format!("{} 秒", fmt_num(num(r, "CoolTime"))),
            ),
            line(
                "射程",
                format!(
                    "{}〜{}",
                    fmt_num(num(r, "MinRange")),
                    fmt_num(num(r, "MaxRange"))
                ),
            ),
            line("内部 ID", id),
        ];
        for n in 1..=2 {
            if let Some(e) = text(r, &format!("EffectType{n}")) {
                basic.push(line(
                    "状態異常",
                    format!("{e}　{}", fmt_num(num(r, &format!("EffectValue{n}")))),
                ));
            }
        }
        if field(r, "IgnoreRandomInherit") == &Value::Bool(true) {
            basic.push(line("配合での継承", "不可"));
        }
        let mut sections = vec![];
        sections.extend(section("基本情報", basic));
        if let Some(d) = x.descs.get(&low(&format!("ACTION_SKILL_{id}"))) {
            sections.extend(section("説明", vec![x.ink_line("", d)]));
        }
        let mut who = learners.get(&low(id)).cloned().unwrap_or_default();
        who.sort();
        let ls: Vec<Line> = who
            .iter()
            .filter(|(_, p)| {
                monsters
                    .get(&low(p))
                    .is_some_and(|m| field(m, "IsPal") == &Value::Bool(true) && x.pal(p).is_some())
            })
            .map(|(lv, p)| {
                tile_line(
                    format!("Lv.{lv}"),
                    cx.pal_name(p),
                    tile(Cat::Pal, p, cx.pal_name(p), Some(format!("Lv.{lv}"))),
                )
            })
            .collect();
        sections.extend(section("覚えるパル", ls));
        if let Some(f) = fruits.get(&low(id)) {
            sections.extend(section(
                "技の実",
                vec![ref_line(
                    "アイテム",
                    cx.item_name(f),
                    tile(Cat::Item, f, cx.item_name(f), None),
                )],
            ));
        }
        sections.push(raw("DT_WazaDataTable", r));
        order.push((
            // Moves of no element (boss moves) after the elements, as before.
            i64::from(
                element_index(waza_element(r))
                    .filter(|&i| i > 0)
                    .unwrap_or(99),
            ),
            String::new(),
            power as i64,
        ));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.to_owned(),
            subtitle: format!("{element}　威力 {}", fmt_num(num(r, "DisplayPower"))),
            icon: Icon::Skill(false),
            search: low(&format!("{name} {id} {element}")),
            name,
            sections,
        });
    }
    in_game_order(&mut out, order);
    out
}

fn passives(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let mut holders: HashMap<String, Vec<String>> = HashMap::new();
    for (k, r) in cx.rows("DT_PalMonsterParameter") {
        for n in 1..=4 {
            if let Some(p) = text(r, &format!("PassiveSkill{n}")) {
                holders.entry(low(p)).or_default().push(k.clone());
            }
        }
    }
    let mut out = vec![];
    let mut order = vec![];
    for (id, r) in cx.rows("DT_PassiveSkill_Main") {
        let name_key = text(r, "OverrideNameTextId")
            .map(str::to_owned)
            .unwrap_or(format!("PASSIVE_{id}"));
        let Some(name) = x.get(&name_key).map(|s| x.rich(s)) else {
            continue;
        };
        let rank = num(r, "Rank");
        let mut basic = vec![
            line("ランク", fmt_num(rank)),
            line("効果", effects(x, r)),
            line("抽選の重み", fmt_num(num(r, "LotteryWeight"))),
            line("内部 ID", id.clone()),
        ];
        for (f, label) in [
            ("AddPal", "パルに付く"),
            ("AddRarePal", "レアパルに付く"),
            ("AddWorldTreePal", "世界樹のパルに付く"),
            ("AddMutationPal", "突然変異で付く"),
            ("AddShotWeapon", "射撃武器に付く"),
            ("AddMeleeWeapon", "近接武器に付く"),
            ("AddArmor", "防具に付く"),
            ("AddAccessory", "アクセサリーに付く"),
        ] {
            if field(r, f) == &Value::Bool(true) {
                basic.push(line(label, "はい"));
            }
        }
        let desc_key = text(r, "OverrideDescMsgID")
            .map(str::to_owned)
            .unwrap_or(format!("PASSIVE_{id}"));
        let mut sections = vec![];
        if let Some(d) = x.descs.get(&low(&desc_key)) {
            let mut d = x.rich(d);
            for n in 1..=4 {
                d = d.replace(
                    &format!("{{EffectValue{n}}}"),
                    &fmt_num(num(r, &format!("EffectValue{n}"))),
                );
            }
            basic.insert(0, line("説明", d));
        }
        sections.extend(section("基本情報", basic));
        let held = holders.get(&low(id)).map_or(0, |h| h.len());
        let mut who: Vec<Line> = holders
            .get(&low(id))
            .into_iter()
            .flatten()
            .take(60)
            .map(|p| {
                tile_line(
                    "固定で持つ",
                    cx.pal_label(p),
                    tile(Cat::Pal, p, cx.pal_name(p), None),
                )
            })
            .collect();
        more(&mut who, held, 60);
        sections.extend(section("所持するパル", who));
        sections.push(raw("DT_PassiveSkill_Main", r));
        order.push((
            -(rank as i64),
            text(r, "SortKeyJP").unwrap_or("").to_owned(),
        ));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            subtitle: format!("ランク {}", fmt_num(rank)),
            icon: Icon::Skill(true),
            search: low(&format!("{name} {id}")),
            name,
            sections,
        });
    }
    in_game_order(&mut out, order);
    out
}

/// A tower boss (EPalBossType's name, such as GrassBoss) as the game
/// names its tower and its leader: 「レイン密猟団の塔（ゾーイ）」. A tower
/// the game names only 「？？？」 takes its room's name.
fn tower_boss(x: &Texts, key: &str) -> String {
    let named = |k: String| {
        x.get(&k)
            .filter(|s| !s.starts_with('？'))
            .map(str::to_owned)
    };
    let tower = named(format!("BOSS_BATTLE_NAME_{key}")).or_else(|| {
        key.strip_suffix("Boss")
            .and_then(|stem| named(format!("BOSS_BATTLE_NAME_{stem}Room")))
    });
    let leader = named(format!("NAME_{key}"));
    match (tower, leader) {
        (Some(t), Some(l)) => format!("{t}（{l}）"),
        (Some(t), None) => t,
        (None, Some(l)) => l,
        (None, None) => key.to_owned(),
    }
}

fn techs(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let recipes: HashMap<String, &Value> = cx
        .rows("DT_ItemRecipeDataTable")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();
    let buildings: HashMap<String, &Value> = cx
        .rows("DT_BuildObjectDataTable")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();
    let mut out = vec![];
    for (id, r) in cx.rows("DT_TechnologyRecipeUnlock") {
        let name = text(r, "Name").and_then(|n| x.get(n)).map(|s| x.rich(s));
        let Some(name) = name else { continue };
        let boss = field(r, "IsBossTechnology") == &Value::Bool(true);
        let mut basic = vec![
            line("必要レベル", fmt_num(num(r, "LevelCap"))),
            line(
                if boss {
                    "古代テクノロジーポイント"
                } else {
                    "テクノロジーポイント"
                },
                fmt_num(num(r, "Cost")),
            ),
            line("内部 ID", id.clone()),
        ];
        if let Some(t) = text(r, "RequireTechnology") {
            let n = tech_name(cx, t);
            basic.push(ref_line(
                "前提テクノロジー",
                n.clone(),
                tile(Cat::Tech, t, n, None),
            ));
        }
        if let Some(t) = text(r, "RequireDefeatTowerBoss") {
            basic.push(line("塔のボス討伐", tower_boss(x, t)));
        }
        if let Some(t) = text(r, "RequireDefeatUltraTowerBoss") {
            basic.push(line("超ボス討伐", tower_boss(x, t)));
        }
        if let Some(t) = text(r, "RequireResearchId") {
            let n = research_name(cx, t);
            basic.push(ref_line(
                "前提の研究",
                n.clone(),
                tile(Cat::Research, t, n, None),
            ));
        }
        let mut sections = vec![];
        if let Some(d) = text(r, "Description").and_then(|n| x.get(n)) {
            basic.insert(0, x.ink_line("説明", d));
        }
        sections.extend(section("基本情報", basic));
        // Each unlock with the materials it needs, so a technology can be
        // planned without opening every recipe.
        let mut un = vec![];
        let mut total: BTreeMap<String, f64> = BTreeMap::new();
        for i in field(r, "UnlockItemRecipes")
            .list()
            .iter()
            .filter_map(Value::text)
        {
            let mats = recipes
                .get(&low(i))
                .map(|rc| cx.materials(rc, 5))
                .unwrap_or_default();
            for (m, n) in &mats {
                *total.entry(m.clone()).or_default() += n;
            }
            un.push(
                link(cx.item_name(i), cx.material_text(&mats), Cat::Item, i).with(Visual::Make {
                    inputs: cx.material_tiles(&mats),
                    output: tile(Cat::Item, i, cx.item_name(i), None),
                    note: None,
                }),
            );
        }
        for b in field(r, "UnlockBuildObjects")
            .list()
            .iter()
            .filter_map(Value::text)
        {
            let mats = buildings
                .get(&low(b))
                .map(|row| cx.materials(row, 4))
                .unwrap_or_default();
            for (m, n) in &mats {
                *total.entry(m.clone()).or_default() += n;
            }
            un.push(
                link(cx.build_name(b), cx.material_text(&mats), Cat::Build, b).with(Visual::Make {
                    inputs: cx.material_tiles(&mats),
                    output: tile(Cat::Build, b, cx.build_name(b), None),
                    note: None,
                }),
            );
        }
        sections.extend(section("解放内容と素材（1 個ずつ）", un));
        let sum: Vec<Line> = total
            .iter()
            .map(|(m, n)| {
                tile_line(
                    cx.item_name(m),
                    format!("{} 個", fmt_num(*n)),
                    tile(Cat::Item, m, cx.item_name(m), Some(fmt_num(*n))),
                )
            })
            .collect();
        if sum.len() > 1 {
            sections.extend(section("素材の合計（すべて 1 個ずつ作る場合）", sum));
        }
        sections.push(raw("DT_TechnologyRecipeUnlock", r));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            subtitle: format!(
                "Lv.{}{}",
                fmt_num(num(r, "LevelCap")),
                if boss { "　古代" } else { "" }
            ),
            // The technology screen's own icon; otherwise what it unlocks.
            icon: text(r, "IconName")
                .map(|i| Icon::Art(i.to_owned()))
                .or_else(|| {
                    field(r, "UnlockItemRecipes")
                        .list()
                        .iter()
                        .find_map(Value::text)
                        .map(|i| Icon::Item(i.to_owned()))
                })
                .unwrap_or(Icon::None),
            search: low(&format!("{name} {id}")),
            name,
            sections,
        });
    }
    out.sort_by(|a, b| {
        let l = |e: &Entry| {
            e.subtitle
                .trim_start_matches("Lv.")
                .split('　')
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0)
        };
        l(a).cmp(&l(b)).then(a.name.cmp(&b.name))
    });
    out
}

fn builds(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let product: HashMap<String, &Value> = cx
        .rows("DT_MapObjectItemProductDataTable")
        .iter()
        .map(|(k, r)| (low(k), r))
        .collect();
    // Assignment rows are `<MapObjectId>_<slot>`.
    let mut assign: HashMap<String, Vec<&Value>> = HashMap::new();
    for (k, r) in cx.rows("DT_MapObjectAssignData") {
        let base = k.rsplit_once('_').map_or(k.as_str(), |(b, n)| {
            if n.chars().all(|c| c.is_ascii_digit()) {
                b
            } else {
                k.as_str()
            }
        });
        assign.entry(low(base)).or_default().push(r);
    }
    let mut tech: HashMap<String, (String, String)> = HashMap::new();
    for (k, r) in cx.rows("DT_TechnologyRecipeUnlock") {
        let name = text(r, "Name")
            .and_then(|n| x.get(n))
            .map(|s| x.rich(s))
            .unwrap_or_else(|| k.clone());
        for b in field(r, "UnlockBuildObjects")
            .list()
            .iter()
            .filter_map(Value::text)
        {
            tech.entry(low(b)).or_insert((k.clone(), name.clone()));
        }
    }
    let mut out = vec![];
    let mut order = vec![];
    for (id, r) in cx.rows("DT_BuildObjectDataTable") {
        let oid = text(r, "MapObjectId").unwrap_or(id);
        let Some(name) = x.map_object(oid) else {
            continue;
        };
        let (ta, tb) = (
            text(r, "TypeA").unwrap_or("—"),
            text(r, "TypeB").unwrap_or("—"),
        );
        // The build menu's own name of the tab.
        let ta = x
            .get(&format!("CATEGORY_TYPE_A_{}", bare(ta)))
            .unwrap_or(ta);
        // The group inside it has a name only where the game gives one
        // (most are "-"); an internal word like "Infra_Environment" is
        // kept for search only.
        let group = x
            .get(&format!("CATEGORY_TYPE_B_{}", bare(tb)))
            .filter(|g| !g.trim().is_empty() && g.trim() != "-");
        let kind = match group {
            Some(g) => format!("{ta} / {g}"),
            None => ta.to_owned(),
        };
        let mut basic = vec![
            line("種別", kind.clone()),
            line("ランク", fmt_num(num(r, "Rank"))),
            line("建築作業量", fmt_num(num(r, "RequiredBuildWorkAmount"))),
            line("内部 ID", id.clone()),
        ];
        if let Some(e) = text(r, "RequiredEnergyType") {
            basic.push(line(
                "消費エネルギー",
                format!("{e}　{}", fmt_num(num(r, "ConsumeEnergySpeed"))),
            ));
        }
        let n = num(r, "InstallMaxNumInBaseCamp");
        if n > 0. {
            basic.push(line("拠点内の上限", fmt_num(n)));
        }
        let key = text(r, "OverrideDescMsgID")
            .map(str::to_owned)
            .unwrap_or(format!("BUILDOBJECT_DESC_{id}"));
        if let Some(d) = x.descs.get(&low(&key)) {
            basic.insert(0, x.ink_line("説明", d));
        }
        let mut sections = vec![];
        sections.extend(section("基本情報", basic));
        let mut mats: Vec<Line> = cx
            .materials(r, 4)
            .iter()
            .map(|(m, n)| {
                tile_line(
                    cx.item_name(m),
                    format!("{} 個", fmt_num(*n)),
                    tile(Cat::Item, m, cx.item_name(m), Some(fmt_num(*n))),
                )
            })
            .collect();
        if let Some((k, n)) = tech.get(&low(id)) {
            mats.push(ref_line(
                "解放テクノロジー",
                n.clone(),
                tile(Cat::Tech, k, n.clone(), None),
            ));
        }
        if let Some(p) = product.get(&low(oid)) {
            let item = text(p, "Product_Id").unwrap_or("");
            let work = fmt_num(num(p, "RequiredWorkAmount"));
            let mut l = vec![
                link(
                    cx.item_name(item),
                    format!("作業量 {work} ごとに 1 回"),
                    Cat::Item,
                    item,
                )
                .with(Visual::Make {
                    inputs: vec![tile(Cat::Build, id, name.clone(), None)],
                    output: tile(Cat::Item, item, cx.item_name(item), Some("1".into())),
                    note: Some(format!("作業量 {work}")),
                }),
            ];
            let auto = num(p, "AutoWorkAmountBySec");
            if auto > 0. {
                l.push(line("自動の作業量", format!("毎秒 {}", fmt_num(auto))));
            }
            sections.extend(section("生産", l));
        }
        if let Some(c) = farm_crop(cx, oid) {
            let crop = text(c, "CropItemId").unwrap_or("");
            let n = fmt_num(num(c, "CropItemNum"));
            let time = fmt_num(num(c, "GrowupTime"));
            let seeds: Vec<(String, f64)> = (1..=2)
                .filter_map(|k| {
                    let m = text(c, &format!("MaterialItem{k}_Id"))?;
                    Some((m.to_owned(), num(c, &format!("MaterialItem{k}_Num"))))
                })
                .collect();
            let mut l = vec![
                link(
                    cx.item_name(crop),
                    format!(
                        "植え付け {}　収穫 {n} 個　生育 {time} 秒",
                        cx.material_text(&seeds)
                    ),
                    Cat::Item,
                    crop,
                )
                .with(Visual::Make {
                    inputs: cx.material_tiles(&seeds),
                    output: tile(Cat::Item, crop, cx.item_name(crop), Some(n)),
                    note: Some(format!("生育 {time} 秒")),
                }),
            ];
            l.push(line(
                "作業量",
                format!(
                    "種まき {}　水やり {}　収穫 {}",
                    fmt_num(num(c, "SeedingWorkAmount")),
                    fmt_num(num(c, "WateringWorkAmount")),
                    fmt_num(num(c, "HarvestWorkAmount"))
                ),
            ));
            sections.extend(section("栽培", l));
        }
        let mut work = vec![];
        let mut seen = BTreeSet::new();
        for a in assign.get(&low(oid)).into_iter().flatten() {
            let mut add = |w: Option<&str>, rank: f64| {
                if let Some(w) = w
                    && seen.insert((w.to_owned(), rank as i64))
                {
                    let mut l = line(x.work(w), format!("Lv.{} 以上", fmt_num(rank.max(1.))));
                    if let Some(index) = work_index(w) {
                        l = l.with(Visual::Work {
                            index,
                            level: rank.max(1.) as u8,
                        });
                    }
                    work.push(l);
                }
            };
            add(text(a, "WorkSuitability"), num(a, "WorkSuitabilityRank"));
            for n in 1..=2 {
                add(
                    text(a, &format!("MultiWorkSuitability{n}")),
                    num(a, &format!("MultiRequiredRank{n}")),
                );
            }
        }
        sections.extend(section("作業（必要な作業適性）", work));
        sections.extend(section("素材", mats));
        sections.push(raw("DT_BuildObjectDataTable", r));
        order.push((
            i64::from(ta == "—" || bare(ta) == "None"),
            num(r, "SortId") as i64,
        ));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            subtitle: kind,
            icon: Icon::Build(oid.to_owned()),
            search: low(&format!("{name} {id} {ta} {tb}")),
            name,
            sections,
        });
    }
    in_game_order(&mut out, order);
    out
}

/// The buildable object for a map object ID, if any.
fn build_for(cx: &Ctx, map_object: &str) -> Option<String> {
    cx.rows("DT_BuildObjectDataTable")
        .iter()
        .find(|(k, r)| {
            k.eq_ignore_ascii_case(map_object)
                || text(r, "MapObjectId").is_some_and(|m| m.eq_ignore_ascii_case(map_object))
        })
        .map(|(k, _)| k.clone())
}

/// Crop rows are keyed by crop (`Wheat`), plots by object
/// (`FarmBlockV2_wheet`, with the game's own spelling).
fn farm_crop<'a>(cx: &'a Ctx, object: &str) -> Option<&'a Value> {
    let tail = low(object.strip_prefix("FarmBlockV2_")?);
    let key = match tail.as_str() {
        "wheet" => "wheat".to_owned(),
        t => t.to_owned(),
    };
    cx.rows("DT_MapObjectFarmCrop")
        .iter()
        .find(|(k, _)| low(k) == key)
        .map(|(_, r)| r)
}

/// Species that appear in the wild or by fishing (lowercase, without the
/// boss prefix).
fn spawns(cx: &Ctx) -> std::collections::HashSet<String> {
    let mut spawns = std::collections::HashSet::new();
    for (_, r) in cx.rows("DT_PalWildSpawner") {
        for n in 1..=3 {
            if let Some(p) = text(r, &format!("Pal_{n}")) {
                let p = low(p);
                spawns.insert(p.strip_prefix("boss_").unwrap_or(&p).to_owned());
            }
        }
    }
    for (_, r) in cx.rows("DT_PalFishShadowDataTable") {
        if let Some(p) = text(r, "PalId") {
            spawns.insert(low(p));
        }
    }
    spawns
}

fn tech_name(cx: &Ctx, id: &str) -> String {
    cx.rows("DT_TechnologyRecipeUnlock")
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(id))
        .and_then(|(_, r)| text(r, "Name"))
        .and_then(|n| cx.x.get(n))
        .map(|s| cx.x.rich(s))
        .unwrap_or_else(|| id.to_owned())
}

/// A research's kind of item (EPalItemTypeA) in words.
fn item_type_name(t: &str) -> &str {
    match t {
        "ArmorBody" => "防具",
        "PalGear" => "パルの装備",
        "Weapon" => "武器",
        "CaptureBall" => "スフィア",
        "Bullet" => "弾",
        "Dish" => "料理",
        "Ingot" => "インゴット",
        "Ore" => "鉱石",
        "Medicine" => "薬",
        other => other,
    }
}

fn research_name(cx: &Ctx, id: &str) -> String {
    cx.rows("DT_LabResearchDataTable")
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(id))
        .and_then(|(_, r)| text(r, "TextId"))
        .and_then(|t| cx.x.get(t))
        .map(|s| cx.x.rich(s))
        .unwrap_or_else(|| id.to_owned())
}

fn research(cx: &Ctx) -> Vec<Entry> {
    let x = &cx.x;
    let mut unlocks: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (k, r) in cx.rows("DT_TechnologyRecipeUnlock") {
        if let Some(req) = text(r, "RequireResearchId") {
            let name = text(r, "Name")
                .and_then(|n| x.get(n))
                .map(|s| x.rich(s))
                .unwrap_or_else(|| k.clone());
            unlocks.entry(low(req)).or_default().push((k.clone(), name));
        }
    }
    let mut out = vec![];
    for (id, r) in cx.rows("DT_LabResearchDataTable") {
        let name = research_name(cx, id);
        let work = text(r, "LabCategoryWorkSuitability")
            .map(|w| x.work(w))
            .unwrap_or_default();
        let mut field_line = line("分野", work.clone());
        if let Some(index) = text(r, "LabCategoryWorkSuitability").and_then(work_index) {
            field_line = field_line.with(Visual::Work { index, level: 0 });
        }
        let mut basic = vec![
            field_line,
            line("必要な作業量", fmt_num(num(r, "RequiredWorkAmount"))),
        ];
        if let Some(e) = text(r, "EffectType") {
            let work = text(r, "EffectOptionWorkSuitability").map(|w| x.work(w));
            let item = item_type_name(text(r, "EffectOptionItemType").unwrap_or(""));
            let value = signed(num(r, "EffectValue"));
            let key = text(r, "EffectDescriptionTextIdOverwrite")
                .map(str::to_owned)
                .unwrap_or(format!("DESC_EFFECT_{e}"));
            let effect = match x.get(&key) {
                Some(t) => x
                    .rich(t)
                    .replace("{WorkSuitability}", work.as_deref().unwrap_or(""))
                    .replace("{ItemType}", item)
                    .replace("{EffectValue}", &value),
                None => format!(
                    "{e}{} {value}",
                    work.map(|w| format!("（{w}）")).unwrap_or_default()
                ),
            };
            basic.push(line("効果", effect));
        }
        if let Some(d) = text(r, "TextId")
            .and_then(|t| t.strip_prefix("NAME_"))
            .and_then(|t| x.get(&format!("DESC_{t}")))
        {
            basic.insert(0, x.ink_line("説明", d));
        }
        if let Some(p) = text(r, "RequiredResearchId") {
            let n = research_name(cx, p);
            basic.push(ref_line(
                "前提の研究",
                n.clone(),
                tile(Cat::Research, p, n, None),
            ));
        }
        if field(r, "bIsEssential") == &Value::Bool(true) {
            basic.push(line("必須研究", "はい"));
        }
        for (k, n) in unlocks.get(&low(id)).into_iter().flatten() {
            basic.push(ref_line(
                "解放するテクノロジー",
                n.clone(),
                tile(Cat::Tech, k, n.clone(), None),
            ));
        }
        basic.push(line("内部 ID", id.clone()));
        let mats: Vec<Line> = cx
            .materials(r, 4)
            .into_iter()
            .map(|(m, n)| {
                tile_line(
                    cx.item_name(&m),
                    format!("{} 個", fmt_num(n)),
                    tile(Cat::Item, &m, cx.item_name(&m), Some(fmt_num(n))),
                )
            })
            .collect();
        let mut sections = vec![];
        sections.extend(section("基本情報", basic));
        sections.extend(section("素材", mats));
        sections.push(raw("DT_LabResearchDataTable", r));
        out.push(Entry {
            partner_ranks: Vec::new(),
            id: id.clone(),
            subtitle: work.clone(),
            icon: text(r, "LabCategoryWorkSuitability")
                .and_then(work_index)
                .map_or(Icon::None, Icon::Work),
            search: low(&format!("{name} {id} {work}")),
            name,
            sections,
        });
    }
    out
}

#[cfg(test)]
mod ink_tests {
    use super::{Ink, Texts};
    use std::collections::HashMap;

    #[test]
    fn styles_become_spans() {
        let mut text = HashMap::new();
        text.insert("common_element_name_fire".to_owned(), "炎属性".to_owned());
        let x = Texts {
            text,
            descs: HashMap::new(),
        };
        let (t, inks) = x.inked(
            "\r\n満腹度の減りが<NumBlue_13>10%</>減る<img id=|ElemIcon_Fire|/><uiCommon id=|COMMON_ELEMENT_NAME_Fire| style=|Elem_Fire|/>  ",
        );
        assert_eq!(t, "満腹度の減りが10%減る炎属性");
        assert_eq!(&t[inks[0].0.clone()], "10%");
        assert_eq!(inks[0].1, Ink::Up);
        assert_eq!(&t[inks[1].0.clone()], "炎属性");
        assert_eq!(inks[1].1, Ink::Key);
    }
}
