//! The roster keeps verified container positions until the user asks for
//! search results. A cell holds a world index, never an editable slot number.
use super::*;

const STORAGE_ICONS: [Icon; 6] = [
    Icon::PalBox,
    Icon::Camp,
    Icon::Dimension,
    Icon::GlobalBox,
    Icon::OtherStorage,
    Icon::AllStorage,
];
const COLS: usize = 6;
const ROWS: usize = 5;
/// A base camp's table is five wide, in the box's five rows.
const CAMP_COLS: usize = 5;
// The official level cap is 80. Preserve higher observed levels when no
// upper bound is selected, even in a save that contains modded characters.
const OPEN_END: u8 = pal_edit::gate::PAL_LEVEL_LIMIT + 1;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq)]
enum Status {
    Any,
    Favorite,
    Awakened,
    Edited,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Any,
    Pal,
    Human,
    Boss,
    Rare,
    Merchant,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, PartialEq, Eq)]
enum Gender {
    #[default]
    Any,
    Male,
    Female,
    None,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, PartialEq, Eq)]
enum Check {
    #[default]
    Any,
    Clean,
    Review,
    Cheat,
    Locked,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, PartialEq, Eq)]
enum Order {
    #[default]
    Slot,
    Dex,
    Species,
    Nickname,
    Level,
    Iv,
    Rank,
    Trust,
    /// A species value from the guide (`STATS`), the same for every
    /// individual of the species: no IVs, souls or passives.
    Stat(u8),
}
/// Species values the roster sorts by, as the guide names its lines. A
/// mount's speed is split by where it carries its rider: a Pal that is not
/// that kind of mount has no value and follows those that are.
const STATS: [&str; 12] = [
    "HP",
    "攻撃",
    "近接攻撃",
    "防御",
    "作業速度",
    pal_edit::dex::RIDE_SPEEDS[0],
    pal_edit::dex::RIDE_SPEEDS[1],
    pal_edit::dex::RIDE_SPEEDS[2],
    "運搬速度",
    "スタミナ",
    "食事量",
    "レア度",
];
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq)]
struct Options {
    status: Status,
    kind: Kind,
    gender: Gender,
    check: Check,
    levels: [u8; 2],
    #[serde(skip)]
    element: Option<&'static str>,
    work: Option<usize>,
    work_min: u8,
    order: Order,
    descending: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            status: Status::Any,
            kind: Kind::Any,
            gender: Gender::Any,
            check: Check::Any,
            levels: [1, OPEN_END],
            element: None,
            work: None,
            work_min: 1,
            order: Order::Slot,
            descending: false,
        }
    }
}
// Whitespace intersects groups. A pipe offers alternatives within one group.
// Incomplete alternatives never turn into an empty (match-all) term.
fn group_matches(group: &str, mut hit: impl FnMut(&str) -> bool) -> bool {
    group
        .split(['|', '｜'])
        .any(|word| !word.is_empty() && hit(word))
}

fn iv_total(st: &Stats) -> Option<u16> {
    let [a, b, c] = st.iv;
    Some(u16::from(a?) + u16::from(b?) + u16::from(c?))
}

