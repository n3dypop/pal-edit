//! Read-only game guide: Pals, items, skills, technologies, buildings and
//! every decoded DataTable.
use super::*;
use pal_edit::assets::datatable::{DataTable, Value};
use pal_edit::dex::{self, Cat, Dex, Icon as DexIcon};
use pal_edit::gate::SkillPlan;
use pal_edit::save::atlas::Atlas;
use pal_edit::save::settings::Setting;
use std::collections::{BTreeMap, HashMap};
#[path = "dex_breed_child_ui.rs"]
mod breed_child;
#[path = "dex_calc_ui.rs"]
mod calc_ui;
#[path = "dex_draw_ui.rs"]
mod draw;
pub(super) use draw::trait_icon;
use draw::{FULL, Nav, SMALL, flow, pair_speech};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Entries(Cat),
    Breed,
    Calc,
    Tables,
}

impl DexPage {
    /// The open tab, for the screen's entrance.
    pub(crate) fn view_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.view.hash(&mut h);
        h.finish()
    }
}

/// What an entry list is made from: its kind, query, filters and order.
type EntriesKey = (Cat, String, BTreeMap<String, String>, Option<String>, bool);

pub(crate) struct DexPage {
    dex: Arc<Dex>,
    view: View,
    selected: HashMap<View, usize>,
    history: Vec<(View, usize)>,
    /// An entry to scroll the list to once the list's order is known.
    reveal: std::cell::Cell<Option<usize>>,
    /// The last filtered and sorted entry list with what it was made from,
    /// so a frame that changes none of it does not filter all again.
    shown: std::cell::RefCell<Option<(EntriesKey, Arc<Vec<usize>>)>>,
    show_raw: bool,
    list: UniformListScrollHandle,
    detail: ScrollHandle,
    table_row: Option<usize>,
    /// Rows of the table open in the table view, decoded on demand.
    table: Option<(usize, Arc<DataTable>)>,
    /// The screen the guide was opened from, restored when it closes.
    back: Option<Panel>,
    /// Species that can be parents, in guide order.
    breedable: Arc<Vec<(Cat, usize)>>,
    /// Chosen parents (lowercase IDs) and the slot the list fills next.
    breed: [Option<String>; 2],
    /// The child wanted (lowercase ID); slot 2 fills it.
    child: Option<String>,
    slot: usize,
    /// Parent filters: owned only, met in the wild only, no legendary or
    /// raid boss Pals.
    owned_only: bool,
    wild_only: bool,
    no_rare: bool,
    /// The mutation panel's cake (0 is the plain cake, then the game's
    /// breeding items in order), whether a base passive that raises the
    /// chance is placed, and whether the eggs come from the 古代文明の配合器.
    cake: usize,
    booster: bool,
    ancient: bool,
    /// The order of the parent pairs for a chosen child.
    pair_order: usize,
    /// The order of what a mutation of the two parents gives.
    mutation_order: usize,
    /// The order of the parent pairs whose mutation gives the chosen child.
    mutation_pair_order: usize,
    /// Skill route mode: slot 0 picks the target, slot 1 the skills.
    route_mode: bool,
    target: Option<String>,
    /// Passive IDs and `EPalWazaID::` move IDs.
    skills: Vec<(String, bool)>,
    /// Passive and move entries, for picking skills.
    skill_list: Arc<Vec<(Cat, usize)>>,
    plans: Arc<Vec<SkillPlan>>,
    /// Each category's filters and sort keys, worked out once.
    facets: HashMap<Cat, Arc<dex::Facets>>,
    /// The calculator's lists: Pals, with firepower to sort by, and
    /// weapons.
    calc_facets: [Arc<dex::Facets>; 2],
    /// Each calculator species' entry in the Pal list, for its filters.
    calc_entry: Arc<Vec<Option<usize>>>,
    /// Chosen filters (line label, value) and sort key of the open list.
    narrow: BTreeMap<String, String>,
    order: Option<String>,
    descending: bool,
    /// The filter and sort panel is open.
    tools: bool,
    /// Pals and items as a grid of pictures, as the game's Paldeck.
    grid: bool,
    /// The damage calculator's inputs.
    calc: calc_ui::CalcState,
}

/// Tiles in one row of the picture grid.
const GRID_COLS: usize = 4;

impl std::hash::Hash for View {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        match self {
            View::Entries(c) => (0u8, *c as u8).hash(h),
            View::Tables => 1u8.hash(h),
            View::Breed => 3u8.hash(h),
            View::Calc => 4u8.hash(h),
        }
    }
}

/// Item rows: (label, secondary). Built per frame from the filter.
fn matches(e: &dex::Entry, q: &str) -> bool {
    q.is_empty() || e.search.contains(q) || e.name.contains(q)
}

impl DexPage {
    /// Species, or skills while picking skills for a route.
    fn breed_list(&self) -> &Arc<Vec<(Cat, usize)>> {
        if self.route_mode && self.slot == 1 {
            &self.skill_list
        } else {
            &self.breedable
        }
    }
    /// Lowercase entry IDs highlighted in the simulator list.
    fn breed_chosen(&self) -> std::collections::HashSet<String> {
        if self.route_mode {
            if self.slot == 1 {
                self.skills
                    .iter()
                    .map(|(id, _)| low(id.trim_start_matches(WAZA)))
                    .collect()
            } else {
                self.target.iter().cloned().collect()
            }
        } else {
            self.breed
                .iter()
                .chain([&self.child])
                .flatten()
                .cloned()
                .collect()
        }
    }
    /// The screen beneath the guide, for unsaved-change checks.
    pub(crate) fn origin(&self) -> Option<&Panel> {
        self.back.as_ref()
    }
    fn current(&self) -> usize {
        self.selected.get(&self.view).copied().unwrap_or(0)
    }
    fn visible(&self, q: &str) -> Vec<usize> {
        match self.view {
            View::Entries(c) => {
                let key: EntriesKey = (
                    c,
                    q.to_owned(),
                    self.narrow.clone(),
                    self.order.clone(),
                    self.descending,
                );
                if let Some((k, list)) = &*self.shown.borrow()
                    && *k == key
                {
                    return list.as_ref().clone();
                }
                let entries = &self.dex.entries[&c];
                let mut out: Vec<usize> = entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| matches(e, q))
                    .filter(|(_, e)| {
                        self.narrow
                            .iter()
                            .all(|(label, value)| e.facet(label).iter().any(|v| v == value))
                    })
                    .map(|(i, _)| i)
                    .collect();
                if let Some(key) = &self.order {
                    // Entries without the value follow, in guide order.
                    out.sort_by(
                        |&a, &b| match (entries[a].number(key), entries[b].number(key)) {
                            (Some(x), Some(y)) => {
                                let o = x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
                                if self.descending { o.reverse() } else { o }
                            }
                            (x, y) => y.is_some().cmp(&x.is_some()),
                        },
                    );
                }
                *self.shown.borrow_mut() = Some((key, Arc::new(out.clone())));
                out
            }
            View::Tables => self
                .dex
                .tables
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    q.is_empty() || t.stem.contains(q) || low(&t.row_struct).contains(q)
                })
                .map(|(i, _)| i)
                .collect(),
            View::Breed => {
                let list = self.breed_list();
                let skills = self.route_mode && self.slot == 1;
                let entry = |n: usize| {
                    let (c, i) = list[n];
                    &self.dex.entries[&c][i]
                };
                let mut out: Vec<usize> = (0..list.len())
                    .filter(|&n| matches(entry(n), q))
                    .filter(|&n| {
                        skills
                            || self.narrow.iter().all(|(label, value)| {
                                entry(n).facet(label).iter().any(|v| v == value)
                            })
                    })
                    .collect();
                if !skills {
                    self.arrange(&mut out, |n| {
                        self.order.as_ref().and_then(|k| entry(n).number(k))
                    });
                }
                out
            }
            View::Calc => self.calc_rows(q),
        }
    }

    /// The filters and sort keys of the open list, if it has any.
    fn list_facets(&self) -> Option<Arc<dex::Facets>> {
        let f = match self.view {
            View::Entries(c) => self.facets[&c].clone(),
            View::Breed if !(self.route_mode && self.slot == 1) => self.facets[&Cat::Pal].clone(),
            View::Calc => self.calc_facets[usize::from(self.calc.player)].clone(),
            _ => return None,
        };
        (!f.filters.is_empty() || !f.numbers.is_empty()).then_some(f)
    }

    /// Sorts rows by the chosen key; rows without a value follow, in order.
    fn arrange(&self, out: &mut [usize], number: impl Fn(usize) -> Option<f64>) {
        if self.order.is_none() {
            return;
        }
        let keyed: HashMap<usize, Option<f64>> = out.iter().map(|&i| (i, number(i))).collect();
        out.sort_by(|a, b| match (keyed[a], keyed[b]) {
            (Some(x), Some(y)) => {
                let o = x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
                if self.descending { o.reverse() } else { o }
            }
            (x, y) => y.is_some().cmp(&x.is_some()),
        });
    }
}

const WAZA: &str = "EPalWazaID::";

fn low(s: &str) -> String {
    s.to_lowercase()
}

impl Editor {
    /// Drops the built guide and its pictures, after the game or its
    /// language changed.
    pub(crate) fn forget_guide(&mut self) {
        self.dex = None;
        self.dex_failed = None;
        self.dex_pics.clear();
        self.dex_pending.clear();
        self.dex_missing.clear();
    }

    pub(super) fn open_dex(&mut self, cx: &mut Context<Self>) {
        self.open_dex_at(None, cx);
    }

