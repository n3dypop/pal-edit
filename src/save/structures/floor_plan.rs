//! Read-only map geometry, detached from GVAS offsets and raw save buffers.
//! Coordinates use UE world centimetres. Yaw is in radians from +X toward +Y.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct FloorTile {
    pub no: usize,
    /// Square tile center. Z includes the target's exact offset above the surface.
    pub xyz: [f64; 3],
    pub yaw: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct FloorObject {
    pub no: usize,
    pub xyz: [f64; 3],
    pub yaw: f64,
    /// Editor clearance, not an in-game collision mesh.
    pub radius: f64,
    pub height: f64,
    /// Walls and overhead tiles have oriented rectangular footprints.
    pub half_extents: Option<[f64; 2]>,
}

#[derive(Clone, Debug)]
pub struct Floor {
    pub center: [f64; 2],
    pub radius: f64,
    /// The saved position of the selected equipment, even on a different floor.
    pub target: FloorObject,
    /// Owned 400 cm square supports, including occupied locations.
    pub tiles: Vec<FloorTile>,
    /// Objects intersecting the destination height band, excluding the target.
    pub objects: Vec<FloorObject>,
}

struct Camp {
    center: [f64; 2],
    radius: f64,
    tiles: Vec<FloorTile>,
    objects: Vec<FloorObject>,
}

struct Selection {
    base: Guid,
    kind: String,
    label: String,
    lift: f64,
    source: FloorObject,
}

/// A player's floor geometry for one immutable world snapshot. Selection
/// numbers are the 1-based IDs from structures/move/{no}/{axis}.
#[derive(Default)]
pub struct FloorPlan {
    camps: HashMap<Guid, Camp>,
    selections: HashMap<usize, Selection>,
}

impl Block {
    fn preview(&self) -> FloorObject {
        if !self.pose.upright {
            // Same conservative envelope as Block::obstructs. Avoid
            // exposing a non-finite rotation to the renderer.
            return FloorObject {
                no: self.no,
                xyz: self.pose.xyz,
                yaw: 0.,
                radius: 650.,
                height: 652.,
                half_extents: None,
            };
        }
        let (radius, height, half_extents) = match self.shape {
            Shape::Tile => (HALF_TILE.hypot(HALF_TILE), 0., Some([HALF_TILE, HALF_TILE])),
            Shape::Wall => (30f64.hypot(HALF_TILE), 325., Some([30., HALF_TILE])),
            Shape::Solid(r, h) => (r, h, None),
        };
        FloorObject {
            no: self.no,
            xyz: self.pose.xyz,
            yaw: self.pose.sin.atan2(self.pose.cos),
            radius,
            height,
            half_extents,
        }
    }
}

impl Camp {
    fn capture(t: &Target) -> Self {
        let [x, y, _] = t.center;
        let mut tiles = t.area.by_camp[&t.base]
            .iter()
            .map(|id| {
                let b = &t.area.blocks[id];
                FloorTile {
                    no: b.no,
                    xyz: b.pose.xyz,
                    yaw: b.pose.sin.atan2(b.pose.cos),
                }
            })
            .collect::<Vec<_>>();
        // Include other owners' buildings near the camp. An obstacle can
        // intersect the boundary even when its center lies outside it.
        let mut objects = t
            .area
            .blocks
            .values()
            .filter_map(|b| {
                let o = b.preview();
                ((o.xyz[0] - x).hypot(o.xyz[1] - y) <= t.radius + o.radius).then_some(o)
            })
            .collect::<Vec<_>>();
        tiles.sort_by_key(|b| b.no);
        objects.sort_by_key(|b| b.no);
        Self {
            center: [x, y],
            radius: t.radius,
            tiles,
            objects,
        }
    }
}

impl FloorPlan {
    pub(in crate::save::structures) fn capture<'a>(
        targets: impl Iterator<Item = &'a Target>,
    ) -> Self {
        let mut plan = Self::default();
        for t in targets {
            plan.camps.entry(t.base).or_insert_with(|| Camp::capture(t));
            plan.selections.insert(
                t.no,
                Selection {
                    base: t.base,
                    kind: t.kind.clone(),
                    label: t.label.clone(),
                    lift: t.lift,
                    source: t.area.blocks[&t.place.id].preview(),
                },
            );
        }
        plan
    }

    /// Sorted integer Z values accepted as candidate heights for this target.
    pub fn heights(&self, no: usize) -> Vec<i64> {
        let Some(t) = self.selections.get(&no) else {
            return Vec::new();
        };
        self.camps[&t.base]
            .tiles
            .iter()
            .map(|tile| cm(tile.xyz[2] + t.lift))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// An absent selection or unsupported height has no preview. Applying a
    /// change independently revalidates links, ownership and final occupancy.
    pub fn floor(&self, no: usize, z: i64) -> Option<Floor> {
        let t = self.selections.get(&no)?;
        let camp = &self.camps[&t.base];
        let tiles = camp
            .tiles
            .iter()
            .copied()
            .filter_map(|mut tile| {
                tile.xyz[2] += t.lift;
                (cm(tile.xyz[2]) == z).then_some(tile)
            })
            .collect::<Vec<_>>();
        let floor_z = tiles.first()?.xyz[2];
        let objects = camp
            .objects
            .iter()
            .copied()
            .filter(|o| {
                let dz = o.xyz[2] - floor_z;
                o.no != no
                    && dz < t.source.height + 2.
                    && if o.height == 0. {
                        dz > 2.
                    } else {
                        dz > -o.height
                    }
            })
            .collect();
        Some(Floor {
            center: camp.center,
            radius: camp.radius,
            target: t.source,
            tiles,
            objects,
        })
    }
}

