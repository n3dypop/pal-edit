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

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct BreedState {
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
}

impl BreedState {
    fn checkpoint(&self, view: View) -> Option<Self> {
        (view == View::Breed).then(|| self.clone())
    }
}

struct DexReturn {
    simulation: Option<BreedState>,
    view: View,
    index: usize,
    query: String,
    narrow: BTreeMap<String, String>,
    order: Option<String>,
    descending: bool,
    list: UniformListScrollHandle,
    detail: ScrollHandle,
}
impl DexPage {
    fn remember_entry(&mut self, query: String) {
        if self.history.len() >= 24 {
            self.history.remove(0);
        }
        self.history.push(DexReturn {
            simulation: self.simulation.checkpoint(self.view),
            view: self.view,
            index: self.current(),
            query,
            narrow: self.narrow.clone(),
            order: self.order.clone(),
            descending: self.descending,
            list: std::mem::take(&mut self.list),
            detail: std::mem::take(&mut self.detail),
        });
    }

    fn rebuild_routes(&mut self, game: &Game, session: Option<&Session>) {
        let world = session.map(|s| (&*s.world, s.player, &s.edits));
        let inputs = &self.simulation;
        self.plans = Arc::new(match &inputs.target {
            Some(target) if !inputs.skills.is_empty() => {
                game.skill_plans(target, &inputs.skills, world)
            }
            _ => vec![],
        });
    }
}
pub(crate) struct DexPage {
    dex: Arc<Dex>,
    view: View,
    selected: HashMap<View, usize>,
    history: Vec<DexReturn>,
    /// An entry to scroll the list to once the list's order is known.
    reveal: std::cell::Cell<Option<usize>>,
    /// The last filtered and sorted entry list with what it was made from,
    /// so a frame that changes none of it does not filter all again.
    shown: std::cell::RefCell<Option<(EntriesKey, Arc<Vec<usize>>)>>,
    show_raw: bool,
    list: UniformListScrollHandle,
    detail: ScrollHandle,
    table_error: Option<(usize, String)>,
    table_row: Option<usize>,
    /// Rows of the table open in the table view, decoded on demand.
    table: Option<(usize, Arc<DataTable>)>,
    /// The screen the guide was opened from, restored when it closes.
    back: Option<(Panel, String)>,
    /// Species that can be parents, in guide order.
    breedable: Arc<Vec<(Cat, usize)>>,
    simulation: BreedState,
    parent_lists: breed_child::PairLists,
    /// Passive and move entries, for picking skills.
    skill_list: Arc<Vec<(Cat, usize)>>,
    breed_facets: [Arc<dex::Facets>; 2],
    owned: Arc<HashMap<String, usize>>,
    owned_moves: Arc<HashMap<String, usize>>,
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
    /// Pals and items as a grid of pictures, as the game's Paldeck.
    grid: bool,
    /// The damage calculator's inputs.
    calc: calc_ui::CalcState,
}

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

fn matches(e: &dex::Entry, q: &str) -> bool {
    q.is_empty() || e.search.contains(q) || e.name.contains(q)
}