    /// The guide for the running game, if it is already built.
    pub(super) fn ready_dex(&self) -> Option<Arc<Dex>> {
        let g = self.game.as_ref()?;
        self.dex.clone().filter(|d| d.version == g.assets.version())
    }

    /// Build the guide in the background once a game is open, so editor
    /// screens can show its cross references without a wait.
    pub(super) fn ensure_dex(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.game.clone() else { return };
        let version = g.assets.version().to_owned();
        if self.dex_loading
            || self.ready_dex().is_some()
            || self.dex_failed.as_ref().is_some_and(|(v, _)| *v == version)
        {
            return;
        }
        self.dex_loading = true;
        let language = pal_edit::assets::language();
        let task = cx.background_spawn(async move { Dex::build(&g) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            settle(&this, cx, |e, cx| {
                e.dex_loading = false;
                if pal_edit::assets::language() != language {
                    // Built with the names of the language before a switch.
                    e.ensure_dex(cx);
                    return;
                }
                match result {
                    Ok(d) => e.dex = Some(Arc::new(d)),
                    Err(err) => e.dex_failed = Some((version, format!("{err:#}"))),
                }
                cx.notify();
            })
            .await;
        })
        .detach();
    }

    /// Open the guide, optionally at one entry, and remember the current
    /// screen so closing the guide returns to it.
    pub(super) fn open_dex_at(&mut self, target: Option<(Cat, String)>, cx: &mut Context<Self>) {
        if self.filter.naming {
            self.stage_input();
            if self.filter.naming {
                return;
            }
        }
        let Some(g) = self.game.clone() else {
            self.warn("先に「設定」でゲーム本体のフォルダを指定してください".into());
            return;
        };
        if let Some(d) = self.ready_dex() {
            self.show_dex(d, target, cx);
            return;
        }
        if self.busy {
            return;
        }
        // Same as `run`, but the icon of the target entry needs the context.
        self.busy = true;
        self.warning = false;
        self.notice = "ゲーム本体の全データテーブルを解析しています…".into();
        cx.notify();
        let task = cx.background_spawn(async move { Dex::build(&g) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            settle(&this, cx, |e, cx| {
                e.busy = false;
                match result {
                    Ok(d) => {
                        let d = Arc::new(d);
                        e.dex = Some(d.clone());
                        e.dex_loading = false;
                        e.show_dex(d, target, cx);
                    }
                    Err(err) => e.warn(format!("{err:#}")),
                }
                cx.notify();
            })
            .await;
        })
        .detach();
    }

    fn show_dex(&mut self, dex: Arc<Dex>, target: Option<(Cat, String)>, _cx: &mut Context<Self>) {
        self.filter.clear();
        self.notice = format!(
            "Palworld v{} の本体データ {} 表を表示しています（読み取り専用）",
            dex.version,
            dex.tables.len()
        );
        let back = match std::mem::replace(&mut self.panel, Panel::Roster) {
            Panel::Dex(old) => old.back,
            Panel::Roster => None,
            other => Some(other),
        };
        let breedable = Arc::new(dex.breedable());
        let facets: HashMap<Cat, Arc<dex::Facets>> = Cat::ALL
            .iter()
            .map(|c| (*c, Arc::new(dex::Facets::of(&dex.entries[c]))))
            .collect();
        let calc_facets = calc_ui::list_facets(&dex, &facets[&Cat::Pal]);
        let calc_entry = Arc::new(calc_ui::entry_index(&dex));
        // Only skills a Pal can carry: displayable passives and valid moves.
        let learn = self.game.as_ref().map(|g| &g.learn);
        let skill_list = Arc::new(
            [Cat::Passive, Cat::Active]
                .into_iter()
                .flat_map(|c| (0..dex.entries[&c].len()).map(move |i| (c, i)))
                .filter(|&(c, i)| {
                    let id = &dex.entries[&c][i].id;
                    learn.is_none_or(|l| {
                        if c == Cat::Passive {
                            l.passives.contains(id)
                        } else {
                            l.actions.contains(&format!("{WAZA}{id}"))
                        }
                    })
                })
                .collect(),
        );
        self.panel = Panel::Dex(Box::new(DexPage {
            dex,
            view: View::Entries(Cat::Pal),
            selected: HashMap::new(),
            history: vec![],
            reveal: Default::default(),
            shown: Default::default(),
            show_raw: false,
            list: UniformListScrollHandle::new(),
            detail: ScrollHandle::new(),
            table_row: None,
            table: None,
            back,
            breedable,
            breed: [None, None],
            child: None,
            slot: 0,
            owned_only: false,
            wild_only: false,
            no_rare: false,
            cake: 0,
            booster: false,
            ancient: false,
            pair_order: 0,
            mutation_order: 0,
            mutation_pair_order: 0,
            route_mode: false,
            target: None,
            skills: vec![],
            skill_list,
            plans: Arc::new(vec![]),
            facets,
            calc_facets,
            calc_entry,
            narrow: BTreeMap::new(),
            order: None,
            descending: true,
            tools: false,
            grid: true,
            calc: Default::default(),
        }));
        if let Some((cat, id)) = target
            && let Panel::Dex(p) = &mut self.panel
        {
            match p.dex.resolve(cat, &id) {
                Some((cat, i)) => {
                    p.view = View::Entries(cat);
                    p.selected.insert(p.view, i);
                    p.reveal.set(Some(i));
                    self.notice = format!(
                        "{} を図鑑で表示しています。閉じると元の画面に戻ります",
                        p.dex.entries[&cat][i].name
                    );
                }
                None => self.notice = format!("{id} は図鑑に項目がありません"),
            }
        }
    }

