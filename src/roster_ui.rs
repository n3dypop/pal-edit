//! The roster keeps verified container positions until the user asks for
//! search results. A cell holds a world index, never an editable slot number.
use super::*;

const COLS: usize = 6;
const ROWS: usize = 5;
/// A base camp's table is five wide, in the box's five rows.
const CAMP_COLS: usize = 5;
// The official level cap is 80. Preserve higher observed levels when no
// upper bound is selected, even in a save that contains modded characters.
const OPEN_END: u8 = 81;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Any,
    Favorite,
    Awakened,
    Edited,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Any,
    Pal,
    Human,
    Boss,
    Rare,
    Merchant,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Gender {
    #[default]
    Any,
    Male,
    Female,
    None,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Check {
    #[default]
    Any,
    Clean,
    Review,
    Cheat,
    Locked,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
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
#[derive(Clone, Copy, PartialEq, Eq)]
struct Options {
    status: Status,
    kind: Kind,
    gender: Gender,
    check: Check,
    levels: [u8; 2],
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
fn iv_total(st: &Stats) -> Option<u16> {
    let [a, b, c] = st.iv;
    Some(u16::from(a?) + u16::from(b?) + u16::from(c?))
}

impl Options {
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
            let Some(spec) = game.and_then(|g| g.growth(p)) else {
                return false;
            };
            let level = i32::from(spec.minimum(st.training.rank)[work])
                .saturating_add(st.training.work[work]);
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
        // Keep stable ties in storage order. Missing values follow known
        // totals in either direction instead of treating them as zero.
        entries.sort_by(|&(_, a), &(_, b)| {
            let x = s.stats(a);
            let y = s.stats(b);
            let cmp = match self.order {
                Order::Slot => unreachable!(),
                Order::Dex => {
                    let dex = |i: usize| game.map(|g| g.dex_order(&s.world.pals[i].id));
                    dex(a).cmp(&dex(b)).then_with(|| label(a).cmp(label(b)))
                }
                Order::Species | Order::Nickname => label(a).cmp(label(b)),
                Order::Level => x.level.unwrap_or(1).cmp(&y.level.unwrap_or(1)),
                Order::Iv => match (iv_total(x), iv_total(y)) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (left, right) => return right.is_some().cmp(&left.is_some()),
                },
                Order::Rank => x.training.rank.cmp(&y.training.rank),
                Order::Trust => x.training.friendship.cmp(&y.training.friendship),
                Order::Stat(k) => {
                    let value = |i: usize| {
                        let dex = dex?;
                        let id = &s.world.pals[i].id;
                        let (c, j) = dex.resolve(pal_edit::dex::Cat::Pal, id)?;
                        dex.entries[&c][j].number(STATS[k as usize])
                    };
                    match (value(a), value(b)) {
                        (Some(l), Some(r)) => {
                            l.partial_cmp(&r).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        (l, r) => return r.is_some().cmp(&l.is_some()),
                    }
                }
            };
            if self.descending { cmp.reverse() } else { cmp }
        });
        for (pos, (visual, _)) in entries.iter_mut().enumerate() {
            *visual = pos
        }
    }
}

pub(crate) struct Grid {
    /// None combines the visible player's pals and shared locations.
    scope: Option<Location>,
    options: Options,
    expanded: bool,
    page: usize,
}

impl Grid {
    pub(crate) fn new(location: Location) -> Self {
        Self {
            scope: Some(location),
            options: Options::default(),
            expanded: false,
            page: 0,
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
        fields.push(info.clone());
    }
    for (passive, skills) in [
        (true, &st.passives),
        (false, &st.learned),
        (false, &st.equipped),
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

struct Results {
    // Sparse saves may have very large slot numbers. Only allocate occupied positions.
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
    fn cells(&self, page: usize) -> Vec<Option<usize>> {
        let mut slots = vec![None; self.page];
        let offset = self
            .entries
            .partition_point(|(pos, _)| pos / self.page < page);
        for &(pos, id) in &self.entries[offset..] {
            if pos / self.page != page {
                break;
            }
            slots[pos % self.page] = Some(id);
        }
        slots
    }
}

impl Results {
    fn build(
        s: &Session,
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
                s.grid.scope,
                Some(Location::Box | Location::Camp(_) | Location::Dimension | Location::Global)
            );
        let mut entries = vec![];
        for (i, p) in s.world.pals.iter().enumerate() {
            if !s.visible(p) || s.grid.scope.is_some_and(|loc| loc != p.location) {
                continue;
            }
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
                if !words.iter().all(|&word| {
                    if word.starts_with('#') {
                        extra.as_ref().is_some_and(|q| {
                            q.split_whitespace()
                                .any(|tag| tag == word || word == "#" && tag.starts_with('#'))
                        })
                    } else {
                        text.contains(word) || extra.as_ref().is_some_and(|q| q.contains(word))
                    }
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
            s.grid
                .scope
                .and_then(|loc| s.world.slot_count(loc, s.player))
                .map_or(span, |count| count.max(span))
        } else {
            span
        };
        // A camp shows every slot the highest base level opens, those its
        // level has not opened yet greyed.
        let mut open = None;
        if let (true, Some(Location::Camp(n)), Some(g)) = (aligned, s.grid.scope, game)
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
        let cols = if aligned && matches!(s.grid.scope, Some(Location::Camp(_))) {
            CAMP_COLS
        } else {
            COLS
        };
        Results {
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
        let dex = self.ready_dex();
        Results::build(
            s,
            self.game.as_deref(),
            dex.as_deref(),
            &self.roster_filter.text,
            &self.labels,
        )
    }
    fn adjust_options(&mut self, apply: impl FnOnce(&mut Options)) {
        let Some(s) = self.data.as_mut() else { return };
        apply(&mut s.grid.options);
        if s.grid.options == Options::default() {
            self.query_changed()
        } else {
            self.first_page()
        }
    }

    pub(crate) fn first_page(&mut self) {
        let Some(s) = &self.data else { return };
        let page = self.results(s).first();
        self.data.as_mut().unwrap().grid.page = page;
    }

    // Clearing the search returns to the selected individual in its original slot.
    pub(crate) fn query_changed(&mut self) {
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
        self.data.as_mut().unwrap().grid.page = page;
    }

    pub(super) fn reveal(&mut self, id: usize) {
        self.select(id);
        self.roster_filter.clear();
        let s = self.data.as_mut().unwrap();
        let p = s.pal();
        if p.location != Location::Party {
            s.grid = Grid::new(p.location);
        } else {
            s.grid.options = Options::default();
            s.grid.expanded = false;
            if matches!(s.grid.scope, Some(Location::Dimension | Location::Global)) {
                s.grid.scope = None;
            }
        }
        self.query_changed();
    }

    fn browse(&mut self, scope: Option<Location>) {
        self.data.as_mut().unwrap().grid.scope = scope;
        let matches = self.results(self.data.as_ref().unwrap());
        self.data.as_mut().unwrap().grid.page = matches.first();
        if let Some(&(_, i)) = matches.entries.first() {
            self.select(i);
        }
    }

    fn turn_page(&mut self, forward: bool) {
        let Some(s) = &self.data else { return };
        let items = self.results(s);
        let current = s.grid.page.min(items.last());
        // Past either end it comes round to the other.
        let pages = items.last() + 1;
        let page = if forward {
            (current + 1) % pages
        } else {
            (current + pages - 1) % pages
        };
        self.go_to_page(page);
    }
    fn go_to_page(&mut self, target: usize) {
        let Some(s) = &self.data else { return };
        let items = self.results(s);
        let current = s.grid.page.min(items.last());
        let page = target.min(items.last());
        if page == current {
            return;
        }
        self.data.as_mut().unwrap().grid.page = page;
        if let Some(id) = items.cells(page).into_iter().flatten().next() {
            self.select(id);
        }
    }

    /// The selected pal may be copied, moved and deleted.
    fn selected_editable(&self) -> bool {
        self.data.as_ref().is_some_and(|s| {
            let Some(p) = s.world.pals.get(s.selected) else {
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
            "escape" if self.data.as_ref().is_some_and(|s| s.grid.expanded) => {
                self.data.as_mut().unwrap().grid.expanded = false;
            }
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
    let mut controls = row();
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

fn level_control(t: Palette, cx: &mut Context<Editor>, levels: [u8; 2], index: usize) -> Div {
    let id = if index == 0 { "min-lv" } else { "max-lv" };
    let value = levels[index];
    let (min, max) = if index == 0 {
        (1, levels[1].min(80))
    } else {
        (levels[0], OPEN_END)
    };
    let mut out = row().gap_1().flex_none();
    for (n, (delta, label)) in [(-10, "−10"), (-1, "−"), (1, "+"), (10, "+10")]
        .into_iter()
        .enumerate()
    {
        if n == 2 {
            let display = if value == OPEN_END {
                "指定なし".into()
            } else {
                value.to_string()
            };
            out = out.child(bold(display, 13., t.fg).min_w(px(59.)).text_center());
        }
        let target = value.saturating_add_signed(delta).clamp(min, max);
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
            button.cursor_not_allowed().id((id, n))
        } else {
            button
                .cursor_pointer()
                .hover(move |d| d.bg(rgb(t.hover)))
                .id((id, n))
                .press((id, n), cx)
                .aria_label(tr(format!(
                    "{} を {label}",
                    if index == 0 {
                        "最低レベル"
                    } else {
                        "最高レベル"
                    }
                )))
                .on_click(cx.listener(move |e, _, _, cx| {
                    if !e.busy {
                        e.adjust_options(|o| o.levels[index] = target);
                        cx.notify();
                    }
                }))
        });
    }
    out
}

impl Editor {
    fn roster_options(&self, s: &Session, count: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let o = s.grid.options;
        let mut controls = col()
            .id("roster-options")
            .min_h_0()
            .flex_1()
            .scroll_y("roster-options")
            .gap_3()
            .pr_1()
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
                ],
                Options::set_order,
            ))
            .child(options(
                t,
                cx,
                "種族値順",
                o.order,
                STATS
                    .iter()
                    .enumerate()
                    .map(|(k, label)| (Order::Stat(k as u8), *label)),
                Options::set_order,
            ));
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
            .child(option_row(t, "最低 Lv.", level_control(t, cx, o.levels, 0)))
            .child(option_row(t, "最高 Lv.", level_control(t, cx, o.levels, 1)));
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
                        (Kind::Boss, "ボス"),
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
        col()
            .min_h_0()
            .flex_1()
            .bg(rgb(t.surface))
            .rounded_lg()
            .border_1()
            .border_color(rgb(t.line))
            .gap_3()
            .p_3()
            .child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(bold("絞り込みと並べ替え", 14., t.fg))
                    .child(gap())
                    .child(t.badge(format!("{} 体", count), t.dim)),
            )
            .child(controls)
            .child(t.line())
            .child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(t.tool(
                        "reset-conditions",
                        Icon::Reset,
                        "詳細をリセット",
                        t.fg,
                        cx,
                        |e, _| e.adjust_options(|o| *o = Options::default()),
                    ))
                    .child(gap())
                    .child(t.primary("close-conditions", "一覧を表示", cx, |e, _| {
                        e.data.as_mut().unwrap().grid.expanded = false;
                    })),
            )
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
        for (label, v) in ["HP", "攻撃", "防御"].iter().zip(self.iv) {
            let k = v.map_or(0., |v| f32::from(v) / 100.);
            ivs = ivs.child(
                row()
                    .gap_2()
                    .h(px(14.))
                    .child(txt((*label).to_owned(), 11.5, dim).w(px(30.)).flex_none())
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
            .child(bold(self.name.clone(), 14., t.fg).truncate())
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
    pub(super) fn pal_card(
        &self,
        s: &Session,
        i: usize,
        party: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let selected = if s.multi {
            s.marked.contains(&i)
        } else {
            s.selected == i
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
            value(st.level),
            gender_name(&st.training.gender),
            st.training.rank.saturating_sub(1)
        );
        let status = super::pal_mark_ui::status_text(p, st);
        let status_marks: Vec<(Option<Arc<RenderImage>>, String)> =
            super::pal_mark_ui::status_marks(p, st)
                .into_iter()
                .map(|(k, n)| (k.and_then(|k| self.mark_image(k, 14.)), n))
                .collect();
        let hover_place = format!("{} / {}", place(p.location), s.world.slot_text(p));
        let hover_level = format!("Lv.{}", value(st.level));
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
        let key = if party { "party-pal" } else { "pal" };
        let speech = format!(
            "{}　{}{}{}",
            name.replace("  ·  ", "　"),
            info.split_whitespace().collect::<Vec<_>>().join(" "),
            if status.is_empty() { "" } else { "　" },
            status
        );
        act((key, i), cx, move |e, _| {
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
        })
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
                let s = e.data.as_mut().unwrap();
                if s.multi {
                    s.marked.insert(i);
                } else if party
                    && matches!(s.grid.scope, Some(Location::Dimension | Location::Global))
                {
                    e.reveal(i);
                } else if s.selected != i {
                    e.select(i);
                }
                e.open_card_menu(ev.position, window, cx);
                cx.stop_propagation();
            }),
        )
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
        .tooltip(move |_, cx| {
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
            marks = marks.child(Icon::Copy.view(13., t.blue));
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
    fn tabs(&self, s: &Session, compact: bool, cx: &mut Context<Self>) -> Stateful<Div> {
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
        let small = compact || counts[4] > 0;
        let mut tabs = row()
            .id("storage-tabs")
            .role(Role::TabList)
            .aria_label(tr("保管場所"))
            .gap(px(if small { 12. } else { 18. }))
            .w_full()
            .flex_none()
            .overflow_x_scroll()
            .h(px(if compact { 36. } else { 42. }));
        let camp = match s.grid.scope {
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
            let active = s.grid.scope == loc;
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
            let tab = act(("tab", i), cx, move |e, _| e.browse(loc));
            // A Pal dropped on a place's tab takes its first free slot.
            let tab = match loc {
                Some(location) if i < 4 => self.pal_target(tab, Spot { location, slot: 0 }, cx),
                _ => tab,
            };
            // Long place names (Russian, German…) give way with an
            // ellipsis so every tab stays in view; "all" and the open tab
            // never shrink.
            let tab = if i == 5 || active {
                tab.flex_none()
            } else {
                tab.flex_shrink(1.).min_w(px(48.))
            };
            tabs = tabs.child(
                tab.role(Role::Tab)
                    .hint(t, caption)
                    .aria_label(tr(format!("{caption}　{} 体", counts[i])))
                    .aria_selected(active)
                    .h_full()
                    .gap_1()
                    .rounded_none()
                    .border_b_2()
                    .border_color(rgb(if active { t.fg } else { t.base }))
                    .focus_visible(keys_ui::underline)
                    .child(
                        bold(caption, if small { 13. } else { 14. }, c)
                            .min_w_0()
                            .truncate(),
                    ),
            );
        }
        if s.world.global_only() && !s.issues.is_empty() {
            tabs = tabs.child(t.button(
                "review-global",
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
    fn pager(&self, s: &Session, items: &Results, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let active_count = s
            .world
            .pals
            .iter()
            .filter(|p| {
                s.visible(p)
                    && match s.grid.scope {
                        None => true,
                        Some(Location::Camp(_)) => matches!(p.location, Location::Camp(_)),
                        Some(l) => p.location == l,
                    }
            })
            .count();
        let last = items.last();
        let page = s.grid.page.min(last);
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
                .id(if forward { "next-page" } else { "prev-page" });
            if enabled {
                v.bg(rgb(t.surface))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                    .press(forward, cx)
                    .aria_label(tr(if forward {
                        "次のページ"
                    } else {
                        "前のページ"
                    }))
                    .on_click(cx.listener(move |e, _, _, cx| {
                        if !e.busy {
                            e.turn_page(forward);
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
            .child(t.badge(format!("{active_count} 体"), t.dim))
            .child(
                row()
                    .flex_none()
                    .gap_1()
                    .child(arrow(false, last > 0, cx))
                    .child(
                        mono(
                            format!(
                                "{:0width$} / {}",
                                page + 1,
                                last + 1,
                                width = (last + 1).to_string().len()
                            ),
                            12.,
                            t.fg,
                        )
                        .min_w(px(47.))
                        .text_center(),
                    )
                    .child(arrow(true, last > 0, cx)),
            )
    }

    fn storage_strip(
        &self,
        s: &Session,
        loc: Location,
        items: &Results,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let mut bar = row().flex_none().h(px(30.)).gap_1();
        if loc == Location::Box {
            // The palbox lives in the world: its slots are counted there.
            let used = s
                .world
                .pals
                .iter()
                .filter(|p| p.location == loc && p.player == Some(s.player))
                .count();
            bar = bar.child(txt(format!("{used} / {} 枠", items.capacity), 13., t.dim));
        } else {
            let Some(info) = s.world.storage(loc, s.player) else {
                return bar.child(txt("この保管ファイルは見つかりません", 13., t.dim));
            };
            if info.problem.is_some() {
                return bar.child(txt("保管ファイルを読み込めません", 13., t.gold));
            }
            bar = bar.child(txt(
                format!("{} / {} 枠", info.count(), info.capacity),
                13.,
                t.dim,
            ));
            if info.locked > 0 {
                bar = bar.child(t.badge(format!("閲覧のみ {}", info.locked), t.gold));
            }
        }
        let current = s.grid.page.min(items.last());
        let tail = items.entries.last().map_or(0, |(pos, _)| pos / items.page);
        bar = bar.child(gap());
        if items.last() > 0 {
            let pages = items.last() + 1;
            for (i, (label, target, speech)) in [
                ("先頭", 0, "最初のページ"),
                ("−10", current.saturating_sub(10), "10 ページ戻る"),
                ("+10", (current + 10).min(items.last()), "10 ページ進む"),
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
                        ("page-skip", i),
                        label,
                        if current == target { t.disabled } else { t.fg },
                        cx,
                        move |e, _| e.go_to_page(target),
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
        let empty = s.world.pals.is_empty();
        let scope = s.grid.scope.unwrap_or(Location::Other);
        let global = scope == Location::Global;
        if !empty
            && (!matches!(self.panel, Panel::Roster)
                || !matches!(scope, Location::Global | Location::Dimension))
        {
            return None;
        }
        let items = self.results(s);
        if !empty
            && items
                .cells(s.grid.page.min(items.last()))
                .contains(&Some(s.selected))
        {
            return None;
        }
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
        } else if items
            .cells(s.grid.page.min(items.last()))
            .iter()
            .all(Option::is_none)
        {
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
                "ワールド内のプレイヤー別保管です。所有者とロッカーの個体IDが一致した個体を編集できます。",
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

    fn camps(&self, s: &Session, current: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let group = 9;
        let start = s.camps.iter().position(|&x| x == current).unwrap_or(0) / group * group;
        let mut strip = row().flex_none().gap_1().h(px(30.));
        let jump = |i: usize, forward: bool, cx: &mut Context<Self>| {
            let number = s.camps[i];
            act(("jump-camp", i), cx, move |e, _| {
                e.browse(Some(Location::Camp(number)))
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
        if start > 0 {
            strip = strip.child(jump(start - 1, false, cx));
        }
        for &number in s.camps.iter().skip(start).take(group) {
            let selected = number == current;
            strip = strip.child(
                self.pal_target(
                    self.camp_card(
                        t.button(
                            ("camp", number),
                            number.to_string(),
                            if selected { t.surface } else { t.dim },
                            cx,
                            move |e, _| e.browse(Some(Location::Camp(number))),
                        ),
                        s,
                        number,
                    ),
                    Spot {
                        location: Location::Camp(number),
                        slot: 0,
                    },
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
        if start + group < s.camps.len() {
            strip = strip.child(jump(start + group, true, cx));
        }
        strip
    }

    fn roster_search(
        &self,
        s: &Session,
        count: usize,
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
            bar = bar
                .child(mono(format!("{count} 体"), 11.5, t.dim).flex_none())
                .child(
                    act("clear-roster", cx, |e, _| {
                        e.roster_filter.clear();
                        let grid = &mut e.data.as_mut().unwrap().grid;
                        grid.options = Options::default();
                        grid.expanded = false;
                        e.query_changed();
                    })
                    .size(px(25.))
                    .hover(move |d| d.bg(rgb(t.soft)))
                    .child(Icon::Close.view(16., t.dim))
                    .hint(t, "検索・絞り込みを解除"),
                );
        }
        let active = detailed || s.grid.expanded;
        let ink = if active { t.surface } else { t.fg };
        bar.child(
            act("roster-filters", cx, |e, _| {
                let grid = &mut e.data.as_mut().unwrap().grid;
                grid.expanded = !grid.expanded;
            })
            .h(px(32.))
            .px_2()
            .gap_1()
            .border_1()
            .border_color(rgb(if active { t.fg } else { t.border }))
            .bg(rgb(if active { t.fg } else { t.surface }))
            .hover(move |d| d.bg(rgb(if active { t.primary_hover } else { t.hover })))
            .child(Icon::Filter.view(16., ink))
            .hint(
                t,
                if s.grid.expanded {
                    "絞り込みを閉じる"
                } else {
                    "絞り込みと並べ替え"
                },
            ),
        )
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
    pub(super) fn selection_page(&self, s: &Session) -> Vec<usize> {
        let results = self.results(s);
        results
            .cells(s.grid.page.min(results.last()))
            .into_iter()
            .flatten()
            .collect()
    }

    pub(super) fn roster(&self, s: &Session, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let narrow = width < 1120.;
        let compact = width < 1150. || height < 725.;
        let strip = matches!(
            s.grid.scope,
            Some(Location::Box | Location::Camp(_) | Location::Dimension | Location::Global)
        );
        let items = self.results(s);
        let page = s.grid.page.min(items.last());
        let cells = items.cells(page);
        let pad = if compact { 10. } else { 16. };
        let spacing = if compact { 6. } else { 12. };
        let gutter = if compact { 4. } else { 7. };
        let mut panel = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(pad))
            .pt_2()
            .pb_3()
            .gap(px(spacing))
            .child(self.tabs(s, compact, cx));
        if let Some(Location::Camp(n)) = s.grid.scope {
            panel = panel.child(self.camps(s, n, cx));
        }
        if let Some(loc @ (Location::Box | Location::Dimension | Location::Global)) = s.grid.scope {
            panel = panel.child(self.storage_strip(s, loc, &items, compact, cx));
        }
        panel = panel.child(
            // The filter button's frame and the pager's badge show at their
            // box edges, the multi-select icon inside its button's 6 px
            // padding: 14 px either side of each line (12 when compact).
            self.roster_search(s, items.entries.len(), window, compact, cx)
                .child(t.rule(8., 2.))
                .child({
                    // One button in both states, so keyboard focus stays on
                    // it when it is pressed.
                    let multi = s.multi;
                    t.tool(
                        "multi",
                        Icon::Grid,
                        if multi {
                            "複数選択を終了"
                        } else {
                            "複数選択（Ctrl+クリックでも開始）"
                        },
                        if multi { t.surface } else { t.fg },
                        cx,
                        move |e, _| {
                            if multi {
                                e.end_multi()
                            } else {
                                e.start_multi()
                            }
                        },
                    )
                    .when(multi, |d| d.bg(rgb(t.fg)))
                    .aria_selected(multi)
                })
                .child(t.rule(2., 8.))
                .child(self.pager(s, &items, cx)),
        );
        if s.grid.expanded {
            return panel.child(self.roster_options(s, items.entries.len(), cx));
        }
        if items.entries.is_empty() && (!items.aligned || (strip && items.capacity == 0)) {
            return panel.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .child(Icon::Search.view(20., t.dim))
                    .child(txt("該当する個体がありません", 14., t.dim)),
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
            - if strip { 38. + spacing } else { 0. }
            - (rows - 1) as f32 * gutter)
            / rows as f32;
        let cell_w = (width
            - if s.world.global_only() {
                0.
            } else if narrow {
                176.
            } else {
                216.
            }
            - 385.
            - 2. * pad
            - (COLS - 1) as f32 * gutter)
            / COLS as f32;
        // Every place's cards are as wide as the box's; a narrower table
        // (a camp's five columns) sits centred with room either side.
        let grid_w = cols as f32 * cell_w + (cols - 1) as f32 * gutter;
        // A tile is its portrait and about 42 px of number and name; the
        // portrait gives way so every row stays inside the panel.
        let icon_size = (cell_h - 44.).min(cell_w - 9.).clamp(24., 88.).floor();
        let font_size = if cell_w < 76. { 11. } else { 12. };
        // A new place rises in; a later page comes from the right, an
        // earlier one from the left.
        let mut shift = self.grid_shift.get();
        let place_key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", s.grid.scope).hash(&mut h);
            h.finish()
        };
        let last = self.grid_page.get();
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
        self.grid_page.set(Some((place_key, page)));
        shift.see(place_key.wrapping_mul(31).wrapping_add(page as u64), dir);
        self.grid_shift.set(shift);
        let mut grid = col()
            .flex_1()
            .min_h_0()
            .gap(px(gutter))
            .when(cols < COLS, |d| d.w(px(grid_w)).mx_auto());
        for r in 0..rows {
            let mut line = row().w_full().flex_1().min_h_0().gap(px(gutter));
            for c in 0..cols {
                let offset = r * cols + c;
                let Some(i) = cells[offset] else {
                    let number = page * items.page + offset + 1;
                    if number > items.capacity && items.open.is_some() {
                        line = line.child(div().flex_1().min_w_0().h_full());
                        continue;
                    }
                    if items.open.is_some_and(|o| number > o) {
                        // Opened by a higher base level: shown, not usable.
                        line = line.child(
                            col()
                                .id(("locked-slot", number))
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
                    let empty = col();
                    let empty = match s.grid.scope {
                        Some(location) if items.aligned && location != Location::Other => self
                            .pal_target(
                                empty,
                                Spot {
                                    location,
                                    slot: (page * items.page + offset + 1) as u32,
                                },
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
                let slot = short_slot(&s.world, &s.world.pals[i], s.grid.scope.is_none());
                let card = self
                    .pal_card(s, i, false, cx)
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
                    .child(self.icon(s, i, icon_size))
                    .child(
                        bold(s.labels[i].clone(), font_size, t.fg)
                            .max_w_full()
                            .truncate()
                            .px(px(2.)),
                    );
                let p = &s.world.pals[i];
                let card = self.pal_source(card, s, i);
                let card = if p.location == Location::Other || p.slot == 0 {
                    card
                } else {
                    self.pal_target(
                        card,
                        Spot {
                            location: p.location,
                            slot: p.slot,
                        },
                        cx,
                    )
                };
                line = line.child(card);
            }
            grid = grid.child(line);
        }
        panel.child(shift.enter(grid, self.animate))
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