impl DexPage {
    /// Species, or skills while picking skills for a route.
    fn breed_list(&self) -> &Arc<Vec<(Cat, usize)>> {
        if self.simulation.route_mode && self.simulation.slot == 1 {
            &self.skill_list
        } else {
            &self.breedable
        }
    }
    /// Lowercase entry IDs highlighted in the simulator list.
    fn breed_chosen(&self) -> std::collections::HashSet<String> {
        if self.simulation.route_mode {
            if self.simulation.slot == 1 {
                self.simulation
                    .skills
                    .iter()
                    .map(|(id, _)| low(id.trim_start_matches(WAZA)))
                    .collect()
            } else {
                self.simulation.target.iter().cloned().collect()
            }
        } else {
            self.simulation
                .breed
                .iter()
                .chain([&self.simulation.child])
                .flatten()
                .cloned()
                .collect()
        }
    }
    /// The screen beneath the guide, for unsaved-change checks.
    pub(crate) fn origin(&self) -> Option<&Panel> {
        self.back.as_ref().map(|(panel, _)| panel)
    }
    // Once parked as a workspace tab, the guide may outlive the selection
    // that opened it. Its own navigation history is still valid.
    pub(super) fn detach_origin(&mut self) {
        self.back = None;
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
                let skills = self.simulation.route_mode && self.simulation.slot == 1;
                let entry = |n: usize| {
                    let (c, i) = list[n];
                    &self.dex.entries[&c][i]
                };
                let mut out: Vec<usize> = (0..list.len())
                    .filter(|&n| matches(entry(n), q))
                    .filter(|&n| {
                        self.narrow
                            .iter()
                            .all(|(label, value)| match label.as_str() {
                                "種類" if skills => {
                                    value
                                        == if list[n].0 == Cat::Passive {
                                            "パッシブ"
                                        } else {
                                            "技"
                                        }
                                }
                                "所持状況" if skills => {
                                    self.owned_moves.contains_key(&low(&entry(n).id))
                                        == (value == "所持")
                                }
                                _ => entry(n).facet(label).contains(value),
                            })
                    })
                    .collect();
                self.arrange(&mut out, |n| {
                    self.order.as_ref().and_then(|k| {
                        if skills && k == "所持数" {
                            Some(
                                self.owned_moves
                                    .get(&low(&entry(n).id))
                                    .copied()
                                    .unwrap_or(0) as f64,
                            )
                        } else {
                            entry(n).number(k)
                        }
                    })
                });
                out
            }
            View::Calc => self.calc_rows(q),
        }
    }

    /// The filters and sort keys of the open list, if it has any.
    fn list_facets(&self) -> Option<Arc<dex::Facets>> {
        let f = match self.view {
            View::Entries(c) => self.facets[&c].clone(),
            View::Breed => self.breed_facets
                [usize::from(self.simulation.route_mode && self.simulation.slot == 1)]
            .clone(),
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

fn has_pair(owned: &HashMap<String, usize>, a: &str, b: &str) -> bool {
    owned.contains_key(a) && owned.get(b).copied().unwrap_or(0) > usize::from(a == b)
}

const WAZA: &str = "EPalWazaID::";

fn low(s: &str) -> String {
    s.to_lowercase()
}

impl Editor {
    /// Drops the built guide and its pictures, after the game or its
    /// language changed.
    pub(crate) fn forget_guide(&mut self) {
        self.dex_generation = self.dex_generation.wrapping_add(1);
        self.dex_loading = false;
        if self.dex_request.take().is_some() {
            self.busy = false;
        }
        self.dex_wanted.borrow_mut().clear();
        self.sheets_loading = false;
        self.habitat_art.borrow_mut().clear();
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
        let generation = self.dex_generation;
        let language = pal_edit::assets::language();
        let task = cx.background_spawn(async move { Dex::build(&g) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            settle(&this, cx, |e, cx| {
                if e.dex_generation != generation {
                    return;
                }
                e.dex_loading = false;
                if pal_edit::assets::language() != language {
                    // Built with the names of the language before a switch.
                    e.ensure_dex(cx);
                    return;
                }
                let request = e.dex_request.take();
                if request.is_some() {
                    e.busy = false;
                }
                match result {
                    Ok(d) => {
                        let guide = Arc::new(d);
                        e.dex = Some(guide.clone());
                        if let Some(target) = request {
                            e.show_dex(guide, target, cx);
                        }
                    }
                    Err(err) => {
                        let message = format!("{err:#}");
                        if request.is_some() {
                            e.warn(message.clone())
                        }
                        e.dex_failed = Some((version, message));
                    }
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
        if self.game.is_none() {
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
        // Reuse the in-flight background load, including a Ctrl+G pressed at startup.
        self.dex_request = Some(target);
        self.busy = true;
        self.warning = false;
        self.notice = "ゲーム本体の全データテーブルを解析しています…".into();
        self.dex_failed = None;
        self.ensure_dex(cx);
        cx.notify();
    }

    fn show_dex(&mut self, dex: Arc<Dex>, target: Option<(Cat, String)>, _cx: &mut Context<Self>) {
        if let Some((cat, id)) = &target
            && dex.resolve(*cat, id).is_none()
        {
            self.warn(format!("{id} は図鑑に項目がありません"));
            return;
        }
        let back = match std::mem::replace(&mut self.panel, Panel::Roster) {
            Panel::Dex(old) => old.back,
            Panel::Roster => None,
            other => Some((other, self.filter.text.clone())),
        };
        self.filter.clear();
        self.notice = format!(
            "Palworld v{} のデータ表を {} 件表示しています（読み取り専用）",
            dex.version,
            dex.tables.len()
        );
        let breedable = Arc::new(dex.breedable());
        let facets: HashMap<Cat, Arc<dex::Facets>> = Cat::ALL
            .iter()
            .map(|c| (*c, Arc::new(dex::Facets::of(&dex.entries[c]))))
            .collect();
        let calc_facets = calc_ui::list_facets(&dex, &facets[&Cat::Pal]);
        let calc_entry = Arc::new(calc_ui::entry_index(&dex));
        // Only skills a Pal can carry: displayable passives and valid moves.
        let learn = self.game.as_ref().map(|g| &g.learn);
        let skill_list: Arc<Vec<_>> = Arc::new(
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
        let owned = Arc::new(self.owned_species());
        let owned_moves = Arc::new(self.owned_skills());
        let breed_filters =
            dex::Facets::from_entries(breedable.iter().map(|(c, i)| &dex.entries[c][*i]));
        let skill_filters = Self::skill_facets(&dex, &skill_list, &owned_moves);
        self.panel = Panel::Dex(Box::new(DexPage {
            owned,
            owned_moves,
            breed_facets: [Arc::new(breed_filters), Arc::new(skill_filters)],
            dex,
            view: View::Entries(Cat::Pal),
            selected: HashMap::new(),
            history: vec![],
            reveal: Default::default(),
            shown: Default::default(),
            show_raw: false,
            list: UniformListScrollHandle::new(),
            detail: ScrollHandle::new(),
            table_error: None,
            table_row: None,
            table: None,
            back,
            breedable,
            simulation: BreedState::default(),
            parent_lists: Default::default(),
            skill_list,
            plans: Arc::new(vec![]),
            facets,
            calc_facets,
            calc_entry,
            narrow: BTreeMap::new(),
            order: None,
            descending: true,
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
        p.remember_entry(self.filter.text.clone());
        p.narrow.clear();
        p.order = None;
        p.view = View::Breed;
        p.simulation.breed = [Some(id.to_lowercase()), None];
        p.simulation.slot = 1;
        p.simulation.route_mode = false;
        self.filter.clear();
    }

    /// Open the route finder with a target species.
    pub(super) fn dex_route_to(&mut self, id: &str) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        p.remember_entry(self.filter.text.clone());
        p.narrow.clear();
        p.order = None;
        p.view = View::Breed;
        p.simulation.route_mode = true;
        p.simulation.target = Some(id.to_lowercase());
        p.simulation.slot = 1;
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
        if !p.simulation.route_mode {
            if p.simulation.slot == 2 {
                p.simulation.child = Some(id.to_lowercase());
            } else {
                p.simulation.breed[p.simulation.slot] = Some(id.to_lowercase());
                if p.simulation.slot == 0 && p.simulation.breed[1].is_none() {
                    p.simulation.slot = 1;
                }
            }
            p.detail = ScrollHandle::new();
            return;
        }
        if p.simulation.slot == 0 {
            p.simulation.target = Some(id.to_lowercase());
            p.narrow.clear();
            p.order = None;
            p.simulation.slot = 1;
            self.filter.clear();
            p.list.scroll_to_item(0, ScrollStrategy::Top);
        } else {
            let skill = if c == Cat::Active {
                (format!("{WAZA}{id}"), false)
            } else {
                (id, true)
            };
            if let Some(k) = p.simulation.skills.iter().position(|s| *s == skill) {
                p.simulation.skills.remove(k);
            } else {
                let same = p
                    .simulation
                    .skills
                    .iter()
                    .filter(|s| s.1 == skill.1)
                    .count();
                let max = if skill.1 { 4 } else { 3 };
                if same >= max {
                    self.notice = format!(
                        "{}は {max} 個まで選べます",
                        if skill.1 { "パッシブ" } else { "技" }
                    );
                    return;
                }
                p.simulation.skills.push(skill);
            }
        }
        self.dex_route_refresh();
    }

    fn skill_facets(
        dex: &Dex,
        skill_list: &[(Cat, usize)],
        owned_moves: &HashMap<String, usize>,
    ) -> dex::Facets {
        let mut skill_filters =
            dex::Facets::from_entries(skill_list.iter().map(|(c, i)| &dex.entries[c][*i]));
        let passives = skill_list
            .iter()
            .filter(|(c, _)| *c == Cat::Passive)
            .count();
        let held = skill_list
            .iter()
            .filter(|(c, i)| owned_moves.contains_key(&low(&dex.entries[c][*i].id)))
            .count();
        for (key, a, b, total) in [
            ("種類", "パッシブ", "技", passives),
            ("所持状況", "所持", "未所持", held),
        ] {
            if total > 0 && total < skill_list.len() {
                skill_filters.filters.insert(
                    0,
                    (
                        key.into(),
                        vec![(a.into(), total), (b.into(), skill_list.len() - total)],
                    ),
                );
            }
        }
        skill_filters.numbers.insert(0, "所持数".to_owned());
        skill_filters
    }

    /// Keep browsing the same guide after saving. Only the previous panel
    /// and ownership-dependent data refer to the pre-save session.
    pub(crate) fn resume_dex(&mut self, mut page: Box<DexPage>, query: String) {
        page.detach_origin();
        page.owned = Arc::new(self.owned_species());
        page.parent_lists = Default::default();
        page.owned_moves = Arc::new(self.owned_skills());
        page.breed_facets[1] = Arc::new(Self::skill_facets(
            &page.dex,
            &page.skill_list,
            &page.owned_moves,
        ));
        page.shown.get_mut().take();
        let routes = page.simulation.target.is_some() && !page.simulation.skills.is_empty();
        self.panel = Panel::Dex(page);
        self.filter.clear();
        self.filter.text = query;
        if routes {
            self.dex_route_refresh();
        }
    }

    /// Recompute the routes for the chosen target and skills.
    fn dex_route_refresh(&mut self) {
        let (Some(g), Panel::Dex(p)) = (&self.game, &mut self.panel) else {
            return;
        };
        p.rebuild_routes(g, self.data.as_ref());
        p.detail = ScrollHandle::new();
    }

    pub(super) fn dex_back(&mut self) {
        if let Panel::Dex(p) = &mut self.panel
            && let Some(prev) = p.history.pop()
        {
            p.view = prev.view;
            if let Some(simulation) = prev.simulation {
                p.simulation = simulation;
                if let Some(g) = &self.game {
                    p.rebuild_routes(g, self.data.as_ref());
                }
            }
            p.narrow = prev.narrow;
            p.order = prev.order;
            p.descending = prev.descending;
            p.selected.insert(p.view, prev.index);
            p.reveal.set(None);
            p.list = prev.list;
            p.detail = prev.detail;
            self.filter.clear();
            self.filter.text = prev.query;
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
        let (panel, query) = back.unwrap_or_else(|| (Panel::Roster, String::new()));
        self.panel = panel;
        self.filter.clear();
        self.filter.text = query;
    }

    fn dex_follow(&mut self, cat: Cat, id: &str, cx: &mut Context<Self>) {
        let Panel::Dex(p) = &mut self.panel else {
            return;
        };
        let Some((cat, i)) = p.dex.resolve(cat, id) else {
            self.notice = format!("{id} の項目はありません");
            return;
        };
        p.remember_entry(self.filter.text.clone());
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
        p.table_error = None;
        let guide = p.dex.clone();
        let generation = self.dex_generation;
        let task = cx.background_spawn(async move { g.assets.data_table(&stem) });
        cx.spawn(async move |this, cx| {
            let table = task.await;
            settle(&this, cx, |e, cx| {
                if generation == e.dex_generation
                    && let Panel::Dex(p) = &mut e.panel
                    && Arc::ptr_eq(&guide, &p.dex)
                    && p.view == View::Tables
                    && p.current() == i
                {
                    match table {
                        Ok(t) => p.table = Some((i, Arc::new(t))),
                        Err(err) => {
                            p.table_error = Some((i, format!("表を読み込めません　{err:#}")))
                        }
                    }
                    cx.notify();
                }
            })
            .await;
        })
        .detach();
    }

    pub(super) fn close_dex(&mut self) {
        if let Panel::Dex(p) = &mut self.panel {
            p.history.clear();
            self.dex_back();
        }
    }

    pub(super) fn dex_header(
        &self,
        top: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let Panel::Dex(p) = &self.panel else {
            return None;
        };
        let t = self.colors;
        let history = !p.history.is_empty();
        let back = history || p.origin().is_some() || !self.has_workspace();
        let mismatch = p.dex.version != SUPPORTED_GAME;
        if !back && !mismatch {
            return None;
        }
        Some(
            top.when(mismatch, |d| {
                d.child(t.badge(format!("Palworld v{}", p.dex.version), t.gold))
            })
            .when(back, |d| {
                d.child(self.header_tool(
                    "dex-back",
                    Icon::ArrowLeft,
                    if history {
                        "前の項目に戻る"
                    } else {
                        "エディタに戻る"
                    },
                    t.fg,
                    cx,
                    |e, _| e.dex_back(),
                ))
            })
            .when(history, |d| {
                d.child(self.header_tool(
                    "dex-close",
                    Icon::Close,
                    "図鑑を閉じる",
                    t.dim,
                    cx,
                    |e, _| e.close_dex(),
                ))
            }),
        )
    }

    pub(super) fn dex_body(&self, p: &DexPage, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        // Leave space for full category labels, counts and the scrollbar.
        let rail_width = 212.;
        let short = f32::from(window.viewport_size().height) < 680.;
        let results_width = (f32::from(window.viewport_size().width) - 920.).clamp(300., 336.);
        let mut rail = col()
            .id("dex-categories")
            .role(Role::TabList)
            .aria_label(tr("ゲーム図鑑"))
            .scroll_y("dex-categories")
            .w(px(rail_width))
            .flex_none()
            .h_full()
            .bg(rgb(t.surface))
            .border_r_1()
            .border_color(rgb(t.line))
            .p_3()
            .gap(px(if short { 2. } else { 4. }))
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
        views.push((
            View::Breed,
            "配合シミュレーター".into(),
            p.breed_list().len(),
        ));
        views.push((
            View::Calc,
            "火力計算機".into(),
            if p.calc.player {
                p.dex.calc.weapons.len()
            } else {
                p.dex.calc.pals.len()
            },
        ));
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
                .group("category")
                .flex_none()
                .aria_label(tr(format!("{title}　{count} 件")))
                .aria_selected(active)
                .justify_between()
                .px_2()
                .min_h(px(if short { 28. } else { 32. }))
                .bg(rgb(if active { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(if active { t.soft } else { t.hover })))
                .gap_2()
                .child(
                    txt(title, 13., if active { t.fg } else { t.dim })
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal(),
                )
                .child(t.category_count(count, active)),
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
                        .child(
                            bold("ゲーム本体のデータ", 13., t.fg)
                                .min_w_0()
                                .whitespace_normal(),
                        )
                        .child(note("読み取り専用", t.dim).text_size(font_px(12.))),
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
        let skill_mode = p.simulation.route_mode && p.simulation.slot == 1;
        let owned = if skill_mode {
            p.owned_moves.clone()
        } else {
            p.owned.clone()
        };
        let owned_pals = p.owned.clone();
        // The virtual list only formats the rows it actually draws.
        let calc_on = if p.calc.player {
            p.calc.weapon
        } else {
            p.calc.pal
        };
        keys_ui::follow_list(&p.list);
        let grid = p.grid
            && matches!(
                view,
                View::Entries(Cat::Pal | Cat::Other | Cat::Item | Cat::Tech | Cat::Build)
            );
        // Variant names include an epithet before the species. Keep their
        // position, keyboard navigation and scroll-to-selection in the same grid.
        let columns = if view == View::Entries(Cat::Other) {
            2
        } else {
            4
        };
        if let Some(i) = p.reveal.take()
            && let Some(at) = visible.iter().position(|&v| v == i)
        {
            let line = if grid { at / columns } else { at };
            p.list.scroll_to_item(line, ScrollStrategy::Center);
        }
        let sort_key = p.order.clone();
        let list = if grid {
            let visible = visible.clone();
            let dex = dex.clone();
            // The results pane has two 12px insets, a 1px border and a
            // scrollbar. Each tile reserves 3px on either side of its name.
            let tiles = columns as f32;
            let tile_w = (results_width - 25. - keys_ui::GUTTER - 4. * (tiles - 1.)) / tiles;
            uniform_list(
                "dex-grid",
                count.div_ceil(columns),
                cx.processor(
                    move |e: &mut Editor, range: std::ops::Range<usize>, window, cx| {
                        let View::Entries(c) = view else {
                            return vec![];
                        };
                        let rows = range
                            .map(|r| {
                                let mut line = row().w_full().gap_1().h(px(108.)).pb_1();
                                for k in r * columns..(r + 1) * columns {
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
                                            .child(super::roster_ui::card_name(
                                                window,
                                                &dex.entries[&c][v].name,
                                                tile_w - 3.,
                                                true,
                                                e.colors.fg,
                                            ))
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
                            let extra_line =
                                matches!(view, View::Entries(Cat::Topic) | View::Tables);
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
                                    let Panel::Dex(page) = &e.panel else { continue };
                                    let (name, mut sub, art) = page.calc_row(i);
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
                                            "{}　{}",
                                            if c == Cat::Passive {
                                                "パッシブ"
                                            } else {
                                                "技"
                                            },
                                            en.subtitle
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
                                View::Calc => {
                                    if let Panel::Dex(page) = &e.panel {
                                        page.calc_row(i).2
                                    } else {
                                        None
                                    }
                                }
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
                                calc_on == i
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
                                .role(Role::ListItem)
                                .aria_label(tr(format!("{title}　{sub}")))
                                .aria_selected(active)
                                .w_full()
                                .h(px(if view == View::Tables {
                                    82.
                                } else if extra_line {
                                    64.
                                } else {
                                    46.
                                }))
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
                                        .child(bold(title, 13., t.fg).map(|d| {
                                            if view == View::Tables {
                                                d.whitespace_normal().line_clamp(2)
                                            } else {
                                                d.truncate()
                                            }
                                        }))
                                        .child(txt(sub, 11., t.dim).map(|d| {
                                            if extra_line {
                                                d.whitespace_normal().line_clamp(2)
                                            } else {
                                                d.truncate()
                                            }
                                        })),
                                ),
                            );
                        }
                        e.load_dex_pics(cx);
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
            .w(px(results_width))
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
                    let open = self.popup.is(PopupKind::Guide);
                    let active = open || !p.narrow.is_empty() || p.order.is_some();
                    bar = bar.child(
                        t.toggle_tool(
                            "dex-tools",
                            Icon::Filter,
                            "絞り込みと並べ替え",
                            active,
                            cx,
                            |e, _| e.open_popup(PopupKind::Guide),
                        )
                        .popup_trigger(PopupKind::Guide)
                        .aria_expanded(open),
                    );
                }
                if let View::Entries(c) = view
                    && matches!(
                        c,
                        Cat::Pal | Cat::Other | Cat::Item | Cat::Tech | Cat::Build
                    )
                {
                    bar = bar.child(t.toggle_tool(
                        "dex-grid-toggle",
                        Icon::Gallery,
                        if p.grid {
                            "一覧で表示"
                        } else {
                            "ゲームの図鑑のように絵で表示"
                        },
                        p.grid,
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
            .child(txt(format!("{count} 件"), 11., t.dim))
            .when(count == 0, |d| {
                d.child(note(
                    "条件に合う項目がありません。検索と絞り込みを解除できます。",
                    t.dim,
                ))
                .child(t.tool(
                    "dex-clear-search",
                    Icon::Reset,
                    "検索と絞り込みを解除",
                    t.fg,
                    cx,
                    |e, _| {
                        e.filter.clear();
                        if let Panel::Dex(p) = &mut e.panel {
                            p.narrow.clear();
                            p.order = None;
                        }
                    },
                ))
            })
            .child(
                div()
                    .id("dex-results")
                    .role(Role::List)
                    .aria_label(tr("ゲーム図鑑"))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(list),
            );

        let detail = match view {
            View::Entries(c) => self.dex_entry(p, c, current, cx).into_any_element(),
            View::Tables => self.dex_table(p, current, cx).into_any_element(),
            View::Breed => self
                .dex_breed(
                    p,
                    f32::from(window.viewport_size().width) - rail_width - results_width < 745.,
                    cx,
                )
                .into_any_element(),
            View::Calc => self.dex_calc(p, cx).into_any_element(),
        };
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .child(
                div()
                    .w(px(rail_width))
                    .flex_none()
                    .h_full()
                    .child(rail)
                    .region(),
            )
            .child(middle.region())
            .child(detail)
    }

    pub(super) fn clear_guide_options(&mut self) {
        if let Panel::Dex(p) = &mut self.panel {
            p.narrow.clear();
            p.order = None;
            p.list.scroll_to_item(0, ScrollStrategy::Top);
        }
    }
    pub(super) fn guide_options(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Panel::Dex(p) = &self.panel else {
            return None;
        };
        Some(
            col()
                .min_h_0()
                .flex_1()
                .child(self.dex_tools(p, p.list_facets()?, cx)),
        )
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
            .text_size(font_px(11.5))
            .checked(Role::RadioButton, on)
            .when(on, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg)))
        };
        let mut panel = col()
            .id("dex-tools-panel")
            .flex_1()
            .min_h_0()
            .scroll_y("dex-tools-panel")
            .gap_2()
            .pr_2();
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
                    mark.map(|m| m.into_any_element()),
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
        .role(Role::ListItem)
        .group("art-card")
        .hint(
            t,
            format!("{}　{}\n{}", e.name, tr(e.subtitle.clone()), e.id),
        )
        .aria_label(tr(format!("{}　{}", e.name, e.subtitle)))
        .aria_selected(active)
        .flex_1()
        .min_w_0()
        .h_full()
        .flex_col()
        .gap(px(2.))
        .p(px(2.))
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
        .child(lighting::artwork(
            self.dex_art(dex, cat, &e.id, 46.),
            self.light_ground(),
            active,
            0.,
        ))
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
        let mut where_found = Vec::new();
        if matches!(cat, Cat::Pal | Cat::Other)
            && let Some(s) = &self.data
        {
            for pal in s
                .world
                .pals
                .iter()
                .filter(|pal| {
                    s.visible(pal)
                        && pal
                            .id
                            .trim_start_matches("BOSS_")
                            .eq_ignore_ascii_case(&e.id)
                })
                .take(4)
            {
                where_found.push(format!(
                    "{} / {}",
                    tr(place(pal.location)),
                    s.world.slot_text(pal)
                ));
            }
        }
        // The name has the whole width; the actions wrap on a line below,
        // so a narrow window never covers the name.
        let title = row()
            .id("dex-title")
            .role(Role::Group)
            .aria_label(tr(format!("{}　{}", e.name, e.subtitle)))
            .gap_3()
            .flex_none()
            .child(art)
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(bold(e.name.clone(), 20., t.fg))
                    .when(!where_found.is_empty(), |d| {
                        d.child(txt(where_found.join(" · "), 12., t.dim).truncate())
                    })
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
        for (section_no, s) in e.sections.iter().enumerate() {
            if s.raw && !p.show_raw {
                continue;
            }
            let lines: Vec<&dex::Line> = s.lines.iter().collect();
            body = body.child(
                col()
                    .gap_1()
                    .flex_none()
                    .id(("dex-section", section_no))
                    .when(cat != Cat::Topic, |d| {
                        d.role(Role::Group).aria_label(tr(s.title.clone()))
                    })
                    .when_some(s.banner.and_then(|path| self.game_ui(path)), |d, image| {
                        d.child(
                            img(image)
                                .w_full()
                                .h(px(86.))
                                .rounded_md()
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(
                        div()
                            .id(("dex-heading", section_no))
                            .when(cat == Cat::Topic, |d| {
                                d.role(Role::Heading).aria_label(tr(s.title.clone()))
                            })
                            .child(bold(s.title.clone(), 14., t.fg).mb_1()),
                    )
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
            if let Some((_, error)) = p.table_error.as_ref().filter(|(n, _)| *n == i) {
                return out.child(note(error.clone(), t.dim)).child(t.tool(
                    "dex-table-retry",
                    Icon::Reset,
                    "再読み込み",
                    t.fg,
                    cx,
                    move |e, cx| e.dex_load_table(i, cx),
                ));
            }
            return out.child(txt("読み込んでいます…", 13., t.dim));
        };
        let selected = p.table_row;
        let rows = table.rows.len();
        out = out.child(note(
            "一覧をスクロールして行を選ぶと、各項目を確認できます。",
            t.dim,
        ));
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
                            .aria_selected(selected == Some(r))
                            .when(selected == Some(r), |d| d.bg(rgb(t.soft)))
                            .aria_label(tr(format!("{k}　{}", v.display())))
                            .hint(
                                t,
                                format!(
                                    "{k}
{}",
                                    v.display()
                                ),
                            )
                            .w_full()
                            .h(px(44.))
                            .px_2()
                            .gap_3()
                            .justify_start()
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .child(
                                mono(k.clone(), 11., t.fg)
                                    .w(px(220.))
                                    .flex_none()
                                    .whitespace_normal()
                                    .line_clamp(2),
                            )
                            .child(
                                txt(v.display(), 11., t.dim)
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .line_clamp(2),
                            )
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
                .child(bold(k.clone(), 13., t.fg).whitespace_normal());
            if let Value::Fields(f) = v {
                for (name, value) in f {
                    fields = fields.child(
                        row()
                            .items_start()
                            .gap_3()
                            .child(
                                mono(name.to_string(), 11., t.dim)
                                    .w(px(230.))
                                    .flex_none()
                                    .whitespace_normal(),
                            )
                            .child(
                                note(value.display(), t.fg)
                                    .text_size(font_px(12.))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    );
                }
            } else {
                fields = fields.child(note(v.display(), t.fg));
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
                .child(row().gap_2().child(bold("使っている値", 13., t.fg)).child(txt(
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
                .hint(t, hint.clone())
                .aria_label(tr(format!("{label}　{hint}")))
                .child(txt(label, 12., t.fg).w(px(300.)).flex_none().truncate())
                .child(value.min_w_0().flex_1())
        };
        let mut list = col()
            .id("dex-facts-list")
            .gap_1()
            .role(Role::List)
            .aria_label(tr("ゲームデータ"));
        for s in facts {
            let f = &FACTS[s.fact];
            let source = pal_edit::i18n::text(f.source);
            let baseline = pal_edit::i18n::text(f.baseline);
            let where_ = pal_edit::i18n::format(
                "{0}：{1}　使う機能：{2}",
                &[
                    &pal_edit::i18n::text(f.kind.label()),
                    &source,
                    &pal_edit::i18n::text(f.used_by),
                ],
            );
            match &s.state {
                State::Changed(new) => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        format!("v{READ_FROM}：{}　この版：{new}　{where_}", baseline),
                        row()
                            .gap_2()
                            .child(txt(baseline, 12., t.dim).line_through().truncate())
                            .child(symbol(FLOW, 14., t.dim))
                            .child(bold(new.clone(), 12., t.fg).truncate()),
                    ));
                }
                State::Missing => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        format!(
                            "{}　{where_}",
                            s.reason.as_deref().unwrap_or("読み取れません")
                        ),
                        txt("読み取れません", 12., t.dim),
                    ));
                }
                State::ByHand => {
                    list = list.child(item(
                        s.fact,
                        f.label.into(),
                        pal_edit::i18n::format(
                            "v{0} の参考値：{1}　{2}",
                            &[READ_FROM, &baseline, &where_],
                        ),
                        txt(
                            format!(
                                "{}　{}",
                                if f.kind == dex::facts::Kind::Default {
                                    "実行ファイルは未確認"
                                } else if same_version {
                                    "手動確認"
                                } else {
                                    "要再確認"
                                },
                                source
                            ),
                            12.,
                            t.dim,
                        )
                        .truncate(),
                    ));
                }
                _ => {}
            }
        }
        if changed + missing + by_hand > 0 {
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

    fn dex_breed(&self, p: &DexPage, compact: bool, cx: &mut Context<Self>) -> Div {
        if p.simulation.route_mode {
            return self.dex_route(p, cx);
        }
        let t = self.colors;
        let dex = p.dex.clone();
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let owned = &p.owned;
        let mut slots = row().gap_2().flex_none();
        let fit = |id: &str| {
            (!p.simulation.owned_only || self.data.is_none() || owned.contains_key(id))
                && (!p.simulation.wild_only || dex.spawns.contains(id))
                && !(p.simulation.no_rare && dex.traits.get(id).is_some_and(|t| t.rare()))
        };
        for k in 0..3usize {
            let on = p.simulation.slot == k;
            let chosen = if k < 2 {
                p.simulation.breed[k].clone()
            } else {
                p.simulation.child.clone()
            };
            let role = if k < 2 {
                format!("親 {}", k + 1)
            } else {
                "子".to_owned()
            };
            let action = if k == 2 {
                "子を指定して親を探す".to_owned()
            } else {
                format!("{role}を指定")
            };
            let label = chosen
                .as_deref()
                .map(&name)
                .unwrap_or_else(|| tr("未選択").to_string());
            let count = chosen.as_ref().and_then(|id| owned.get(id));
            let ink = if chosen.is_some() { t.fg } else { t.dim };
            let size = if compact { 28. } else { 44. };
            let picture = match &chosen {
                Some(c) => self.dex_art(&dex, Cat::Pal, c, size),
                None => row()
                    .size(px(size))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(t.border_hover))
                    .child(Icon::Plus.view(16., t.dim)),
            };
            let clear = chosen.as_ref().map(|_| {
                t.mini(
                    ("breed-clear", k),
                    Icon::Close,
                    format!("{}　{}を外す", tr(role.clone()), label),
                    t.dim,
                    cx,
                    move |e, _| {
                        if let Panel::Dex(p) = &mut e.panel {
                            match k {
                                2 => p.simulation.child = None,
                                _ => p.simulation.breed[k] = None,
                            }
                            p.simulation.slot = k;
                        }
                    },
                )
            });
            let mut speech = format!("{}　{label}", tr(action));
            if let Some(n) = count {
                speech.push_str(&format!("　{}", tr(format!("所持 {n} 体"))));
            }
            let card = act(("breed-slot", k), cx, move |e, _| {
                if let Panel::Dex(p) = &mut e.panel {
                    p.simulation.slot = k;
                }
            })
            .flex_1()
            .min_w_0()
            .h(px(62.))
            .border_1()
            .border_color(rgb(if on { t.fg } else { t.line }))
            .bg(rgb(t.surface))
            .hover(move |d| d.bg(rgb(t.hover)))
            .role(Role::Button)
            .aria_label(speech)
            .aria_selected(on);
            // At minimum width a slot has only 118 px. Give the name a full
            // line instead of squeezing it between the portrait and clear.
            let card = if compact {
                let caption = match count {
                    Some(n) => format!("{} ×{n}", tr(role)),
                    None => tr(role).to_string(),
                };
                card.flex_col()
                    .px_1()
                    .justify_center()
                    .child(
                        row()
                            .w_full()
                            .gap_1()
                            .child(picture)
                            .child(
                                txt(caption, 12., t.dim)
                                    .flex_1()
                                    .min_w_0()
                                    .text_center()
                                    .truncate(),
                            )
                            .children(clear),
                    )
                    .child(bold(label, 13., ink).w_full().text_center().truncate())
            } else {
                let caption = if on {
                    format!("{} · {}", tr(role), tr("選択中"))
                } else {
                    tr(role).to_string()
                };
                card.px_3()
                    .gap_2()
                    .justify_start()
                    .child(picture)
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(txt(caption, 12., t.dim).truncate())
                            .child(bold(label, 15., ink).truncate())
                            .when_some(count, |d, n| {
                                d.child(txt(format!("所持 {n} 体"), 11., t.dim).truncate())
                            }),
                    )
                    .children(clear)
            };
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
                            p.simulation.breed.swap(0, 1);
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
        let both = p.simulation.breed[0].is_some() && p.simulation.breed[1].is_some();
        if let Some(c) = p.simulation.child.as_ref().filter(|_| !both) {
            body = body.child(self.breed_for_child(p, c, &fit, cx));
        } else {
            match (&p.simulation.breed[0], &p.simulation.breed[1]) {
                (Some(a), Some(b)) => {
                    let kids = dex.children(a, b);
                    if let Some(c) = &p.simulation.child {
                        let yes = kids.iter().any(|(k, _)| &k.child == c);
                        let mutation = !kids.is_empty()
                            && !yes
                            && dex
                                .mutation
                                .outcomes_at(a, b, p.simulation.ancient)
                                .iter()
                                .any(|o| o.id == c && o.share > 0.);
                        body = body.child(
                        row()
                            .gap_2()
                            .flex_none()
                            .p_2()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(if yes { t.fg } else { t.line }))
                            .child(
                                (if yes||mutation { Icon::Check } else { Icon::Close })
                                    .view(16., if yes { t.fg } else { t.dim }),
                            )
                            .child(txt(
                                if yes {
                                    format!("この組み合わせで {} が生まれます", name(c))
                                    }else if mutation{format!("{} は突然変異で生まれる可能性があります。",name(c))} else {
                                    format!(
                                        "通常配合では {} は生まれません。親を 1 体外すと、{} が生まれる相手を表示します。",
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
                        if !fit(partner)
                            || (p.simulation.owned_only
                                && self.data.is_some()
                                && !has_pair(owned, a, partner))
                        {
                            continue;
                        }
                        let list = by_child.entry(pair.child.clone()).or_default();
                        if !list.iter().any(|(x, _)| x == partner) {
                            list.push((partner.clone(), pair.special));
                        }
                    }
                    let order = |id: &str| {
                        dex.resolve(Cat::Pal, id)
                            .unwrap_or((Cat::Other, usize::MAX))
                    };
                    let mut by_child: Vec<_> = by_child.into_iter().collect();
                    by_child.sort_by_cached_key(|(id, _)| order(id));
                    for (_, mates) in &mut by_child {
                        mates.sort_by_cached_key(|(id, _)| order(id));
                    }
                    let empty = if p.simulation.breed[0].is_some() {
                        1
                    } else {
                        0
                    };
                    let mut grid = row().gap_2().flex_wrap().items_start();
                    for (n, (child, partners)) in by_child.iter().enumerate() {
                        let mut mates = row().gap_1().flex_wrap().w(px(232.));
                        for (j, (m, special)) in partners.iter().enumerate() {
                            let mate = m.clone();
                            let label = format!(
                                "{}と組み合わせる{}",
                                name(m),
                                if *special { "（特殊配合）" } else { "" }
                            );
                            mates = mates.child(
                                act(
                                    SharedString::from(format!("breed-mate-{n}-{j}")),
                                    cx,
                                    move |e, _| {
                                        if let Panel::Dex(p) = &mut e.panel {
                                            p.simulation.breed[empty] = Some(mate.clone());
                                            p.detail = ScrollHandle::new();
                                        }
                                    },
                                )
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
                                            Some("子"),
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
                            format!("相手の顔を選ぶと、親 {} に入ります。きらめきの印は特殊配合です。",empty+1),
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
            .child(body.when(match &p.simulation.breed{[Some(a),Some(b)]=>!dex.children(a,b).is_empty(),_=>true},|d|d.child(self.breed_mutation(p,&fit,cx))))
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
                    .text_size(font_px(12.)),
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
        let mut modes = row()
            .id("dex_ui-tabs")
            .role(Role::TabList)
            .aria_label(tr("配合"))
            .gap_1()
            .flex_wrap()
            .min_w_0();
        for (k, label) in ["親と子を調べる", "スキルの継承ルート"]
            .into_iter()
            .enumerate()
        {
            let on = p.simulation.route_mode == (k == 1);
            modes = modes.child(
                act(("breed-mode", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.narrow.clear();
                        p.order = None;
                        p.simulation.route_mode = k == 1;
                        p.simulation.slot = if k == 1 && p.simulation.target.is_some() {
                            1
                        } else {
                            0
                        };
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
            .flex_wrap()
            .child(bold("配合シミュレーター", 20., t.fg).whitespace_normal())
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
        let source = |plan: &SkillPlan, key: &str| {
            let method = plan.carrier.unwrap_or("スキルの取得元");
            let icon = match method {
                "ラッキー個体" | "ラッキー個体の追加技" => Icon::Star,
                "固定パッシブ" => Icon::Crown,
                _ => Icon::MapPin,
            };
            let ways = self
                .game
                .as_ref()
                .map(|g| g.acquisition().ways(key, None))
                .unwrap_or_default();
            let place = pal_edit::gate::acquire::Acquire::describe(&ways);
            let sentence = match method {
                "ラッキー個体" | "ラッキー個体の追加技" => {
                    format!("野生で捕獲（{method}）")
                }
                "突然変異" => "突然変異で孵化".to_owned(),
                _ if !place.is_empty() => format!("{method}　種族の入手方法　{place}"),
                _ => format!("{method}　種族の入手経路は未確認"),
            };
            (Some((icon, method)), sentence)
        };
        // Slots: target species and the skills list.
        let mut slots = row().gap_2().flex_none();
        for k in 0..2usize {
            let on = p.simulation.slot == k;
            let (title, value, set) = if k == 0 {
                (
                    "目的のパル",
                    p.simulation
                        .target
                        .as_deref()
                        .map(&pal)
                        .unwrap_or_else(|| "未選択".into()),
                    p.simulation.target.is_some(),
                )
            } else {
                (
                    "引き継ぐスキル",
                    if p.simulation.skills.is_empty() {
                        "未選択".into()
                    } else {
                        let n = p.simulation.skills.iter().filter(|s| s.1).count();
                        format!("パッシブ {n}・技 {}", p.simulation.skills.len() - n)
                    },
                    !p.simulation.skills.is_empty(),
                )
            };
            slots = slots.child(
                act(("route-slot", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.simulation.slot = k;
                        p.narrow.clear();
                        p.order = None;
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
        for (n, (id, passive)) in p.simulation.skills.iter().enumerate() {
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
                        format!("{}　外す", skill_name(id, *passive)),
                        t.dim,
                        cx,
                        move |e, _| {
                            if let Panel::Dex(p) = &mut e.panel {
                                p.simulation.skills.retain(|s| *s != key);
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
        if p.simulation.target.is_none() || p.simulation.skills.is_empty() {
            body = body.child(note(
                "目的のパルを選び、引き継ぎたいパッシブ・技を一覧から追加してください。スキルが最初に現れる種族（レイド・伝説・固定パッシブのパルなど）や、所持している個体を起点に、目的のパルまでの最短の配合手順を表示します。",
                t.dim,
            ));
        }
        let target = p.simulation.target.clone().unwrap_or_default();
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
            e.dex_pal(&dex, id, None, male, mark, strong, c, Nav::Guide, size, cx)
        };

        for (k, plan) in p.plans.iter().enumerate() {
            let explanation = plan
                .direct
                .iter()
                .chain(&plan.origin)
                .chain(&plan.problem)
                .map(|v| pal_edit::i18n::text(v))
                .collect::<Vec<_>>()
                .join("　");
            let mut block = col()
                .id(("route-plan", k))
                .role(Role::List)
                .aria_label(tr(format!(
                    "{}　{}　{explanation}",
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
                    let mark = source(plan, s).0;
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
                let who = r.owned.and_then(|i| {
                    let data = self.data.as_ref()?;
                    let pal = data.world.pals.get(i)?;
                    Some(format!(
                        "{}　{} {} 番",
                        data.labels.get(i)?,
                        place(pal.location),
                        pal.slot
                    ))
                });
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
                                .child(chip(
                                    self,
                                    &r.start,
                                    None,
                                    source(plan, &r.start).0,
                                    false,
                                    34.,
                                    cx,
                                ))
                                .child(note(source(plan, &r.start).1, t.fg)),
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
                        None => source(plan, &r.start),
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
            .when(!p.simulation.skills.is_empty(), |d| d.child(chips))
            .child(t.line())
            .child(body)
    }
}

#[cfg(test)]
mod pair_tests {
    #[test]
    fn breeding_links_preserve_parent_and_route_lists_independently() {
        use super::{BreedState, Cat, View};
        let parents = BreedState {
            slot: 2,
            breed: [Some("a".into()), Some("b".into())],
            child: Some("c".into()),
            owned_only: true,
            cake: 1,
            ..Default::default()
        };
        let route = BreedState {
            slot: 1,
            route_mode: true,
            target: Some("c".into()),
            skills: vec![("skill".into(), true)],
            ..Default::default()
        };
        for (before, after) in [(&parents, &route), (&route, &parents)] {
            let mut active = before.clone();
            let mut history = vec![
                active.checkpoint(View::Breed),
                active.checkpoint(View::Entries(Cat::Pal)),
            ];
            active.clone_from(after);
            for _ in 0..2 {
                if let Some(state) = history.pop().unwrap() {
                    active = state;
                }
            }
            assert_eq!(&active, before);
        }
    }

    #[test]
    fn same_species_needs_two_individuals() {
        let mut owned = std::collections::HashMap::from([("a".to_owned(), 1), ("b".to_owned(), 1)]);
        assert!(super::has_pair(&owned, "a", "b"));
        assert!(!super::has_pair(&owned, "a", "a"));
        owned.insert("a".into(), 2);
        assert!(super::has_pair(&owned, "a", "a"));
    }
}