    /// Open the breeding simulator with one parent chosen.
    pub(super) fn dex_breed_with(&mut self, id: &str) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        p.history.push((p.view, p.current()));
        p.view = View::Breed;
        p.breed = [Some(id.to_lowercase()), None];
        p.slot = 1;
        p.route_mode = false;
        self.filter.clear();
    }

    /// Open the route finder with a target species.
    pub(super) fn dex_route_to(&mut self, id: &str) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        p.history.push((p.view, p.current()));
        p.view = View::Breed;
        p.route_mode = true;
        p.target = Some(id.to_lowercase());
        p.slot = 1;
        p.list.scroll_to_item(0, ScrollStrategy::Top);
        self.filter.clear();
        self.dex_route_refresh();
    }

    fn dex_breed_pick(&mut self, n: usize) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        let Some(&(c, i)) = p.breed_list().get(n) else {
            return;
        };
        let id = p.dex.entries[&c][i].id.clone();
        if !p.route_mode {
            if p.slot == 2 {
                p.child = Some(id.to_lowercase());
            } else {
                p.breed[p.slot] = Some(id.to_lowercase());
                if p.slot == 0 && p.breed[1].is_none() {
                    p.slot = 1;
                }
            }
            p.detail = ScrollHandle::new();
            return;
        }
        if p.slot == 0 {
            p.target = Some(id.to_lowercase());
            p.slot = 1;
            self.filter.clear();
            p.list.scroll_to_item(0, ScrollStrategy::Top);
        } else {
            let skill = if c == Cat::Active {
                (format!("{WAZA}{id}"), false)
            } else {
                (id, true)
            };
            if let Some(k) = p.skills.iter().position(|s| *s == skill) {
                p.skills.remove(k);
            } else {
                let same = p.skills.iter().filter(|s| s.1 == skill.1).count();
                let max = if skill.1 { 4 } else { 3 };
                if same >= max {
                    self.notice = format!(
                        "{}は {max} 個まで選べます",
                        if skill.1 { "パッシブ" } else { "技" }
                    );
                    return;
                }
                p.skills.push(skill);
            }
        }
        self.dex_route_refresh();
    }

    /// Recompute the routes for the chosen target and skills.
    fn dex_route_refresh(&mut self) {
        let Some(g) = self.game.clone() else { return };
        let data = &self.data;
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        let world = data.as_ref().map(|s| (&*s.world, s.player, &s.edits));
        p.plans = Arc::new(match &p.target {
            Some(target) if !p.skills.is_empty() => g.skill_plans(target, &p.skills, world),
            _ => vec![],
        });
        p.detail = ScrollHandle::new();
    }

    pub(super) fn dex_back(&mut self) {
        if let Panel::Dex(p) = &mut self.panel
            && let Some((view, i)) = p.history.pop()
        {
            p.view = view;
            p.selected.insert(view, i);
            p.reveal.set(Some(i));
            p.detail = ScrollHandle::new();
            self.filter.clear();
            return;
        }
        let back = match &mut self.panel {
            Panel::Dex(p) => p.back.take(),
            _ => None,
        };
        self.notice = if back.is_some() {
            "ゲーム図鑑を閉じ、元の画面に戻りました"
        } else {
            "ゲーム図鑑を閉じました"
        }
        .into();
        self.panel = back.unwrap_or(Panel::Roster);
        self.filter.clear();
    }

    fn dex_follow(&mut self, cat: Cat, id: &str, cx: &mut Context<Self>) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        let Some((cat, i)) = p.dex.resolve(cat, id) else {
            self.notice = format!("{id} の項目はありません");
            return;
        };
        p.history.push((p.view, p.current()));
        // A followed link always shows its entry: the narrowing of the list
        // goes, and the order too when the list changes.
        if p.view != View::Entries(cat) {
            p.order = None;
        }
        p.narrow.clear();
        p.view = View::Entries(cat);
        p.selected.insert(p.view, i);
        p.reveal.set(Some(i));
        p.detail = ScrollHandle::new();
        self.filter.clear();
        let _ = cx;
    }

    fn dex_select(&mut self, view: View, i: usize, cx: &mut Context<Self>) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        p.view = view;
        p.selected.insert(view, i);
        p.detail = ScrollHandle::new();
        p.table_row = None;
        match view {
            View::Tables => self.dex_load_table(i, cx),
            View::Entries(_) | View::Breed | View::Calc => {}
        }
    }

    fn dex_load_table(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Panel::Dex(p), Some(g)) = (&mut self.panel, self.game.clone()) else {
            return;
        };
        if p.table.as_ref().is_some_and(|(n, _)| *n == i) {
            return;
        }
        let Some(stem) = p.dex.tables.get(i).map(|t| t.stem.clone()) else {
            return;
        };
        p.table = None;
        let task = cx.background_spawn(async move { g.assets.data_table(&stem) });
        cx.spawn(async move |this, cx| {
            let table = task.await;
            settle(&this, cx, |e, cx| {
                if let Panel::Dex(p) = &mut e.panel
                    && p.view == View::Tables
                    && p.current() == i
                {
                    match table {
                        Ok(t) => p.table = Some((i, Arc::new(t))),
                        Err(err) => e.warn(format!("表を読み込めません　{err:#}")),
                    }
                    cx.notify();
                }
            })
            .await;
        })
        .detach();
    }

    pub(super) fn dex_top(&self, top: Div, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Panel::Dex(p) = &self.panel else {
            return top;
        };
        top.child(t.badge(format!("Palworld v{}", p.dex.version), t.dim))
            .child(t.tool(
                "dex-back",
                Icon::ArrowLeft,
                if p.history.is_empty() {
                    "エディタに戻る"
                } else {
                    "前の項目に戻る"
                },
                t.fg,
                cx,
                |e, _| e.dex_back(),
            ))
            .child(t.tool(
                "dex-close",
                Icon::Close,
                "図鑑を閉じる",
                t.dim,
                cx,
                |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.history.clear();
                    }
                    e.dex_back();
                },
            ))
    }

    pub(super) fn dex_body(&self, p: &DexPage, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        // Categories.
        let mut rail = col()
            .w(px(188.))
            .flex_none()
            .h_full()
            .bg(rgb(t.surface))
            .border_r_1()
            .border_color(rgb(t.line))
            .p_3()
            .gap_1()
            .child(bold("ゲーム図鑑", 16., t.fg).mb_2());
        let mut views: Vec<(View, String, usize)> = Cat::ALL
            .iter()
            .map(|c| {
                (
                    View::Entries(*c),
                    c.title().to_owned(),
                    p.dex.entries[c].len(),
                )
            })
            .collect();
        views.push((View::Breed, "配合シミュレーター".into(), p.breedable.len()));
        views.push((View::Calc, "火力計算機".into(), p.dex.calc.pals.len()));
        views.push((View::Tables, "全データ表".into(), p.dex.tables.len()));
        for (n, (view, title, count)) in views.into_iter().enumerate() {
            let active = view == p.view;
            rail = rail.child(
                act(("dex-view", n), cx, move |e, cx| {
                    e.filter.clear();
                    let i = if let Panel::Dex(p) = &mut e.panel {
                        if p.view != view {
                            p.narrow.clear();
                            p.order = None;
                        }
                        p.selected.get(&view).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    e.dex_select(view, i, cx);
                })
                .role(Role::Tab)
                .aria_label(tr(format!("{title}　{count} 件")))
                .aria_selected(active)
                .justify_between()
                .px_2()
                .h(px(32.))
                .bg(rgb(if active { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .gap_2()
                .child(
                    txt(title, 13., if active { t.fg } else { t.dim })
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(mono(count.to_string(), 11., t.dim).flex_none()),
            );
        }
        // The same box as the roster's 要確認 card in this place: a framed
        // row with its symbol, then a bold line and a dim one.
        rail = rail.child(gap()).child(
            row()
                .px_2()
                .py(px(10.))
                .w_full()
                .min_w_0()
                .flex_none()
                .overflow_hidden()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(t.line))
                .gap_2()
                .child(Icon::InfoCircle.view(16., t.dim).flex_none())
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(bold("ゲーム本体のデータ", 13., t.fg).min_w_0().truncate())
                        .child(note("読み取り専用", t.dim).text_size(px(12.))),
                ),
        );

        let q = low(self.filter.text.trim());
        let visible = Arc::new(p.visible(&q));
        let count = visible.len();
        let dex = p.dex.clone();
        let view = p.view;
        let current = p.current();
        let breedable = p.breed_list().clone();
        let chosen = Arc::new(p.breed_chosen());
        let owned = Arc::new(if p.route_mode && p.slot == 1 {
            self.owned_skills()
        } else {
            self.owned_species()
        });
        let skill_mode = p.route_mode && p.slot == 1;
        let owned_pals = Arc::new(if view == View::Calc {
            self.owned_species()
        } else {
            Default::default()
        });
        // The calculator's rows and which one is chosen, for the list.
        type CalcRow = ((String, String, Option<(Cat, String)>), bool);
        let calc_rows: Arc<Vec<CalcRow>> = Arc::new(if view == View::Calc {
            let n = match p.calc.player {
                true => p.dex.calc.weapons.len(),
                false => p.dex.calc.pals.len(),
            };
            (0..n).map(|i| (p.calc_row(i), p.calc_chosen(i))).collect()
        } else {
            vec![]
        });
        let calc_row = {
            let rows = calc_rows.clone();
            move |i: usize| rows[i].0.clone()
        };
        let calc_on = move |i: usize| calc_rows[i].1;
        keys_ui::follow_list(&p.list);
        let grid = p.grid
            && matches!(
                view,
                View::Entries(Cat::Pal | Cat::Other | Cat::Item | Cat::Tech | Cat::Build)
            );
        if let Some(i) = p.reveal.take()
            && let Some(at) = visible.iter().position(|&v| v == i)
        {
            let line = if grid { at / GRID_COLS } else { at };
            p.list.scroll_to_item(line, ScrollStrategy::Center);
        }
        let sort_key = p.order.clone();
        let list = if grid {
            let visible = visible.clone();
            let dex = dex.clone();
            uniform_list(
                "dex-grid",
                count.div_ceil(GRID_COLS),
                cx.processor(
                    move |e: &mut Editor, range: std::ops::Range<usize>, _w, cx| {
                        let View::Entries(c) = view else {
                            return vec![];
                        };
                        let rows = range
                            .map(|r| {
                                let mut line = row().w_full().gap_1().h(px(92.));
                                for k in r * GRID_COLS..(r + 1) * GRID_COLS {
                                    line = line.child(match visible.get(k) {
                                        Some(&v) => e
                                            .dex_grid_tile(
                                                &dex,
                                                c,
                                                v,
                                                v == current,
                                                sort_key.as_deref(),
                                                cx,
                                            )
                                            .into_any_element(),
                                        // A short last row keeps the tiles' width.
                                        None => div().flex_1().min_w_0().into_any_element(),
                                    });
                                }
                                line.into_any_element()
                            })
                            .collect::<Vec<_>>();
                        // The rows are laid out after the frame asked for
                        // its pictures: ask for theirs now.
                        e.load_dex_pics(cx);
                        rows
                    },
                ),
            )
            .track_scroll(&p.list)
            .pr(px(keys_ui::GUTTER))
            .flex_1()
            .min_h_0()
        } else {
            uniform_list(
                "dex-list",
                count,
                cx.processor(
                    move |e: &mut Editor, range: std::ops::Range<usize>, _w, cx| {
                        let t = e.colors;
                        let mut out = vec![];
                        for n in range {
                            let i = visible[n];
                            let (title, sub) = match view {
                                View::Entries(c) => {
                                    let en = &dex.entries[&c][i];
                                    (en.name.clone(), en.subtitle.clone())
                                }
                                View::Tables => {
                                    let tb = &dex.tables[i];
                                    (
                                        tb.stem.clone(),
                                        format!("{}　{} 行", tb.row_struct, tb.rows),
                                    )
                                }
                                View::Calc => {
                                    let (name, mut sub, art) = calc_row(i);
                                    if let Some((Cat::Pal, id)) = &art
                                        && let Some(n) = owned_pals.get(&id.to_lowercase())
                                    {
                                        sub.push_str(&format!("　所持 {n}"));
                                    }
                                    (name, sub)
                                }
                                View::Breed => {
                                    let (c, j) = breedable[i];
                                    let en = &dex.entries[&c][j];
                                    let mut sub = if skill_mode {
                                        format!(
                                            "{}　{}　{}",
                                            if c == Cat::Passive {
                                                "パッシブ"
                                            } else {
                                                "技"
                                            },
                                            en.subtitle,
                                            en.id
                                        )
                                    } else {
                                        en.subtitle.clone()
                                    };
                                    if let Some(n) = owned.get(&en.id.to_lowercase()) {
                                        sub.push_str(&format!(
                                            "　{}{n}",
                                            if skill_mode {
                                                "所持個体 "
                                            } else {
                                                "所持 "
                                            }
                                        ));
                                    }
                                    (en.name.clone(), sub)
                                }
                            };
                            // The entry's art beside its name, as the game's
                            // menus show it.
                            let art = match view {
                                View::Entries(c) => Some((c, dex.entries[&c][i].id.clone())),
                                View::Breed => {
                                    let (c, j) = breedable[i];
                                    Some((c, dex.entries[&c][j].id.clone()))
                                }
                                View::Calc => calc_row(i).2,
                                _ => None,
                            }
                            .filter(|(c, id)| {
                                dex.resolve(*c, id).is_some_and(|(c, j)| {
                                    !matches!(dex.entries[&c][j].icon, pal_edit::dex::Icon::None)
                                })
                            })
                            .map(|(c, id)| e.dex_art(&dex, c, &id, 32.));
                            let active = if view == View::Breed {
                                let (c, j) = breedable[i];
                                chosen.contains(&dex.entries[&c][j].id.to_lowercase())
                            } else if view == View::Calc {
                                calc_on(i)
                            } else {
                                i == current
                            };
                            out.push(
                                act(("dex-row", i), cx, move |e, cx| {
                                    if view == View::Breed {
                                        e.dex_breed_pick(i);
                                    } else if view == View::Calc {
                                        e.dex_calc_pick(i);
                                    } else {
                                        e.dex_select(view, i, cx)
                                    }
                                })
                                .aria_label(tr(format!("{title}　{sub}")))
                                .aria_selected(active)
                                .w_full()
                                .h(px(46.))
                                .px_2()
                                .gap_2()
                                .justify_start()
                                .bg(rgb(if active { t.soft } else { t.base }))
                                .hover(move |d| d.bg(rgb(t.hover)))
                                .children(art)
                                .child(
                                    col()
                                        .min_w_0()
                                        .flex_1()
                                        .child(bold(title, 13., t.fg).truncate())
                                        .child(txt(sub, 11., t.dim).truncate()),
                                ),
                            );
                        }
                        out
                    },
                ),
            )
            .track_scroll(&p.list)
            .pr(px(keys_ui::GUTTER))
            .flex_1()
            .min_h_0()
        };
        let middle = col()
            .w(px(300.))
            .flex_none()
            .h_full()
            .p_3()
            .gap_2()
            .border_r_1()
            .border_color(rgb(t.line))
            .child({
                let mut bar =
                    row()
                        .gap_1()
                        .child(self.filter.view(window, t, false, "名前・ID で検索", cx));
                if p.list_facets().is_some() {
                    let busy = !p.narrow.is_empty() || p.order.is_some();
                    let ink = if busy || p.tools { t.surface } else { t.fg };
                    bar = bar.child(
                        act("dex-tools", cx, |e, _| {
                            if let Panel::Dex(p) = &mut e.panel {
                                p.tools = !p.tools;
                            }
                        })
                        .aria_expanded(p.tools)
                        .size(px(32.))
                        .border_1()
                        .border_color(rgb(if busy || p.tools { t.fg } else { t.border }))
                        .bg(rgb(if busy || p.tools { t.fg } else { t.surface }))
                        .child(Icon::Filter.view(16., ink))
                        .hint(t, "絞り込みと並べ替え"),
                    );
                }
                if let View::Entries(c) = view
                    && matches!(
                        c,
                        Cat::Pal | Cat::Other | Cat::Item | Cat::Tech | Cat::Build
                    )
                {
                    bar = bar.child(t.tool(
                        "dex-grid-toggle",
                        if p.grid { Icon::List } else { Icon::Grid },
                        if p.grid {
                            "一覧で表示"
                        } else {
                            "ゲームの図鑑のように絵で表示"
                        },
                        t.fg,
                        cx,
                        |e, _| {
                            if let Panel::Dex(p) = &mut e.panel {
                                p.grid = !p.grid;
                            }
                        },
                    ));
                }
                bar
            })
            .when_some(
                match p.list_facets() {
                    Some(f) if p.tools => Some(self.dex_tools(p, f, cx)),
                    _ => None,
                },
                |d, tools| d.child(tools),
            )
            .child(txt(format!("{count} 件"), 11., t.dim))
            .child(list);

        let detail = match view {
            View::Entries(c) => self.dex_entry(p, c, current, cx).into_any_element(),
            View::Tables => self.dex_table(p, current, cx).into_any_element(),
            View::Breed => self.dex_breed(p, cx).into_any_element(),
            View::Calc => self.dex_calc(p, cx).into_any_element(),
        };
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .child(rail.region())
            .child(middle.region())
            .child(detail)
    }

    /// The filter and sort panel of a guide list: the sort keys, then each
    /// filter's values with how many entries have them.
    fn dex_tools(
        &self,
        p: &DexPage,
        facets: Arc<dex::Facets>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let chip = |id: (&'static str, usize),
                    label: String,
                    on: bool,
                    cx: &mut Context<Self>,
                    f: Box<dyn Fn(&mut DexPage)>| {
            t.button(
                id,
                label,
                if on { t.surface } else { t.fg },
                cx,
                move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        f(p);
                        p.list.scroll_to_item(0, ScrollStrategy::Top);
                    }
                },
            )
            .h(px(24.))
            .px(px(6.))
            .text_size(px(11.5))
            .checked(Role::RadioButton, on)
            .when(on, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg)))
        };
        let mut panel = col()
            .id("dex-tools-panel")
            .flex_none()
            .max_h(px(320.))
            .overflow_y_scroll()
            .gap_2()
            .p_2()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(t.border))
            .bg(rgb(t.surface));
        if !facets.numbers.is_empty() {
            let mut keys = div()
                .id("dex-order")
                .flex()
                .flex_wrap()
                .gap_1()
                .role(Role::RadioGroup)
                .aria_label(tr("並び順"));
            keys = keys.child(chip(
                ("dex-order", 0),
                "図鑑の順".into(),
                p.order.is_none(),
                cx,
                Box::new(|p| p.order = None),
            ));
            for (k, key) in facets.numbers.iter().enumerate() {
                let on = p.order.as_deref() == Some(key.as_str());
                let key = key.clone();
                keys = keys.child(chip(
                    ("dex-order", k + 1),
                    key.clone(),
                    on,
                    cx,
                    Box::new(move |p| p.order = Some(key.clone())),
                ));
            }
            panel = panel.child(bold("並び順", 12., t.fg)).child(keys);
            if p.order.is_some() {
                let mut dir = row().gap_1();
                for (k, (label, down)) in [("大きい順", true), ("小さい順", false)]
                    .into_iter()
                    .enumerate()
                {
                    dir = dir.child(chip(
                        ("dex-dir", k),
                        label.into(),
                        p.descending == down,
                        cx,
                        Box::new(move |p| p.descending = down),
                    ));
                }
                panel = panel.child(dir);
            }
        }
        for (f, (label, values)) in facets.filters.iter().enumerate() {
            let chosen = p.narrow.get(label);
            let mut chips = div()
                .id(("dex-facet", f))
                .flex()
                .flex_wrap()
                .gap_1()
                .role(Role::RadioGroup)
                .aria_label(tr(label.clone()));
            let key = label.clone();
            chips = chips.child(chip(
                ("dex-facet-all", f),
                "すべて".into(),
                chosen.is_none(),
                cx,
                Box::new(move |p| {
                    p.narrow.remove(&key);
                }),
            ));
            for (v, (value, n)) in values.iter().enumerate() {
                let on = chosen == Some(value);
                let (key, value2) = (label.clone(), value.clone());
                // The game's own mark: an element glyph, a work icon.
                let mark = match facets.marks.get(&(label.clone(), value.clone())) {
                    Some(dex::Visual::Elements(list)) => list.first().and_then(|(k, _)| {
                        let g = self.game.as_ref()?;
                        self.skill_pic(&g.element_art(*k)?.label, ELEMENT_INLINE)
                    }),
                    Some(dex::Visual::Work { index, .. }) => {
                        self.mark_pic(PalIcon::Work(*index), 16.)
                    }
                    _ => None,
                };
                chips = chips.child(t.count_chip(
                    ("dex-facet-value", f * 1000 + v),
                    (value.clone(), *n),
                    on,
                    mark,
                    cx,
                    move |e, _| {
                        if let Panel::Dex(p) = &mut e.panel {
                            if p.narrow.get(&key) == Some(&value2) {
                                p.narrow.remove(&key);
                            } else {
                                p.narrow.insert(key.clone(), value2.clone());
                            }
                            p.list.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    },
                ));
            }
            panel = panel.child(bold(label.clone(), 12., t.fg)).child(chips);
        }
        if !p.narrow.is_empty() || p.order.is_some() {
            panel = panel.child(t.labeled(
                "dex-tools-clear",
                Icon::Close,
                ("解除", "絞り込みと並べ替えを解除"),
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.narrow.clear();
                        p.order = None;
                    }
                },
            ));
        }
        panel
    }

    /// One tile of the picture grid: the art, the number or sort value,
    /// and the name, as the game's Paldeck lays them out.
    fn dex_grid_tile(
        &self,
        dex: &Dex,
        cat: Cat,
        i: usize,
        active: bool,
        key: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let e = &dex.entries[&cat][i];
        let corner = match key.and_then(|k| e.number(k)) {
            Some(v) => dex::fmt_num(v),
            None if cat == Cat::Pal => e
                .subtitle
                .split('　')
                .next()
                .unwrap_or_default()
                .trim_start_matches("No.")
                .to_owned(),
            None => String::new(),
        };
        act(("dex-tile", i), cx, move |ed, cx| {
            ed.dex_select(View::Entries(cat), i, cx)
        })
        .aria_label(tr(format!("{}　{}", e.name, e.subtitle)))
        .aria_selected(active)
        .flex_1()
        .min_w_0()
        .h_full()
        .flex_col()
        .gap(px(2.))
        .p_1()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(if active { t.fg } else { t.line }))
        .bg(rgb(if active { t.soft } else { t.base }))
        .hover(move |d| d.bg(rgb(t.hover)))
        .child(
            row()
                .w_full()
                .child(mono(corner, 9.5, t.dim).truncate())
                .child(gap()),
        )
        .child(self.dex_art(dex, cat, &e.id, 46.))
        .child(
            txt(e.name.clone(), 10.5, t.fg)
                .truncate()
                .w_full()
                .text_center(),
        )
    }

    fn dex_entry(&self, p: &DexPage, cat: Cat, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some(e) = p.dex.entries[&cat].get(i) else {
            return col()
                .flex_1()
                .p_5()
                .child(txt("項目がありません", 14., t.dim));
        };
        let art = self.dex_art(&p.dex, cat, &e.id, 64.);
        // The name has the whole width; the actions wrap on a line below,
        // so a narrow window never covers the name.
        let title = row().gap_3().flex_none().child(art).child(
            col()
                .min_w_0()
                .flex_1()
                .gap_1()
                .child(bold(e.name.clone(), 20., t.fg))
                .child(
                    // The summary translates whole, as the list shows it.
                    txt(
                        format!("{}　·　{}", tr(e.subtitle.clone()), e.id),
                        12.,
                        t.dim,
                    )
                    .truncate(),
                ),
        );
        let actions = row()
            .gap_2()
            .flex_wrap()
            .flex_none()
            .when(
                matches!(cat, Cat::Pal | Cat::Other)
                    && p.breedable.iter().any(|&(c, j)| c == cat && j == i),
                |d| {
                    let id = e.id.clone();
                    let target = e.id.clone();
                    d.child(t.button(
                        "dex-route-to",
                        "スキルの継承ルート",
                        t.fg,
                        cx,
                        move |e, _| e.dex_route_to(&target),
                    ))
                    .child(t.button(
                        "dex-breed-with",
                        "この種族で配合を試す",
                        t.fg,
                        cx,
                        move |e, _| e.dex_breed_with(&id),
                    ))
                },
            )
            .child(t.button(
                "dex-raw",
                if p.show_raw {
                    "全項目を隠す"
                } else {
                    "全項目を表示"
                },
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.show_raw = !p.show_raw;
                    }
                },
            ));
        let header = col().gap_2().flex_none().child(title).child(actions);
        let mut body = col()
            .id(("dex-detail", i))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .follow(&p.detail)
            .gap_4()
            .pb_6();
        let mut n = 0usize;
        for s in &e.sections {
            if s.raw && !p.show_raw {
                continue;
            }
            let lines: Vec<&dex::Line> = s.lines.iter().collect();
            body = body.child(
                col()
                    .gap_1()
                    .flex_none()
                    .child(bold(s.title.clone(), 14., t.fg).mb_1())
                    .child(self.dex_lines(&p.dex, &lines, &mut n, s.raw, Nav::Guide, FULL, cx)),
            );
        }
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_4()
            .child(header)
            .child(t.line())
            .child(body)
    }

    fn dex_table(&self, p: &DexPage, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some(info) = p.dex.tables.get(i) else {
            return col()
                .flex_1()
                .p_5()
                .child(txt("表がありません", 14., t.dim));
        };
        let mut out = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_3()
            .child(bold(info.stem.clone(), 18., t.fg))
            .child(txt(
                format!("行の型 {}　{} 行", info.row_struct, info.rows),
                12.,
                t.dim,
            ));
        let Some(table) = p
            .table
            .as_ref()
            .filter(|(n, _)| *n == i)
            .map(|(_, t)| t.clone())
        else {
            return out.child(txt("読み込んでいます…", 13., t.dim));
        };
        let rows = table.rows.len();
        let shown = table.clone();
        let list = uniform_list(
            ("dex-table", i),
            rows,
            cx.processor(
                move |e: &mut Editor, range: std::ops::Range<usize>, _w, cx| {
                    let t = e.colors;
                    let table = &shown;
                    range
                        .map(|r| {
                            let (k, v) = &table.rows[r];
                            act(("dex-cell", r), cx, move |e, _| {
                                if let Panel::Dex(p) = &mut e.panel {
                                    p.table_row = Some(r);
                                }
                            })
                            .aria_label(tr(format!("{k}　{}", v.display())))
                            .w_full()
                            .h(px(26.))
                            .px_2()
                            .gap_3()
                            .justify_start()
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .child(
                                mono(k.clone(), 11., t.fg)
                                    .w(px(220.))
                                    .flex_none()
                                    .truncate(),
                            )
                            .child(txt(v.display(), 11., t.dim).flex_1().min_w_0().truncate())
                        })
                        .collect::<Vec<_>>()
                },
            ),
        )
        .flex_1()
        .min_h_0();
        if let Some((k, v)) = p.table_row.and_then(|r| table.rows.get(r)) {
            let mut fields = col()
                .id("dex-row-fields")
                .max_h(px(300.))
                .scroll_y("dex-row-fields")
                .flex_none()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(t.line))
                .child(bold(k.clone(), 13., t.fg));
            if let Value::Fields(f) = v {
                for (name, value) in f {
                    fields = fields.child(
                        row()
                            .items_start()
                            .gap_3()
                            .child(mono(name.to_string(), 11., t.dim).w(px(230.)).flex_none())
                            .child(
                                note(value.display(), t.fg)
                                    .text_size(px(12.))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    );
                }
            }
            out = out.child(fields);
        }
        out.child(list)
    }

    /// The game values the editor relies on, against the version they were
    /// read from: what changed, what could not be read, and what to check
    /// by hand after an update. Shown with 設定 › ゲームデータ.
    pub(super) fn facts_view(&self, version: &str, facts: &[dex::facts::Status]) -> Stateful<Div> {
        use dex::facts::{FACTS, READ_FROM, State};
        let t = self.colors;
        let same_version = version == READ_FROM;
        let count = |f: &dyn Fn(&State) -> bool| facts.iter().filter(|s| f(&s.state)).count();
        let changed = count(&|s| matches!(s, State::Changed(_)));
        let missing = count(&|s| *s == State::Missing);
        let by_hand = count(&|s| *s == State::ByHand);
        let same = count(&|s| *s == State::Same);
        // A part of the game data card: one line of counts, then only what
        // differs from the version the values were checked on.
        let mut out =
            col()
                .id("dex-facts")
                .gap_2()
                .child(row().gap_2().child(bold("使う値", 13., t.fg)).child(txt(
                format!(
                    "{} 件　一致 {same}・変更 {changed}・読めない {missing}・手動確認 {by_hand}",
                    FACTS.len()
                ),
                12.,
                t.dim,
            )));
        if facts.is_empty() {
            return out;
        }
        let item = |k: usize, label: String, hint: String, value: Div| {
            row()
                .id(("dex-fact", k))
                .gap_2()
                .min_h(px(28.))
                .px_2()
                .rounded(px(6.))
                .bg(rgb(t.surface))
                .role(Role::ListItem)
                .aria_label(tr(format!("{label}　{hint}")))
                .hint(t, hint)
                .child(txt(label, 12., t.fg).w(px(300.)).flex_none().truncate())
                .child(value.min_w_0().flex_1())
        };
        let mut list = col().id("dex-facts-list").gap_1().role(Role::List);
        for s in facts {
            let f = &FACTS[s.fact];
            let where_ = format!("{}：{}　使う機能：{}", f.kind.label(), f.source, f.used_by);
            match &s.state {
                State::Changed(new) => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        format!("v{READ_FROM}：{}　この版：{new}　{where_}", f.baseline),
                        row()
                            .gap_2()
                            .child(txt(f.baseline, 12., t.dim).line_through().truncate())
                            .child(symbol(FLOW, 14., t.dim))
                            .child(bold(new.clone(), 12., t.fg).truncate()),
                    ));
                }
                State::Missing => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        format!("読み取れません　{where_}"),
                        txt("読み取れません", 12., t.dim),
                    ));
                }
                State::ByHand if !same_version => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        format!("v{READ_FROM} の値：{}　{where_}", f.baseline),
                        txt(format!("要再確認　{}", f.source), 12., t.dim).truncate(),
                    ));
                }
                _ => {}
            }
        }
        if changed + missing > 0 || !same_version {
            out = out.child(list);
        }
        if !same_version {
            out = out.child(note(
                format!(
                    "要再確認の値は v{READ_FROM} のまま使います。項目に重ねると場所を表示します。"
                ),
                t.dim,
            ));
        }
        out
    }
}

