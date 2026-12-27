//! Grounded equipment can change its parent tile. Preserve the local height
//! above the supporting plane and never rewrite structural sockets or work IDs.
use super::*;
#[path = "construction.rs"]
mod construction;
#[path = "floor_plan.rs"]
mod floor_plan;
pub use floor_plan::{Floor, FloorObject, FloorPlan, FloorTile};
use std::ops::Range;

type Point = [f64; 3];
const AXES: [&str; 3] = ["x", "y", "z"];
const HALF_TILE: f64 = 200.;
const ATTACHED: u8 = 0xfe;

#[derive(Clone, Copy)]
struct Pose {
    xyz: Point,
    cos: f64,
    sin: f64,
    upright: bool,
}

impl Pose {
    fn read(m: &[u8]) -> Self {
        let [x, y, z] = triple(&m[72..96]);
        let w = f64::from_le_bytes(m[96..104].try_into().unwrap());
        Self {
            xyz: triple(&m[104..128]),
            cos: w * w - z * z,
            sin: 2. * w * z,
            // Slight floating point drift on some otherwise upright models.
            upright: x.hypot(y) < 0.00002
                && (w * w + z * z - 1.).abs() < 1e-6
                && triple(&m[128..152]) == [1.; 3],
        }
    }
    fn local(&self, [x, y, _]: Point) -> (f64, f64) {
        let (x, y) = (x - self.xyz[0], y - self.xyz[1]);
        (
            (self.cos * x + self.sin * y).abs(),
            (self.cos * y - self.sin * x).abs(),
        )
    }
    fn covers(&self, point: Point, half: f64) -> bool {
        let (x, y) = self.local(point);
        x <= half && y <= half
    }
}

// Conservative editor clearances in cm. These are not physics meshes.
// Unknown equipment is treated as an oversized obstacle, never as a floor.
#[derive(Clone, Copy)]
enum Shape {
    Tile,
    Wall,
    Solid(f64, f64),
}
fn clearance(name: &str) -> Option<(f64, f64)> {
    Some(match name {
        "Signboard" => (120., 250.),
        "EnergyStorage_Electric" => (180., 310.),
        "ItemChest_03" | "ItemChest_04" => (280., 310.),
        "MedicalPalBed_04" | "MedicalPalBed_05" => (260., 180.),
        "Sofa02_Stone" | "TableDresser01_Stone" => (280., 300.),
        "RepairBench"
        | "OperatingTable"
        | "CharacterRankUp"
        | "SkinChange"
        | "BuildableGoddessStatue" => (400., 600.),
        "Ancient_MedicalPalBed" => (500., 260.),
        "Spa2" | "Ancient_Spa" => (600., 600.),
        "AncientFarmBlock" => (250., 310.),
        "FarmBlockV2_Berries" => (360., 310.),
        "FarmBlockV2_wheet" | "Farm_SkillFruits" => (500., 600.),
        _ => return None,
    })
}

fn shape(name: &str) -> Shape {
    match name {
        "Glass_roof" | "Metal_Roof" | "Ancient_roof" | "Metal_Foundation"
        | "Ancient_foundation" => Shape::Tile,
        "Metal_wall" | "Glass_wall" | "Ancient_wall" | "Metal_WindowWall" => Shape::Wall,
        "Metal_pillars" | "Glass_pillars" | "Ancient_Pillars" => Shape::Solid(60., 325.),
        _ => {
            let (r, h) = clearance(name).unwrap_or((600., 650.));
            Shape::Solid(r, h)
        }
    }
}

struct Block {
    no: usize,
    pose: Pose,
    shape: Shape,
    sockets: Option<Range<usize>>,
}
impl Block {
    fn obstructs(&self, at: Point, radius: f64, height: f64) -> bool {
        let [x, y, z] = self.pose.xyz;
        let dz = z - at[2];
        let distance = (x - at[0]).hypot(y - at[1]);
        if dz >= height + 2. || dz < -652. || distance > radius + 650. {
            return false;
        }
        if !self.pose.upright {
            return true;
        }
        let (dx, dy) = self.pose.local(at);
        match self.shape {
            Shape::Tile => {
                dz > 2. && (dx - HALF_TILE).max(0.).hypot((dy - HALF_TILE).max(0.)) <= radius
            }
            Shape::Wall => {
                dz > -325. && (dx - 30.).max(0.).hypot((dy - HALF_TILE).max(0.)) <= radius
            }
            Shape::Solid(r, h) => dz > -h && distance <= radius + r,
        }
    }
}

