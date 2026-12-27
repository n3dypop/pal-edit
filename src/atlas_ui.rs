//! Views of the same typed settings as the list. Edits are only staged here.
use super::*;
#[path = "atlas_detail_ui.rs"]
mod detail_ui;
#[path = "draw_ui.rs"]
mod draw_ui;
#[path = "floor_ui.rs"]
mod floor_ui;
#[path = "atlas_layer_ui.rs"]
mod layer_ui;
#[path = "research_ui.rs"]
mod research_ui;
use pal_edit::save::atlas::pins::{self, Pins};

use pal_edit::save::atlas::fog::Mask;
use pal_edit::save::atlas::{Atlas, Bounds as MapBounds, Point as WorldPoint};
use pal_edit::save::structures::FloorPlan;
use std::collections::HashMap;

pub(crate) struct Artwork {
    pub(super) data: Atlas,
    /// The map sheets as read, for enlarging the part in view.
    pub(super) sources: Vec<Arc<image::RgbaImage>>,
    icons: HashMap<String, Arc<RenderImage>>,
    maps: Vec<(MapBounds, Arc<RenderImage>)>,
}

impl Artwork {
    /// A picture of the map or the settings by its key, such as a
    /// technology's or a character maker choice's (`look/<field>/<row>`).
    pub(super) fn icon(&self, key: &str) -> Option<&Arc<RenderImage>> {
        self.icons.get(key)
    }
    pub(super) fn load(g: &Game) -> Self {
        let mut data = Atlas::load(g);
        let mut icons = data
            .icons
            .drain()
            .map(|(k, p)| (k, image_source(p)))
            .collect::<HashMap<_, _>>();
        for tile in &mut data.technology {
            if let Some(p) = tile.art.take() {
                icons.insert(tile.key.clone(), image_source(p));
            }
        }
        let sources = data.maps.iter().map(|(_, p)| Arc::new(p.clone())).collect();
        let maps = data
            .maps
            .drain(..)
            .map(|(b, p)| (b, image_source(p)))
            .collect();
        Self {
            data,
            sources,
            icons,
            maps,
        }
    }
}

const BONUS_INDEX: &str = "exploration/record/NpcBonusExpTableIndex";
fn reward_ids(f: &Setting) -> impl Iterator<Item = &str> {
    f.detail
        .rsplit_once("　報酬ID=")
        .into_iter()
        .flat_map(|(_, ids)| ids.split(','))
        .filter(|id| !id.is_empty())
}
fn relation_key(f: &Setting) -> Option<String> {
    if let Some(id) = quest(f) {
        return (!id.is_empty()).then(|| format!("quest/{id}"));
    }
    let mut parts = f.key.split('/');
    let domain = parts.next()?;
    let kind = parts.next()?;
    match domain {
        "structures"
            if matches!(
                kind,
                "move"
                    | "swap"
                    | "build"
                    | "dismantle"
                    | "hp"
                    | "switch"
                    | "lock"
                    | "production"
                    | "energy"
                    | "field_job"
                    | "water"
                    | "growth"
                    | "sign"
            ) =>
        {
            let no = parts.next()?.parse::<usize>().ok()?;
            (no > 0).then(|| format!("structure/{no}"))
        }
        "condition" if kind.len() == 32 => Some(format!("condition/{kind}")),
        // The membership provider emits only roles of the current player's
        // source guild. Each prospective destination has a separate key.
        "membership" if kind == "role" || kind == "master" => Some("guild/source".to_owned()),
        "membership" if kind == "join" => Some(format!(
            "guild/join/{}",
            parts.next()?.parse::<usize>().ok()?
        )),
        "expedition" if kind == "site" => {
            let id = parts.next()?;
            (id.len() == 32 && u128::from_str_radix(id, 16).is_ok_and(|n| n != 0))
                .then(|| format!("site/{id}"))
        }
        _ => None,
    }
}
fn linked_fields(fields: &[Setting], plan: Option<&FloorPlan>) -> HashMap<String, Vec<usize>> {
    let mut index = HashMap::<String, Vec<usize>>::new();
    for (i, f) in fields.iter().enumerate() {
        if let Some(key) = relation_key(f) {
            index.entry(key).or_default().push(i);
        }
    }
    let links = index
        .keys()
        .filter_map(|group| {
            let other = if group.starts_with("guild/join/") {
                "guild/source".to_owned()
            } else {
                let id = u128::from_str_radix(group.strip_prefix("site/")?, 16).ok()?;
                format!("structure/{}", plan?.expedition_number(id)?)
            };
            Some((group.clone(), other))
        })
        .collect::<Vec<_>>();
    for (group, other) in links {
        if let Some(fields) = index.get(&other).cloned() {
            if group.starts_with("site/") {
                let site = index[&group].clone();
                index.get_mut(&other).unwrap().extend(site);
            }
            index.get_mut(&group).unwrap().extend(fields);
        }
    }
    for ids in index.values_mut() {
        ids.sort_by_key(|&i| {
            let key = &fields[i].key;
            [
                "player/active/",
                "player/stage/",
                "player/completed/",
                "player/npc/",
                "player/join/",
                "player/return/",
                "player/claim/",
                "quest/claim/",
                "egg/claim",
            ]
            .iter()
            .position(|p| key.starts_with(p))
            .unwrap_or(10)
        });
    }
    index
}
fn quest(f: &Setting) -> Option<&str> {
    if f.key == "egg/claim" {
        return Some("Sub_BossCapture_WorldTreeDragon");
    }
    if let Some(id) = f.key.strip_prefix("quest/claim/") {
        return Some(id);
    }
    let (kind, id) = f.key.strip_prefix("player/")?.split_once('/')?;
    matches!(
        kind,
        "completed" | "stage" | "active" | "npc" | "join" | "return" | "claim"
    )
    .then(|| id.split('/').next())
    .flatten()
}

#[derive(Clone, Copy)]
struct Anchor {
    x: usize,
    y: usize,
    z: Option<usize>,
}
#[derive(Clone, Copy)]
struct Pin {
    field: usize,
    at: WorldPoint,
    stage: Option<usize>,
}

#[derive(Clone, Copy)]
enum Area {
    Start,
    Corner([usize; 2]),
    Selected([usize; 4]),
    Brush(bool, usize),
}

#[derive(Clone, Copy)]
struct Camera {
    sheet: usize,
    center: [f64; 2],
    zoom: f64,
    cursor: Option<[i64; 2]>,
    stage: Option<usize>,
    area: Option<Area>,
    /// View size in multiples of the full map side.
    aspect: [f64; 2],
}
type TechLine = [Option<(usize, u32)>; 9];

fn add_tech(lines: &mut Vec<TechLine>, ancient: bool, tile: (usize, u32)) {
    for line in lines.iter_mut() {
        let columns = if ancient { 8..9 } else { 0..8 };
        if let Some(slot) = line[columns].iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(tile);
            return;
        }
    }
    let mut next = TechLine::default();
    next[if ancient { 8 } else { 0 }] = Some(tile);
    lines.push(next);
}

impl Camera {
    fn full(sheet: usize) -> Self {
        Self {
            sheet,
            center: [0.5; 2],
            zoom: 1.,
            cursor: None,
            stage: None,
            area: None,
            aspect: [1.; 2],
        }
    }
    /// Takes the shape of the view this frame and keeps the map in it.
    fn fit(mut self, aspect: [f64; 2]) -> Self {
        self.aspect = aspect;
        self.recenter(self.center);
        self
    }
    /// Whether a view position (in map widths) is inside the view.
    fn inside(&self, pos: [f64; 2]) -> bool {
        (0..2).all(|i| (0.0..=self.aspect[i]).contains(&pos[i]))
    }
    fn middle(&self) -> [f64; 2] {
        self.aspect.map(|a| a * 0.5)
    }
    fn place(&self, uv: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| (uv[i] - self.center[i]) * self.zoom + self.aspect[i] * 0.5)
    }
    fn uv(&self, pos: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| (pos[i] - self.aspect[i] * 0.5) / self.zoom + self.center[i])
    }
    fn viewport(&self, n: usize) -> Area {
        let [x, y] = self
            .uv([0.; 2])
            .map(|p| ((p.max(0.) * n as f64).floor() as usize).min(n - 1));
        let [r, b] = self
            .uv(self.aspect)
            .map(|p| ((p.max(0.) * n as f64).ceil() as usize).min(n));
        Area::Selected([x, y, r, b])
    }
    fn corner(&mut self, pos: [f64; 2], n: usize) {
        let [x, y] = self
            .uv(pos)
            .map(|p| ((p * n as f64).floor() as usize).min(n - 1));
        self.area = Some(match self.area {
            Some(Area::Corner([a, b])) => {
                Area::Selected([a.min(x), b.min(y), a.max(x) + 1, b.max(y) + 1])
            }
            _ => Area::Corner([x, y]),
        });
    }
    fn recenter(&mut self, center: [f64; 2]) {
        self.center = std::array::from_fn(|i| {
            let edge = self.aspect[i] * 0.5 / self.zoom;
            if edge >= 0.5 {
                0.5
            } else {
                center[i].clamp(edge, 1. - edge)
            }
        });
    }
    fn zoom_at(&mut self, scale: f64, pos: [f64; 2], limit: f64) {
        let uv = self.uv(pos);
        self.zoom = (self.zoom * scale).clamp(1., limit);
        let half = self.middle();
        self.recenter(std::array::from_fn(|i| {
            uv[i] - (pos[i] - half[i]) / self.zoom
        }));
    }
    /// Moves the view by a distance in map widths on screen.
    fn pan(&mut self, from: [f64; 2], delta: [f64; 2]) {
        self.recenter(std::array::from_fn(|i| from[i] - delta[i] / self.zoom));
    }
}

/// Pixels a press may move and still count as a click, not a pan.
const DRAG: f32 = 4.;

pub(super) struct Viewer {
    pub(super) art: Arc<Artwork>,
    badges: HashMap<String, Arc<RenderImage>>,
    fog: HashMap<usize, Arc<RenderImage>>,
    initial_fog: HashMap<usize, Arc<RenderImage>>,
    before: Option<usize>,
    saved_camera: Option<(Camera, BTreeSet<usize>)>,
    expanded: Option<usize>,
    by_event: HashMap<String, Vec<usize>>,
    companions: HashMap<usize, Arc<RenderImage>>,
    keys: HashMap<String, usize>,
    flag_keys: HashMap<String, usize>,
    anchors: HashMap<usize, Anchor>,
    missions: HashMap<String, usize>,
    route: Vec<Pin>,
    plan: Option<Arc<FloorPlan>>,
    group: Option<floor_ui::Group>,
    region: Option<floor_ui::Region>,
    last_shift: Option<Values>,
    marker_kind: u8,
    marker_count: usize,
    marker_limit: usize,
    trace: Vec<[usize; 2]>,
    camera: Option<Camera>,
    pub(super) list: bool,
    level_page: usize,
    /// The map layers shown, by index into `LAYERS`.
    pub(super) layers: BTreeSet<usize>,
    /// The sharper piece of the map in view, and whether one is being made.
    detail: Option<detail_ui::MapDetail>,
    previous_detail: Option<detail_ui::MapDetail>,
    detail_pending: Arc<std::sync::atomic::AtomicBool>,
    /// The shape of the map view last drawn, for the camera's geometry.
    frame: std::cell::Cell<[f64; 2]>,
    /// Where a drag that pans the map began: the pointer and the centre.
    drag: Option<(gpui::Point<Pixels>, [f64; 2])>,
}