impl Editor {
    /// Editable Pals of the loaded save by lowercase species ID.
    fn owned_species(&self) -> HashMap<String, usize> {
        let mut out = HashMap::new();
        if let Some(s) = &self.data {
            for p in &s.world.pals {
                if s.world.may_edit(s.player, p) {
                    *out.entry(p.id.to_lowercase()).or_default() += 1;
                }
            }
        }
        out
    }

    fn dex_breed(&self, p: &DexPage, cx: &mut Context<Self>) -> Div {
        if p.route_mode {
            return self.dex_route(p, cx);
        }
        let t = self.colors;
        let dex = p.dex.clone();
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let owned = self.owned_species();
        let mut slots = row().gap_2().flex_none();
        let fit = |id: &str| {
            (!p.owned_only || self.data.is_none() || owned.contains_key(id))
                && (!p.wild_only || dex.spawns.contains(id))
                && !(p.no_rare && dex.traits.get(id).is_some_and(|t| t.rare()))
        };
        for k in 0..3usize {
            let on = p.slot == k;
            let chosen = if k < 2 {
                p.breed[k].clone()
            } else {
                p.child.clone()
            };
            let role = if k < 2 {
                format!("親 {}", k + 1)
            } else {
                "子".to_owned()
            };
            let mut card = act(("breed-slot", k), cx, move |e, _| {
                if let Panel::Dex(p) = &mut e.panel {
                    p.slot = k;
                }
            })
            .flex_1()
            .min_w_0()
            .h(px(62.))
            .px_3()
            .gap_2()
            .justify_start()
            .border_1()
            .border_color(rgb(if on { t.fg } else { t.line }))
            .bg(rgb(t.surface))
            .hover(move |d| d.bg(rgb(t.hover)))
            .role(Role::Button)
            .aria_label(tr(format!(
                "{role}　{}",
                chosen
                    .as_deref()
                    .map(&name)
                    .unwrap_or_else(|| "未選択".into())
            )))
            .child(match &chosen {
                Some(c) => self.dex_art(&dex, Cat::Pal, c, 44.),
                None => row()
                    .size(px(44.))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(t.border_hover))
                    .child(Icon::Plus.view(16., t.dim)),
            })
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        txt(
                            format!("{role}{}", if on { "　一覧から選択中" } else { "" }),
                            12.,
                            t.dim,
                        )
                        .truncate(),
                    )
                    .child(
                        bold(
                            chosen
                                .as_deref()
                                .map(&name)
                                .unwrap_or_else(|| "未選択".into()),
                            15.,
                            if chosen.is_some() { t.fg } else { t.dim },
                        )
                        .truncate(),
                    )
                    .when_some(chosen.as_ref().and_then(|c| owned.get(c)), |d, n| {
                        d.child(txt(format!("所持 {n} 体"), 11., t.dim))
                    }),
            );
            if chosen.is_some() {
                card = card.child(t.mini(
                    ("breed-clear", k),
                    Icon::Close,
                    "外す",
                    t.dim,
                    cx,
                    move |e, _| {
                        if let Panel::Dex(p) = &mut e.panel {
                            match k {
                                2 => p.child = None,
                                _ => p.breed[k] = None,
                            }
                            p.slot = k;
                        }
                    },
                ));
            }
            slots = slots.child(card);
            if k == 1 {
                slots = slots.child(flow(t, None));
            }
            if k == 0 {
                slots = slots.child(t.tool(
                    "breed-swap",
                    Icon::ArrowLeftArrowRight,
                    "親を入れ替える",
                    t.fg,
                    cx,
                    |e, _| {
                        if let Panel::Dex(p) = &mut e.panel {
                            p.breed.swap(0, 1);
                        }
                    },
                ));
            }
        }
        let mut body = col()
            .id("dex-breed")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .follow(&p.detail)
            .gap_4()
            .pb_6()
            .child(self.breed_filters(p, cx));
        let both = p.breed[0].is_some() && p.breed[1].is_some();
        if let Some(c) = p.child.as_ref().filter(|_| !both) {
            body = body.child(self.breed_for_child(p, c, &fit, cx));
        } else {
            match (&p.breed[0], &p.breed[1]) {
                (Some(a), Some(b)) => {
                    let kids = dex.children(a, b);
                    if let Some(c) = &p.child {
                        let yes = kids.iter().any(|(k, _)| &k.child == c);
                        body = body.child(
                        row()
                            .gap_2()
                            .flex_none()
                            .p_2()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(if yes { t.fg } else { t.line }))
                            .child(
                                (if yes { Icon::Check } else { Icon::Close })
                                    .view(16., if yes { t.fg } else { t.dim }),
                            )
                            .child(txt(
                                if yes {
                                    format!("この組み合わせで {} が生まれます", name(c))
                                } else {
                                    format!(
                                        "この組み合わせでは {} は生まれません。親を 1 体外すと、{} が生まれる相手を表示します。",
                                        name(c),
                                        name(c)
                                    )
                                },
                                13.,
                                t.fg,
                            )),
                    );
                    }
                    let mut block = col()
                        .gap_2()
                        .flex_none()
                        .child(bold("生まれる子", 14., t.fg));
                    if kids.is_empty() {
                        block = block.child(note("この組み合わせでは子が生まれません。", t.dim));
                    }
                    let mut grid = row().gap_2().flex_wrap();
                    for (n, (pair, a_male)) in kids.iter().enumerate() {
                        grid = grid.child(self.dex_pair(
                            &dex,
                            a,
                            b,
                            *a_male,
                            &pair.child,
                            pair.special,
                            n,
                            Nav::Guide,
                            56.,
                            cx,
                        ));
                    }
                    body = body.child(block.child(grid));
                    let mut more = col()
                        .gap_1()
                        .flex_none()
                        .child(bold("同じ子が生まれる他の組み合わせ", 14., t.fg).mb_1());
                    let mut shown = 0;
                    for (pair, _) in &kids {
                        let others = dex.parents_of(&pair.child);
                        more = more.child(note(
                            format!(
                                "{} は {} 組の親から生まれます。図鑑の項目に一覧があります。",
                                name(&pair.child),
                                others.len()
                            ),
                            t.dim,
                        ));
                        shown += 1;
                    }
                    if shown > 0 {
                        body = body.child(more);
                    }
                }
                (Some(a), None) | (None, Some(a)) => {
                    // Everything one parent can produce, grouped by child, with
                    // the partners as portraits that complete the pair.
                    let mut by_child: std::collections::BTreeMap<String, Vec<(String, bool)>> =
                        Default::default();
                    for pair in &dex.pairs {
                        let partner = if &pair.a == a {
                            &pair.b
                        } else if &pair.b == a {
                            &pair.a
                        } else {
                            continue;
                        };
                        if !fit(partner) {
                            continue;
                        }
                        let list = by_child.entry(pair.child.clone()).or_default();
                        if !list.iter().any(|(x, _)| x == partner) {
                            list.push((partner.clone(), pair.special));
                        }
                    }
                    let empty = if p.breed[0].is_some() { 1 } else { 0 };
                    let mut grid = row().gap_2().flex_wrap().items_start();
                    for (n, (child, partners)) in by_child.iter().enumerate() {
                        let mut mates = row().gap_1().flex_wrap().w(px(232.));
                        for (j, (m, special)) in partners.iter().take(15).enumerate() {
                            let mate = m.clone();
                            let label = format!(
                                "{}と組み合わせる{}",
                                name(m),
                                if *special { "（特殊配合）" } else { "" }
                            );
                            mates = mates.child(
                                act(("breed-mate", n * 64 + j), cx, move |e, _| {
                                    if let Panel::Dex(p) = &mut e.panel {
                                        p.breed[empty] = Some(mate.clone());
                                        p.detail = ScrollHandle::new();
                                    }
                                })
                                .relative()
                                .rounded_full()
                                .hover(move |d| d.bg(rgb(t.hover)))
                                .role(Role::Button)
                                .aria_label(tr(label.clone()))
                                .hint(t, label)
                                .child(self.dex_art(&dex, Cat::Pal, m, 28.))
                                .when(*special, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .bottom(px(-3.))
                                            .right(px(-3.))
                                            .rounded_full()
                                            .bg(rgb(t.surface))
                                            .child(symbol(SPARKLE, 12., t.fg)),
                                    )
                                }),
                            );
                        }
                        if partners.len() > 15 {
                            mates =
                                mates.child(t.badge(format!("+{}", partners.len() - 15), t.dim));
                        }
                        grid = grid.child(
                            col()
                                .gap_1()
                                .p_2()
                                .w(px(258.))
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgb(t.line))
                                .bg(rgb(t.surface))
                                .child(
                                    row()
                                        .gap_2()
                                        .child(self.dex_pal(
                                            &dex,
                                            child,
                                            None,
                                            None,
                                            true,
                                            n,
                                            Nav::Guide,
                                            40.,
                                            cx,
                                        ))
                                        .child(
                                            col()
                                                .min_w_0()
                                                .child(txt("組み合わせる相手", 11., t.dim))
                                                .child(mono(
                                                    format!("{} 種", partners.len()),
                                                    12.,
                                                    t.fg,
                                                )),
                                        ),
                                )
                                .child(mates),
                        );
                    }
                    body = body.child(
                    col()
                        .gap_2()
                        .flex_none()
                        .child(bold(
                            format!(
                                "{} と組み合わせて生まれる子　{} 種",
                                name(a),
                                by_child.len()
                            ),
                            14.,
                            t.fg,
                        ))
                        .child(note(
                            "相手の顔を選ぶと、その組み合わせを親 2 に入れて表示します。きらめきの印は特殊配合です。",
                            t.dim,
                        ))
                        .child(grid),
                );
                }
                (None, None) => {
                    body = body
                    .child(note(
                        "中央の一覧から親を 2 体選ぶと、生まれる子と性別の条件を表示します。1 体だけ選ぶと、その親から生まれる子をすべて表示します。",
                        t.dim,
                    ))
                    .child(note(
                        "子だけを選ぶと、その子が生まれる親の組み合わせをすべて表示します。",
                        t.dim,
                    ));
                }
            }
        }
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_4()
            .child(self.breed_header(p, cx))
            .child(note(
                "ゲーム本体の配合ランクと特殊配合表から求めた結果です。パッシブ・技を引き継ぐ手順は「スキルの継承ルート」で調べられます。",
                t.dim,
            ))
            .child(slots)
            .child(t.line())
            .child(body.child(self.breed_mutation(p, &fit, cx)))
    }

    /// A compact block of guide facts for editor screens. Lines with a link
    /// open the guide at that entry; the header opens the entry itself.
    pub(super) fn dex_card(
        &self,
        targets: &[(Cat, String)],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = self.colors;
        if targets.is_empty() || self.game.is_none() {
            return None;
        }
        let Some(dex) = self.ready_dex() else {
            return Some(match &self.dex_failed {
                Some((_, err)) if !self.dex_loading => {
                    note(format!("図鑑のデータを読み込めません　{err}"), t.gold)
                }
                _ => note("図鑑のデータを準備しています…", t.dim),
            });
        };
        let mut out = col().gap_3().flex_none();
        let mut any = false;
        let mut n = 0usize;
        for (k, (cat, id)) in targets.iter().enumerate() {
            let Some((cat, i)) = dex.resolve(*cat, id) else {
                continue;
            };
            let e = &dex.entries[&cat][i];
            any = true;
            let id = e.id.clone();
            let mut card = col()
                .gap_1()
                .p_3()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(t.line))
                .bg(rgb(t.base))
                .child(
                    row()
                        .gap_2()
                        .child(Icon::ListTree.view(16., t.dim))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(bold(e.name.clone(), 13., t.fg).truncate())
                                .child(txt(format!("図鑑・{}", cat.title()), 11., t.dim)),
                        )
                        .child(t.mini(
                            ("dex-card-open", k),
                            Icon::ChevronRight,
                            "図鑑で開く",
                            t.fg,
                            cx,
                            move |ed, cx| ed.open_dex_at(Some((cat, id.clone())), cx),
                        )),
                );
            for s in dex.summary(cat, i) {
                card = card.child(
                    txt(s.title.clone(), 11.5, t.dim)
                        .font_weight(FontWeight::SEMIBOLD)
                        .mt_1(),
                );
                let lines: Vec<_> = s.lines.iter().filter(|l| l.label != "内部 ID").collect();
                n += 1000;
                card = card.child(
                    self.dex_lines(
                        &dex,
                        &lines[..lines.len().min(10)],
                        &mut n,
                        false,
                        Nav::Card,
                        SMALL,
                        cx,
                    )
                    .text_size(px(12.)),
                );
                if lines.len() > 10 {
                    card = card.child(
                        txt(
                            format!("ほか {} 件は図鑑で表示", lines.len() - 10),
                            11.,
                            t.dim,
                        )
                        .px_1(),
                    );
                }
            }
            out = out.child(card);
        }
        any.then_some(out)
    }
}