struct Tile {
    base: Guid,
    children: usize,
    // (serialized length offset, original length) for RawData's byte count,
    // RawData, Connector, and Model. Transfers have zero net world size.
    lengths: [(usize, usize); 4],
}

#[derive(Default)]
pub(crate) struct Area {
    per_camp: HashMap<Guid, usize>,
    per_kind: HashMap<(Guid, String), usize>,
    rules: Option<BuildRules>,
    blocks: HashMap<Guid, Block>,
    tiles: HashMap<Guid, Tile>,
    by_camp: HashMap<Guid, Vec<Guid>>,
    pub(crate) incomplete: bool,
}

struct BuildRules {
    max: usize,
    limits: HashMap<String, usize>,
}
impl Area {
    pub(in crate::save::structures) fn read_limits(&mut self, w: &World, g: &Game) -> Result<()> {
        let data = w.setting_read(&Updates::new(), Path::new("WorldOption.sav"))?;
        let settings = gvas::open(&data, "/Script/Pal.PalWorldOptionSaveGame")?
            .get("OptionWorldData", "StructProperty:PalOptionWorldSaveData")?
            .fields(&data)?
            .get("Settings", "StructProperty:PalOptionWorldSettings")?
            .fields(&data)?;
        let max = settings.integer(&data, "MaxBuildingLimitNum")? as usize;
        ensure!(max <= 100_000, "建築物の上限を確認できません");
        let table = g.assets.data_table("DT_BuildObjectDataTable")?;
        let mut limits = HashMap::new();
        for (id, r) in &table.rows {
            let n = r
                .get("InstallMaxNumInBaseCamp")
                .and_then(|v| v.number())
                .unwrap_or(0.);
            if n.is_finite() && n.fract() == 0. && (-1.0..=100_000.).contains(&n) {
                limits.insert(id.to_ascii_lowercase(), n.max(0.) as usize);
            }
        }
        ensure!(
            !limits.is_empty(),
            "DT_BuildObjectDataTable の建築物を確認できません"
        );
        self.rules = Some(BuildRules { max, limits });
        Ok(())
    }
    // Observe *before* the ownership filter. A foreign object, unfinished
    // construction or locked chest still blocks an otherwise valid site.
    pub(crate) fn observe(
        &mut self,
        d: &[u8],
        object: &Fields,
        model: &Fields,
        m: &[u8],
        no: usize,
        id: Guid,
    ) -> Result<()> {
        let pose = Pose::read(m);
        if !pose.xyz.iter().all(|v| v.is_finite() && v.abs() < 1e9) {
            self.incomplete = true;
        }
        let name = object.get("MapObjectId", "NameProperty")?.text(d)?;
        let base: Guid = m[32..48].try_into()?;
        if base != ZERO {
            *self.per_camp.entry(base).or_default() += 1;
            *self
                .per_kind
                .entry((base, name.to_ascii_lowercase()))
                .or_default() += 1;
        }
        let sockets = model
            .optional("Connector", CONNECTOR)?
            .map(|t| -> Result<_> {
                let f = t.fields(d)?;
                let raw = f.get("RawData", RAW)?;
                let start = raw.raw(d)?.offset();
                Ok(start..raw.body.end)
            })
            .transpose()?;
        self.blocks.insert(
            id,
            Block {
                no,
                pose,
                shape: shape(&name),
                sockets,
            },
        );
        Ok(())
    }

    pub(super) fn tile(
        &mut self,
        part: &Part<'_>,
        level: i32,
        children: usize,
        connector: &gvas::Tag,
        raw: &gvas::Tag,
    ) -> Result<()> {
        let block = &self.blocks[&part.id];
        if !matches!(block.shape, Shape::Tile)
            || !block.pose.upright
            || level
                != if matches!(part.name, "Metal_Foundation" | "Ancient_foundation") {
                    2
                } else {
                    1
                }
            || !part.kinds.is_empty()
        {
            return Ok(());
        }
        let model = part
            .object
            .get("Model", "StructProperty:PalMapObjectModelSaveData")?;
        self.by_camp.entry(part.base).or_default().push(part.id);
        self.tiles.insert(
            part.id,
            Tile {
                base: part.base,
                children,
                lengths: [
                    (raw.body.start, raw.body.len() - 4),
                    (raw.size_offset, raw.body.len()),
                    (connector.size_offset, connector.body.len()),
                    (model.size_offset, model.body.len()),
                ],
            },
        );
        Ok(())
    }
}