impl Options {
    fn filter_count(self) -> usize {
        let base = Self::default();
        [
            self.status != base.status,
            self.kind != base.kind,
            self.gender != base.gender,
            self.check != base.check,
            self.levels != base.levels,
            self.element.is_some(),
            self.work.is_some(),
        ]
        .into_iter()
        .filter(|active| *active)
        .count()
    }
    fn matches(self, s: &Session, i: usize, game: Option<&Game>) -> bool {
        let p = &s.world.pals[i];
        let st = s.stats(i);
        let level = st.level.unwrap_or(1);
        if self.levels != [1, OPEN_END]
            && (level < self.levels[0] || (self.levels[1] != OPEN_END && level > self.levels[1]))
        {
            return false;
        }
        let gender = st.training.gender.as_str();
        if !match self.gender {
            Gender::Any => true,
            Gender::Male => gender == MALE,
            Gender::Female => gender == FEMALE,
            Gender::None => gender.is_empty(),
        } {
            return false;
        }
        if !match self.check {
            Check::Any => true,
            Check::Clean => game.is_some() && !s.issues.contains_key(&i) && !cheat_only(p),
            Check::Review => s.issues.contains_key(&i) && !cheat_only(p),
            Check::Cheat => cheat_only(p),
            Check::Locked => !s.world.may_edit(s.player, p),
        } {
            return false;
        }
        if !match self.kind {
            Kind::Any => true,
            Kind::Rare => p.rare,
            Kind::Pal => game.is_some_and(|g| !g.learn.is_human(&p.id) && g.growth(p).is_some()),
            Kind::Human => game.is_some_and(|g| g.learn.is_human(&p.id)),
            Kind::Merchant => game.is_some_and(|g| {
                g.assets
                    .shop(&p.id, p.npc.as_deref())
                    .ok()
                    .flatten()
                    .is_some()
            }),
            Kind::Boss => p.boss(),
        } {
            return false;
        }
        if let Some(element) = self.element
            && !game.is_some_and(|g| g.crystals(p).contains(&element))
        {
            return false;
        }
        if let Some(work) = self.work {
            let Some(g) = game else {
                return false;
            };
            let Some(spec) = g.growth(p) else {
                return false;
            };
            let level = i32::from(spec.minimum(st.training.rank)[work])
                .saturating_add(st.training.work[work])
                .clamp(0, 10)
                .saturating_add(g.passive_work(p, &st.passives)[work])
                .clamp(
                    0,
                    pal_edit::assets::baseline_int("WorkSuitabilityMaxRank") as i32,
                );
            return level >= i32::from(self.work_min);
        }
        true
    }
    fn set_order(&mut self, order: Order) {
        if self.order != order {
            self.order = order;
            self.descending = matches!(
                order,
                Order::Level | Order::Iv | Order::Rank | Order::Trust | Order::Stat(_)
            );
        }
    }
    fn sort(
        self,
        s: &Session,
        game: Option<&Game>,
        dex: Option<&pal_edit::dex::Dex>,
        entries: &mut [(usize, usize)],
    ) {
        if self.order == Order::Slot {
            return;
        }
        let label = |i| {
            if self.order == Order::Nickname && !s.stats(i).training.nickname.is_empty() {
                s.stats(i).training.nickname.as_str()
            } else {
                s.labels[i].as_str()
            }
        };
        // Filtering assigns dense positions before any non-slot sort. Use
        // them to compute expensive guide keys exactly once per result.
        let numbers = if let Order::Stat(k) = self.order {
            entries
                .iter()
                .map(|&(_, i)| {
                    let dex = dex?;
                    let (c, j) = dex.resolve(pal_edit::dex::Cat::Pal, &s.world.pals[i].id)?;
                    dex.entries[&c][j].number(STATS[k as usize])
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let dex_keys = if self.order == Order::Dex {
            entries
                .iter()
                .map(|&(_, i)| game.map(|g| g.dex_order(&s.world.pals[i].id)))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        // Keep stable ties in storage order. Missing values follow known
        // totals in either direction instead of treating them as zero.
        entries.sort_by(|&(left, a), &(right, b)| {
            let x = s.stats(a);
            let y = s.stats(b);
            let cmp = match self.order {
                Order::Slot => unreachable!(),
                Order::Dex => dex_keys[left]
                    .cmp(&dex_keys[right])
                    .then_with(|| label(a).cmp(label(b))),
                Order::Species | Order::Nickname => label(a).cmp(label(b)),
                Order::Level => x.level.unwrap_or(1).cmp(&y.level.unwrap_or(1)),
                Order::Iv => match (iv_total(x), iv_total(y)) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (left, right) => return right.is_some().cmp(&left.is_some()),
                },
                Order::Rank => x.training.rank.cmp(&y.training.rank),
                Order::Trust => x.training.friendship.cmp(&y.training.friendship),
                Order::Stat(_) => match (numbers[left], numbers[right]) {
                    (Some(l), Some(r)) => l.partial_cmp(&r).unwrap_or(std::cmp::Ordering::Equal),
                    (l, r) => return r.is_some().cmp(&l.is_some()),
                },
            };
            if self.descending { cmp.reverse() } else { cmp }
        });
        for (pos, (visual, _)) in entries.iter_mut().enumerate() {
            *visual = pos
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Side {
    Left,
    Right,
}

impl Side {
    fn key(self, index: usize) -> usize {
        2 * index + self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Pane {
    scope: Option<Location>,
    page: usize,
}

#[derive(Clone)]
pub(crate) struct Grid {
    /// None combines the visible player's pals and shared locations.
    scope: Option<Location>,
    options: Options,
    page: usize,
    active: Side,
    peer: Pane,
}

impl Grid {
    fn pane(&self, side: Side) -> Pane {
        if self.active == side {
            Pane {
                scope: self.scope,
                page: self.page,
            }
        } else {
            self.peer
        }
    }
    pub(super) fn activate(&mut self, side: Side) {
        if self.active != side {
            std::mem::swap(&mut self.scope, &mut self.peer.scope);
            std::mem::swap(&mut self.page, &mut self.peer.page);
            self.active = side;
        }
    }
    pub(super) fn snapshot(&self, query: &str) -> serde_json::Value {
        serde_json::json!([
            self.scope,
            self.options,
            self.options.element,
            false, // Legacy workspace slot. Popovers never reopen on load.
            query,
            (self.active, self.page, self.peer)
        ])
    }
    pub(super) fn restore(mut data: serde_json::Value) -> Option<(Self, String)> {
        // Earlier workspaces stored just the active tab and shared filters.
        let fields = data.as_array_mut()?;
        let pair = if fields.len() == 6 {
            Some(serde_json::from_value(fields.pop()?).ok()?)
        } else {
            None
        };
        let (scope, options, element, _, query): (
            Option<Location>,
            Options,
            Option<String>,
            bool,
            String,
        ) = serde_json::from_value(data).ok()?;
        if matches!(options.order,Order::Stat(n) if n as usize>=STATS.len())
            || options.work.is_some_and(|n| n >= WORK_LABELS.len())
            || query.len() > 4096
            || options.levels[0] > options.levels[1]
            || options.work_min > 10
        {
            return None;
        }
        let data_element_present = element.is_some();
        let element = ["無", "炎", "水", "雷", "草", "氷", "地", "闇", "竜"]
            .into_iter()
            .find(|e| Some(*e) == element.as_deref());
        if element.is_none() && data_element_present {
            return None;
        }
        let (active, page, peer) = pair.unwrap_or((Side::Left, 0, Pane { scope, page: 1 }));
        Some((
            Self {
                scope,
                options: Options { element, ..options },
                page,
                active,
                peer,
            },
            query,
        ))
    }

    pub(crate) fn new(location: Location) -> Self {
        Self {
            scope: Some(location),
            options: Options::default(),
            page: 0,
            active: Side::Left,
            peer: Pane {
                scope: Some(location),
                page: 1,
            },
        }
    }
}

pub(super) fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap(),
            _ => c,
        })
        .collect()
}

/// The game supplies the names. Only the labels in front of them need
/// translation, even for ranch lists containing several products.
pub(super) fn pal_search_info(info: &str) -> String {
    let mut words = info.to_owned();
    if pal_edit::i18n::active() {
        for line in info.lines() {
            let (key, value) = line.split_once('　').unwrap_or((line, ""));
            if let Some(t) = pal_edit::i18n::tr(key) {
                words.push('\n');
                words.push_str(&t);
                words.push(' ');
                words.push_str(value);
            }
        }
    }
    words
}

pub(crate) fn search_entry(game: Option<&Game>, p: &Pal, name: &str, st: &Stats) -> String {
    let mut fields = vec![
        name.to_owned(),
        p.id.clone(),
        st.training.nickname.clone(),
        super::pal_mark_ui::status_text(p, st),
        match p.location {
            Location::Dimension => "パル次元ストレージ".into(),
            Location::Global => "グローバルパルボックス".into(),
            _ => place(p.location).replace(' ', ""),
        },
    ];
    if p.imported {
        fields.push("遺伝子コピーパル 遺伝子復元されたパル".into());
    }
    if p.on_expedition {
        fields.push("派遣中パル 遠征派遣中".into());
    }
    if let Some(info) = game.and_then(|g| g.learn.pal_info.get(&p.id.to_ascii_lowercase())) {
        fields.push(pal_search_info(info));
    }
    if pal_edit::i18n::active() {
        fields.extend(
            fields[3..]
                .iter()
                .filter_map(|v| pal_edit::i18n::tr(v))
                .collect::<Vec<_>>(),
        );
    }
    let implicit = game.map(|g| {
        g.implicit_moves(p, st)
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    });
    for (passive, skills) in [
        (true, &st.passives),
        (false, &st.learned),
        (false, implicit.as_ref().unwrap_or(&st.equipped)),
    ] {
        for id in skills {
            fields.push(id.clone());
            if let Some(game) = game {
                fields.push(game.name(id, passive));
            }
        }
    }
    if let Some(stock) = game.and_then(|g| g.assets.shop(&p.id, p.npc.as_deref()).ok().flatten()) {
        fields.push("商人 販売".into());
        fields.push(stock.table.clone());
        for offer in &stock.products {
            fields.push(offer.name.clone());
            fields.push(offer.id.clone());
        }
    }
    fold(&fields.join("\n"))
}

/// Reserve the same space for every name in a pane. Prefer a single line,
/// then a balanced pair of lines. Only shorten the tail of the last line.
fn fit_name(
    name: &str,
    width: f32,
    two: bool,
    measure: impl Fn(&str, f32) -> f32,
) -> (String, f32) {
    use unicode_segmentation::UnicodeSegmentation;
    let normal = measure(name, 12.);
    if normal <= width {
        return (name.to_owned(), 12.);
    }
    let small = 10.5;
    if normal <= width * 1.2 {
        for size in [11.5, 11., small] {
            if measure(name, size) <= width {
                return (name.to_owned(), size);
            }
        }
    }
    let mut breaks: Vec<_> = name
        .grapheme_indices(true)
        .skip(1)
        .map(|(i, _)| i)
        .collect();
    let mut tail = name;
    let mut prefix = String::new();
    if two && !breaks.is_empty() {
        let center = breaks.len() / 2;
        // Avoid splitting a short name just before a small kana or a long vowel.
        let mut candidates: Vec<_> = breaks
            .iter()
            .enumerate()
            .filter(|&(k, &i)| k.abs_diff(center) <= 2 || name[i..].starts_with('　'))
            .collect();
        candidates.sort_by_key(|&(k, &i)| {
            let awkward = name[i..].starts_with([
                'ー', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ッ', 'ン', '・',
            ]);
            (
                awkward,
                !name[i..].starts_with(char::is_whitespace),
                k.abs_diff(center),
            )
        });
        if normal <= width * 2.5 {
            for size in [12., 11., small] {
                for &(_, &i) in &candidates {
                    let (a, b) = name.split_at(i);
                    if measure(a, size) <= width && measure(b, size) <= width {
                        return (format!("{}\n{}", a.trim_end(), b.trim_start()), size);
                    }
                }
            }
        }
        let count = breaks.partition_point(|&i| measure(&name[..i], small) <= width);
        if count > 0 {
            let offset = breaks[count - 1];
            prefix.push_str(&name[..offset]);
            prefix.push('\n');
            tail = &name[offset..];
            breaks.drain(..count);
            for i in &mut breaks {
                *i -= offset;
            }
        }
    }
    if measure(tail, small) <= width {
        prefix.push_str(tail);
    } else {
        let n = breaks.partition_point(|&i| measure(&format!("{}…", &tail[..i]), small) <= width);
        if n > 0 {
            prefix.push_str(&tail[..breaks[n - 1]]);
        }
        prefix.push('…');
    }
    (prefix, small)
}

fn fit_scaled_name(
    name: &str,
    width: f32,
    two: bool,
    target: f32,
    measure: impl Fn(&str, f32) -> f32,
) -> (String, f32) {
    // Preserve every character the unscaled grid could fit. Shrink before
    // splitting and grow only while the chosen lines still fit this tile.
    let (display, mut size) = fit_name(name, width, two, |s, base| measure(s, base.min(target)));
    size = size.min(target);
    let mut candidate = target.min(if display.contains('\n') { 13. } else { 15. });
    while candidate > size {
        if display
            .lines()
            .all(|line| measure(line, candidate) <= width)
        {
            size = candidate;
            break;
        }
        candidate -= 0.5;
    }
    (display, size)
}

pub(super) fn card_name(window: &Window, name: &str, cell_w: f32, two: bool, color: u32) -> Div {
    let width = (cell_w.floor() - 4.).max(1.);
    let name = tr(name.to_owned());
    let mut base = window.text_style().to_run(name.len());
    base.font = sans();
    base.font.weight = FontWeight::SEMIBOLD;
    let measure = |s: &str, size: f32| {
        let mut run = base.clone();
        run.len = s.len();
        let runs = crate::typography::runs(s, run);
        let text = if s == name.as_ref() {
            name.clone()
        } else {
            s.to_owned().into()
        };
        f32::from(
            window
                .text_system()
                .layout_line(text, px(size), &runs, None)
                .width,
        )
    };
    let (display, size) = fit_scaled_name(&name, width, two, font_px(12.).into(), measure);
    let lines = display.contains('\n');
    let height = if two { 28. } else { 19. };
    col()
        .w_full()
        .flex_none()
        .items_center()
        .h(px(height))
        .child(
            div()
                .w_full()
                .text_center()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .text_size(px(size))
                .line_height(px(if lines { 14. } else { 19. }))
                .child(crate::typography::Label::new(display)),
        )
}

const PAGE_GAP: f32 = 25.;
const MIN_PAIR_WIDTH: f32 = 900.;

#[derive(Clone, Copy)]
struct RosterLayout {
    compact: bool,
    narrow: bool,
    split: bool,
    page_w: f32,
    height: f32,
    spacing: f32,
    gutter: f32,
}

impl RosterLayout {
    // Keep the result count off the search row when the pager competes
    // with the search field for space.
    fn count_in_strip(self) -> bool {
        self.split || self.page_w < 560.
    }
}

#[derive(Clone, Copy)]
struct PaneView<'a> {
    side: Side,
    scope: Option<Location>,
    page: usize,
    items: &'a Results,
    layout: RosterLayout,
}
impl<'a> PaneView<'a> {
    fn new(grid: &Grid, side: Side, items: &'a Results, layout: RosterLayout) -> Self {
        let Pane { scope, page } = grid.pane(side);
        Self {
            side,
            scope,
            page: page.min(items.last()),
            items,
            layout,
        }
    }
}

struct Results {
    // Sparse saves may have very large slot numbers. Only allocate occupied positions.
    total: usize,
    entries: Vec<(usize, usize)>,
    aligned: bool,
    capacity: usize,
    /// In a camp, the slots its base level opens; the rest show greyed.
    open: Option<usize>,
    /// Slots a page: the box's 30, a camp's 25.
    page: usize,
    cols: usize,
}
impl Results {
    fn last(&self) -> usize {
        self.capacity.saturating_sub(1) / self.page
    }
    fn page_of(&self, i: usize) -> Option<usize> {
        self.entries
            .iter()
            .find(|(_, id)| *id == i)
            .map(|(pos, _)| pos / self.page)
    }
    fn first(&self) -> usize {
        self.entries.first().map_or(0, |(pos, _)| pos / self.page)
    }
    fn visible(&self, page: usize) -> &[(usize, usize)] {
        let page = page.min(self.last());
        let start = self
            .entries
            .partition_point(|(pos, _)| pos / self.page < page);
        let end = self
            .entries
            .partition_point(|(pos, _)| pos / self.page <= page);
        &self.entries[start..end]
    }
    fn cells(&self, page: usize) -> Vec<Option<usize>> {
        let mut slots = vec![None; self.page];
        for &(pos, id) in self.visible(page) {
            slots[pos % self.page] = Some(id);
        }
        slots
    }
}

impl Results {
    fn build(
        s: &Session,
        scope: Option<Location>,
        game: Option<&Game>,
        dex: Option<&pal_edit::dex::Dex>,
        input: &str,
        labels: &pal_edit::labels::Book,
    ) -> Self {
        let query = fold(input);
        let words = query.split_whitespace().collect::<Vec<_>>();
        let aligned = words.is_empty()
            && s.grid.options == Options::default()
            && matches!(
                scope,
                Some(Location::Box | Location::Camp(_) | Location::Dimension | Location::Global)
            );
        let mut total = 0;
        let mut entries = vec![];
        for (i, p) in s.world.pals.iter().enumerate() {
            if !s.visible(p) || scope.is_some_and(|loc| loc != p.location) {
                continue;
            }
            total += 1;
            let st = s.stats(i);
            if !match s.grid.options.status {
                Status::Any => true,
                Status::Favorite => st.training.favorite != 0,
                Status::Awakened => st.training.awakened,
                Status::Edited => s.edits.contains_key(&i),
            } {
                continue;
            }
            if !s.grid.options.matches(s, i, game) {
                continue;
            }
            if !words.is_empty() {
                let updated;
                let text = if s.edits.contains_key(&i) {
                    updated = search_entry(game, p, &s.labels[i], st);
                    &updated
                } else {
                    &s.search_index[i]
                };
                let extra = labels.labels(p).map(|v| fold(&label_ui::terms(v)));
                if !words.iter().all(|&group| {
                    group_matches(group, |word| {
                        if word.starts_with('#') {
                            extra.as_ref().is_some_and(|q| {
                                q.split_whitespace()
                                    .any(|tag| tag == word || word == "#" && tag.starts_with('#'))
                            })
                        } else {
                            text.contains(word) || extra.as_ref().is_some_and(|q| q.contains(word))
                        }
                    })
                }) {
                    continue;
                }
            }
            let pos = if aligned {
                p.slot as usize - 1
            } else {
                entries.len()
            };
            entries.push((pos, i));
        }
        if aligned && !s.batches.is_empty() {
            entries.sort_unstable();
        }
        s.grid.options.sort(s, game, dex, &mut entries);
        let span = entries.last().map_or(0, |(pos, _)| pos + 1);
        // Every page the game shows, empty ones included: the container's
        // own slot count, as saved.
        let mut capacity = if aligned {
            scope
                .and_then(|loc| s.world.slot_count(loc, s.player))
                .map_or(span, |count| count.max(span))
        } else {
            span
        };
        // A camp shows every slot the highest base level opens, those its
        // level has not opened yet greyed.
        let mut open = None;
        if let (true, Some(Location::Camp(n)), Some(g)) = (aligned, scope, game)
            && let Some(caps) = g.camp_caps()
            && let Some(&top) = caps.last()
        {
            // A world whose settings let more Pals work keeps them usable.
            open = s
                .world
                .camp_level(n)
                .and_then(|l| caps.get(l).copied())
                .map(|o| o.max(span));
            let room = s
                .world
                .slot_count(Location::Camp(n), s.player)
                .unwrap_or(top);
            capacity = top.min(room).max(span);
        }
        let cols = if matches!(scope, Some(Location::Camp(_))) {
            CAMP_COLS
        } else {
            COLS
        };
        Results {
            total,
            entries,
            aligned,
            capacity,
            open,
            page: cols * ROWS,
            cols,
        }
    }
}
impl Editor {
    fn results(&self, s: &Session) -> Results {
        self.results_in(s, s.grid.scope)
    }
    fn results_in(&self, s: &Session, scope: Option<Location>) -> Results {
        let dex = self.ready_dex();
        Results::build(
            s,
            scope,
            self.game.as_deref(),
            dex.as_deref(),
            &self.roster_filter.text,
            &self.labels,
        )
    }
    fn adjust_options(&mut self, apply: impl FnOnce(&mut Options)) {
        let Some(s) = self.data.as_mut() else { return };
        apply(&mut s.grid.options);
        if s.grid.options == Options::default() && !self.popup.open() {
            self.query_changed()
        } else {
            self.first_page()
        }
    }

    pub(crate) fn first_page(&mut self) {
        let Some(s) = &self.data else { return };
        let items = self.results(s);
        let page = items.first();
        if s.selection().is_some()
            && (s.pal().location == Location::Party || items.page_of(s.selected) == Some(page))
        {
            self.data.as_mut().unwrap().grid.page = page;
        } else {
            self.show_page(&items, page, false);
        }
    }

    // Clearing the search returns to the selected individual in its original slot.
    pub(crate) fn query_changed(&mut self) {
        if self.popup.is(PopupKind::Commands) {
            self.reset_command_cursor();
        }
        if self.popup.open() {
            return;
        }
        self.setting_query();
        if !matches!(self.panel, Panel::Roster) {
            return;
        }
        let Some(s) = &self.data else { return };
        let page = if self.roster_filter.text.trim().is_empty() {
            let results = self.results(s);
            results
                .page_of(s.selected)
                .unwrap_or_else(|| results.first())
        } else {
            0
        };
        let items = self.results(s);
        if self.roster_filter.text.trim().is_empty()
            && s.selection().is_some()
            && s.pal().location == Location::Party
        {
            self.data.as_mut().unwrap().grid.page = page;
        } else {
            self.show_page(&items, page, true);
        }
    }

    fn show_page(&mut self, items: &Results, page: usize, preserve: bool) {
        let s = self.data.as_mut().unwrap();
        s.grid.page = page.min(items.last());
        let entries = items.visible(s.grid.page);
        let id = s
            .selection()
            .filter(|id| preserve && entries.iter().any(|(_, i)| i == id))
            .or_else(|| entries.first().map(|&(_, id)| id));
        if let Some(i) = id {
            self.select(i);
        } else {
            s.selection_active = false;
            self.report = Report::default();
        }
    }

    /// Retain the roster's scope, query and sorting after editing a copy of the world.
    pub(crate) fn resume_roster(&mut self, focus: Option<usize>) {
        self.preset_view = None;
        let Some(s) = self.data.as_ref() else { return };
        let items = self.results(s);
        let page = s.grid.page.min(items.last());
        if let Some(i) = focus.filter(|&i| s.world.pals.get(i).is_some_and(|p| s.visible(p))) {
            let target = items.page_of(i);
            if target.is_some() || s.world.pals[i].location == Location::Party {
                self.data.as_mut().unwrap().grid.page = target.unwrap_or(page);
                self.select(i);
                return;
            }
        }
        self.show_page(&items, page, true);
    }

    pub(crate) fn reveal(&mut self, id: usize) {
        self.select(id);
        self.effects.show(Cue::Pal(id), self.animate);
        self.roster_filter.clear();
        let s = self.data.as_mut().unwrap();
        let p = s.pal();
        if p.location != Location::Party {
            let loc = p.location;
            s.grid.scope = Some(loc);
            s.grid.options = Options::default();
        } else {
            s.grid.options = Options::default();
            if matches!(s.grid.scope, Some(Location::Dimension | Location::Global)) {
                s.grid.scope = None;
            }
        }
        self.query_changed();
    }

    fn browse(&mut self, side: Side, scope: Option<Location>) {
        let grid = &mut self.data.as_mut().unwrap().grid;
        grid.activate(side);
        let current = (grid.scope == scope).then_some(grid.page);
        grid.scope = scope;
        let matches = self.results(self.data.as_ref().unwrap());
        self.show_page(&matches, current.unwrap_or_else(|| matches.first()), true);
    }

    fn turn_page(&mut self, forward: bool) {
        let Some(s) = &self.data else { return };
        let items = self.results(s);
        let current = s.grid.page.min(items.last());
        if items.last() > 0 {
            let page = step_page(current, items.last() + 1, if forward { 1 } else { -1 });
            self.show_page(&items, page, false);
        }
    }
    fn go_to_page(&mut self, side: Side, target: usize) {
        let Some(s) = &mut self.data else { return };
        s.grid.activate(side);
        let items = self.results(self.data.as_ref().unwrap());
        self.show_page(&items, target, false);
    }

    /// The selected pal may be copied, moved and deleted.
    fn selected_editable(&self) -> bool {
        self.data.as_ref().is_some_and(|s| {
            let Some(p) = s.selection().map(|_| s.pal()) else {
                return false;
            };
            s.world.may_edit(s.player, p) && (self.mode == Mode::Cheat || !cheat_only(p))
        })
    }

    pub(super) fn roster_key(
        &mut self,
        k: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.data.as_ref().is_none_or(|s| s.world.pals.is_empty())
            || !matches!(self.panel, Panel::Roster)
            || self.roster_filter.composing()
        {
            return;
        }
        let mods = k.keystroke.modifiers;
        let only_ctrl = mods.control && mods.number_of_modifiers() == 1;
        // The pal shortcuts are not for text being typed.
        let typing =
            self.roster_filter.focus.is_focused(window) || self.filter.focus.is_focused(window);
        match k.keystroke.key.as_str() {
            "left" if !typing && mods.alt && mods.number_of_modifiers() == 1 => {
                self.previous_roster()
            }
            "f" if only_ctrl => window.focus(&self.roster_filter.focus, cx),
            "d" if only_ctrl && !typing => {
                if self.data.as_ref().is_some_and(|s| s.multi) {
                    self.arrange(1, None)
                } else if self.selected_editable() {
                    self.panel = Panel::Duplicate(Draft::default())
                } else {
                    self.warn("この個体は複製できません".into())
                }
            }
            "m" if only_ctrl && !typing => {
                if self.data.as_ref().is_some_and(|s| s.multi) || self.selected_editable() {
                    self.arrange(0, None)
                } else {
                    self.warn("この個体は移動できません".into())
                }
            }
            "delete" if mods == Modifiers::default() && !typing => {
                if self.data.as_ref().is_some_and(|s| s.multi) || self.selected_editable() {
                    self.arrange(2, None)
                } else {
                    self.warn("この個体は削除できません".into())
                }
            }
            "f10" if mods.shift && mods.number_of_modifiers() == 1 && !typing => {
                self.open_card_menu_by_key(window, cx)
            }
            "menu" if !typing => self.open_card_menu_by_key(window, cx),
            "pageup" if mods == Modifiers::default() => self.turn_page(false),
            "pagedown" if mods == Modifiers::default() => self.turn_page(true),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

fn short_slot(w: &World, p: &Pal, combined: bool) -> String {
    let slot = w.slot_text(p);
    if !combined {
        return slot;
    }
    let label = match p.location {
        Location::Party => "手".to_owned(),
        Location::Box => "箱".to_owned(),
        Location::Camp(n) => format!("拠{n}"),
        Location::Other => "他".to_owned(),
        Location::Dimension => "次".to_owned(),
        Location::Global => "グ".to_owned(),
    };
    format!("{label} {slot}")
}

fn option_row(t: Palette, title: &'static str, controls: Div) -> Div {
    row()
        .flex_none()
        .w_full()
        .items_start()
        .gap_2()
        .child(bold(title, 12., t.dim).w(px(72.)).pt_1().flex_none())
        .child(controls.flex_1().min_w_0().flex_wrap().gap_1())
}

fn options<T: Copy + Eq + 'static>(
    t: Palette,
    cx: &mut Context<Editor>,
    title: &'static str,
    selected: T,
    values: impl IntoIterator<Item = (T, &'static str)>,
    set: fn(&mut Options, T),
) -> Div {
    let mut controls = row().flex_wrap();
    for (index, (value, label)) in values.into_iter().enumerate() {
        let active = value == selected;
        controls = controls.child(
            act((title, index), cx, move |e, cx| {
                e.adjust_options(|o| set(o, value));
                // Species values come from the guide.
                e.ensure_dex(cx);
            })
            .aria_label(tr(format!("{title}　{label}")))
            .aria_selected(active)
            .px_2()
            .h(px(27.))
            .border_1()
            .border_color(rgb(if active { t.fg } else { t.border }))
            .bg(rgb(if active { t.fg } else { t.surface }))
            .hover(move |d| d.bg(rgb(if active { t.primary_hover } else { t.hover })))
            .child(txt(label, 12., if active { t.surface } else { t.fg })),
        );
    }
    option_row(t, title, controls)
}

pub(super) fn step_page(current: usize, pages: usize, delta: isize) -> usize {
    (current as isize + delta).rem_euclid(pages.max(1) as isize) as usize
}

fn level_control(
    t: Palette,
    cx: &mut Context<Editor>,
    levels: [u8; 2],
    index: usize,
    cap: u8,
) -> Div {
    let id = if index == 0 { "min-lv" } else { "max-lv" };
    let value = levels[index];
    let (min, max) = if index == 0 {
        (1, levels[1].min(cap))
    } else {
        (levels[0], cap + 1)
    };
    let title = if index == 0 {
        "最低レベル"
    } else {
        "最高レベル"
    };
    let display = if value == OPEN_END {
        "指定なし".to_string()
    } else {
        value.to_string()
    };
    let mut out = row()
        .id(id)
        .gap_1()
        .flex_none()
        .role(Role::Group)
        .aria_label(tr(format!("{title}　{display}")));
    for (n, (delta, label)) in [(-10, "−10"), (-1, "−"), (1, "+"), (10, "+10")]
        .into_iter()
        .enumerate()
    {
        if n == 2 {
            out = out.child(
                bold(display.clone(), 13., t.fg)
                    .min_w(px(59.))
                    .text_center(),
            );
        }
        let target = value
            .min(cap + 1)
            .saturating_add_signed(delta)
            .clamp(min, max);
        let target = if target > cap { OPEN_END } else { target };
        let button = row()
            .flex_none()
            .w(px(36.))
            .h(px(26.))
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(t.border))
            .child(txt(
                label,
                12.,
                if target == value { t.disabled } else { t.fg },
            ));
        out = out.child(if target == value {
            button
                .cursor_not_allowed()
                .id((id, n))
                .role(Role::Button)
                .hint(t, format!("{title}　{display}　{label}（範囲外）"))
        } else {
            button
                .cursor_pointer()
                .hover(move |d| d.bg(rgb(t.hover)))
                .id((id, n))
                .press((id, n), cx)
                .aria_label(tr(format!("{title}　{display}　{label}")))
                .on_click(cx.listener(move |e, _, _, cx| {
                    if !e.busy {
                        e.adjust_options(|o| o.levels[index] = target);
                        cx.notify();
                    }
                }))
        });
    }
    row().child(out)
}

impl Editor {
    pub(super) fn clear_roster_options(&mut self) {
        self.adjust_options(|o| *o = Options::default());
    }
    pub(super) fn roster_options(&self, s: &Session, cx: &mut Context<Self>) -> Div {
        let cap = self
            .game
            .as_ref()
            .map_or(pal_edit::gate::PAL_LEVEL_LIMIT, |g| g.pal_level_limit());
        let t = self.colors;
        let o = s.grid.options;
        let mut controls = col()
            .id("roster-options")
            .min_h_0()
            .flex_1()
            .scroll_y("roster-options")
            .gap_3()
            .pr_1()
            .when(
                o.filter_count() > 0 || !self.roster_filter.text.is_empty(),
                |d| d.child(self.filter_removals(s, None, cx)),
            )
            .child(options(
                t,
                cx,
                "状態",
                o.status,
                [
                    (Status::Any, "すべて"),
                    (Status::Favorite, "お気に入り"),
                    (Status::Awakened, "覚醒"),
                    (Status::Edited, "編集あり"),
                ],
                |opt, v| opt.status = v,
            ))
            .child(options(
                t,
                cx,
                "並び順",
                o.order,
                [
                    (Order::Slot, "保管順"),
                    (Order::Dex, "図鑑番号"),
                    (Order::Species, "種族名"),
                    (Order::Nickname, "名前"),
                    (Order::Level, "レベル"),
                    (Order::Iv, "個体値合計"),
                    (Order::Rank, "濃縮"),
                    (Order::Trust, "信頼度"),
                ]
                .into_iter()
                .filter(|(k, _)| *k != Order::Dex || self.game.is_some()),
                Options::set_order,
            ))
            .child(if self.ready_dex().is_none() {
                option_row(
                    t,
                    "種族値順",
                    row().child(note(
                        if self.game.is_none() {
                            "ゲームデータが必要です"
                        } else {
                            "図鑑の読み込みを待っています"
                        },
                        t.dim,
                    )),
                )
            } else {
                options(
                    t,
                    cx,
                    "種族値順",
                    o.order,
                    STATS
                        .iter()
                        .enumerate()
                        .map(|(k, label)| (Order::Stat(k as u8), *label)),
                    Options::set_order,
                )
            });
        if o.order != Order::Slot {
            controls = controls.child(options(
                t,
                cx,
                "順序",
                o.descending,
                [(false, "昇順"), (true, "降順")],
                |opt, v| opt.descending = v,
            ));
        }
        controls = controls
            .child(t.line())
            .child(options(
                t,
                cx,
                "性別",
                o.gender,
                [
                    (Gender::Any, "すべて"),
                    (Gender::Male, "オス"),
                    (Gender::Female, "メス"),
                    (Gender::None, "性別なし"),
                ],
                |opt, v| opt.gender = v,
            ))
            .child(option_row(
                t,
                "最低 Lv.",
                level_control(t, cx, o.levels, 0, cap),
            ))
            .child(option_row(
                t,
                "最高 Lv.",
                level_control(t, cx, o.levels, 1, cap),
            ));
        if self.game.is_some() {
            controls = controls
                .child(options(
                    t,
                    cx,
                    "種類",
                    o.kind,
                    [
                        (Kind::Any, "すべて"),
                        (Kind::Pal, "パル"),
                        (Kind::Boss, "アルファパル"),
                        (Kind::Rare, "ラッキー"),
                        (Kind::Human, "人間"),
                        (Kind::Merchant, "商人"),
                    ],
                    |opt, v| opt.kind = v,
                ))
                .child(options(
                    t,
                    cx,
                    "判定",
                    o.check,
                    [
                        (Check::Any, "すべて"),
                        (Check::Review, "要確認"),
                        (Check::Cheat, "Extended mode 専用"),
                        (Check::Clean, "指摘なし"),
                        (Check::Locked, "閲覧のみ"),
                    ],
                    |opt, v| opt.check = v,
                ))
                .child(options(
                    t,
                    cx,
                    "属性",
                    o.element,
                    std::iter::once((None, "すべて")).chain(
                        ["無", "炎", "水", "草", "雷", "氷", "地", "闇", "竜"]
                            .into_iter()
                            .map(|name| (Some(name), name)),
                    ),
                    |opt, v| opt.element = v,
                ))
                .child(options(
                    t,
                    cx,
                    "作業適性",
                    o.work,
                    std::iter::once((None, "すべて")).chain(
                        WORK_LABELS
                            .into_iter()
                            .enumerate()
                            .map(|(i, name)| (Some(i), name)),
                    ),
                    |opt, v| {
                        opt.work = v;
                        if v.is_none() {
                            opt.work_min = 1
                        }
                    },
                ));
            if o.work.is_some() {
                controls = controls.child(options(
                    t,
                    cx,
                    "適性の下限",
                    o.work_min,
                    (1..=10).zip(["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]),
                    |opt, v| opt.work_min = v,
                ));
            }
        } else {
            controls = controls.child(note(
                "種類・判定・属性・作業適性で絞り込むにはゲーム本体を指定してください。",
                t.dim,
            ));
        }
        let [left, right] = self.popup.counts.get();
        let mut results = row().flex_none().gap_2().child(gap());
        for (i, count) in [left, right].into_iter().flatten().enumerate() {
            let prefix = match (right, i) {
                (Some(_), 0) => "◧ ",
                (Some(_), _) => "◨ ",
                _ => "",
            };
            results = results.child(t.badge(format!("{prefix}{count} 体"), t.dim));
        }
        col()
            .min_h_0()
            .flex_1()
            .gap_2()
            .child(controls)
            .child(results)
    }
}

struct HoverInfo {
    theme: Palette,
    name: String,
    /// Where it is (box and slot), its level, sex and rank, each a chip.
    place: String,
    level: String,
    sex: String,
    stars: u8,
    /// Each state (ボス, お気に入り, 遠征中 and the like) with its game mark.
    status: Vec<(Option<Arc<RenderImage>>, String)>,
    /// The HP, attack and defense individual values, and their sum.
    iv: [Option<u8>; 3],
    iv_sum: Option<u16>,
    profile: Option<String>,
    /// When the card was first shown, for its entrance.
    born: std::time::Instant,
}
impl Render for HoverInfo {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let dim = glass::dim(t);
        let chip = |icon: Option<Icon>, text: String| {
            row()
                .flex_none()
                .gap_1()
                .h(px(20.))
                .px(px(7.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(t.line))
                .bg(rgb(t.surface))
                .when_some(icon, |d, i| d.child(i.view(11., dim)))
                .child(txt(text, 11.5, t.fg))
        };
        let mut chips = row()
            .gap_1()
            .flex_wrap()
            .child(chip(Some(Icon::MapPin), self.place.clone()))
            .child(chip(None, self.level.clone()))
            .child(chip(None, self.sex.clone()));
        if self.stars > 0 {
            chips = chips.child(chip(Some(Icon::Star), format!("{}", self.stars)));
        }
        // A state is a fact, not a warning: its game mark and its name.
        for (mark, name) in &self.status {
            chips = chips.child(
                row()
                    .flex_none()
                    .gap_1()
                    .h(px(20.))
                    .px(px(7.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.soft))
                    .when_some(mark.clone(), |d, pic| {
                        d.child(img(pic).size(px(14.)).object_fit(ObjectFit::Contain))
                    })
                    .child(txt(name.clone(), 11.5, t.fg).font_weight(FontWeight::SEMIBOLD)),
            );
        }
        // The individual values as short bars, as the sheet shows them.
        let mut ivs = col().gap(px(3.)).pt_1();
        for (i, label) in TALENTS {
            let v = self.iv[i];
            let k = v.map_or(0., |v| f32::from(v) / 100.);
            ivs = ivs.child(
                row()
                    .gap_2()
                    .h(px(14.))
                    .child(txt(label, 12., dim).min_w(px(30.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .h(px(5.))
                            .rounded(px(3.))
                            .bg(rgb(t.line))
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(3.))
                                    .bg(rgb(t.fg))
                                    .w(relative(k.clamp(0., 1.))),
                            ),
                    )
                    .child(
                        mono(
                            v.map_or_else(|| "—".to_owned(), |v| v.to_string()),
                            11.5,
                            t.fg,
                        )
                        .font_weight(FontWeight::SEMIBOLD)
                        .w(px(26.))
                        .flex_none()
                        .text_right(),
                    ),
            );
        }
        let body = col()
            .font(sans())
            .py_2()
            .px_3()
            .gap(px(6.))
            .w(px(300.))
            .child(
                verbatim(self.name.clone(), 14., t.fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate(),
            )
            .child(chips)
            .child(
                col()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(t.line))
                    .child(
                        row()
                            .gap_2()
                            .child(txt("個体値".to_owned(), 11.5, dim).flex_1())
                            .when_some(self.iv_sum, |d, n| {
                                d.child(txt("合計".to_owned(), 11.5, dim)).child(
                                    mono(n.to_string(), 12., t.fg)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                            }),
                    )
                    .child(ivs),
            )
            .when_some(self.profile.clone(), |d, text| {
                d.child(
                    note(text, dim)
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(t.line)),
                )
            });
        glass::card(t, None, self.born, window, body)
    }
}

impl Editor {
    pub(super) fn card_context(
        &mut self,
        i: usize,
        side: Option<Side>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &self.data else { return };
        if self.busy
            || !matches!(self.panel, Panel::Roster)
            || !s.world.pals.get(i).is_some_and(|p| s.visible(p))
        {
            return;
        }
        let s = self.data.as_mut().unwrap();
        if let Some(side) = side {
            s.grid.activate(side);
        }
        if s.multi {
            s.marked.insert(i);
        }
        if side.is_none() && matches!(s.grid.scope, Some(Location::Dimension | Location::Global)) {
            self.reveal(i);
        } else if s.selection() != Some(i) {
            self.select(i);
        }
        self.open_card_menu(at, window, cx);
    }

    pub(super) fn pal_card(
        &self,
        s: &Session,
        i: usize,
        side: Option<Side>,
        icon_size: f32,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Div) {
        let t = self.colors;
        let party = side.is_none();
        let selected = if s.multi {
            s.marked.contains(&i)
        } else {
            s.selection() == Some(i)
        };
        let p = &s.world.pals[i];
        let st = s.stats(i);
        let name = if st.training.nickname.is_empty() {
            s.labels[i].clone()
        } else {
            format!("{}  ·  {}", st.training.nickname, s.labels[i])
        };
        let info = format!(
            "{}  /  {}    Lv.{}    {}    ★{}",
            place(p.location),
            s.world.slot_text(p),
            st.level.unwrap_or(1),
            gender_name(&st.training.gender),
            st.training.rank.saturating_sub(1)
        );
        let status = super::pal_mark_ui::status_text(p, st);
        let status_marks: Vec<(Option<Arc<RenderImage>>, String)> =
            super::pal_mark_ui::status_marks(p, st)
                .into_iter()
                .map(|(k, n)| {
                    (
                        match k {
                            Some(key) => self.mark_image(key, 14.),
                            None => self.awakening_badge(14.),
                        },
                        n,
                    )
                })
                .collect();
        let hover_place = format!("{} / {}", place(p.location), s.world.slot_text(p));
        let hover_level = format!("Lv.{}", st.level.unwrap_or(1));
        let hover_sex = gender_name(&st.training.gender).to_owned();
        let stars = st.training.rank.saturating_sub(1);
        let iv = [st.iv[0], st.iv[1], st.iv[2]];
        let iv_sum = iv_total(st);
        let profile = self
            .game
            .as_ref()
            .and_then(|g| g.learn.pal_info.get(&p.id.to_ascii_lowercase()))
            .cloned();
        let profile = if let Some(labels) = self.labels.labels(p) {
            Some(match profile {
                Some(desc) => format!("{}\n{desc}", label_ui::terms(labels)),
                None => label_ui::terms(labels),
            })
        } else {
            profile
        };
        let key = match side {
            None => "party-pal",
            Some(Side::Left) => "pal",
            Some(Side::Right) => "right-pal",
        };
        let mut speech = format!(
            "{}　{}{}{}",
            name.replace("  ·  ", "　"),
            info.split_whitespace().collect::<Vec<_>>().join(" "),
            if status.is_empty() { "" } else { "　" },
            status
        );
        if cheat_only(p) {
            speech.push_str("　Extended mode 専用");
        }
        if let Some(issues) = s.issues.get(&i)
            && !issues.is_empty()
        {
            speech.push_str(&format!("　要確認 {} 件", issues.len()));
        }
        if !s.world.may_edit(s.player, p) {
            speech.push_str("　閲覧のみ");
        }
        // A swap can reuse the slot and index. Discard the old hover state with the world.
        let card_id = SharedString::from(format!("{key}-{i}-{:p}", Arc::as_ptr(&s.generation)));
        let destination = Spot {
            location: p.location,
            slot: p.slot,
        };
        let card = act(card_id, cx, move |e, cx| {
            if e.interaction.destination.is_some() {
                e.click_mods = Modifiers::default();
                e.pick_destination(destination, side, cx);
                return;
            }
            if let (Some(side), Some(s)) = (side, &mut e.data) {
                s.grid.activate(side);
            }
            // Ctrl or Shift with a click starts a multiple selection.
            let mods = std::mem::take(&mut e.click_mods);
            if (mods.control || mods.shift)
                && matches!(e.panel, Panel::Roster)
                && e.data.as_ref().is_some_and(|s| !s.multi)
            {
                e.start_multi();
                e.data.as_mut().unwrap().marked.insert(i);
                return;
            }
            if let Some(s) = e.data.as_mut()
                && s.multi
                && matches!(e.panel, Panel::Roster)
            {
                if !s.marked.remove(&i) {
                    s.marked.insert(i);
                }
                return;
            }
            if party
                && e.data.as_ref().is_some_and(|s| {
                    matches!(s.grid.scope, Some(Location::Dimension | Location::Global))
                })
            {
                e.reveal(i);
            } else {
                e.select(i);
            }
        });
        keys_ui::record_card(i, side);
        let card = card
            .group("art-card")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|e, ev: &MouseDownEvent, _, _| e.click_mods = ev.modifiers),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    if !matches!(e.panel, Panel::Roster) || e.busy {
                        return;
                    }
                    e.card_context(i, side, ev.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            // Windows exposes SelectionItem for list items, not plain buttons.
            .role(Role::ListItem)
            .aria_label(tr(speech))
            .aria_selected(selected)
            .relative()
            .overflow_hidden()
            .child(triangles(t.fg))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(if selected {
                t.fg
            } else if party {
                t.surface
            } else {
                t.line
            }))
            .bg(rgb(if selected { t.soft } else { t.surface }))
            .hover(move |d| {
                d.bg(rgb(if selected { t.soft } else { t.hover }))
                    .border_color(rgb(if selected { t.fg } else { t.border_hover }))
            })
            .when(self.menu.is_none() && !cx.has_active_drag(), |card| {
                card.tooltip(move |_, cx| {
                    cx.new(|_| HoverInfo {
                        theme: t,
                        name: name.clone(),
                        place: hover_place.clone(),
                        level: hover_level.clone(),
                        sex: hover_sex.clone(),
                        stars,
                        status: status_marks.clone(),
                        iv,
                        iv_sum,
                        profile: profile.clone(),
                        born: std::time::Instant::now(),
                    })
                    .into()
                })
            });
        let pulse = if selected && !s.multi {
            lighting::flare(self.detail_shift.get().progress(self.animate))
        } else {
            0.
        };
        let arrival = self.pulse(Cue::Pal(i));
        let card = card.when(arrival > 0., |d| {
            d.shadow(vec![lighting::glow(t.fg, arrival * 0.25, 9., 1.).inset()])
        });
        let pulse = pulse.max(arrival);
        let icon = self.icon(s, i, icon_size).rounded_full();
        (
            card,
            lighting::artwork(icon, self.light_ground(), selected, pulse),
        )
    }

    pub(super) fn markers(&self, s: &Session, i: usize) -> Div {
        let t = self.colors;
        let mut marks = row().gap(px(3.)).flex_none();
        if self
            .labels
            .labels(&s.world.pals[i])
            .is_some_and(|v| v.protected)
        {
            marks = marks.child(Icon::LockClosed.view(13., t.blue));
        }
        if s.multi {
            return marks.child(
                row()
                    .size(px(14.))
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(t.border_hover))
                    .when(s.marked.contains(&i), |d| {
                        d.bg(rgb(t.blue)).child(symbol(CHECK, 11., 0xffffff))
                    }),
            );
        }
        if i >= s.world.original_count() {
            marks = marks.child(Icon::NewPal.view(13., t.blue));
        } else if s.edits.contains_key(&i) {
            marks = marks.child(dot(t.blue));
        }
        // Both cautions are drawn alike: an outline in the warning ink at
        // one size, so neither stands out more than the other.
        if cheat_only(&s.world.pals[i]) {
            marks = marks.child(symbol(LOCK, 13., t.gold));
        } else if s.issues.contains_key(&i) {
            marks = marks.child(symbol(WARN, 13., t.gold));
        }
        marks
    }

    /// Where the Pals are kept, by the names the game gives each place.
    fn tabs(&self, s: &Session, view: PaneView<'_>, cx: &mut Context<Self>) -> Stateful<Div> {
        let PaneView {
            side,
            scope,
            layout,
            ..
        } = view;
        let compact = layout.compact;
        let symbols = layout.page_w < 580.;
        let t = self.colors;
        let mut counts = [0usize; 6];
        for p in s.world.pals.iter().filter(|p| s.visible(p)) {
            counts[match p.location {
                Location::Box => 0,
                Location::Camp(_) => 1,
                Location::Dimension => 2,
                Location::Global => 3,
                Location::Other => 4,
                Location::Party => 5,
            }] += 1;
        }
        counts[5] = counts.iter().sum();
        let small = compact || counts[4] > 0 || layout.split;
        let mut tabs = row()
            .id(("storage-tabs", side as usize))
            .role(Role::TabList)
            .aria_label(tr("保管場所"))
            .gap(px(if symbols {
                8.
            } else if small {
                12.
            } else {
                18.
            }))
            .w_full()
            .flex_none()
            .overflow_x_scroll()
            .h(px(if compact { 36. } else { 42. }));
        let camp = match scope {
            Some(Location::Camp(n)) => Location::Camp(n),
            _ => Location::Camp(*s.camps.first().unwrap_or(&1)),
        };
        for (i, loc) in [
            Some(Location::Box),
            Some(camp),
            Some(Location::Dimension),
            Some(Location::Global),
            Some(Location::Other),
            None,
        ]
        .into_iter()
        .enumerate()
        {
            if (i == 4 && counts[i] == 0) || (s.world.global_only() && i != 3) {
                continue;
            }
            let active = scope == loc;
            let c = if active { t.fg } else { t.dim };
            // DT_UI_Common_Text and DT_MapObjectNameText name the places.
            let caption = [
                "パルボックス",
                "拠点にいるパル",
                "パル次元ストレージ",
                "グローバルパルボックス",
                "その他",
                "すべて",
            ][i];
            let tab = act(("tab", side.key(i)), cx, move |e, _| e.browse(side, loc));
            // Prefer the current camp, then the first accessible camp with room.
            let mut drop_caption = None;
            let tab = match loc {
                Some(location) if i < 4 => {
                    let mut spot = Spot { location, slot: 0 };
                    if i == 1
                        && cx.has_active_drag()
                        && let Some(game) = &self.game
                    {
                        let count = if s.multi { s.marked.len().max(1) } else { 1 };
                        let targets = s.world.targets(game, s.player);
                        if let Some(target) = targets
                            .iter()
                            .filter(|t| {
                                matches!(t.location, Location::Camp(_)) && t.free.len() >= count
                            })
                            .min_by_key(|t| (t.location != camp, t.location))
                        {
                            spot = Spot {
                                location: target.location,
                                slot: target.free[0],
                            };
                            drop_caption =
                                Some(format!("{} {} 番", place(spot.location), spot.slot));
                        }
                    }
                    self.pane_target(tab, spot, Some(side), cx)
                }
                None if cx.has_active_drag() => tab.cursor_not_allowed().opacity(0.5).on_drop(
                    cx.listener(|e, _: &super::pal_drag_ui::PalDragData, _, cx| {
                        e.warn("移動先の保管場所を選んでください".into());
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
                _ => tab,
            };
            let caption = drop_caption.unwrap_or_else(|| caption.to_owned());
            // Long place names (Russian, German…) give way with an
            // ellipsis so every tab stays in view; "all" and the open tab
            // never shrink.
            let tab = if symbols && !active {
                tab.flex_none().w(px(34.))
            } else if i == 5 || active {
                tab.flex_none()
            } else {
                tab.flex_shrink(1.).min_w(px(48.))
            };
            tabs = tabs.child(
                tab.role(Role::Tab)
                    .hint(t, caption.clone())
                    .aria_label(tr(format!("{caption}　{} 体", counts[i])))
                    .aria_selected(active)
                    .h_full()
                    .gap_1()
                    .rounded_none()
                    .border_b_2()
                    .border_color(rgb(if active { t.fg } else { t.base }))
                    .focus_visible(keys_ui::underline)
                    .relative()
                    .group("section-tab")
                    .child(t.tab_light(active))
                    .when(symbols, |d| d.child(STORAGE_ICONS[i].view(17., c)))
                    .when(!symbols || active, |d| {
                        d.child(
                            bold(caption, if small { 13. } else { 14. }, c)
                                .min_w_0()
                                .max_w(px(if symbols { 185. } else { 300. }))
                                .truncate(),
                        )
                    }),
            );
        }
        if s.world.global_only() && !s.issues.is_empty() {
            tabs = tabs.child(t.button(
                ("review-global", side as usize),
                format!("指摘 {} 体", s.issues.len()),
                t.gold,
                cx,
                |e, _| {
                    e.panel = Panel::Review;
                    e.resolve = None;
                },
            ));
        }
        tabs
    }

    /// The count in the open place and the page turner.
    fn pager(&self, s: &Session, view: PaneView<'_>, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let PaneView {
            side,
            scope,
            page,
            items,
            layout,
            ..
        } = view;
        let count_here = !layout.count_in_strip() || matches!(scope, None | Some(Location::Other));

        let active_count = items.total;
        let last = items.last();
        let can_turn = last > 0;
        let pages = last + 1;
        let label = format!(
            "{:0width$} / {pages}",
            page + 1,
            width = pages.to_string().len()
        );
        let arrow = |forward: bool, enabled: bool, cx: &mut Context<Self>| {
            let ink = if enabled { t.fg } else { t.disabled };
            let v = row()
                .size(px(27.))
                .justify_center()
                .flex_none()
                .rounded_md()
                .border_1()
                .border_color(rgb(if enabled { t.border } else { t.line }))
                .child(symbol(if forward { NEXT } else { PREV }, 15., ink))
                .id((
                    if forward { "next-page" } else { "prev-page" },
                    side as usize,
                ));
            if enabled {
                v.bg(rgb(t.surface))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                    .press((side as usize, forward), cx)
                    .aria_label(tr(if forward {
                        "次のページ"
                    } else {
                        "前のページ"
                    }))
                    .on_click(cx.listener(move |e, _, _, cx| {
                        if !e.busy {
                            e.go_to_page(
                                side,
                                step_page(page, pages, if forward { 1 } else { -1 }),
                            );
                            cx.notify();
                        }
                    }))
            } else {
                v.cursor_not_allowed()
            }
        };
        row()
            .flex_none()
            .gap_2()
            .when(
                count_here
                    && (!self.roster_filter.text.trim().is_empty()
                        || items.entries.len() != active_count),
                |d| {
                    d.child(t.badge(
                        if layout.count_in_strip() {
                            format!("{}/{active_count}", items.entries.len())
                        } else {
                            format!("{} 件（{active_count} 体中）", items.entries.len())
                        },
                        t.dim,
                    ))
                },
            )
            .when(
                count_here
                    && scope.is_none()
                    && self.roster_filter.text.trim().is_empty()
                    && items.entries.len() == active_count,
                |d| d.child(t.badge(format!("{active_count} 体"), t.dim)),
            )
            .child(
                row()
                    .flex_none()
                    .gap_1()
                    .child(arrow(false, can_turn, cx))
                    .child(
                        mono(label, 12., if s.grid.active == side { t.fg } else { t.dim })
                            .min_w(px(47.))
                            .text_center(),
                    )
                    .child(arrow(true, can_turn, cx)),
            )
    }

    fn storage_strip(
        &self,
        s: &Session,
        loc: Location,
        view: PaneView<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let PaneView {
            side,
            page: current,
            items,
            layout,
            ..
        } = view;
        let compact = layout.compact || layout.split;
        let t = self.colors;
        let mut bar = row().flex_1().min_w_0().h(px(30.)).gap_1();
        let counter = |used: usize, total: usize| {
            let text = if layout.count_in_strip()
                && (!self.roster_filter.text.trim().is_empty()
                    || items.entries.len() != items.total)
            {
                format!("{} 件（{} 体中）", items.entries.len(), items.total)
            } else {
                format!("{used} / {total} 枠")
            };
            txt(text, 13., t.dim).min_w_0().truncate()
        };
        if loc == Location::Box {
            // The palbox lives in the world: its slots are counted there.
            let total = s.world.slot_count(loc, s.player).unwrap_or(items.capacity);
            bar = bar.child(counter(items.total, total));
        } else {
            let Some(info) = s.world.storage(loc, s.player) else {
                return bar.child(txt("この保管ファイルは見つかりません", 13., t.dim));
            };
            if info.problem.is_some() {
                return bar.child(txt("保管ファイルを読み込めません", 13., t.gold));
            }
            bar = bar.child(counter(info.count(), info.capacity));
            if layout.split && (!info.writable || info.locked > 0) {
                let hint = if info.writable {
                    format!("閲覧のみ {}", info.locked)
                } else {
                    "このセーブ形式は閲覧のみです".into()
                };
                bar = bar.child(
                    row()
                        .id(("storage-lock", side as usize))
                        .hint(t, hint)
                        .child(Icon::LockClosed.view(14., t.gold)),
                );
            } else if !info.writable {
                bar = bar.child(t.badge("このセーブ形式は閲覧のみです", t.gold));
            } else if info.locked > 0 {
                bar = bar.child(t.badge(format!("閲覧のみ {}", info.locked), t.gold));
            }
        }
        let tail = items.entries.last().map_or(0, |(pos, _)| pos / items.page);
        bar = bar.child(gap());
        if items.last() > 0 {
            let pages = items.last() + 1;
            for (i, (label, target, speech)) in [
                ("先頭", 0, "最初のページ"),
                ("−10", step_page(current, pages, -10), "10 ページ戻る"),
                ("+10", step_page(current, pages, 10), "10 ページ進む"),
                (
                    if compact { "最終" } else { "最終個体" },
                    tail,
                    "最後の個体のページ",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                bar = bar.child(
                    t.button(
                        ("page-skip", side.key(i)),
                        label,
                        if current == target { t.disabled } else { t.fg },
                        cx,
                        move |e, _| e.go_to_page(side, target),
                    )
                    .aria_label(tr(format!("{speech}　{} / {pages} ページへ", target + 1)))
                    .px(px(if compact { 5. } else { 8. }))
                    .h(px(26.)),
                );
            }
        }
        bar
    }

    pub(super) fn storage_info(&self, s: &Session) -> Option<Div> {
        if s.selection().is_some() {
            return None;
        }
        let scope = s.grid.scope.unwrap_or(Location::Other);
        let global = scope == Location::Global;
        let items = self.results(s);
        let info = s.world.storage(scope, s.player);
        let t = self.colors;
        let title = match scope {
            Location::Global => "グローバルパルボックス",
            Location::Dimension => "パル次元ストレージ",
            _ => "パル一覧",
        };
        let mut body = col()
            .h_full()
            .flex_none()
            .w(px(385.))
            .p_4()
            .gap_3()
            .bg(rgb(t.surface))
            .child(bold(title, 16., t.fg))
            .child(t.line());
        let Some(data) = info else {
            let message = match scope {
                Location::Global => {
                    "ワールドの 1 階層上に GlobalPalStorage.sav がありません。別の場所にある場合は「セーブを開く」でファイルを直接選択してください。"
                }
                Location::Dimension => {
                    "選択中のプレイヤーの *_dps.sav が Players フォルダにありません。"
                }
                _ if !items.entries.is_empty() => "このページは空です",
                _ if !self.roster_filter.text.trim().is_empty() => "該当する個体がありません",
                _ => "個体がありません。",
            };
            return Some(body.child(note(message, t.dim)));
        };
        if let Some(message) = &data.problem {
            return Some(body.child(note(message.clone(), t.gold)));
        }
        let msg = if data.count() == 0 {
            "保管されている個体はありません"
        } else if items.entries.is_empty() {
            "該当する個体がありません"
        } else if items.visible(s.grid.page).is_empty() {
            "このページは空です"
        } else {
            "個体を選択してください"
        };
        let (file, description) = if global {
            (
                "GlobalPalStorage.sav",
                "アカウント共通の保管データです。ここでの編集はワールド内の同じ個体には反映されません。",
            )
        } else {
            (
                "Players/*_dps.sav",
                "ワールド内のプレイヤー別保管です。所有者が選択中のプレイヤーで、個体IDがロッカーの記録と一致する個体を編集できます。",
            )
        };
        let used = data.count();
        let free = data.capacity - used;
        body = body
            .child(bold(msg, 15., t.fg))
            .child(note(format!("使用 {used} 枠　空き {free} 枠"), t.dim))
            .child(mono(file, 12., t.dim))
            .child(note(description, t.dim));
        Some(body)
    }

    fn camps(
        &self,
        s: &Session,
        current: usize,
        view: PaneView<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let side = view.side;
        let t = self.colors;
        let group = if view.layout.split && view.layout.page_w < 555. {
            5
        } else {
            9
        };
        let start = s.camps.iter().position(|&x| x == current).unwrap_or(0) / group * group;
        let mut strip = row().flex_1().min_w_0().gap_1().h(px(30.));
        let jump = |i: usize, forward: bool, cx: &mut Context<Self>| {
            let number = s.camps[i];
            act(("jump-camp", side.key(i)), cx, move |e, _| {
                e.browse(side, Some(Location::Camp(number)))
            })
            .aria_label(tr(if forward {
                "後の拠点"
            } else {
                "前の拠点"
            }))
            .size(px(25.))
            .hover(move |d| d.bg(rgb(t.soft)))
            .child(symbol(if forward { NEXT } else { PREV }, 14., t.fg))
        };
        if s.camps.len() > group {
            strip = strip.child(jump(step_page(start, s.camps.len(), -1), false, cx));
        }
        for &number in s.camps.iter().skip(start).take(group) {
            let selected = number == current;
            strip = strip.child(
                self.pane_target(
                    self.camp_card(
                        t.button(
                            ("camp", side.key(number)),
                            number.to_string(),
                            if selected { t.surface } else { t.dim },
                            cx,
                            move |e, _| e.browse(side, Some(Location::Camp(number))),
                        ),
                        s,
                        number,
                    ),
                    Spot {
                        location: Location::Camp(number),
                        slot: 0,
                    },
                    Some(side),
                    cx,
                )
                .min_w(px(30.))
                .px_1()
                .aria_label(tr(format!(
                    "拠点 {number}　{} 体",
                    s.world
                        .pals
                        .iter()
                        .filter(|p| p.location == Location::Camp(number))
                        .count()
                )))
                .aria_selected(selected)
                .when(selected, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg))),
            );
        }
        if s.camps.len() > group {
            strip = strip.child(jump(
                if start + group >= s.camps.len() {
                    0
                } else {
                    start + group
                },
                true,
                cx,
            ));
        }
        let location = Location::Camp(current);
        let (used, span) = s
            .world
            .pals
            .iter()
            .filter(|p| p.location == location)
            .fold((0usize, 0usize), |(count, span), p| {
                (count + 1, span.max(p.slot as usize))
            });
        let room = s.world.slot_count(location, s.player).unwrap_or(span);
        let cap = self
            .game
            .as_ref()
            .and_then(|g| g.camp_caps())
            .and_then(|caps| caps.get(s.world.camp_level(current)?).copied())
            .unwrap_or(room)
            .min(room)
            .max(span)
            .max(used);
        strip.child(gap()).child(
            mono(
                if view.layout.count_in_strip()
                    && (!self.roster_filter.text.trim().is_empty()
                        || view.items.total != view.items.entries.len())
                {
                    format!("{} / {}", view.items.entries.len(), view.items.total)
                } else {
                    format!("{used} / {cap}")
                },
                12.,
                t.dim,
            )
            .flex_none(),
        )
    }

    fn roster_search(
        &self,
        s: &Session,
        window: &Window,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let mut bar = row()
            .w_full()
            .gap(px(if compact { 4. } else { 6. }))
            .flex_none()
            .child(self.roster_filter.view(
                window,
                t,
                false,
                if compact {
                    "名前・技・ID"
                } else {
                    "名前・技・ID・騎乗装備・牧場の品"
                },
                cx,
            ));
        let detailed = s.grid.options != Options::default();
        if !self.roster_filter.text.is_empty() || detailed {
            bar = bar.child(t.tool(
                "clear-roster",
                Icon::Close,
                "検索・絞り込みを解除",
                t.dim,
                cx,
                Editor::clear_roster_filters,
            ));
        }
        let count = s.grid.options.filter_count();
        if count > 0 {
            bar = bar.child(t.badge(count.to_string(), t.dim));
        }
        let open = self.popup.is(PopupKind::Roster);
        let label = if open {
            "絞り込みを閉じる"
        } else {
            "絞り込みと並べ替え"
        };
        bar.child(
            t.toggle_tool(
                "roster-filters",
                Icon::Filter,
                label,
                detailed || open,
                cx,
                |e, cx| {
                    e.ensure_dex(cx);
                    e.open_popup(PopupKind::Roster);
                },
            )
            .popup_trigger(PopupKind::Roster)
            .aria_expanded(open),
        )
    }

    fn filter_removals(&self, s: &Session, side: Option<Side>, cx: &mut Context<Self>) -> Div {
        let o = s.grid.options;
        let d = Options::default();
        let t = self.colors;
        let mut strip = row().flex_wrap().justify_center().gap_1();
        let k = side.map_or(0, |s| 1 + s as usize);
        for (n, (show, name)) in [
            (!self.roster_filter.text.is_empty(), "検索"),
            (o.status != d.status, "状態"),
            (o.kind != d.kind, "種類"),
            (o.gender != d.gender, "性別"),
            (o.check != d.check, "判定"),
            (o.levels != d.levels, "レベル"),
            (o.element.is_some(), "属性"),
            (o.work.is_some(), "作業適性"),
        ]
        .into_iter()
        .enumerate()
        {
            if !show {
                continue;
            }
            strip = strip.child(t.button(
                ("remove-condition", 10 * k + n),
                format!("{} ×", tr(name)),
                t.fg,
                cx,
                move |e, _| {
                    if n == 0 {
                        e.roster_filter.clear();
                    }
                    e.adjust_options(|v| match n {
                        1 => v.status = d.status,
                        2 => v.kind = d.kind,
                        3 => v.gender = d.gender,
                        4 => v.check = d.check,
                        5 => v.levels = d.levels,
                        6 => v.element = None,
                        7 => {
                            v.work = None;
                            v.work_min = d.work_min;
                        }
                        _ => {}
                    });
                },
            ));
        }
        strip
    }

    fn clear_roster_filters(&mut self, _: &mut Context<Self>) {
        self.roster_filter.clear();
        if let Some(s) = self.data.as_mut() {
            s.grid.options = Options::default();
            self.query_changed();
        }
    }

    pub(super) fn all_results_label(&self, s: &Session) -> SharedString {
        let count = self
            .results(s)
            .entries
            .into_iter()
            .filter(|&(_, i)| {
                !s.marked.contains(&i) && s.world.may_edit(s.player, &s.world.pals[i])
            })
            .count();
        let label: SharedString =
            format!("{}  +{count}", tr("現在の検索結果を全ページ選択に追加")).into();
        if self.paired_roster() && s.grid.peer.scope != s.grid.scope {
            let scope = s
                .grid
                .scope
                .map_or_else(|| tr("すべて"), |loc| tr(place(loc)));
            return format!("{scope}  ·  {label}").into();
        }
        label
    }
    pub(super) fn select_results(&mut self) {
        let Some(s) = &self.data else {
            return;
        };
        if !s.multi || !matches!(self.panel, Panel::Roster) {
            return;
        }
        let hits = self.results(s);
        let s = self.data.as_mut().unwrap();
        let before = s.marked.len();
        s.marked.extend(
            hits.entries
                .into_iter()
                .map(|(_, i)| i)
                .filter(|&i| s.world.may_edit(s.player, &s.world.pals[i])),
        );
        self.notice = format!(
            "全ページから {} 体を追加　・　選択中 {} 体",
            s.marked.len() - before,
            s.marked.len()
        );
        self.warning = false;
    }
    pub(super) fn selection_page(&self, s: &Session) -> (Vec<usize>, SharedString) {
        let results = self.results(s);
        let mut ids: Vec<_> = results
            .visible(s.grid.page)
            .iter()
            .map(|&(_, i)| i)
            .collect();
        let mut label = tr("ページを選択");
        if self.paired_roster() {
            let peer = s.grid.peer;
            let other = (peer.scope != s.grid.scope).then(|| self.results_in(s, peer.scope));
            let second = other.as_ref().unwrap_or(&results);
            ids.extend(second.visible(peer.page).iter().map(|&(_, i)| i));
            ids.sort_unstable();
            ids.dedup();
            label = format!("{label} × 2").into();
        }
        (ids, label)
    }

    pub(super) fn roster(&self, s: &Session, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let narrow = width < 1120.;
        let compact = width < 1150. || height < 725.;
        let items = self.results(s);
        let pad = if compact { 10. } else { 16. };
        let party_w = if s.world.global_only() {
            0.
        } else if narrow {
            176.
        } else {
            216.
        };
        let available = width - party_w - 385. - 2. * pad;
        self.roster_wide.set(available >= MIN_PAIR_WIDTH);
        let split = self.paired_roster();
        let count = items.entries.len();
        self.popup.counts.set([Some(count), None]);
        let page_w = if split {
            (available - PAGE_GAP) / 2.
        } else {
            available
        };
        let density = self.density();
        let spacing = if compact {
            [4., 6., 7.][density]
        } else {
            [8., 12., 14.][density]
        };
        let gutter = if split || compact {
            [3., 4., 5.][density]
        } else {
            [4., 7., 9.][density]
        };
        let layout = RosterLayout {
            compact,
            narrow,
            split,
            page_w,
            height,
            spacing,
            gutter,
        };
        let active = PaneView::new(&s.grid, s.grid.active, &items, layout);
        let panel = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(pad))
            .pt_2()
            .pb_3()
            .gap(px(spacing));
        let controls = self
            .roster_search(s, window, compact, cx)
            .child(t.rule(8., 2.))
            .child({
                // One button in both states, so keyboard focus stays on
                // it when it is pressed.
                let multi = s.multi;
                t.toggle_tool(
                    "multi",
                    Icon::SelectMany,
                    if multi {
                        "複数選択を終了"
                    } else {
                        "複数選択（Ctrl+クリックでも開始）"
                    },
                    multi,
                    cx,
                    move |e, _| {
                        if multi {
                            e.end_multi()
                        } else {
                            e.start_multi()
                        }
                    },
                )
            });
        // In a narrow window keep the original order, with the pager
        // beside the search field. A wide layout shares only its filters.
        if !self.roster_wide.get() {
            let panel = panel.child(self.tabs(s, active, cx));
            let panel = match active.scope {
                Some(Location::Camp(n)) => panel.child(self.camps(s, n, active, cx).flex_none()),
                Some(loc @ (Location::Box | Location::Dimension | Location::Global)) => {
                    panel.child(self.storage_strip(s, loc, active, cx).flex_none())
                }
                _ => panel,
            };
            let panel = panel.child(
                controls
                    .child(t.rule(2., 8.))
                    .child(self.pager(s, active, cx)),
            );
            return panel.child(self.roster_page(s, active, window, cx));
        }
        let panel = panel.child(controls.child(t.rule(2., 2.)).child(t.toggle_tool(
            "two-pages",
            Icon::TwoPages,
            format!("{} × 2", tr("パル一覧")),
            split,
            cx,
            |e, _| e.toggle_roster_layout(),
        )));
        let other = (split && s.grid.peer.scope != s.grid.scope)
            .then(|| self.results_in(s, s.grid.peer.scope));
        if split {
            let peer = other.as_ref().map_or(count, |r| r.entries.len());
            self.popup.counts.set(if s.grid.active == Side::Left {
                [Some(count), Some(peer)]
            } else {
                [Some(peer), Some(count)]
            });
        }
        let pane = |side: Side, cx: &mut Context<Self>| {
            let results = if side == s.grid.active {
                &items
            } else {
                other.as_ref().unwrap_or(&items)
            };
            let view = PaneView::new(&s.grid, side, results, layout);
            let mut bar = row().w_full().h(px(30.)).flex_none().gap_2();
            bar = match view.scope {
                Some(Location::Camp(n)) => bar.child(self.camps(s, n, view, cx)),
                Some(loc @ (Location::Box | Location::Dimension | Location::Global)) => {
                    bar.child(self.storage_strip(s, loc, view, cx))
                }
                _ => bar.child(gap()),
            };
            col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .gap(px(spacing))
                .id(("roster-pane", side as usize))
                .child(self.tabs(s, view, cx))
                .child(bar.child(self.pager(s, view, cx)))
                .child(self.roster_page(s, view, window, cx))
        };
        let mut content = row().min_h_0().flex_1().w_full();
        if split {
            content = content
                .gap(px((PAGE_GAP - 1.) / 2.))
                .child(pane(Side::Left, cx))
                .child(div().flex_none().h_full().w(px(1.)).bg(rgb(t.line)))
                .child(pane(Side::Right, cx));
        } else {
            content = content.child(pane(s.grid.active, cx));
        }
        panel.child(content)
    }

    fn roster_page(
        &self,
        s: &Session,
        view: PaneView<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let PaneView {
            side,
            scope,
            page,
            items,
            layout,
        } = view;
        let RosterLayout {
            compact,
            narrow,
            height,
            page_w,
            spacing,
            gutter,
            ..
        } = layout;
        let t = self.colors;
        let strip = matches!(
            scope,
            Some(Location::Box | Location::Camp(_) | Location::Dimension | Location::Global)
        );
        let panel = col().flex_1().min_h_0().min_w_0();
        let filter_active =
            !self.roster_filter.text.trim().is_empty() || s.grid.options.filter_count() > 0;
        let reset = |cx: &mut Context<Self>| {
            t.button(
                if side == Side::Left {
                    "clear-empty-left"
                } else {
                    "clear-empty-right"
                },
                "検索・絞り込みを解除",
                t.fg,
                cx,
                Editor::clear_roster_filters,
            )
        };
        if items.entries.is_empty()
            && let Some(scope @ (Location::Global | Location::Dimension)) = scope
        {
            let storage = s.world.storage(scope, s.player);
            let (message, action) = match storage {
                None if scope == Location::Global => {
                    ("GlobalPalStorage.sav が見つかりません", true)
                }
                None => ("パル次元ストレージが見つかりません", true),
                Some(data) if data.problem.is_some() => ("保管ファイルを読み込めません", true),
                Some(data) if data.count() == 0 => ("保管されている個体はありません", false),
                _ => ("該当する個体がありません", false),
            };
            // Keep an empty aligned grid available for drops.
            if action || !items.aligned || items.capacity == 0 {
                return panel.child(
                    col()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .gap_3()
                        .child(note(message, t.dim))
                        .when(
                            !action && filter_active && storage.is_some_and(|d| d.count() > 0),
                            |d| d.child(reset(cx)),
                        )
                        .when(action, |d| {
                            d.child(t.primary(
                                if side == Side::Left {
                                    "locate-storage"
                                } else {
                                    "locate-storage-right"
                                },
                                "セーブを開く",
                                cx,
                                pick_save,
                            ))
                        }),
                );
            }
        }
        if items.entries.is_empty() && (!items.aligned || (strip && items.capacity == 0)) {
            return panel.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .child(Icon::Search.view(20., t.dim))
                    .child(txt(
                        if filter_active {
                            "該当する個体がありません"
                        } else {
                            "このページは空です"
                        },
                        14.,
                        t.dim,
                    ))
                    .when(filter_active, |d| {
                        d.child(reset(cx))
                            .child(self.filter_removals(s, Some(side), cx))
                    }),
            );
        }
        // A base camp is a 5-wide table in the box's rows (25 a page); the
        // other places keep the game's 6-wide box.
        let (cols, rows) = (items.cols, ROWS);
        // Rows always share the available height, including on the smallest
        // window. Scale only the portraits; do not change the column count.
        let cell_h = (height
            - 94.
            - 20.
            - if compact { 36. } else { 42. }
            - 32.
            - 2. * spacing
            - if strip || self.roster_wide.get() {
                38. + spacing
            } else {
                0.
            }
            - (rows - 1) as f32 * gutter)
            / rows as f32;
        let cell_w = (page_w - (COLS - 1) as f32 * gutter) / COLS as f32;
        // Every place's cards are as wide as the box's; a narrower table
        // (a camp's five columns) sits centred with room either side.
        let grid_w = cols as f32 * cell_w + (cols - 1) as f32 * gutter;
        let two_lines = (layout.split || cell_w < 96.) && cell_h >= 70.;
        let reserve = if two_lines { 48. } else { 44. };
        let icon_size = (cell_h - reserve).min(cell_w - 9.).clamp(24., 88.).floor();
        // A new place rises in; a later page comes from the right, an
        // earlier one from the left.
        let mut shift = self.grid_shift[side as usize].get();
        let place_key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", scope).hash(&mut h);
            h.finish()
        };
        let last = self.grid_page[side as usize].get();
        let dir = match last {
            Some((k, p)) if k == place_key && p != page => {
                if page > p {
                    1.
                } else {
                    -1.
                }
            }
            _ => 0.,
        };
        self.grid_page[side as usize].set(Some((place_key, page)));
        shift.see(place_key.wrapping_mul(31).wrapping_add(page as u64), dir);
        self.grid_shift[side as usize].set(shift);
        let cells = items.cells(page);
        let mut grid = col().min_w_0().min_h_0().h_full().flex_1().gap(px(gutter));
        for r in 0..rows {
            let mut line = row().w_full().flex_1().min_h_0().gap(px(gutter));
            for c in 0..cols {
                let offset = r * cols + c;
                let Some(i) = cells[offset] else {
                    let number = page * items.page + offset + 1;
                    if number > items.capacity && items.aligned {
                        line = line.child(div().flex_1().min_w_0().h_full());
                        continue;
                    }
                    if items.open.is_some_and(|o| number > o) {
                        // Opened by a higher base level: shown, not usable.
                        line = line.child(
                            col()
                                .id(("locked-slot", side.key(number)))
                                .role(Role::Group)
                                .hint(t, "拠点レベルで未解放の枠")
                                .on_drop(cx.listener(
                                    |e, _: &super::pal_drag_ui::PalDragData, _, cx| {
                                        e.warn("拠点レベルで未解放の枠".into());
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                ))
                                .aria_label(tr(format!("{number} 番　拠点レベルで未解放の枠")))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .rounded(px(9.))
                                .border_1()
                                .border_color(rgb(t.line))
                                .bg(rgb(t.hover))
                                .items_center()
                                .justify_center()
                                .child(Icon::LockClosed.view(14., t.disabled)),
                        );
                        continue;
                    }
                    if self.interaction.destination.is_some()
                        && items.aligned
                        && let Some(location) = scope
                        && location != Location::Other
                    {
                        let spot = Spot {
                            location,
                            slot: number as u32,
                        };
                        line = line.child(
                            act(("empty-move", side.key(number)), cx, move |e, cx| {
                                e.pick_destination(spot, Some(side), cx)
                            })
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .border_1()
                            .border_color(rgb(t.line))
                            .rounded(px(9.))
                            .aria_label(format!(
                                "{} · {} / {}",
                                tr("移動先"),
                                tr(place(location)),
                                number
                            ))
                            .hover(move |d| d.bg(rgb(t.soft)).border_color(rgb(t.fg)))
                            .child(mono(
                                number.to_string(),
                                12.,
                                t.dim,
                            )),
                        );
                        continue;
                    }
                    let empty = col();
                    let empty = match scope {
                        Some(location) if items.aligned && location != Location::Other => self
                            .pane_target(
                                empty,
                                Spot {
                                    location,
                                    slot: (page * items.page + offset + 1) as u32,
                                },
                                Some(side),
                                cx,
                            ),
                        _ => empty,
                    };
                    line = line.child(
                        empty
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(9.))
                            .border_1()
                            .border_color(rgb(t.line))
                            .when(items.aligned, |d| {
                                d.child(
                                    mono(
                                        format!(
                                            "{:0width$}",
                                            page * items.page + offset + 1,
                                            width = items.capacity.max(1).to_string().len()
                                        ),
                                        10.5,
                                        t.disabled,
                                    )
                                    .mt(px(2.))
                                    .ml(px(5.)),
                                )
                            }),
                    );
                    continue;
                };
                let slot = short_slot(&s.world, &s.world.pals[i], scope.is_none());
                let (card, icon) = self.pal_card(s, i, Some(side), icon_size, cx);
                let card = card
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        row()
                            .w_full()
                            .px(px(if narrow { 3. } else { 5. }))
                            .h(px(16.))
                            .flex_none()
                            .child(mono(slot, 10.5, t.dim).min_w_0().truncate())
                            .child(gap())
                            .child(self.markers(s, i)),
                    )
                    .child(icon)
                    .child(card_name(window, &s.labels[i], cell_w, two_lines, t.fg));
                let p = &s.world.pals[i];
                let card = self.pal_source(card, s, i);
                let card = if p.location == Location::Other || p.slot == 0 {
                    card
                } else {
                    self.pane_target(
                        card,
                        Spot {
                            location: p.location,
                            slot: p.slot,
                        },
                        Some(side),
                        cx,
                    )
                };
                line = line.child(card);
            }
            grid = grid.child(line);
        }
        let grid = grid.when(cols < COLS, |d| d.w(px(grid_w)).mx_auto());
        panel.child(
            shift
                .enter(grid, self.animate)
                .id(("pal-page", side.key(page)))
                .role(Role::List)
                .aria_label(format!("{} {}", tr("パル一覧"), page + 1)),
        )
    }
}

/// The faint triangles behind the game's pal list buttons
/// (WBP_Menu_PalList Pal_list_tri_0..6, T_prt_menu_pal_base_tri): seven
/// 128 × 102 triangles 62 apart from x −74 of a 102 px button, every other
/// one flipped, at 10 % on the ends and 5 % between, in the text colour.
fn triangles(ink: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let h = f32::from(bounds.size.height);
            let unit = h / 102.;
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            for k in 0..7 {
                let left = x0 + (-74. + 62. * k as f32) * unit;
                let w = 128. * unit;
                let flipped = k % 2 == 0;
                let alpha = if k == 0 || k == 6 { 0.10 } else { 0.05 };
                let (base, apex) = if flipped { (y0 + h, y0) } else { (y0, y0 + h) };
                let mut path = PathBuilder::fill();
                path.move_to(point(px(left), px(base)));
                path.line_to(point(px(left + w), px(base)));
                path.line_to(point(px(left + w / 2.), px(apex)));
                path.close();
                if let Ok(path) = path.build() {
                    let c = gpui::rgb(ink);
                    window.paint_path(path, gpui::Rgba { a: alpha, ..c });
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod page_tests {
    use super::{
        CAMP_COLS, COLS, Grid, Location, Pane, ROWS, Results, Side, group_matches, step_page,
    };

    #[test]
    fn independent_tabs_can_show_identical_slots_and_round_trip() {
        let mut g = Grid::new(Location::Box);
        g.activate(Side::Right);
        assert_eq!(g.page, 1);
        g.scope = Some(Location::Camp(3));
        g.page = 0;
        let (mut g, query) = Grid::restore(g.snapshot("test")).unwrap();
        assert_eq!(query, "test");
        assert_eq!(g.active, Side::Right);
        assert_eq!(
            g.pane(Side::Left),
            Pane {
                scope: Some(Location::Box),
                page: 0
            }
        );
        assert_eq!(
            g.pane(Side::Right),
            Pane {
                scope: Some(Location::Camp(3)),
                page: 0
            }
        );
        g.scope = Some(Location::Box);
        assert_eq!(g.pane(Side::Left), g.pane(Side::Right));
        g.activate(Side::Left);
        g.page = 19;
        assert_eq!(g.pane(Side::Right).page, 0);
        g.activate(Side::Right);
        assert_eq!(g.pane(Side::Left).page, 19);
    }

    #[test]
    fn previous_workspace_opens_adjacent_pages() {
        let mut data = Grid::new(Location::Dimension).snapshot("");
        data.as_array_mut().unwrap().pop();
        data[3] = true.into(); // A previously open options panel is transient now.
        let (g, _) = Grid::restore(data).unwrap();
        assert_eq!(g.snapshot("")[3], false);
        assert_eq!(g.page, 0);
        assert_eq!(
            g.peer,
            Pane {
                scope: g.scope,
                page: 1
            }
        );
    }

    #[test]
    fn alternatives_are_local_and_empty_terms_do_not_match() {
        assert!(group_matches("fire|ice", |v| v == "ice"));
        assert!(group_matches("炎｜氷", |v| v == "炎"));
        assert!(!group_matches("|fire|", |v| v.is_empty()));
        assert!(!group_matches("||", |_| true));
    }
    #[test]
    fn sparse_and_filtered_pages_are_limited_to_the_requested_pane() {
        for cols in [COLS, CAMP_COLS] {
            let page = cols * ROWS;
            let mut items = Results {
                total: 4,
                entries: vec![(page - 1, 9), (page, 2), (page + 3, 1), (page * 3, 7)],
                capacity: 6 * page,
                page,
                cols,
                aligned: true,
                open: None,
            };
            assert_eq!(items.visible(1), &items.entries[1..3]);
            assert!(items.visible(2).is_empty());
            assert_eq!(items.cells(3)[0], Some(7));
            items.entries = (0..=page * 2).map(|p| (p, 1000 - p)).collect();
            items.capacity = 2 * page + 1;
            items.aligned = false;
            assert_eq!(items.visible(0).len(), page);
            assert_eq!(items.visible(1).len(), page);
            assert_eq!(items.visible(40), &[(2 * page, 1000 - 2 * page)]);
        }
    }

    #[test]
    fn storage_tabs_are_distinct_from_each_other_and_the_app_tabs() {
        for (index, icon) in super::STORAGE_ICONS.iter().enumerate() {
            assert!(!super::STORAGE_ICONS[..index].contains(icon));
            assert!(
                super::super::studio_ui::TABS
                    .iter()
                    .all(|(tab, _)| tab != icon)
            );
        }
    }

    #[test]
    fn names_fit_the_pair_without_splitting_graphemes() {
        use unicode_segmentation::UnicodeSegmentation;
        let measure = |s: &str, size: f32| s.graphemes(true).count() as f32 * size;
        for name in [
            "モモンパ",
            "シャーキッド",
            "シャーマンダー",
            "ミルフィー",
            "ブラウン博士",
            "ネプティオス",
            "プラムルリム",
        ] {
            let (display, size) = super::fit_name(name, 64., true, measure);
            assert_eq!(display.replace('\n', ""), name);
            assert!(display.lines().count() <= 2);
            assert!(display.lines().all(|s| measure(s, size) <= 64.));
        }
        let (epithet, _) = super::fit_name("でっかいもこもこ　モコロン", 116., true, measure);
        assert_eq!(epithet, "でっかいもこもこ\nモコロン");
        let (display, _) = super::fit_name(&"か\u{3099}".repeat(18), 64., true, measure);
        assert_eq!(
            display,
            format!("{}\n{}…", "か\u{3099}".repeat(6), "か\u{3099}".repeat(5))
        );
        assert_eq!(
            super::fit_name("シャーマンダー", 64., false, measure).0,
            "シャーマン…"
        );
    }
    #[test]
    fn larger_font_keeps_the_same_grid_name_in_narrow_tiles() {
        let measure = |s: &str, size: f32| s.chars().count() as f32 * size;
        for width in [56., 64., 96., 124.] {
            for name in ["ゼノドラン", "シャーマンダー", "でっかいもこもこ　モコロン"]
            {
                for two in [false, true] {
                    let (base, _) = super::fit_name(name, width, two, measure);
                    let (label, size) = super::fit_scaled_name(name, width, two, 14.5, measure);
                    assert_eq!(label, base);
                    assert!(label.lines().all(|s| measure(s, size) <= width));
                }
            }
        }
        assert_eq!(
            super::fit_scaled_name("モモンパ", 80., true, 14.5, measure).1,
            14.5
        );
        assert_eq!(
            super::fit_scaled_name("モモンパ", 80., true, 11., measure).1,
            11.
        );
    }

    #[test]
    fn ten_pages_wrap_just_like_one() {
        for pages in [1, 2, 10, 12, 19, 32, 320] {
            for start in 0..pages {
                let next = step_page(start, pages, 10);
                assert_eq!(next, (start + 10) % pages);
                assert_eq!(step_page(next, pages, -10), start);
            }
        }
    }
}