impl Editor {
    /// Guide entries an editor field refers to, derived from its key, its
    /// detail text and its current value.
    pub(super) fn setting_targets(&self, f: &Setting, value: &str) -> Vec<(Cat, String)> {
        let parts: Vec<&str> = f.key.split('/').collect();
        let mut out = vec![];
        // Console keys write instance IDs little-endian; selection IDs are
        // big-endian. Accept either.
        let species = |guid: &str| {
            let s = self.data.as_ref()?;
            let swapped: String = (0..guid.len().min(32) / 2)
                .rev()
                .filter_map(|i| guid.get(i * 2..i * 2 + 2))
                .collect();
            s.world
                .pals
                .iter()
                .find(|p| {
                    let id = p.selection_id();
                    id == guid || id == swapped
                })
                .map(|p| (Cat::Pal, p.id.clone()))
        };
        match parts.as_slice() {
            ["player", "tech", id] if *id != "all" => out.push((Cat::Tech, (*id).to_owned())),
            ["exploration", "level", "lab", id] => out.push((Cat::Research, (*id).to_owned())),
            ["inventory", _, _, "item"] if !value.is_empty() && value != "None" => {
                out.push((Cat::Item, value.to_owned()))
            }
            ["player", "skin", id] => {
                out.push((Cat::Pal, id.split("_Skin").next().unwrap_or(id).to_owned()))
            }
            ["structures", "coat", _, id] => out.push((Cat::Build, (*id).to_owned())),
            ["structures", ..] => out.extend(self.structure_target(f)),
            ["condition", "preset", _, slot] if slot.parse::<u8>().is_ok() => {
                out.extend(species(value))
            }
            ["condition", guid, ..] if guid.len() == 32 => out.extend(species(guid)),
            _ => {}
        }
        if let Some(rest) = f.detail.split("報酬ID=").nth(1)
            && let Some(id) = rest.split_whitespace().next()
        {
            out.push((Cat::Item, id.to_owned()));
        }
        out
    }