pub(crate) struct Target {
    template_ok: bool,
    area: Arc<Area>,
    kind: String,
    label: String,
    place: Place,
    base: Guid,
    parent: Guid,
    no: usize,
    center: Point,
    radius: f64,
    size: (f64, f64),
    lift: f64,
}
fn cm(x: f64) -> i64 {
    x.round() as i64
}

impl Area {
    pub(super) fn offer(
        self: &Arc<Self>,
        e: &Candidate,
        (center, radius): (Point, f64),
        out: &mut Vec<Entry>,
    ) {
        let Some(size) = clearance(&e.kind) else {
            return;
        };
        if self.incomplete || self.tiles.get(&e.parent).is_none_or(|t| t.base != e.base) {
            return;
        }
        let parent = self.blocks[&e.parent].pose;
        let source = self.blocks[&e.place.id].pose;
        let lift = source.xyz[2] - parent.xyz[2];
        // Two families of measured small offsets. Carry the exact source
        // offset (including the fractional part) through a change of floor.
        if !source.upright
            || !parent.covers(source.xyz, HALF_TILE + 0.5)
            || !((0.15..=0.22).contains(&lift) || (1.02..=1.09).contains(&lift))
        {
            return;
        }
        let heights = floor_plan::levels(
            self.by_camp[&e.base]
                .iter()
                .map(|id| self.blocks[id].pose.xyz[2] + lift),
        );
        let target = Target {
            template_ok: e.template_ok,
            area: Arc::clone(self),
            kind: e.kind.clone(),
            label: e.title.clone(),
            place: e.place.clone(),
            base: e.base,
            parent: e.parent,
            no: e.no,
            center,
            radius,
            size,
            lift,
        };
        let usable = (radius - size.0).max(0.);
        for (i, axis) in AXES.into_iter().enumerate() {
            let (control, detail) = if i == 2 {
                (
                    number(
                        heights.first().unwrap().floor() as i64,
                        heights.last().unwrap().ceil() as i64,
                    ),
                    format!(
                        "接地 Z 候補 (cm)　{}",
                        heights
                            .iter()
                            .map(f64::to_string)
                            .collect::<Vec<_>>()
                            .join("・")
                    ),
                )
            } else {
                (
                    number(
                        (center[i] - usable).ceil() as i64,
                        (center[i] + usable).floor() as i64,
                    ),
                    format!(
                        "UE 座標 (cm)　支持材 #{}　中心 X {:.1}・Y {:.1} から半径 {usable:.1} cm 内の床・土台。地形と経路は未判定。",
                        self.blocks[&e.parent].no, center[0], center[1]
                    ),
                )
            };
            out.push(Entry {
                setting: Setting {
                    category: None,
                    section: "建築移設".into(),
                    key: format!("move/{}/{axis}", e.no),
                    name: format!("{} {}", e.title, axis.to_uppercase()),
                    detail,
                    value: if i == 2 {
                        floor_plan::display_height(&heights, source.xyz[2]).to_string()
                    } else {
                        cm(source.xyz[i]).to_string()
                    },
                    control,
                },
                field: Field::Axis,
            });
        }
        let n = out.len();
        out[n - 3].field = Field::Move(Box::new(target));
    }
}

// Socket FE is followed by the structural sockets. The latter have different
// layouts on e.g. pillars and walls. Only read as far as the reciprocal socket
// on peers. On the edited square tile, verify the complete sequence.
fn socket<'a>(b: &mut &'a [u8], slot: u8) -> Result<&'a [u8]> {
    let head = b.split_off(..5).context("支持材の接続ヘッダが不正です")?;
    let n = integer(head, 1);
    ensure!(
        head[0] == slot && (0..=4096).contains(&n),
        "支持材の接続形式が異なります"
    );
    b.split_off(..17 * n as usize)
        .context("支持材の接続が途中で切れています")
}
fn reciprocal(mut b: &[u8], slot: u8, id: Guid, other: u8) -> Result<()> {
    let mut first = true;
    loop {
        let key = *b.first().context("支持材の逆接続がありません")?;
        let children = socket(&mut b, key)?;
        if key == slot {
            ensure!(
                children
                    .as_chunks::<17>()
                    .0
                    .iter()
                    .filter(|link| link[..16] == id && link[16] == other)
                    .count()
                    == 1,
                "支持材の逆接続が重複または不足しています"
            );
            return Ok(());
        }
        if first {
            ensure!(
                key == ATTACHED && b.split_off(..4) == Some(&[0; 4][..]),
                "支持材の逆接続形式が異なります"
            );
            first = false;
        }
    }
}