#[path = "blueprint.rs"]
mod blueprint;
#[path = "diagram.rs"]
mod diagram;

impl FloorPlan {
    /// Only equipment from the same camp and the same actual supporting
    /// plane. The rounded Z of its pivot alone is not enough to identify it.
    pub fn layer(&self, anchor: usize) -> Vec<FloorObject> {
        let Some(base) = self.selections.get(&anchor) else {
            return Vec::new();
        };
        let plane = base.source.xyz[2] - base.lift;
        let mut objects = self
            .selections
            .values()
            .filter(|t| t.base == base.base && (t.source.xyz[2] - t.lift - plane).abs() < 0.01)
            .map(|t| t.source)
            .collect::<Vec<_>>();
        objects.sort_by_key(|o| o.no);
        objects
    }

    fn plane(&self, no: usize, z: i64) -> Result<f64> {
        let t = self
            .selections
            .get(&no)
            .context("移設できる設備を選択してください")?;
        let mut tiles = self.camps[&t.base]
            .tiles
            .iter()
            .filter(|tile| cm(tile.xyz[2] + t.lift) == z);
        let plane = tiles.next().context("接地できる階層を選んでください")?.xyz[2];
        ensure!(
            tiles.all(|tile| (tile.xyz[2] - plane).abs() < 0.01),
            "同じ高さに異なる支持面があります"
        );
        Ok(plane)
    }

    /// The anchor is requested in whole centimetres. Never snap every
    /// member to an integer grid: apply one common displacement instead.
    pub fn translated(
        &self,
        anchor: usize,
        ids: &BTreeSet<usize>,
        dest: [i64; 3],
    ) -> Result<Vec<FloorObject>> {
        ensure!(ids.contains(&anchor), "基準の設備を選択してください");
        let plane = self.plane(anchor, dest[2])?;
        let base = &self.selections[&anchor];
        let [dx, dy] = [0, 1].map(|i| dest[i] as f64 - base.source.xyz[i].round());
        let mut moved = self.layer(anchor);
        moved.retain(|o| ids.contains(&o.no));
        ensure!(
            moved.len() == ids.len(),
            "同じ拠点・階の移設できる設備だけを選択してください"
        );
        for object in &mut moved {
            object.xyz[0] += dx;
            object.xyz[1] += dy;
            object.xyz[2] = plane + self.selections[&object.no].lift;
        }
        Ok(moved)
    }

    /// Build a set of existing move fields. The normal write path re-reads
    /// ownership, support sockets, clearance and references on the full batch.
    pub fn shift(&self, anchor: usize, ids: &BTreeSet<usize>, dest: [i64; 3]) -> Result<Changes> {
        let moved = self.translated(anchor, ids, dest)?;
        self.move_fields(anchor, &moved)
    }

    fn move_fields(&self, anchor: usize, moved: &[FloorObject]) -> Result<Changes> {
        let camp = &self.camps[&self.selections[&anchor].base];
        let mut changes = Changes::new();
        for (i, object) in moved.iter().enumerate() {
            let [x, y, z] = object.xyz;
            let no = object.no;
            ensure!(
                (x - camp.center[0]).hypot(y - camp.center[1]) + object.radius <= camp.radius,
                "設備 #{no} が拠点の境界を越えます"
            );
            for other in &moved[..i] {
                ensure!(
                    (x - other.xyz[0]).hypot(y - other.xyz[1]) > object.radius + other.radius,
                    "設備 #{no} と #{} の間隔が狭すぎます",
                    other.no
                );
            }
            let t = &self.selections[&no];
            let z = cm(z);
            ensure!(
                (self.plane(no, z)? + t.lift - object.xyz[2]).abs() < 0.01,
                "設備 #{no} の接地面が一致しません"
            );
            let source = t.source.xyz;
            let prefix = format!("structures/move/{no}");
            for i in 0..2 {
                if object.xyz[i] != source[i] {
                    // A whole number in the UI denotes a rounded coordinate.
                    // Imported exact coordinates must retain their decimal marker.
                    let mut value = object.xyz[i].to_string();
                    if !value.contains('.') && cm(source[i]) == cm(object.xyz[i]) {
                        value.push_str(".0");
                    }
                    changes.insert(format!("{prefix}/{}", AXES[i]), value);
                }
            }
            if z != cm(source[2]) {
                changes.insert(format!("{prefix}/z"), z.to_string());
            }
        }
        ensure!(
            !changes.is_empty(),
            "現在の位置と異なる移設先を選択してください"
        );
        Ok(changes)
    }
}