    /// Structure rows name the map object in their detail text or, for
    /// crop rows, only by display name.
    fn structure_target(&self, f: &Setting) -> Option<(Cat, String)> {
        let dex = self.ready_dex()?;
        for token in f.detail.split_whitespace() {
            let base = token
                .rsplit_once('_')
                .filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit()))
                .map_or(token, |(b, _)| b);
            for id in [token, base] {
                if dex.resolve(Cat::Build, id).is_some() {
                    return Some((Cat::Build, id.to_owned()));
                }
            }
        }
        let label = f.name.split_once(' ')?.1.split('　').next()?;
        dex.entries[&Cat::Build]
            .iter()
            .find(|e| e.name == label)
            .map(|e| (Cat::Build, e.id.clone()))
    }
}

impl Editor {
    /// Editable Pals of the loaded save by lowercase skill ID (moves without
    /// the enum prefix), counting each individual once per skill.
    fn owned_skills(&self) -> HashMap<String, usize> {
        let mut out = HashMap::new();
        if let Some(s) = &self.data {
            for (i, p) in s.world.pals.iter().enumerate() {
                if !s.world.may_edit(s.player, p) {
                    continue;
                }
                let st = s.edits.get(&i).unwrap_or(&p.stats);
                let ids: std::collections::BTreeSet<String> = st
                    .passives
                    .iter()
                    .chain(&st.learned)
                    .chain(&st.equipped)
                    .map(|id| low(id.trim_start_matches(WAZA)))
                    .collect();
                for id in ids {
                    *out.entry(id).or_default() += 1;
                }
            }
        }
        out
    }