impl Block {
    fn links<'a>(&self, d: &'a [u8]) -> Result<&'a [u8]> {
        let range = self
            .sockets
            .as_ref()
            .context("建築物の接続情報がありません")?;
        d[range.clone()]
            .get(4..)
            .context("建築物の接続が短すぎます")
    }
}

impl Area {
    fn check_links(&self, d: &[u8], id: Guid) -> Result<usize> {
        let mut b = self.blocks[&id].links(d)?;
        let mut seen = HashSet::new();
        for s in [ATTACHED, 5, 4, 3, 2, 6, 7, 8, 9] {
            let list = socket(&mut b, s)?;
            for edge in list.as_chunks::<17>().0 {
                let peer: Guid = edge[..16].try_into()?;
                let slot = edge[16];
                ensure!(
                    peer != id
                        && seen.insert((s, peer, slot))
                        && (s == ATTACHED) == (slot == ATTACHED),
                    "支持材に自己参照、重複または不正な取り付けがあります"
                );
                let peer = self
                    .blocks
                    .get(&peer)
                    .context("支持材の接続先がありません")?;
                reciprocal(peer.links(d)?, slot, id, s)?;
            }
            if s == ATTACHED {
                ensure!(
                    b.split_off(..4) == Some(&[0; 4][..]),
                    "支持材の取り付け形式が異なります"
                );
            }
        }
        ensure!(
            b == [0; 4] && seen.len() > self.tiles[&id].children,
            "支持材の構造接続を確認できません"
        );
        Ok(1 + seen.len())
    }

    fn resize(&self, id: Guid, delta: isize, batch: &mut Patches) -> Result<()> {
        let tile = &self.tiles[&id];
        let start = self.blocks[&id].sockets.as_ref().unwrap().start;
        let n = tile
            .children
            .checked_add_signed(delta)
            .filter(|&n| n <= 4096)
            .context("支持材の取り付け数が範囲外です")?;
        if delta != 0 {
            batch.replace(start + 5..start + 9, (n as u32).to_le_bytes().to_vec());
            for (at, size) in tile.lengths {
                batch.length(at, size, delta * 17)?;
            }
        }
        Ok(())
    }
}

impl Target {
    pub(in crate::save::structures) fn check_precise(
        &self,
        expected: &mut HashMap<String, String>,
    ) -> Result<()> {
        let xy = self.area.blocks[&self.place.id].pose.xyz;
        for (i, axis) in AXES.into_iter().enumerate() {
            let key = format!("move/{}/{axis}", self.no);
            if let Some(val) = expected.get(&key)
                && val.contains('.')
            {
                ensure!(
                    if i == 2 {
                        (xy[i] - val.parse::<f64>()?).abs() < 0.01
                    } else {
                        xy[i] == val.parse::<f64>()?
                    },
                    "設備 #{} の座標を再確認できません",
                    self.no
                );
                expected.remove(&key);
            }
        }
        Ok(())
    }

    fn request(
        &self,
        changes: &Changes,
        expected: &mut HashMap<String, String>,
    ) -> Result<Option<Point>> {
        let mut at = self.area.blocks[&self.place.id].pose.xyz;
        let mut edited = false;
        for (i, key) in AXES
            .map(|axis| format!("move/{}/{axis}", self.no))
            .into_iter()
            .enumerate()
        {
            if let Some(value) = changes.get(&key) {
                let input = value.parse::<f64>()?;
                let old = if value.contains('.') {
                    at[i]
                } else {
                    cm(at[i]) as f64
                };
                if input != old {
                    at[i] = input;
                    edited = true;
                }
                expected.insert(key, value.clone());
            }
        }
        Ok(edited.then_some(at))
    }