impl Viewer {
    pub(super) fn new(
        art: Arc<Artwork>,
        g: &Game,
        fields: &[Setting],
        index: &mut [String],
        plan: Option<Arc<FloorPlan>>,
    ) -> Self {
        let badges = item_pictures(g, fields.iter().flat_map(reward_ids));
        let companions = fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let id = match f.section.as_str() {
                    "NPC加入" => f.detail.rsplit_once("　パル ID=")?.1,
                    "パルを見せる依頼" => {
                        f.detail.split_once("　対象ID=")?.1.split('　').next()?
                    }
                    _ => return None,
                };
                Some((i, image_source(g.assets.portrait(id, None).ok()?)))
            })
            .collect();
        let fog: HashMap<_, _> = fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let Control::Fog(mask) = &f.control else {
                    return None;
                };
                Some((i, image_source(mask.preview(&f.value).ok()?)))
            })
            .collect();
        let keys = fields
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.key.starts_with("player/")
                    || f.key.starts_with("exploration/level/lab/")
                    || f.key == BONUS_INDEX
                    || f.key.contains("/move/")
                    || f.key.contains("/marker/")
                    || f.key == pins::FIELD
                    || f.key
                        .starts_with("exploration/record/NormalBossDefeatFlag/")
            })
            .map(|(i, f)| (f.key.clone(), i))
            .collect::<HashMap<_, _>>();
        let mut anchors = HashMap::new();
        let mut missions = HashMap::new();
        let mut route = vec![];
        for (i, f) in fields.iter().enumerate() {
            if let Some(q) = quest(f)
                && (f.key.starts_with("player/stage/") || f.key.starts_with("player/completed/"))
            {
                missions.insert(q.to_string(), i);
                if let Some(steps) = art.data.missions.get(q) {
                    for (j, group) in steps.iter().enumerate() {
                        for o in group {
                            index[i].push(' ');
                            index[i].push_str(&o.name.to_lowercase());
                            for &at in &o.targets {
                                route.push(Pin {
                                    field: i,
                                    at,
                                    stage: Some(j),
                                })
                            }
                        }
                    }
                }
            }
            if let Some(id) = f
                .key
                .strip_prefix("exploration/record/NormalBossDefeatFlag/")
                && let Some(points) = art.data.bosses.get(&id.to_ascii_lowercase())
            {
                for &at in points {
                    route.push(Pin {
                        field: i,
                        at,
                        stage: None,
                    })
                }
            }
            let Some((base, axis)) = f.key.rsplit_once('/') else {
                continue;
            };
            let (sy, sz) = match (base, axis) {
                ("player/position", "0") => ("1", "2"),
                (p, "x") if p.starts_with("structures/move/") => ("y", "z"),
                (p, "X") if p.starts_with("exploration/local/marker/") => ("Y", "type"),
                _ => continue,
            };
            if let Some(&y) = keys.get(&format!("{base}/{sy}")) {
                let third = keys.get(&format!("{base}/{sz}")).copied();
                let z = third.filter(|_| sz != "type");
                let a = Anchor { x: i, y, z };
                for j in [Some(i), Some(y), third].into_iter().flatten() {
                    anchors.insert(j, a);
                }
            }
        }
        Self {
            art,
            badges,
            initial_fog: fog.clone(),
            fog,
            before: None,
            saved_camera: None,
            expanded: None,
            by_event: linked_fields(fields, plan.as_deref()),
            companions,
            keys,
            flag_keys: fields
                .iter()
                .enumerate()
                .filter(|(_, f)| f.key.starts_with("exploration/record/"))
                .map(|(i, f)| (f.key.to_ascii_lowercase(), i))
                .collect(),
            anchors,
            missions,
            route,
            plan,
            group: None,
            region: None,
            last_shift: None,
            marker_kind: 3,
            marker_limit: pins::limit(g).unwrap_or_default(),
            marker_count: fields
                .iter()
                .filter(|f| f.key.starts_with("exploration/local/marker/") && f.key.ends_with("/X"))
                .count(),
            trace: vec![],
            camera: None,
            list: false,
            level_page: 0,
            layers: pal_edit::save::atlas::LAYERS
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    matches!(l.0, "travel" | "tower" | "alpha" | "predator" | "merchant")
                })
                .map(|(i, _)| i)
                .collect(),
            detail: None,
            previous_detail: None,
            detail_pending: Default::default(),
            frame: std::cell::Cell::new([1.; 2]),
            drag: None,
        }
    }
    pub(super) fn reset(&mut self) {
        self.group = None;
        self.region = None;
        self.remember_camera();
        self.camera = None;
        self.before = None;
        self.expanded = None;
        self.trace.clear();
        self.list = false;
        self.level_page = 0;
    }
    fn remember_camera(&mut self) {
        if let Some(mut cam) = self.camera {
            cam.area = None;
            cam.cursor = None;
            self.saved_camera = Some((cam, self.layers.clone()));
        }
    }
    pub(super) fn update_mask(&mut self, i: usize, mask: &Mask, value: &str) -> Result<()> {
        self.before = None;
        self.fog.insert(i, image_source(mask.preview(value)?));
        if let Some(cam) = &mut self.camera
            && !matches!(cam.area, Some(Area::Brush(..)))
        {
            cam.area = None;
        }
        Ok(())
    }
    pub(super) fn search(&mut self) {
        self.level_page = 0;
    }
}
impl Console {
    pub(super) fn select_tab(&mut self, i: usize) {
        self.tab = i;
        self.only = 0;
        self.page = 0;
        self.picking = false;
        self.narrow = vec![None; self.facets[i].len()];
        self.active = self.tabs[i].1.first().copied();
        self.view.reset();
        if self.tabs[i].0 == "クエスト" {
            self.active = self.active.map(|i| self.primary(i));
        }
        if self.tabs[i].0 == research_ui::TAB {
            self.active = self
                .view
                .art
                .data
                .research
                .iter()
                .find_map(|t| self.view.keys.get(&t.key).copied())
                .or(self.active);
        }
        if self.tabs[i].0 == "テクノロジー" {
            self.active = self
                .view
                .art
                .data
                .technology
                .first()
                .and_then(|t| self.view.keys.get(&t.key).copied())
                .or(self.active);
        }
    }
    pub(super) fn icon(&self, i: usize, size: f32, t: Palette) -> Option<Div> {
        let f = &self.fields[i];
        let v = &self.view;
        // The camp mission: the game's check, lit once it is achieved.
        if f.key.ends_with("/guild/mission") {
            let done = f.value == "達成";
            return Some(
                row()
                    .justify_center()
                    .flex_none()
                    .size(px(size))
                    .child(Icon::MissionCheck.view(size * 0.6, if done { t.fg } else { t.dim })),
            );
        }
        if let Some(pic) = v.companions.get(&i) {
            return Some(
                row()
                    .size(px(size))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(t.ring))
                    .bg(rgb(t.avatar))
                    .child(
                        gpui::img(fitted(pic, size - 2.))
                            .rounded_full()
                            .size(px(size - 2.)),
                    ),
            );
        }
        let completed = quest(f).is_some() && self.completed(self.primary(i));
        let img = if let Some(id) = reward_ids(f).next() {
            v.badges.get(id)
        } else if let Some(q) = quest(f) {
            let done = self.completed(self.primary(i));
            v.art.icons.get(if done {
                "done"
            } else if q.starts_with("Main_") {
                "main"
            } else {
                "sub"
            })
        } else {
            v.art.icons.get(&f.key)
        };
        img.map(|pic| {
            row()
                .justify_center()
                .flex_none()
                .size(px(size))
                .when(completed && t.surface > 0x808080, |d| {
                    d.rounded_full().bg(rgb(t.fg)).p(px(2.))
                })
                .child(
                    gpui::img(pic.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
        })
    }
    fn pin(&self, a: Anchor) -> Option<Pin> {
        Some(Pin {
            field: a.x,
            stage: None,
            at: [
                self.value(a.x).parse().ok()?,
                self.value(a.y).parse().ok()?,
                a.z.and_then(|i| self.value(i).parse().ok())
                    .unwrap_or_default(),
            ],
        })
    }
    fn primary(&self, i: usize) -> usize {
        self.view
            .anchors
            .get(&i)
            .map(|a| a.x)
            .or_else(|| quest(&self.fields[i]).and_then(|q| self.view.missions.get(q).copied()))
            .unwrap_or(i)
    }
    fn map_pins(&self) -> Vec<Pin> {
        let mut pins = self.view.route.clone();
        for (&i, &a) in &self.view.anchors {
            if a.x == i
                && let Some(pin) = self.pin(a)
            {
                pins.push(pin);
            }
        }
        pins.sort_by_key(|p| p.field);
        pins
    }
    fn coordinates(&self, i: usize) -> Vec<Pin> {
        if let Some(&a) = self.view.anchors.get(&i) {
            return self.pin(a).into_iter().collect();
        }
        let key = self.primary(i);
        self.view
            .route
            .iter()
            .copied()
            .filter(|p| p.field == key)
            .collect()
    }
    fn focus_point(&mut self, p: Pin, near: bool) {
        if let Some((sheet, uv)) = self
            .view
            .art
            .maps
            .iter()
            .enumerate()
            .find_map(|(n, (b, _))| Some((n, b.project(p.at)?)))
        {
            let mut camera = Camera::full(sheet);
            camera.stage = p.stage;
            if near {
                camera.zoom = if self.fields[p.field].key.starts_with("structures/move/") {
                    256.
                } else {
                    4.
                };
                camera.recenter(uv);
            }
            self.view.camera = Some(camera);
        }
    }
    fn choose_sheet(&mut self, sheet: usize) {
        self.view.group = None;
        if let Some(i) = self.active
            && self.fields[i].key.starts_with("exploration/local/mask/")
        {
            let target = if self.view.art.maps[sheet].0.tree {
                "exploration/local/mask/Tree"
            } else {
                "exploration/local/mask/MainMap"
            };
            self.active = self.fields.iter().position(|f| f.key == target);
        }
        self.view.trace.clear();
        self.view.camera = Some(Camera::full(sheet));
    }
    fn show_map(&mut self) {
        let tree = self
            .active
            .is_some_and(|i| self.fields[i].key == "exploration/local/mask/Tree");
        let sheet = self
            .view
            .art
            .maps
            .iter()
            .position(|(b, _)| b.tree == tree)
            .unwrap_or_default();
        if let Some((cam, layers)) = &self.view.saved_camera
            && self.active.is_none()
        {
            self.view.layers = layers.clone();
            self.view.camera = Some(*cam);
            return;
        }
        self.choose_sheet(sheet);
        if let Some(i) = self.active {
            let points = self.coordinates(i);
            let stage = self.stage(self.primary(i));
            if let Some(&p) = points
                .iter()
                .find(|p| p.stage == stage)
                .or_else(|| points.first())
            {
                self.focus_point(p, self.fields[i].section == "建築移設");
            }
        }
    }
    pub(super) fn map_on(&self) -> bool {
        self.view.camera.is_some() && !self.picking
    }
    pub(super) fn visible_count(&self, matching: &[usize]) -> usize {
        if self.picking || self.view.list || self.map_on() {
            return matching.len();
        }
        self.rail_count(&self.tabs[self.tab].0, matching)
    }
    pub(super) fn rail_count(&self, tab: &str, matching: &[usize]) -> usize {
        if tab == buff_ui::TAB {
            self.buffs.len()
        } else if tab == "クエスト" && !self.view.missions.is_empty() {
            matching
                .iter()
                .filter_map(|&i| quest(&self.fields[i]))
                .collect::<BTreeSet<_>>()
                .len()
        } else if tab == research_ui::TAB && !self.view.art.data.research.is_empty() {
            self.lab_count(matching)
        } else if tab == "テクノロジー" && !self.view.art.data.technology.is_empty() {
            self.view
                .art
                .data
                .technology
                .iter()
                .filter(|v| {
                    self.view
                        .keys
                        .get(&v.key)
                        .is_some_and(|id| matching.contains(id))
                })
                .count()
        } else {
            matching.len()
        }
    }
    pub(super) fn tech_on(&self) -> bool {
        !self.picking
            && !self.view.list
            && self.tabs[self.tab].0 == "テクノロジー"
            && !self.view.art.data.technology.is_empty()
    }
}
impl Editor {
    fn select_field(&mut self, i: usize) {
        if self.filter.naming {
            self.stage_input();
            if self.filter.naming {
                return;
            }
        }
        if let Panel::Settings(c) = &mut self.panel {
            c.active = Some(i);
        }
    }
    fn jump_field(&mut self, i: usize) {
        self.select_field(i);
        if self.filter.naming {
            return;
        }
        if let Panel::Settings(c) = &mut self.panel
            && let Some(tab) = c.tabs.iter().position(|(k, _)| *k == c.fields[i].section)
        {
            c.select_tab(tab);
            self.filter.clear();
            c.active = Some(i);
            if c.tabs[tab].0 == "クエスト" && c.primary(i) != i {
                c.view.list = true;
            }
            c.page = c.tabs[tab]
                .1
                .iter()
                .position(|&x| x == i)
                .unwrap_or_default()
                / CHUNK;
            if let Some(tile) = c
                .view
                .art
                .data
                .technology
                .iter()
                .find(|v| v.key == c.fields[i].key)
            {
                c.view.level_page = (tile.level as usize - 1) / 10;
            }
        }
    }
    pub(super) fn view_header(&self, c: &Console, mut heading: Div, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let tab = c.tabs[c.tab].0.as_str();
        if !c.picking && !self.filter.naming {
            if let Some(s) = &self.data
                && let Some(i) = s.selection()
                && let Some(indices) = c
                    .view
                    .by_event
                    .get(&format!("condition/{}", s.world.pals[i].setting_id()))
                && let Some(&first) = indices.first()
            {
                heading = heading.child(t.tool(
                    "pal-settings",
                    Icon::Pal,
                    format!("{} · {}", tr("この個体に関係する項目"), s.pal_at(i)),
                    t.fg,
                    cx,
                    move |e, _| {
                        e.jump_field(first);
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.expanded = Some(first);
                        }
                    },
                ));
            }
            if c.tab + 1 == c.tabs.len()
                && let Some(i) = c.active
                && c.changes.contains_key(&c.fields[i].key)
            {
                heading = heading.child(t.tool(
                    "origin-field",
                    Icon::ArrowLeft,
                    "前の表示に戻る",
                    t.fg,
                    cx,
                    move |e, _| e.jump_field(i),
                ));
            }
            if (tab == "テクノロジー" && !c.view.art.data.technology.is_empty())
                || (tab == research_ui::TAB && !c.view.art.data.research.is_empty())
                || (tab == "クエスト" && !c.map_on() && !c.view.missions.is_empty())
                || tab == super::player_ui::TAB
                || tab == super::buff_ui::TAB
            {
                heading = heading.child(t.tool(
                    "switch-tech",
                    if c.tech_on() || c.lab_on() || c.route_on() || c.player_on() || c.buff_on() {
                        Icon::List
                    } else if tab == "クエスト" || tab == research_ui::TAB {
                        Icon::ListTree
                    } else {
                        Icon::Gallery
                    },
                    if c.tech_on() || c.lab_on() || c.route_on() || c.player_on() || c.buff_on() {
                        "一覧"
                    } else if tab == "クエスト" {
                        "進行図"
                    } else if tab == research_ui::TAB {
                        "研究ツリー"
                    } else if tab == super::player_ui::TAB {
                        "装備と持ち物の画面"
                    } else if tab == super::buff_ui::TAB {
                        "効果の一覧画面"
                    } else {
                        "配置表"
                    },
                    t.fg,
                    cx,
                    |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.list = !c.view.list;
                            c.page = 0;
                        }
                    },
                ));
            }
            if (matches!(tab, "建築移設" | "位置" | "マップ" | "実績" | "クエスト") || c.map_on())
                && !c.view.art.maps.is_empty()
            {
                heading = heading.child(t.tool(
                    "switch-map",
                    if c.map_on() {
                        Icon::Close
                    } else {
                        Icon::MapPin
                    },
                    if c.map_on() {
                        "地図を閉じる"
                    } else {
                        "地図"
                    },
                    t.fg,
                    cx,
                    |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            if c.map_on() {
                                c.view.group = None;
                                c.view.remember_camera();
                                c.view.before = None;
                                c.view.camera = None;
                            } else {
                                c.show_map();
                            }
                        }
                    },
                ));
            }
        }
        heading
    }

    pub(super) fn item_link(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        act(("link", i), cx, move |e, _| e.jump_field(i))
            .aria_label(tr(format!("{}　{}", c.fields[i].name, c.display(i))))
            .h(px(35.))
            .gap_2()
            .px_2()
            .bg(rgb(t.base))
            .hover(move |d| d.bg(rgb(t.hover)))
            .when_some(c.icon(i, 25., t), |d, img| d.child(img))
            .child(
                txt(c.fields[i].name.clone(), 12., t.fg)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .child(txt(c.display(i), 12., t.dim).max_w(px(75.)).truncate())
            .child(symbol(NEXT, 12., t.dim))
    }
    fn technologies(&self, c: &Console, matching: &[usize], cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let a = &c.view.art.data;
        let mut layout = BTreeMap::<u32, Vec<TechLine>>::new();
        let mut unlocked = 0;
        // The points the staged unlocks cost, normal and ancient.
        let mut staged = [0_i64; 2];
        for tile in &a.technology {
            let Some(&i) = c.view.keys.get(&tile.key) else {
                continue;
            };
            if c.value(i) == "1" {
                unlocked += 1;
                if c.fields[i].value != "1" {
                    staged[usize::from(tile.ancient)] += i64::from(tile.cost);
                }
            }
            add_tech(
                layout.entry(tile.level).or_default(),
                tile.ancient,
                (i, tile.cost),
            );
        }
        let mut ranges = row().flex_none().gap_1();
        let pages = layout
            .keys()
            .last()
            .copied()
            .unwrap_or_default()
            .div_ceil(10) as usize;
        for j in 0..pages {
            let on = c.view.level_page == j;
            ranges = ranges.child(
                act(("tech-range", j), cx, move |e, _| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.view.level_page = j;
                    }
                })
                .aria_label(tr(format!("レベル {} から {}", 1 + 10 * j, 10 + 10 * j)))
                .aria_selected(on)
                .h(px(28.))
                .flex_1()
                .min_w_0()
                .bg(rgb(if on { t.fg } else { t.soft }))
                .hover(move |d| d.bg(rgb(if on { t.primary_hover } else { t.hover })))
                .child(mono(
                    format!("{}〜{}", 1 + 10 * j, 10 + 10 * j),
                    11.,
                    if on { t.surface } else { t.fg },
                )),
            );
        }
        let mut tools = row()
            .gap_1()
            .flex_none()
            .child(mono(
                format!("{unlocked} / {}", a.technology.len()),
                12.,
                t.dim,
            ))
            .child(gap());
        for &i in &c.tabs[c.tab].1 {
            let f = &c.fields[i];
            if c.view.art.data.technology.iter().any(|v| v.key == f.key) {
                continue;
            }
            let ancient = f.name.starts_with("古代");
            let all = f.key == "player/tech/all";
            let name = if all {
                "一括解放".into()
            } else {
                format!(
                    "{} {} pt",
                    if ancient { "古代" } else { "通常" },
                    c.value(i)
                )
            };
            // The game's mark of each kind of point leads its count.
            let mark = (!all)
                .then(|| self.game_ui(pal_edit::assets::TECH_POINTS[usize::from(ancient)]))
                .flatten();
            let spend = staged[usize::from(ancient)];
            let left = c.value(i).trim().parse::<i64>().ok().map(|n| n - spend);
            tools = tools.child(
                t.button(
                    ("tech-switch", i),
                    name,
                    if c.active == Some(i) { t.blue } else { t.dim },
                    cx,
                    move |e, _| e.select_field(i),
                )
                .when_some(mark, |d, mark| {
                    d.flex_row_reverse()
                        .gap_1()
                        .child(img(mark).size(px(20.)).flex_none())
                }),
            );
            // What the staged unlocks would leave, as a reference: the
            // editor stages the unlocks, not the points.
            if let Some(left) = left.filter(|_| !all && spend > 0) {
                tools = tools.child(
                    div()
                        .id(("tech-spend", i))
                        .hint(
                            t,
                            format!("解放予定 {spend} pt　解放後の残り {left} pt（参考値）"),
                        )
                        .child(txt(
                            format!("解放予定 {spend} pt"),
                            12.,
                            if left < 0 { t.gold } else { t.dim },
                        )),
                );
            }
        }
        let filtered = matching.len() != c.tabs[c.tab].1.len();
        let mut table = col().gap_2().min_h_0().flex_1().child(tools);
        if !filtered {
            table = table.child(ranges);
        }
        let mut heading = row()
            .gap_1()
            .flex_none()
            .child(mono("LV", 11., t.dim).w(px(26.)));
        heading = heading
            .child(txt("通常テクノロジー", 12., t.dim).flex_1())
            .child(bold("古代", 12., t.gold));
        let mut list = col()
            .id((
                "tech-grid",
                if filtered { pages } else { c.view.level_page },
            ))
            .scroll_y((filtered, pages, c.view.level_page))
            .flex_1()
            .min_h_0()
            .gap_1();
        let mut count = 0;
        for (lv, slots) in layout
            .into_iter()
            .flat_map(|(lv, lines)| lines.into_iter().map(move |slots| (lv, slots)))
        {
            if filtered && !slots.iter().flatten().any(|(i, _)| matching.contains(i))
                || !filtered && (lv as usize - 1) / 10 != c.view.level_page
            {
                continue;
            }
            count += 1;
            let mut line = row()
                .flex_none()
                .gap_1()
                .child(mono(lv.to_string(), 12., t.dim).w(px(26.)));
            for (j, slot) in slots.into_iter().enumerate() {
                let ancient = j == 8;
                let Some((i, cost)) = slot.filter(|(i, _)| !filtered || matching.contains(i))
                else {
                    line = line.child(div().flex_1().h(px(63.)).rounded_md().bg(rgb(if ancient {
                        t.warn_bg
                    } else {
                        t.hover
                    })));
                    continue;
                };
                let on = c.active == Some(i);
                let open = c.value(i) == "1";
                let ink = if ancient {
                    t.gold
                } else if open {
                    t.success
                } else {
                    t.dim
                };
                line = line.child(
                    act(("tech", i), cx, move |e, _| e.select_field(i))
                        .aria_label(tr(format!(
                            "{}　{}{}",
                            c.fields[i].name,
                            if open { "解放済み" } else { "未解放" },
                            if ancient { "　古代" } else { "" }
                        )))
                        .aria_selected(on)
                        .relative()
                        .h(px(63.))
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .border_1()
                        .border_color(rgb(if on {
                            t.fg
                        } else if ancient {
                            t.warn_border
                        } else {
                            t.line
                        }))
                        .bg(rgb(if on {
                            t.soft
                        } else if ancient {
                            t.warn_bg
                        } else {
                            t.surface
                        }))
                        .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                        .when_some(c.icon(i, 37., t), |d, img| {
                            d.child(img.opacity(if open { 1. } else { 0.5 }))
                        })
                        .child(
                            row()
                                .gap_1()
                                .child(if open {
                                    symbol(CHECK, 12., ink)
                                } else {
                                    symbol(LOCK, 12., ink)
                                })
                                .child(mono(cost.to_string(), 10., ink)),
                        )
                        .when(c.fields[i].value != c.value(i), |d| {
                            d.child(dot(t.blue).absolute().right_1().top_1())
                        }),
                );
            }
            list = list.child(line);
        }
        if count == 0 {
            list = list.child(note("該当する技術はありません。", t.dim));
        }
        table.child(heading).child(list)
    }

    pub(super) fn visual_detail(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let f = &c.fields[i];
        let mut out = col().gap_2().flex_none();
        if c.picking || self.filter.naming {
            return out;
        }
        if let Some(group) = relation_key(f)
            && let Some(indices) = c.view.by_event.get(&group)
            && indices.len() > 1
        {
            let expanded = c.view.expanded == Some(i);
            out = out.child(t.button(
                "relations",
                format!(
                    "{}  {}  {}",
                    tr("関連項目"),
                    indices.len() - 1,
                    if expanded { "−" } else { "+" }
                ),
                t.fg,
                cx,
                move |e, _| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.view.expanded = (!expanded).then_some(i);
                    }
                },
            ));
            if expanded {
                out = out.child(note("未確認の関連項目が残る場合があります", t.dim));
                let mut related = col()
                    .id(("linked-fields", i))
                    .max_h(px(218.))
                    .overflow_y_scroll()
                    .gap_1();
                for &j in indices.iter().filter(|&&j| j != i) {
                    let field = &c.fields[j];
                    let value = if c.value(j) != field.value {
                        format!("{} → {}", field.value, c.display(j))
                    } else {
                        c.display(j)
                    };
                    let label = format!("{} · {}  {}", tr(&field.section), field.name, value);
                    related = related.child(
                        act(("relation", j), cx, move |e, _| e.jump_field(j))
                            .justify_start()
                            .gap_1()
                            .py_1()
                            .aria_label(label.clone())
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .child(Icon::ChevronRight.view(12., t.dim))
                            .child(txt(label, 12., t.fg).min_w_0().whitespace_normal()),
                    );
                }
                out = out.child(related);
            }
        }
        if let Some(slot) = f
            .key
            .strip_prefix("expedition/box/")
            .or_else(|| f.key.strip_prefix("expedition/visiting/"))
            .and_then(|n| n.parse::<u32>().ok())
            && let Some(s) = self.data.as_ref()
            && let Some(p) = s.world.pals.iter().find(|p| {
                p.player == Some(s.player) && p.location == crate::Location::Box && p.slot == slot
            })
            && let Some(&index) = c.view.keys.get(&format!(
                "condition/{}/bIsExcludedFromTeamMission",
                p.setting_id()
            ))
        {
            out = out.child(self.item_link(c, index, cx));
        }
        if f.section == "パルを見せる依頼" {
            let mut pictures = row().gap_2().flex_wrap();
            for key in reward_ids(f) {
                let name = self
                    .game
                    .as_ref()
                    .and_then(|g| g.assets.item(key))
                    .unwrap_or_else(|| key.to_owned());
                pictures = pictures.child(
                    row()
                        .gap_1()
                        .when_some(c.view.badges.get(key), |d, p| {
                            d.child(
                                div()
                                    .relative()
                                    .size(px(26.))
                                    .when_some(self.rarity_mark(key, 5.), |d, mark| d.child(mark))
                                    .child(gpui::img(fitted(p, 26.)).size(px(26.))),
                            )
                        })
                        .child(txt(name, 12., t.fg)),
                );
            }
            out = out.child(pictures);
        }
        if matches!(f.section.as_str(), "NPC報酬" | "パルを見せる依頼")
            && f.key.starts_with("exploration/record/")
            && let Some(&j) = c.view.keys.get(BONUS_INDEX)
        {
            out = out
                .child(self.item_link(c, j, cx))
                .child(note(c.fields[j].detail.clone(), t.dim));
        }
        if f.key.starts_with("exploration/level/lab/") {
            out = out.child(self.research_detail(c, i, cx));
        }
        if let Some(tile) = c.view.art.data.technology.iter().find(|v| v.key == f.key) {
            let mut previous = tile.previous.as_ref();
            let mut seen = BTreeSet::from([i]);
            let mut chain = Vec::new();
            while let Some(key) = previous {
                let Some(&prev) = c.view.keys.get(key) else {
                    out = out.child(note("要確認", t.dim));
                    break;
                };
                if !seen.insert(prev) {
                    out = out.child(note("要確認", t.gold));
                    break;
                }
                chain.push(prev);
                previous = c
                    .view
                    .art
                    .data
                    .technology
                    .iter()
                    .find(|v| &v.key == key)
                    .and_then(|v| v.previous.as_ref());
            }
            if !chain.is_empty() {
                out = out.child(txt("前提テクノロジー", 12., t.dim));
                for prev in chain.into_iter().rev() {
                    out = out.child(self.item_link(c, prev, cx));
                }
            }
            let next = c
                .view
                .art
                .data
                .technology
                .iter()
                .filter(|v| v.previous.as_ref() == Some(&f.key))
                .filter_map(|n| c.view.keys.get(&n.key))
                .collect::<Vec<_>>();
            if !next.is_empty() {
                out = out.child(txt("この技術から解放", 12., t.dim));
            }
            for &j in next {
                out = out.child(self.item_link(c, j, cx));
            }
        }
        if let Some(q) = quest(f) {
            let key = c.primary(i);
            if c.view.expanded != Some(i) {
                if key != i {
                    out = out.child(self.item_link(c, key, cx));
                }
                for &j in c
                    .tabs
                    .iter()
                    .filter(|(name, _)| {
                        matches!(name.as_str(), "NPC加入" | "NPC報酬" | "クエスト報酬")
                    })
                    .flat_map(|(_, rows)| rows)
                    .filter(|&&j| j != i && quest(&c.fields[j]) == Some(q))
                {
                    out = out
                        .child(txt(c.fields[j].section.clone(), 12., t.dim))
                        .child(self.item_link(c, j, cx));
                }
                for (position, &j) in c
                    .tabs
                    .iter()
                    .find(|(k, _)| k == "クエスト")
                    .into_iter()
                    .flat_map(|(_, v)| v)
                    .filter(|&&j| {
                        j != i
                            && c.fields[j].key.starts_with("player/active/")
                            && quest(&c.fields[j]) == Some(q)
                    })
                    .enumerate()
                {
                    if position == 0 {
                        out = out.child(txt("現在の目的", 12., t.dim));
                    }
                    out = out.child(self.item_link(c, j, cx));
                }
                if let Some(&npc) = c
                    .view
                    .keys
                    .get(&format!("player/npc/{q}"))
                    .filter(|n| **n != i)
                {
                    out = out
                        .child(txt("NPC の出現条件", 12., t.dim))
                        .child(self.item_link(c, npc, cx));
                }
            }
            if let Some(steps) = c.view.art.data.missions.get(q).filter(|s| !s.is_empty()) {
                let current = c.stage(key);
                let done = c.completed(key);
                out = out
                    .child(t.line())
                    .child(bold("ミッションの進行", 13., t.fg));
                let mut target_index = 0;
                for (stage, objectives) in steps.iter().enumerate() {
                    let active = current == Some(stage);
                    let past = done || current.is_some_and(|n| n > stage);
                    let ink = if active {
                        t.blue
                    } else if past {
                        t.success
                    } else {
                        t.dim
                    };
                    let mut card = col()
                        .gap_1()
                        .p_2()
                        .bg(rgb(if active { t.soft } else { t.base }))
                        .rounded_md()
                        .flex_none()
                        .child(
                            row()
                                .gap_2()
                                .child(mono(format!("{:02}", stage + 1), 12., ink))
                                .child(if active {
                                    bold("進行中", 12., ink)
                                } else if past {
                                    txt("通過", 12., ink)
                                } else {
                                    txt("目標", 12., ink)
                                }),
                        );
                    for o in objectives {
                        card = card.child(note(o.name.clone(), t.fg));
                        for &at in &o.targets {
                            target_index += 1;
                            card = card.child(self.target_button(
                                c,
                                Pin {
                                    field: key,
                                    stage: Some(stage),
                                    at,
                                },
                                target_index,
                                cx,
                            ));
                        }
                    }
                    out = out.child(card);
                }
            }
            if let Some(next) = c.view.art.data.successors.get(q) {
                for &j in next.iter().filter_map(|k| c.view.missions.get(k)) {
                    out = out
                        .child(txt("後続ミッション", 12., t.dim))
                        .child(self.item_link(c, j, cx));
                }
            }
        } else {
            if let Some(a) = c.view.anchors.get(&i) {
                let mut axes = row().gap_1().flex_wrap().flex_none();
                for (name, j) in [("X", Some(a.x)), ("Y", Some(a.y)), ("Z", a.z)] {
                    if let Some(j) = j {
                        axes = axes.child(t.button(
                            ("coord", j),
                            format!("{name} {}", label(&c.fields[j], c.value(j))),
                            if i == j { t.blue } else { t.fg },
                            cx,
                            move |e, _| e.select_field(j),
                        ));
                    }
                }
                out = out.child(txt("内部座標  ·  cm", 12., t.dim)).child(axes);
            }
            if let Some((z, heights)) = c.floors(i) {
                let mut levels = row().gap_1().flex_none().flex_wrap();
                for (n, height) in heights.into_iter().enumerate() {
                    let selected = c
                        .group()
                        .map_or_else(|| c.value(z) == height.to_string(), |g| g.z == height);
                    levels = levels.child(t.button(
                        ("floor", n),
                        height.to_string(),
                        if selected { t.blue } else { t.dim },
                        cx,
                        move |e, _| e.set_floor(z, height),
                    ));
                }
                out = out
                    .child(txt("接地 Z を指定  ·  cm", 12., t.dim))
                    .child(levels);
                if c.map_on() {
                    out=out.child(t.help("floor-info","複数選択・階層図","同じ階の設備を点・矩形・表示範囲で追加します。Shift＋クリックで基準設備の移設先を指定します。Z の欄で別の階を選べます。図面は読み込み時の配置、余白は概算です。",cx));
                }
            }
            for (n, pin) in c.coordinates(i).into_iter().enumerate() {
                out = out.child(self.target_button(c, pin, n + 1, cx));
            }
        }
        out
    }
    fn target_button(&self, c: &Console, pin: Pin, n: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some((b, _)) = c
            .view
            .art
            .maps
            .iter()
            .find(|(b, _)| b.project(pin.at).is_some())
        else {
            return note("地図範囲外・位置未確認", t.dim);
        };
        let name = if b.tree { "世界樹" } else { "地上" };
        let [x, y, z] = pin.at;
        let label = if c.view.anchors.contains_key(&pin.field) {
            format!("{name}の地図で見る")
        } else {
            format!("{name}　{x:.0}, {y:.0}, {z:.0}")
        };
        let owner = &c.fields[pin.field].name;
        let point = if let Some(stage) = pin.stage {
            format!("{owner}　段階 {}　目標 {n}", stage + 1)
        } else {
            format!("{owner}　地点 {n}")
        };
        let speech = format!("{point}　{name}　{x:.0}, {y:.0}, {z:.0}　地図で見る");
        row().flex_none().child(
            t.button(("target", n), label, t.blue, cx, move |e, _| {
                if let Panel::Settings(c) = &mut e.panel {
                    c.focus_point(pin, true);
                }
            })
            .aria_label(tr(speech))
            .w_full(),
        )
    }
    pub(super) fn center_visual(
        &self,
        c: &Console,
        matching: &[usize],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if c.route_on() {
            return Some(self.routes(c, matching, cx));
        }
        if c.tech_on() {
            return Some(self.technologies(c, matching, cx));
        }
        if c.lab_on() {
            return Some(self.research_tree(c, matching, cx));
        }
        if c.map_on() {
            return Some(self.world_map(c, window, cx));
        }
        None
    }
    fn stage_xy(&mut self) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let Some((a, xy)) = c.destination() else {
            return;
        };
        let values = [(a.x, xy[0].to_string()), (a.y, xy[1].to_string())];
        for (i, v) in &values {
            if let Err(e) = c.fields[*i].check(v) {
                self.warn(e.to_string());
                return;
            }
        }
        for (i, v) in values {
            if let Err(e) = c.set(i, v) {
                self.warn(e.to_string());
                return;
            }
        }
        if let Some(cam) = &mut c.view.camera {
            cam.cursor = None;
        }
        self.notice =
            "X・Y を変更予定に追加しました。高さは変わりません。Z と接地条件を確認してください"
                .into();
        self.warning = false;
    }

    // GPUI caches rendered textures independently of their Arc. Release
    // the previous map after each change to keep the GPU footprint bounded.
    pub(super) fn replace_preview(&mut self, i: usize, v: String, cx: &mut Context<Self>) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let previous = c.view.fog.get(&i).cloned();
        self.setting_value(i, v);
        if !self.warning
            && let Some(image) = previous
        {
            cx.drop_image(image, None);
        }
    }
    pub(super) fn fog_controls(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let f = &c.fields[i];
        let Control::Fog(mask) = &f.control else {
            return col();
        };
        let value = c.value(i);
        let side = mask.side();
        let tree = f.key == "exploration/local/mask/Tree";
        let mut out = col().flex_none().gap_2();
        if c.view.before == Some(i) && c.map_on() && value != f.value {
            return out.child(note("参照のみ", t.dim));
        }
        let undo = mask.undo(value);
        if value != f.value && undo.is_none() {
            return out.child(note(
                "範囲を選ぶには、先に全域の変更を戻してください。",
                t.dim,
            ));
        }
        if let Some(sheet) = c.view.art.maps.iter().position(|(b, _)| b.tree == tree)
            && c.view.fog.contains_key(&i)
        {
            let cam = c.camera().filter(|cam| cam.sheet == sheet);
            let area = cam.and_then(|cam| cam.area);
            let mut row1 = row().flex_wrap().gap_1().child(t.button(
                "fog-start",
                if area.is_some() {
                    "選択を解除"
                } else {
                    "地図の 2 点で指定"
                },
                t.fg,
                cx,
                move |e, _| {
                    let mut next = cam.unwrap_or_else(|| Camera::full(sheet));
                    next.cursor = None;
                    next.area = area.is_none().then_some(Area::Start);
                    e.set_camera(next);
                },
            ));
            if let Some(mut cam) = cam.filter(|cam| cam.zoom > 1.) {
                cam.cursor = None;
                cam.area = Some(cam.viewport(side));
                row1 = row1.child(t.button(
                    "fog-viewport",
                    "表示範囲を選択",
                    t.fg,
                    cx,
                    move |e, _| e.set_camera(cam),
                ));
            }
            out = out
                .child(self.brush_controls(cam.unwrap_or_else(|| Camera::full(sheet)), cx))
                .child(row1);
            if let Some(Area::Selected(rect)) = area {
                let [x, y, r, b] = rect;
                out = out.child(mono(
                    format!("({x}, {y})   {} × {} px", r - x, b - y),
                    12.,
                    t.fg,
                ));
                let mut actions = row().flex_wrap().gap_1();
                for (id, title, reveal) in [
                    ("fog-reveal", "霧を晴らす", true),
                    ("fog-cover", "霧で覆う", false),
                ] {
                    actions = actions.child(t.button(id, title, t.blue, cx, move |e, cx| {
                        let Panel::Settings(c) = &e.panel else { return };
                        let Control::Fog(mask) = &c.fields[i].control else {
                            return;
                        };
                        match mask.append(c.value(i), rect, reveal) {
                            Ok(next) => e.replace_preview(i, next, cx),
                            Err(error) => e.warn(error.to_string()),
                        }
                    }));
                }
                out = out.child(actions);
            } else {
                let hint = match area {
                    Some(Area::Brush(true, _)) => "地図上でドラッグして霧を晴らします。",
                    Some(Area::Brush(false, _)) => "地図上でドラッグして霧で覆います。",
                    Some(Area::Start) => "地図上で四角形の最初の角をクリックしてください。",
                    Some(Area::Corner(_)) => "反対側の角をクリックしてください。",
                    _ => "暗い部分が霧です。地図を拡大すると表示範囲も選択できます。",
                };
                out = out.child(note(hint, t.dim));
            }
        } else {
            out = out.child(note(
                "この地図の画像が読み込めないため、範囲指定はできません。",
                t.dim,
            ));
        }
        if let Some(previous) = undo {
            let previous = previous.to_string();
            out = out.child(t.button(
                "fog-undo",
                "直前の範囲を戻す",
                t.dim,
                cx,
                move |e, cx| e.replace_preview(i, previous.clone(), cx),
            ));
        } else if c.view.camera.is_none_or(|cam| cam.area.is_none()) {
            out = out
                .child(t.line())
                .child(txt("全域の変更", 12., t.dim))
                .child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .child(t.button("fog-open", "全面表示", t.fg, cx, move |e, cx| {
                            e.replace_preview(i, "open".into(), cx)
                        }))
                        .child(t.button(
                            "fog-close",
                            "全面を霧で覆う",
                            t.fg,
                            cx,
                            move |e, cx| e.replace_preview(i, "closed".into(), cx),
                        )),
                );
        }
        out
    }
    fn world_map(&self, c: &Console, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let cam = c.view.camera.unwrap();
        let (bounds, photo) = &c.view.art.maps[cam.sheet];
        let bounds = *bounds;
        let size = window.viewport_size();
        let active = c.active.map(|i| c.primary(i));
        let fog = active.and_then(|i| {
            let f = &c.fields[i];
            let Control::Fog(mask) = &f.control else {
                return None;
            };
            if (f.key == "exploration/local/mask/Tree") != bounds.tree {
                return None;
            }
            let images = if c.view.before == Some(i) {
                &c.view.initial_fog
            } else {
                &c.view.fog
            };
            Some((mask.side(), images.get(&i)?))
        });
        let selecting = fog.filter(|_| cam.area.is_some()).map(|(n, _)| n);
        let floor = active.and_then(|i| c.floor_preview(i));
        let max_zoom = if floor
            .as_ref()
            .is_some_and(|f| bounds.project(f.target.xyz).is_some())
        {
            2048.
        } else {
            16.
        };
        let mut cam = cam;
        cam.zoom = cam.zoom.min(max_zoom);
        let mut tools = row().gap_1().flex_none().flex_wrap();
        if c.view.saved_camera.is_some() {
            tools = tools.child(t.tool(
                "last-camera",
                Icon::ArrowLeft,
                "前の表示に戻る",
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Settings(c) = &mut e.panel
                        && let Some((cam, layers)) = c.view.saved_camera.take()
                    {
                        c.view.remember_camera();
                        c.view.camera = Some(cam);
                        c.view.layers = layers;
                        c.view.trace.clear();
                        c.view.before = None;
                    }
                },
            ));
        }
        if let Some(i) = active
            && fog.is_some()
            && c.value(i) != c.fields[i].value
            && cam.area.is_none()
        {
            let before = c.view.before == Some(i);
            tools = tools.child(
                t.button(
                    "before-mask",
                    if before { "反映前" } else { "反映後" },
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.before = (!before).then_some(i);
                        }
                    },
                )
                .hint(t, "比較")
                .aria_label(format!(
                    "{} · {}",
                    tr("比較"),
                    tr(if before { "反映前" } else { "反映後" })
                )),
            );
        }
        for (j, (map, _)) in c.view.art.maps.iter().enumerate() {
            tools = tools.child(
                t.button(
                    ("sheet", j),
                    if map.tree { "世界樹" } else { "地上" },
                    if j == cam.sheet { t.blue } else { t.dim },
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.choose_sheet(j);
                        }
                    },
                )
                .checked(Role::RadioButton, j == cam.sheet)
                .when(j == cam.sheet, |d| {
                    d.bg(rgb(t.soft)).border_1().border_color(rgb(t.fg))
                }),
            );
        }
        if let Some(f) = &floor
            && let Some(uv) = bounds.project(f.target.xyz)
        {
            let center = bounds.project([f.center[0], f.center[1], 0.]).unwrap_or(uv);
            let zoom = ((bounds.max[0] - bounds.min[0]) / (2.25 * f.radius))
                .log2()
                .floor()
                .exp2()
                .clamp(1., 2048.);
            tools = tools.child(t.tool(
                "camp-map",
                Icon::Camp,
                "拠点全体を表示",
                t.dim,
                cx,
                move |e, _| {
                    let mut next = cam;
                    next.zoom = zoom;
                    next.recenter(center);
                    e.set_camera(next);
                },
            ));
        }
        let overlay = floor.filter(|f| cam.zoom >= 32. && bounds.project(f.target.xyz).is_some());
        let building = overlay.is_some();
        let layered = c.tabs[c.tab].0 == "マップ" && selecting.is_none() && !building;
        // At full extent the whole square is visible. Zoomed views can
        // use the extra horizontal room.
        let room_w = (f32::from(size.width) - 574.).clamp(196., 1800.);
        let header_height = if building {
            357.
        } else if layered {
            // One line of chips, and 30 px for each line more.
            325. + 30. * Self::layer_rows(c, bounds.tree, room_w) as f32
        } else {
            321.
        };
        let room_h = (f32::from(size.height) - header_height).clamp(196., 1100.);
        let side = room_w.min(if cam.zoom <= 1. {
            room_h
        } else {
            room_h * 1.34
        });
        let (view_w, view_h) = (side, side.min(room_h));
        let aspect = [1., f64::from(view_h / side)];
        c.view.frame.set(aspect);
        let cam = cam.fit(aspect);
        tools = tools
            .child(gap())
            .child(
                t.tool("zoom-out", Icon::Minus, "縮小", t.fg, cx, move |e, _| {
                    e.zoom_map(0.5, max_zoom)
                }),
            )
            .child(mono(format!("×{}", cam.zoom as u32), 12., t.fg))
            .child(
                t.tool("zoom-in", Icon::Plus, "拡大", t.fg, cx, move |e, _| {
                    e.zoom_map(2., max_zoom)
                }),
            )
            .child(
                t.tool("full", Icon::Maximize, "全域", t.dim, cx, move |e, _| {
                    e.set_camera(Camera::full(cam.sheet))
                }),
            );
        let mut pins = vec![];
        let mut tiles = BTreeSet::new();
        let mut centers = Vec::new();
        let plan = c.marker_plan().ok();
        let mut points = c.map_pins();
        if let Some((i, plan)) = &plan {
            for &[x, y, _] in &plan.add {
                points.push(Pin {
                    field: *i,
                    at: [x as f64, y as f64, 0.],
                    stage: None,
                });
            }
        }
        for p in points {
            if selecting.is_some() || building && active != Some(p.field) {
                continue;
            }
            let Some(uv) = bounds.project(p.at) else {
                continue;
            };
            let [u, v] = cam.place(uv);
            if !cam.inside([u, v]) {
                continue;
            }
            let x = u as f32 * side;
            let y = v as f32 * side;
            let selected = active == Some(p.field);
            let primary = selected && (p.stage == cam.stage || cam.stage.is_none());
            let key = &c.fields[p.field].key;
            let color = if key == pins::FIELD {
                t.blue
            } else if plan.as_ref().is_some_and(|(_, plan)| {
                c.pin_no(p.field)
                    .is_some_and(|id| plan.remove.contains(&id))
            }) {
                0xff438c
            } else if key.starts_with("structures/") {
                0x50d6cc
            } else if key.starts_with("player/position/") {
                0x6cafff
            } else if p.stage.is_some() {
                0xffce61
            } else if key.contains("BossDefeat") {
                0xff7979
            } else {
                0xfafafa
            };
            if !selected && !tiles.insert(((x / 6.) as i32, (y / 6.) as i32)) {
                continue;
            }
            if primary {
                centers.push(p.at);
            }
            pins.push((selected, primary, x, y, color, p));
        }
        pins.sort_by_key(|p| (p.0, p.1));
        let top_left = cam.place([0., 0.]);
        let origin = std::rc::Rc::new(std::cell::Cell::new(point(px(0.), px(0.))));
        let measured = origin.clone();
        let mut map = div()
            .id("world-atlas")
            .relative()
            .w(px(view_w))
            .h(px(view_h))
            .flex_none()
            .overflow_hidden()
            .rounded_md()
            .bg(rgb(0x173249))
            .cursor_crosshair()
            .child(
                canvas(move |b, _, _| measured.set(b.origin), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                img(photo.clone())
                    .absolute()
                    .size(px(side * cam.zoom as f32))
                    .left(px(top_left[0] as f32 * side))
                    .top(px(top_left[1] as f32 * side)),
            );
        map = self.map_detail(c, cam, map, side, window, cx);
        if let Some((n, image)) = fog {
            map = map.child(
                img(image.clone())
                    .absolute()
                    .size(px(side * cam.zoom as f32))
                    .left(px(top_left[0] as f32 * side))
                    .top(px(top_left[1] as f32 * side)),
            );
            let point = |x: usize, y: usize| {
                cam.place([x as f64 / n as f64, y as f64 / n as f64])
                    .map(|v| v as f32 * side)
            };
            match cam.area {
                Some(Area::Brush(reveal, r)) => {
                    let size = (side * cam.zoom as f32 / n as f32 * (2 * r + 1) as f32).max(3.);
                    for &[x, y] in &c.view.trace {
                        let [x, y] = cam
                            .place([(x as f64 + 0.5) / n as f64, (y as f64 + 0.5) / n as f64])
                            .map(|v| v as f32 * side);
                        map = map.child(
                            div()
                                .absolute()
                                .left(px(x - size / 2.))
                                .top(px(y - size / 2.))
                                .size(px(size))
                                .rounded_full()
                                .bg(gpui::rgba(if reveal { 0x78ddff88 } else { 0x141a32aa })),
                        );
                    }
                }
                Some(Area::Corner([x, y])) => {
                    let [a, b] = point(x, y);
                    let radius = (cam.zoom as f32 * side / n as f32) * 0.5;
                    map = map.child(
                        div()
                            .absolute()
                            .left(px(a + radius - 5.))
                            .top(px(b + radius - 5.))
                            .size(px(10.))
                            .rounded_full()
                            .bg(rgb(0x3b82f6))
                            .border_2()
                            .border_color(rgb(0xffffff)),
                    );
                }
                Some(Area::Selected([x, y, r, b])) => {
                    let [left, top] = point(x, y);
                    let [right, bottom] = point(r, b);
                    map = map.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px((right - left).max(2.)))
                            .h(px((bottom - top).max(2.)))
                            .bg(gpui::rgba(0x3b82f648))
                            .border_2()
                            .border_color(rgb(0x9ccfff)),
                    );
                }
                _ => {}
            }
        }
        if let Some(i) = active
            && let Some(anchor) = c.view.anchors.get(&i)
            && [anchor.x, anchor.y]
                .into_iter()
                .any(|n| c.fields[n].value != c.value(n))
            && let (Ok(x), Ok(y)) = (
                c.fields[anchor.x].value.parse(),
                c.fields[anchor.y].value.parse(),
            )
            && let Some(uv) = bounds.project([
                x,
                y,
                anchor
                    .z
                    .and_then(|z| c.fields[z].value.parse().ok())
                    .unwrap_or_default(),
            ])
            && cam.inside(cam.place(uv))
        {
            let [x, y] = cam.place(uv).map(|v| v as f32 * side);
            map = map.child(
                div()
                    .absolute()
                    .left(px(x - 9.))
                    .top(px(y - 9.))
                    .size(px(18.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(t.fg))
                    .bg(rgb(t.surface))
                    .id("original-location")
                    .hint(t, "反映前"),
            );
        }
        let mut dots = Vec::new();
        if let Some(floor) = overlay
            && let Some(p) = active.and_then(|j| c.coordinates(j).first().copied())
        {
            let projection = floor_ui::Projection { cam, bounds, side };
            let mut marks = c.marks(projection);
            dots = std::mem::take(&mut marks.dots);
            map = map.child(projection.draw(floor, p.at, marks));
            for &(no, x, y, chosen) in &dots {
                if c.group().is_some_and(|g| g.anchor == no) {
                    continue;
                }
                let size = if chosen { 12. } else { 8. };
                let name = c
                    .view
                    .keys
                    .get(&format!("structures/move/{no}/x"))
                    .map(|&i| c.fields[i].name.trim_end_matches(" X"))
                    .unwrap_or_default();
                map = map.child(
                    div()
                        .id(("shift-member", no))
                        .cursor_pointer()
                        .hint(
                            t,
                            format!(
                                "{}　{}",
                                name,
                                if chosen {
                                    "選択を解除"
                                } else {
                                    "選択に追加"
                                }
                            ),
                        )
                        .absolute()
                        .left(px(x - size / 2.))
                        .top(px(y - size / 2.))
                        .size(px(size))
                        .rounded_full()
                        .bg(rgb(if chosen { 0x157aff } else { 0x62d6be }))
                        .border_1()
                        .border_color(rgb(if chosen { 0xffffff } else { 0x111111 })),
                );
            }
        }
        if layered {
            map = self.layer_marks(c, map, bounds, cam, side, cx);
        }
        for &(selected, primary, x, y, color, _) in &pins {
            let d = if primary {
                15.
            } else if selected {
                11.
            } else {
                7.
            };
            let mut mark = div()
                .absolute()
                .left(px(x - d / 2.))
                .top(px(y - d / 2.))
                .size(px(d))
                .rounded_full()
                .border_1()
                .border_color(rgb(0x142330))
                .bg(rgb(color));
            if selected {
                mark = mark.border_2().border_color(rgb(0xffffff)).shadow_md();
                if primary {
                    mark = mark.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(3.))
                            .size(px(5.))
                            .rounded_full()
                            .bg(rgb(0x121212)),
                    );
                }
            }
            map = map.child(mark);
        }
        if let Some(xy) = cam.cursor
            && let Some(uv) = bounds.project([xy[0] as f64, xy[1] as f64, 0.])
        {
            let [x, y] = cam.place(uv).map(|p| p as f32 * side);
            map = map.child(
                div()
                    .absolute()
                    .top(px(y - 11.))
                    .left(px(x - 11.))
                    .size(px(22.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(0xff438c))
                    .shadow_md()
                    .child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .left(px(8.))
                            .size(px(2.))
                            .bg(rgb(0xffffff)),
                    ),
            );
        }
        let region = c.view.region.filter(|_| building && c.group().is_some());
        if let Some(floor_ui::Region::Corner(projection)) = region {
            let [x, y] = cam.place(projection).map(|v| v as f32 * side);
            map = map.child(
                div()
                    .absolute()
                    .left(px(x - 6.))
                    .top(px(y - 6.))
                    .size(px(12.))
                    .bg(rgb(0x157aff))
                    .border_2()
                    .border_color(rgb(0xffffff)),
            );
        }
        let at = move |pos: gpui::Point<Pixels>| {
            let delta = pos - origin.get();
            [
                f64::from(f32::from(delta.x) / side),
                f64::from(f32::from(delta.y) / side),
            ]
        };
        if let Some(n) = selecting
            && let Some(i) = active
            && matches!(cam.area, Some(Area::Brush(..)))
        {
            let trace = at.clone();
            map = map
                .on_mouse_move(cx.listener(move |e, ev: &MouseMoveEvent, _, cx| {
                    if ev.pressed_button == Some(MouseButton::Left)
                        && let Panel::Settings(c) = &mut e.panel
                        && !c.view.trace.is_empty()
                    {
                        c.trace(i, trace(ev.position), n, false);
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |e, _: &MouseUpEvent, _, cx| e.finish_stroke(i, cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |e, _: &MouseUpEvent, _, cx| e.finish_stroke(i, cx)),
                );
        }
        let click = at.clone();
        let press = at.clone();
        if selecting.is_none() {
            // Dragging the map pans it; a press that barely moves is a click.
            map = map
                .on_mouse_move(cx.listener(move |e, ev: &MouseMoveEvent, _, cx| {
                    if ev.pressed_button == Some(MouseButton::Left)
                        && let Panel::Settings(c) = &mut e.panel
                        && let Some((start, from)) = c.view.drag
                    {
                        let moved = ev.position - start;
                        let far = f32::from(moved.x).hypot(f32::from(moved.y)) >= DRAG;
                        if far || c.view.camera.is_some_and(|v| v.center != from) {
                            let mut next = cam;
                            next.pan(
                                from,
                                [
                                    f64::from(f32::from(moved.x) / side),
                                    f64::from(f32::from(moved.y) / side),
                                ],
                            );
                            c.view.camera = Some(next);
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|e, _: &MouseUpEvent, _, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.drag = None;
                        }
                    }),
                );
        }
        map = map
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, evt: &MouseDownEvent, _, cx| {
                    if e.busy || e.filter.naming {
                        return;
                    }
                    let pos = press(evt.position);
                    if let Some(n) = selecting {
                        if let Panel::Settings(c) = &mut e.panel
                            && let Some(current) = &mut c.view.camera
                            && current.sheet == cam.sheet
                            && current.area.is_some()
                        {
                            current.aspect = cam.aspect;
                            if matches!(current.area, Some(Area::Brush(..)))
                                && let Some(i) = active
                            {
                                c.trace(i, pos, n, true);
                            } else {
                                current.corner(pos, n);
                            }
                            cx.notify();
                        }
                    } else if let Panel::Settings(c) = &mut e.panel {
                        c.view.drag = Some((evt.position, cam.center));
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |e, evt: &MouseUpEvent, _, cx| {
                    if e.busy || e.filter.naming || selecting.is_some() {
                        return;
                    }
                    let Panel::Settings(c) = &mut e.panel else {
                        return;
                    };
                    let Some((start, _)) = c.view.drag.take() else {
                        return;
                    };
                    let moved = evt.position - start;
                    if f32::from(moved.x).hypot(f32::from(moved.y)) >= DRAG {
                        cx.notify();
                        return;
                    }
                    let pos = click(start);
                    let nearest = pins
                        .iter()
                        .rev()
                        .map(|p| {
                            (
                                p.5,
                                (pos[0] as f32 * side - p.2).hypot(pos[1] as f32 * side - p.3),
                            )
                        })
                        .filter(|(_, d)| *d <= 6.)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Panel::Settings(c) = &mut e.panel {
                        let mut next = cam;
                        if region.is_some() {
                            c.add_region(cam.uv(pos), bounds);
                        } else if building && c.group().is_some() {
                            let nearest = dots
                                .iter()
                                .map(|&(no, x, y, _)| {
                                    (
                                        no,
                                        (pos[0] as f32 * side - x).hypot(pos[1] as f32 * side - y),
                                    )
                                })
                                .filter(|&(_, d)| d <= 8.)
                                .min_by(|a, b| a.1.total_cmp(&b.1));
                            if let Some((no, _)) = nearest.filter(|_| !evt.modifiers.shift) {
                                c.mark_member(no);
                            } else {
                                next.cursor = bounds.unproject(cam.uv(pos));
                            }
                        } else if let Some((p, _)) = nearest.filter(|_| !evt.modifiers.shift) {
                            c.view.group = None;
                            if let Some(tab) = c
                                .tabs
                                .iter()
                                .position(|(k, _)| *k == c.fields[p.field].section)
                            {
                                if c.tab != tab {
                                    c.select_tab(tab);
                                }
                                e.filter.clear();
                                c.page = c.tabs[tab]
                                    .1
                                    .iter()
                                    .position(|&x| x == p.field)
                                    .unwrap_or_default()
                                    / CHUNK;
                            }
                            c.active = Some(p.field);
                            next.stage = p.stage;
                            next.cursor = None;
                        } else {
                            next.cursor = bounds.unproject(cam.uv(pos));
                        }
                        c.view.camera = Some(next);
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(move |e, ev: &ScrollEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                if e.busy || e.filter.naming || dy == 0. {
                    return;
                }
                let mut next = cam;
                if let Panel::Settings(c) = &e.panel
                    && !c.view.trace.is_empty()
                {
                    cx.stop_propagation();
                    return;
                }
                next.zoom_at(if dy > 0. { 2. } else { 0.5 }, at(ev.position), max_zoom);
                e.set_camera(next);
                cx.notify();
            }))
            // The keyboard does what the mouse does: arrows pan, + and −
            // zoom, and Enter marks the point at the centre.
            .press(("world-atlas", 0usize), cx)
            .map(keys_ui::above_map)
            .role(Role::Group)
            .aria_label(tr(
                if region.is_some()
                    || selecting.is_some() && !matches!(cam.area, Some(Area::Brush(..)))
                {
                    "地図　矢印キーで移動・Enter で中央を範囲の端に指定"
                } else if selecting.is_some() {
                    "地図　矢印キーで移動・Enter で中央を塗る"
                } else {
                    "地図　矢印キーで移動・＋と−で拡大縮小・Enter で中央を地点に指定"
                },
            ))
            .on_key_down(cx.listener(move |e, k: &KeyDownEvent, _, cx| {
                let m = k.keystroke.modifiers;
                if e.busy || e.filter.naming || m.control || m.alt || m.platform {
                    return;
                }
                let mut next = cam;
                let step = 0.15;
                if (selecting.is_some() || region.is_some())
                    && matches!(k.keystroke.key.as_str(), "left" | "right" | "up" | "down")
                {
                    if next.zoom <= 1. {
                        next.zoom = 2.;
                    }
                    if let Some(Area::Selected([x, y, ..])) = next.area {
                        next.area = Some(Area::Corner([x, y]));
                    }
                }
                match k.keystroke.key.as_str() {
                    "left" => next.pan(cam.center, [step * cam.aspect[0], 0.]),
                    "right" => next.pan(cam.center, [-step * cam.aspect[0], 0.]),
                    "up" => next.pan(cam.center, [0., step * cam.aspect[1]]),
                    "down" => next.pan(cam.center, [0., -step * cam.aspect[1]]),
                    "+" | "=" | "add" => next.zoom_at(2., cam.middle(), max_zoom),
                    "-" | "subtract" => next.zoom_at(0.5, cam.middle(), max_zoom),
                    "enter" | "space" if region.is_some() => {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.add_region(cam.center, bounds);
                        }
                    }
                    "enter" | "space" if selecting.is_some() => {
                        if let Some(Area::Brush(..)) = cam.area {
                            if let (Some(i), Some(n)) = (active, selecting)
                                && let Panel::Settings(c) = &mut e.panel
                                && c.view.trace.is_empty()
                            {
                                c.trace(i, cam.middle(), n, true);
                                e.finish_stroke(i, cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        if let Some(n) = selecting {
                            next.corner(cam.middle(), n);
                        }
                    }
                    "enter" | "space" if selecting.is_none() && region.is_none() => {
                        next.cursor = bounds.unproject(cam.uv(cam.middle()));
                    }
                    _ => return,
                }
                cx.stop_propagation();
                e.set_camera(next);
                cx.notify();
            }));
        let mut strip = row().gap_2().flex_none().h(px(30.));
        if let Some(phase) = region {
            strip = strip.child(note(
                match phase {
                    floor_ui::Region::Start => "追加範囲の 1 点目を選択",
                    floor_ui::Region::Corner(_) => "対角の 2 点目を選択",
                },
                t.fg,
            ));
        } else if let Some(area) = cam.area.filter(|_| selecting.is_some()) {
            strip = strip.child(note(
                match area {
                    Area::Brush(true, _) => "ドラッグで晴らす",
                    Area::Brush(false, _) => "ドラッグで覆う",
                    Area::Start => "地図の 1 点目を選んでください",
                    Area::Corner(_) => "対角の 2 点目を選んでください",
                    Area::Selected(_) => "選択中の範囲を右側のボタンで変更できます",
                },
                t.fg,
            ));
        } else if let Some([x, y]) = cam.cursor {
            strip = strip
                .child(mono(format!("X {x}   Y {y}"), 12., t.fg))
                .child(gap())
                .child(t.tool(
                    "center-map",
                    Icon::Target,
                    "指定地点を中心に表示",
                    t.dim,
                    cx,
                    move |e, _| {
                        if let Some(uv) = bounds.project([x as f64, y as f64, 0.]) {
                            let mut next = cam;
                            next.recenter(uv);
                            e.set_camera(next);
                        }
                    },
                ));
            if !self.filter.naming
                && (building || c.group().is_none())
                && let Some((a, _)) = c.destination()
                && (self.mode == Mode::Cheat || c.fields[a.x].section != "位置")
            {
                if let Some(g) = c.group() {
                    strip = strip.child(t.tool(
                        "apply-shift",
                        Icon::Move,
                        format!("{} 台を一括移設予定に追加", g.ids.len()),
                        t.blue,
                        cx,
                        |e, _| e.shift_group(),
                    ));
                } else {
                    strip = strip.child(t.tool(
                        "apply-xy",
                        Icon::Check,
                        "X・Y を指定",
                        t.blue,
                        cx,
                        |e, _| e.stage_xy(),
                    ));
                }
            }
        } else if let Some([x, y, _]) = centers.first() {
            strip = strip.child(mono(format!("X {x:.0}   Y {y:.0}   cm"), 12., t.fg));
        } else {
            strip = strip.child(note("地点を選択すると内部座標を表示します", t.dim));
        }
        let pins_enabled = c.tabs[c.tab].0 == "マップ"
            && !bounds.tree
            && selecting.is_none()
            && !self.filter.naming;
        if pins_enabled {
            strip = self.pin_tools(c, strip, cam, cx);
        }
        let mut legend = row().flex_none().gap_2().justify_center();
        let keys: &[(u32, &str)] = if selecting.is_some() {
            &[(0x173249, "霧"), (0x9ccfff, "選択範囲")]
        } else if building && c.group().is_some() {
            &[
                (0x62d6be, "同じ階"),
                (0x157aff, "選択中"),
                (0xff7979, "障害物"),
                (0xf5b734, "指定先"),
            ]
        } else if building {
            &[
                (0x50d6cc, "支持床"),
                (0xff7979, "障害物"),
                (0x69cbf5, "選択設備"),
                (0xf5b734, "指定先"),
            ]
        } else {
            &[
                (0x6cafff, "自分"),
                (0x50d6cc, "設備"),
                (0xffce61, "目標"),
                (0xff7979, "ボス"),
                (0xd1d1d1, "ピン"),
            ]
        };
        for &(color, name) in keys {
            let mark = match name {
                "自分" | "選択中" => "●",
                "設備" | "支持床" | "霧" => "■",
                "ボス" | "障害物" => "▲",
                "目標" | "指定先" | "選択範囲" => "◆",
                _ => "○",
            };
            legend = legend
                .child(txt(mark, 11., color))
                .child(txt(name, 11., t.dim));
        }
        let mut header = col().flex_none().gap_1().child(tools);
        if layered {
            header = header.child(self.layer_chips(c, bounds.tree, cx));
        }
        if building
            && let Some(j) = active
            && let Some(no) = c.object_no(j)
            && let Some((z, _)) = c.floors(j)
            && let Ok(height) = c.value(z).parse()
        {
            header = header.child(self.floor_buttons(c, no, height, cx));
        }
        col()
            .min_h_0()
            .flex_1()
            .gap_2()
            .child(header)
            .child(row().flex_1().min_h_0().justify_center().child(map))
            .child(if pins_enabled && cam.cursor.is_some() && c.marker_plan().is_ok() {self.pin_choices(c,cx)}else{legend})
            .child(strip)
            .child(
                txt(
                    if selecting.is_some() {
                        "ホイールで拡大縮小　·　左上が画像の原点"
                    } else if c.group().is_some() {
                        "点で追加・解除　·　Shift＋クリックで移設先を指定"
                    } else {
                        "ホイールか＋−で拡大縮小　·　ドラッグか矢印キーで移動　·　Shift＋クリックか Enter で地点を指定"
                    },
                    11.,
                    t.dim,
                )
                .truncate()
                .flex_none(),
            )
    }
    fn set_camera(&mut self, cam: Camera) {
        if let Panel::Settings(c) = &mut self.panel {
            if !c.view.trace.is_empty() {
                return;
            }
            c.view.camera = Some(cam);
        }
    }
    fn zoom_map(&mut self, scale: f64, max_zoom: f64) {
        if let Panel::Settings(c) = &mut self.panel
            && c.view.trace.is_empty()
            && let Some(cam) = &mut c.view.camera
        {
            *cam = cam.fit(c.view.frame.get());
            let pos = cam
                .cursor
                .and_then(|xy| {
                    c.view.art.maps[cam.sheet]
                        .0
                        .project([xy[0] as f64, xy[1] as f64, 0.])
                })
                .map(|uv| cam.place(uv))
                .filter(|pos| cam.inside(*pos))
                .unwrap_or(cam.middle());
            cam.zoom_at(scale, pos, max_zoom);
        }
    }
}
impl Console {
    /// The camera in the shape of the map view last drawn.
    fn camera(&self) -> Option<Camera> {
        self.view.camera.map(|c| c.fit(self.view.frame.get()))
    }
    fn destination(&self) -> Option<(Anchor, [i64; 2])> {
        let cam = self.camera()?;
        let a = *self.view.anchors.get(&self.active?)?;
        let b = self.view.art.maps[cam.sheet].0;
        b.project(self.pin(a)?.at)?;
        let xy = cam.cursor?;
        b.project([xy[0] as f64, xy[1] as f64, 0.])?;
        Some((a, xy))
    }
}

impl Console {
    pub(super) fn route_on(&self) -> bool {
        !self.picking
            && !self.map_on()
            && !self.view.list
            && self.tabs[self.tab].0 == "クエスト"
            && !self.view.missions.is_empty()
    }
    fn completed(&self, key: usize) -> bool {
        matches!(self.value(key), "done" | "完了")
            || (self.fields[key].key.starts_with("player/completed/") && self.value(key) == "1")
    }
    fn stage(&self, key: usize) -> Option<usize> {
        self.fields[key]
            .key
            .starts_with("player/stage/")
            .then(|| self.value(key).parse().ok())
            .flatten()
    }
}
impl Editor {
    fn routes(&self, c: &Console, matching: &[usize], cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut list = col()
            .id(("mission-chart", matching.len()))
            .scroll_y(("mission-chart", matching.len()))
            .min_h_0()
            .flex_1()
            .gap_2();
        let mut marked = BTreeSet::new();
        for &i in matching {
            let Some(q) = quest(&c.fields[i]) else {
                continue;
            };
            let Some(&key) = c.view.missions.get(q) else {
                continue;
            };
            if !marked.insert(key) {
                continue;
            }
            let f = &c.fields[key];
            let current = c.stage(key);
            let done = c.completed(key);
            let on = c.active.is_some_and(|n| c.primary(n) == key);
            let steps = c
                .view
                .art
                .data
                .missions
                .get(q)
                .map_or(&[][..], |s| s.as_slice());
            let status = if done {
                "完了".into()
            } else if let Some(j) = current {
                format!("{} / {}", j + 1, steps.len())
            } else if matches!(c.value(key), "new" | "未受注" | "0") {
                "未受注".into()
            } else {
                c.display(key)
            };
            let ink = if done {
                t.success
            } else if current.is_some() {
                t.blue
            } else {
                t.dim
            };
            let mut card = col()
                .flex_none()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }));
            // Different requests can have exactly the same title and stage.
            let spoken = format!("{}　{}", marked.len(), f.name);
            let header = act(("mission", key), cx, move |e, _| e.select_field(key))
                .aria_label(tr(format!("{spoken}　{status}")))
                .aria_selected(on)
                .h(px(36.))
                .px_1()
                .gap_2()
                .hover(move |d| d.bg(rgb(t.hover)))
                .when_some(c.icon(key, 28., t), |d, icon| d.child(icon))
                .child(
                    bold(f.name.clone(), 14., t.fg)
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                )
                .when(f.value != c.value(key), |d| d.child(dot(t.blue)))
                .when(matches!(f.control, Control::ReadOnly), |d| {
                    d.child(symbol(LOCK, 12., t.dim))
                })
                .child(t.badge(status, ink))
                .child(symbol(NEXT, 12., t.dim));
            card = card.child(header);
            if !steps.is_empty() {
                let mut track = row().gap_1().flex_wrap().flex_none().px_1();
                for (j, group) in steps.iter().enumerate() {
                    let target = group.iter().find_map(|o| o.targets.first().copied());
                    let selected = current == Some(j);
                    let passed = done || current.is_some_and(|n| n > j);
                    let tone = if selected {
                        t.surface
                    } else if passed {
                        t.success
                    } else {
                        t.dim
                    };
                    let bg = if selected {
                        t.fg
                    } else if passed {
                        t.success_bg
                    } else {
                        t.soft
                    };
                    track = track.child(
                        act(("objective", key * 128 + j), cx, move |e, _| {
                            e.select_field(key);
                            if let Some(at) = target
                                && let Panel::Settings(c) = &mut e.panel
                            {
                                c.focus_point(
                                    Pin {
                                        field: key,
                                        stage: Some(j),
                                        at,
                                    },
                                    true,
                                );
                            }
                        })
                        .aria_label(tr(format!(
                            "{spoken}　段階 {}{}{}",
                            j + 1,
                            if passed { "　達成" } else { "" },
                            if target.is_some() {
                                "　地図で見る"
                            } else {
                                ""
                            }
                        )))
                        .aria_selected(selected)
                        .w(px(34.))
                        .h(px(24.))
                        .gap_1()
                        .bg(rgb(bg))
                        .border_1()
                        .border_color(rgb(bg))
                        .hover(move |d| d.border_color(rgb(t.border_hover)))
                        .child(mono((j + 1).to_string(), 11., tone))
                        .when(target.is_some(), |d| {
                            d.child(dot(if selected { tone } else { t.gold }))
                        }),
                    );
                }
                card = card.child(track);
            }
            if let Some(step) = current.and_then(|k| steps.get(k)) {
                let hint = step
                    .iter()
                    .map(|o| o.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ・ ");
                card = card.child(txt(hint, 12., t.dim).truncate().px_1());
            }
            list = list.child(card);
        }
        if marked.is_empty() {
            list = list.child(note("該当するミッションはありません。", t.dim));
        }
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(row().gap_2().flex_none().child(dot(t.gold)).child(
                txt("地点のある段階は番号を押すと地図で確認できます", 12., t.dim).truncate(),
            ))
            .child(list)
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn relations_are_scoped_by_exact_ids_and_ordered_by_stage() {
    let fields = [
        "player/claim/Q",
        "player/stage/Q",
        "player/stage/Q2",
        "player/active/Q/1",
        "structures/move/13/x",
        "structures/swap/13",
        "structures/build/130",
        "structures/move/invalid/x",
        "egg/claim",
        "player/completed/Sub_BossCapture_WorldTreeDragon",
        "player/active//1",
        "player/other/Q",
        "membership/role/0",
        "membership/master",
        "membership/join/1",
        "membership/join/2",
        "expedition/box/13",
        "expedition/box/14",
        "structures/lottery/13/1/2",
        "structures/hp/13",
        "expedition/site/00000000000000000000000000000010/1/0",
        "expedition/site/00000000000000000000000000000010/1/0/manual",
    ]
    .map(|key| Setting {
        key: key.to_owned(),
        category: None,
        section: String::new(),
        name: String::new(),
        detail: String::new(),
        value: String::new(),
        control: Control::ReadOnly,
    });
    let index = linked_fields(&fields, None);
    assert_eq!(index.len(), 9);
    assert_eq!(index["guild/join/1"], [14, 12, 13]);
    assert_eq!(index["guild/join/2"], [15, 12, 13]);
    assert_eq!(index["site/00000000000000000000000000000010"], [20, 21]);
    assert!(relation_key(&fields[16]).is_none() && relation_key(&fields[17]).is_none());
    assert_eq!(index["quest/Q"], [3, 1, 0]);
    assert_eq!(index["quest/Q2"], [2]);
    assert_eq!(index["structure/13"], [4, 5, 19]);
    assert_eq!(index["structure/130"], [6]);
    assert_eq!(index["quest/Sub_BossCapture_WorldTreeDragon"], [9, 8]);
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn tech_overflow_keeps_all_tiles() {
    let mut lines = Vec::new();
    for i in 0..19 {
        add_tech(&mut lines, i >= 17, (i, 1));
    }
    assert_eq!(lines.len(), 3);
    assert_eq!(lines.iter().flatten().flatten().count(), 19);
    assert_eq!(lines[1][8], Some((18, 1)));
    assert_eq!(lines[2][0], Some((16, 1)));
}