    fn breed_header(&self, p: &DexPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut modes = row().gap_1().flex_none();
        for (k, label) in ["親から子を調べる", "スキルの継承ルート"]
            .into_iter()
            .enumerate()
        {
            let on = p.route_mode == (k == 1);
            modes = modes.child(
                act(("breed-mode", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.route_mode = k == 1;
                        p.slot = if k == 1 && p.target.is_some() { 1 } else { 0 };
                        p.detail = ScrollHandle::new();
                    }
                    e.filter.clear();
                })
                .role(Role::Tab)
                .aria_label(tr(label))
                .aria_selected(on)
                .px_3()
                .h(px(30.))
                .bg(rgb(if on { t.soft } else { t.surface }))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(label, 13., if on { t.fg } else { t.dim })),
            );
        }
        row()
            .gap_2()
            .flex_none()
            .child(bold("配合シミュレーター", 20., t.fg))
            .child(gap())
            .child(modes)
            .child(t.badge(format!("配合表 {} 組", p.dex.pairs.len()), t.dim))
    }

    fn dex_route(&self, p: &DexPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let dex = p.dex.clone();
        let pal = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let skill_name = |id: &str, passive: bool| {
            let (cat, bare) = if passive {
                (Cat::Passive, id)
            } else {
                (Cat::Active, id.trim_start_matches(WAZA))
            };
            dex.find(cat, bare)
                .map(|i| dex.entries[&cat][i].name.clone())
                .unwrap_or_else(|| bare.to_owned())
        };
        // How the first carrier species can be obtained.
        let obtain = |key: &str| -> &'static str {
            if dex.spawns.contains(key) {
                "野生で捕獲できます"
            } else if dex
                .pairs
                .iter()
                .any(|x| x.child == key && (x.a != key || x.b != key))
            {
                "配合で生まれます"
            } else {
                "通常の野生出現・配合では入手できません（レイド・特殊なボスなど）"
            }
        };
        let labels = self.data.as_ref().map(|s| s.labels.clone());
        // Slots: target species and the skills list.
        let mut slots = row().gap_2().flex_none();
        for k in 0..2usize {
            let on = p.slot == k;
            let (title, value, set) = if k == 0 {
                (
                    "目的のパル",
                    p.target
                        .as_deref()
                        .map(&pal)
                        .unwrap_or_else(|| "未選択".into()),
                    p.target.is_some(),
                )
            } else {
                (
                    "引き継ぐスキル",
                    if p.skills.is_empty() {
                        "未選択".into()
                    } else {
                        let n = p.skills.iter().filter(|s| s.1).count();
                        format!("パッシブ {n}・技 {}", p.skills.len() - n)
                    },
                    !p.skills.is_empty(),
                )
            };
            slots = slots.child(
                act(("route-slot", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.slot = k;
                        p.list.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    e.filter.clear();
                })
                .aria_label(tr(format!("{title}　{value}")))
                .aria_selected(on)
                .flex_1()
                .min_w_0()
                .h(px(62.))
                .px_3()
                .justify_start()
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(t.surface))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            txt(
                                format!(
                                    "{title}{}",
                                    if on {
                                        if k == 0 {
                                            "　一覧から選択中"
                                        } else {
                                            "　一覧から追加・解除"
                                        }
                                    } else {
                                        ""
                                    }
                                ),
                                12.,
                                t.dim,
                            )
                            .truncate(),
                        )
                        .child(bold(value, 15., if set { t.fg } else { t.dim }).truncate()),
                ),
            );
        }
        let mut chips = row().gap_1().flex_wrap().flex_none();
        for (n, (id, passive)) in p.skills.iter().enumerate() {
            let key = (id.clone(), *passive);
            chips = chips.child(
                row()
                    .id(("route-skill", n))
                    .skill_hint(self.skill_tip(id, *passive))
                    .gap_1()
                    .pl_2()
                    .h(px(28.))
                    .rounded(px(6.))
                    .bg(rgb(t.soft))
                    .relative()
                    .when_some(self.skill_glow(id, *passive, 6., Rim::Bare), |d, glow| {
                        d.child(glow)
                    })
                    .child(self.skill_name(id, *passive, true, t.soft, 12.5))
                    .child(t.mini(
                        ("route-skill-x", n),
                        Icon::Close,
                        "外す",
                        t.dim,
                        cx,
                        move |e, _| {
                            if let Panel::Dex(p) = &mut e.panel {
                                p.skills.retain(|s| *s != key);
                            }
                            e.dex_route_refresh();
                        },
                    )),
            );
        }
        let mut body = col()
            .id("dex-route")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .follow(&p.detail)
            .gap_4()
            .pb_6();
        if p.target.is_none() || p.skills.is_empty() {
            body = body.child(note(
                "目的のパルを選び、引き継ぎたいパッシブ・技を一覧から追加してください。スキルが最初に現れる種族（レイド・伝説・固定パッシブのパルなど）や、所持している個体を起点に、目的のパルまでの最短の配合手順を表示します。",
                t.dim,
            ));
        }
        let target = p.target.clone().unwrap_or_default();
        // Chips of one route view are numbered from here.
        let mut c = 1usize << 20;
        let mut chip = |e: &Editor,
                        id: &str,
                        male: Option<bool>,
                        mark: Option<(Icon, &'static str)>,
                        strong: bool,
                        size: f32,
                        cx: &mut Context<Self>| {
            c += 1;
            e.dex_pal(&dex, id, male, mark, strong, c, Nav::Guide, size, cx)
        };
        let raid = (Icon::Crown, "レイド・特殊なボスなど");
        for (k, plan) in p.plans.iter().enumerate() {
            let mut block = col()
                .id(("route-plan", k))
                .role(Role::Group)
                .aria_label(tr(format!(
                    "{}　{}",
                    if plan.passive { "パッシブ" } else { "技" },
                    skill_name(&plan.id, plan.passive)
                )))
                .gap_2()
                .flex_none()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(t.line))
                .child(
                    row()
                        .gap_2()
                        .child(self.skill_name(&plan.id, plan.passive, true, t.surface, 15.))
                        .child(t.badge(if plan.passive { "パッシブ" } else { "技" }, t.dim)),
                );
            if let Some(d) = &plan.direct {
                block = block.child(
                    row()
                        .gap_2()
                        .items_start()
                        .child(Icon::CircleCheckFilled.view(16., t.fg))
                        .child(note(d.clone(), t.fg).flex_1().min_w_0()),
                );
            }
            if let Some(o) = &plan.origin {
                let mut faces = row().gap_1().flex_wrap().items_start();
                for s in plan.sources.iter().take(12) {
                    let mark = obtain(s).starts_with("通常の").then_some(raid);
                    faces = faces.child(chip(self, s, None, mark, false, 34., cx));
                }
                if plan.sources.len() > 12 {
                    faces = faces.child(t.badge(format!("+{}", plan.sources.len() - 12), t.dim));
                }
                block = block.child(
                    col()
                        .gap_1()
                        .child(row().gap_1().child(symbol(SPARKLE, 14., t.dim)).child(txt(
                            format!("出現元　{o}"),
                            12.,
                            t.dim,
                        )))
                        .when(!plan.sources.is_empty(), |d| d.child(faces)),
                );
            }
            if let Some(pr) = &plan.problem {
                block = block.child(
                    row()
                        .gap_2()
                        .items_start()
                        .child(Icon::Warning.view(16., t.gold))
                        .child(note(pr.clone(), t.gold).flex_1().min_w_0()),
                );
            }
            if let Some(r) = &plan.route {
                let who = r.owned.and_then(|i| labels.as_ref().map(|l| l[i].clone()));
                if r.steps.is_empty() {
                    if let Some(who) = who {
                        block =
                            block.child(row().gap_2().child(Icon::Account.view(16., t.fg)).child(
                                note(format!("所持している {who} が既に持っています"), t.fg),
                            ));
                    } else if plan.direct.is_none() {
                        block = block.child(
                            row()
                                .gap_2()
                                .child(chip(self, &r.start, None, None, false, 34., cx))
                                .child(note("野生で捕獲（希少個体）", t.fg)),
                        );
                    }
                } else {
                    // A vertical timeline: the start, then one pair per step.
                    let node = |inner: AnyElement, last: bool| {
                        col()
                            .w(px(28.))
                            .flex_none()
                            .items_center()
                            .child(
                                row()
                                    .size(px(26.))
                                    .rounded_full()
                                    .justify_center()
                                    .border_1()
                                    .border_color(rgb(t.border_hover))
                                    .bg(rgb(t.surface))
                                    .child(inner),
                            )
                            .when(!last, |d| {
                                d.child(div().w(px(2.)).h(px(56.)).bg(rgb(t.line)))
                            })
                    };
                    let mut line = col().gap_0().mt_1().child(
                        txt(
                            if plan.direct.is_some() {
                                "配合で引き継ぐ場合"
                            } else {
                                "配合ルート"
                            },
                            12.,
                            t.dim,
                        )
                        .font_weight(FontWeight::SEMIBOLD)
                        .mb_1(),
                    );
                    let (mark, how) = match &who {
                        Some(w) => (Some((Icon::Account, "所持個体")), format!("所持個体 {w}")),
                        None => (
                            obtain(&r.start).starts_with("通常の").then_some(raid),
                            obtain(&r.start).to_owned(),
                        ),
                    };
                    line = line.child(
                        row()
                            .id(("route-start", k))
                            .role(Role::ListItem)
                            .aria_label(tr(format!("起点　{}　{how}", pal(&r.start))))
                            .gap_3()
                            .items_start()
                            .child(node(Icon::MapPin.view(14., t.fg).into_any_element(), false))
                            .child(chip(self, &r.start, None, mark, false, 40., cx))
                            .child(
                                col()
                                    .pt_2()
                                    .min_w_0()
                                    .flex_1()
                                    .child(bold("起点", 12., t.fg))
                                    .child(note(how, t.dim)),
                            ),
                    );
                    let last = r.steps.len() - 1;
                    for (n, st) in r.steps.iter().enumerate() {
                        let speech = format!(
                            "手順 {}　{}{}",
                            n + 1,
                            pair_speech(
                                &dex,
                                &st.carrier,
                                &st.partner,
                                st.carrier_male,
                                &st.child,
                                st.special
                            ),
                            if st.partner_owned {
                                "　相手は所持個体"
                            } else {
                                ""
                            }
                        );
                        let carrier = chip(
                            self,
                            &st.carrier,
                            st.carrier_male,
                            Some((Icon::Star, "スキルを持つ親")),
                            false,
                            40.,
                            cx,
                        );
                        let partner = chip(
                            self,
                            &st.partner,
                            st.carrier_male.map(|m| !m),
                            st.partner_owned.then_some((Icon::Account, "所持個体")),
                            false,
                            40.,
                            cx,
                        );
                        let child = chip(
                            self,
                            &st.child,
                            None,
                            (n == last).then_some((Icon::Target, "目的のパル")),
                            true,
                            40.,
                            cx,
                        );
                        line = line.child(
                            row()
                                .id(("route-step", k * 64 + n))
                                .role(Role::ListItem)
                                .aria_label(tr(speech))
                                .gap_3()
                                .items_start()
                                .child(node(
                                    mono((n + 1).to_string(), 12., t.fg).into_any_element(),
                                    n == last,
                                ))
                                // Inside the route's frame the step needs
                                // none of its own.
                                .child(
                                    row()
                                        .gap_1()
                                        .p_1()
                                        .child(carrier)
                                        .child(Icon::Plus.view(16., t.dim))
                                        .child(partner)
                                        .child(flow(t, st.special.then_some("特殊")))
                                        .child(child),
                                ),
                        );
                    }
                    block = block.child(line);
                }
            }
            body = body.child(block);
        }
        if !p.plans.is_empty() {
            let passives = p.plans.iter().filter(|x| x.passive).count();
            let bred_moves = p
                .plans
                .iter()
                .filter(|x| !x.passive && x.direct.is_none() && x.route.is_some())
                .count();
            let cake = self.game.as_ref().is_some_and(|g| g.learn.special_cake);
            let mut merge = col()
                .gap_1()
                .flex_none()
                .w_full()
                .child(bold("まとめ方", 14., t.fg).mb_1())
                .child(note(
                    format!(
                        "ルートが複数ある場合は、それぞれで生まれた{}どうしを配合して重ねます。継承はタマゴごとの抽選のため、各段階で目的のスキルを持つ子が生まれるまで孵化してください。手術台・技の実で付けられるものは最後に付けると手順が減ります。",
                        pal(&target)
                    ),
                    t.dim,
                ));
            if passives > 4 {
                merge = merge.child(note("パッシブは最大 4 つまでです。", t.gold));
            }
            let limit = if cake { 6 } else { 1 };
            merge = merge.child(note(
                if cake {
                    "技は通常のケーキで 1 つ、スペシャルケーキなら両親の装備技（最大 6）を引き継げます。".to_string()
                } else {
                    "技は通常のケーキで 1 つ引き継げます。".to_string()
                },
                t.dim,
            ));
            if bred_moves > limit {
                merge = merge.child(note(
                    format!("配合でしか付かない技が {bred_moves} 個あり、一度に引き継げる数を超えています。"),
                    t.gold,
                ));
            }
            body = body.child(merge);
        }
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_3()
            .child(self.breed_header(p, cx))
            .child(note(
                "本体の配合表・固定パッシブ・習得技・抽選表から、スキルが最初に現れる種族を起点に求めます。所持個体があれば起点として優先します。",
                t.dim,
            ))
            .child(slots)
            .when(!p.skills.is_empty(), |d| d.child(chips))
            .child(t.line())
            .child(body)
    }
}