    fn destination(&self, mut at: Point, supports: &mut HashSet<Guid>) -> Result<(Guid, Point)> {
        let (radius, _) = self.size;
        ensure!(
            (at[0] - self.center[0]).hypot(at[1] - self.center[1]) + radius <= self.radius,
            "設備 #{} の移設先が拠点境界に近すぎるか範囲外です",
            self.no
        );
        let mut floor = None;
        for &id in &self.area.by_camp[&self.base] {
            let pose = self.area.blocks[&id].pose;
            if cm(pose.xyz[2] + self.lift) == cm(at[2])
                && (at[2].fract() == 0. || (pose.xyz[2] + self.lift - at[2]).abs() < 0.01)
                && pose.covers(at, HALF_TILE)
            {
                ensure!(
                    floor.is_none(),
                    "設備 #{} の支持材が複数あります。マス境界を避けてください",
                    self.no
                );
                floor = Some(id);
            }
        }
        let floor = floor.with_context(|| {
            format!(
                "設備 #{} の位置に所有する床・土台がありません。接地 Z と XY を確認してください",
                self.no
            )
        })?;
        let support = self.area.blocks[&floor].pose;
        let [tx, ty, z] = support.xyz;
        at[2] = if floor == self.parent {
            self.area.blocks[&self.place.id].pose.xyz[2]
        } else {
            z + self.lift
        };

        // A rotated 400 cm grid. Cover every cell intersecting the clearance
        // disc, not just its center. Adjacent squares must match both the
        // support plane and the grid orientation, modulo a quarter turn.
        let nearby = self.area.by_camp[&self.base]
            .iter()
            .filter_map(|id| {
                let pose = self.area.blocks[id].pose;
                (pose.covers(at, HALF_TILE + radius + 0.01) && (pose.xyz[2] - z).abs() < 0.01)
                    .then_some((*id, pose))
            })
            .collect::<Vec<_>>();
        let span = (radius / (2. * HALF_TILE)).ceil() as i32;
        for u in -span..=span {
            for v in -span..=span {
                let x = u as f64 * 2. * HALF_TILE;
                let y = v as f64 * 2. * HALF_TILE;
                let cx = tx + support.cos * x - support.sin * y;
                let cy = ty + support.sin * x + support.cos * y;
                let cell = Pose {
                    xyz: [cx, cy, z],
                    ..support
                };
                let (dx, dy) = cell.local(at);
                if (dx - HALF_TILE).max(0.).hypot((dy - HALF_TILE).max(0.)) >= radius {
                    continue;
                }
                let mut matches = nearby.iter().filter(|(_, p)| {
                    let dot = (p.sin * support.sin + p.cos * support.cos).abs();
                    (p.xyz[0] - cx).hypot(p.xyz[1] - cy) < 0.01
                        && (dot < 1e-6 || (dot - 1.).abs() < 1e-6)
                });
                let Some(&(id, _)) = matches.next() else {
                    anyhow::bail!("設備 #{} の周囲に十分な床がありません", self.no);
                };
                ensure!(
                    matches.next().is_none(),
                    "設備 #{} の周囲に重なった床があります",
                    self.no
                );
                supports.insert(id);
            }
        }
        Ok((floor, at))
    }
}

fn bytes(point: Point) -> [u8; 24] {
    point
        .map(f64::to_le_bytes)
        .as_flattened()
        .try_into()
        .unwrap()
}

// Positions duplicated in opaque data can imply a second world-space record.
// Do not try to infer the semantics of any such record.
fn check_coordinates(d: &[u8], mut counts: HashMap<[u8; 24], usize>) -> Result<()> {
    let mut prefixes = vec![false; 65536];
    for k in counts.keys() {
        // The low bytes of whole-centimetre doubles are usually all zero.
        prefixes[u16::from_le_bytes([k[6], k[14]]) as usize] = true;
    }
    for b in d.array_windows::<24>() {
        if prefixes[u16::from_le_bytes([b[6], b[14]]) as usize]
            && let Some(n) = counts.get_mut(b)
        {
            *n = n.checked_sub(1).context("設備の座標に別の参照があります")?;
        }
    }
    ensure!(
        counts.values().all(|n| *n == 0),
        "移設元の座標を確認できません"
    );
    Ok(())
}

pub(super) fn plan(
    d: &[u8],
    batch: &mut Patches,
    records: &[Entry],
    changes: &Changes,
    expected: &mut HashMap<String, String>,
    refs: &mut HashMap<Guid, usize>,
) -> Result<()> {
    if !changes.keys().any(|k| k.starts_with("move/")) {
        return Ok(());
    }
    let mut pending = std::collections::BTreeMap::new();
    let mut supports = HashSet::new();
    let mut coordinates = HashMap::new();
    let mut destinations = HashSet::new();
    for record in records {
        let Field::Move(target) = &record.field else {
            continue;
        };
        let Some(request) = target.request(changes, expected)? else {
            continue;
        };
        ensure!(
            !expected.contains_key(&format!("swap/{}", target.no)),
            "同じ設備を移設と配置交換に指定できません"
        );
        let (tile, at) = target.destination(request, &mut supports)?;
        for (id, n) in target.place.references() {
            ensure!(
                id != ZERO && refs.insert(id, n).is_none(),
                "移設設備または関連データの ID が重複しています"
            );
        }
        let origin = target.area.blocks[&target.place.id].pose.xyz;
        ensure!(
            coordinates.insert(bytes(origin), 1).is_none() && destinations.insert(bytes(at)),
            "移設元または移設先の座標が重複しています"
        );
        pending.insert(target.place.id, (target, tile, at));
    }
    // A destination may be the verified, vacated origin of another
    // member of this batch. It must still occur exactly once in the input.
    for at in destinations {
        coordinates.entry(at).or_insert(0);
    }
    let Some((target, _, _)) = pending.values().next() else {
        return Ok(());
    };
    let area = &target.area;
    let mut deltas = HashMap::<Guid, isize>::new();
    for (&id, &(target, tile, at)) in &pending {
        for (&other, block) in &area.blocks {
            if id == other {
                continue;
            }
            let clear = if let Some((adjacent, _, p)) = pending.get(&other) {
                let (radius, height) = adjacent.size;
                let origin = area.blocks[&id].pose.xyz;
                let unchanged = translated_pair(origin, at, block.pose.xyz, *p);
                unchanged
                    || p[2] >= at[2] + target.size.1 + 2.
                    || at[2] >= p[2] + height + 2.
                    || (p[0] - at[0]).hypot(p[1] - at[1]) > radius + target.size.0
            } else {
                !block.obstructs(at, target.size.0, target.size.1)
            };
            ensure!(
                clear,
                "設備 #{} の移設先は #{} に近すぎます。周囲と上階に空きを確保してください",
                target.no,
                block.no
            );
        }
        let p = &target.place;
        let start = p.transform + 32;
        batch.replace(start..start + 24, bytes(at).to_vec());
        supports.insert(target.parent);
        if target.parent == tile {
            continue;
        }
        // Replace the child's single parent, remove exactly its own reverse
        // link and append it to the FE list, ahead of all structural sockets.
        batch.replace(p.link + 9..p.link + 25, tile.to_vec());
        batch.replace(p.reverse..p.reverse + 17, Vec::new());
        let pos = area.blocks[&tile].sockets.as_ref().unwrap().start
            + 9
            + 17 * area.tiles[&tile].children;
        batch.replace(pos..pos, d[p.reverse..p.reverse + 17].to_vec());
        *deltas.entry(target.parent).or_default() -= 1;
        *deltas.entry(tile).or_default() += 1;
    }
    for id in supports {
        let n = area
            .check_links(d, id)
            .with_context(|| format!("支持材 #{} の接続を照合できません", area.blocks[&id].no))?;
        ensure!(
            refs.insert(id, n).is_none(),
            "支持材と関連データの ID が重複しています"
        );
        if let Some(&delta) = deltas.get(&id) {
            area.resize(id, delta, batch)?;
        }
    }
    check_coordinates(d, coordinates)
}

fn translated_pair(old_a: Point, a: Point, old_b: Point, b: Point) -> bool {
    (0..3).all(|i| ((a[i] - old_a[i]) - (b[i] - old_b[i])).abs() < 1e-7)
}
#[test]
fn clearance_exception_requires_an_unchanged_relative_position() {
    let a = [1.1, 3.1, 0.1];
    let b = [15.2, 60.1, 0.1];
    let moved = a.map(|v| v + 300.);
    let other = b.map(|v| v + 300.);
    assert!(translated_pair(a, moved, b, other));
    for i in 0..3 {
        let mut changed = other;
        changed[i] += 0.01;
        assert!(!translated_pair(a, moved, b, changed));
    }
}
