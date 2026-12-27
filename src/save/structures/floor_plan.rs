//! Read-only map geometry, detached from GVAS offsets and raw save buffers.
//! Coordinates use UE world centimetres. Yaw is in radians from +X toward +Y.
use super::*;
use std::collections::BTreeSet;

// Keep whole centimetres for ordinary floors. Distinct support surfaces
// falling in the same display centimetre need their actual coordinates.
pub(super) fn levels(heights: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut values = heights.filter(|h| h.is_finite()).collect::<Vec<_>>();
    values.sort_by(f64::total_cmp);
    values.dedup_by(|a, b| cm(*a) == cm(*b) && (*a - *b).abs() < 0.01);
    for group in values.chunk_by_mut(|a, b| cm(*a) == cm(*b)) {
        if let [only] = group {
            *only = only.round();
        }
    }
    values
}
pub(super) fn display_height(values: &[f64], height: f64) -> f64 {
    values
        .iter()
        .find(|&&z| (height - z).abs() < 0.01)
        .copied()
        .unwrap_or_else(|| height.round())
}
#[test]
fn nearby_supports_do_not_merge_on_the_map() {
    let v = levels([0.1, 0.2, 0.205, 10.22, 10.225].into_iter());
    assert_eq!(v, [0.1, 0.2, 10.]);
    assert_eq!(display_height(&v, 0.204), 0.2);
    assert_eq!(display_height(&v, 10.22), 10.);
}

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
    identities: HashMap<usize, (Guid, Guid)>,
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
    /// The expedition record uses the concrete model's GUID, not the
    /// map object's GUID used for journal entries. Reject ambiguous links.
    pub fn expedition_number(&self, site: u128) -> Option<usize> {
        if site == 0 {
            return None;
        }
        let needle = site.to_be_bytes();
        let mut found = self
            .identities
            .iter()
            .filter_map(|(&n, (_, concrete))| (*concrete == needle).then_some(n));
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// Match a journal row to the same object after a removal renumbers
    /// the save's array. The edit itself still uses the checked row key.
    pub fn report_key(&self, key: &str) -> Option<String> {
        let (kind, rest) = key.strip_prefix("structures/")?.split_once('/')?;
        if !matches!(
            kind,
            "move"
                | "hp"
                | "switch"
                | "lock"
                | "production"
                | "energy"
                | "field_job"
                | "water"
                | "growth"
                | "sign"
                | "build"
                | "dismantle"
                | "swap"
        ) {
            return None;
        }
        let (no, field) = rest.split_once('/').unwrap_or((rest, ""));
        let (guid, _) = self.identities.get(&no.parse::<usize>().ok()?)?;
        Some(format!(
            "structures/{kind}/@{:032x}/{field}",
            u128::from_le_bytes(*guid)
        ))
    }

    pub(in crate::save::structures) fn capture<'a>(
        identities: HashMap<usize, (Guid, Guid)>,
        targets: impl Iterator<Item = &'a Target>,
    ) -> Self {
        let mut plan = Self {
            identities,
            ..Self::default()
        };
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

    pub fn levels(&self, no: usize) -> Vec<f64> {
        let Some(t) = self.selections.get(&no) else {
            return Vec::new();
        };
        levels(
            self.camps[&t.base]
                .tiles
                .iter()
                .map(|tile| tile.xyz[2] + t.lift),
        )
    }

    /// An absent selection or unsupported height has no preview. Applying a
    /// change independently revalidates links, ownership and final occupancy.
    pub fn floor(&self, no: usize, z: i64) -> Option<Floor> {
        let target = self.selections.get(&no)?;
        let height = if cm(target.source.xyz[2]) == z {
            display_height(&self.levels(no), target.source.xyz[2])
        } else {
            z as f64
        };
        self.floor_at(no, height)
    }

    pub fn floor_at(&self, no: usize, z: f64) -> Option<Floor> {
        let plane = self.plane(no, z).ok()?;
        let t = self.selections.get(&no)?;
        let camp = &self.camps[&t.base];
        let tiles = camp
            .tiles
            .iter()
            .copied()
            .filter_map(|mut tile| {
                tile.xyz[2] += t.lift;
                ((tile.xyz[2] - plane - t.lift).abs() < 0.01).then_some(tile)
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

    fn plane(&self, no: usize, z: f64) -> Result<f64> {
        let t = self
            .selections
            .get(&no)
            .context("移設できる設備を選択してください")?;
        let heights = self.levels(no);
        let exact = heights.iter().filter(|&&n| cm(n) == cm(z)).count() > 1;
        let mut tiles = self.camps[&t.base].tiles.iter().filter(|tile| {
            let h = tile.xyz[2] + t.lift;
            cm(h) == cm(z) && (!exact || (h - z).abs() < 0.01)
        });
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
        self.translated_at(anchor, ids, dest.map(|x| x as f64))
    }
    pub fn translated_at(
        &self,
        anchor: usize,
        ids: &BTreeSet<usize>,
        dest: [f64; 3],
    ) -> Result<Vec<FloorObject>> {
        ensure!(ids.contains(&anchor), "基準の設備を選択してください");
        let plane = self.plane(anchor, dest[2])?;
        let base = &self.selections[&anchor];
        let [dx, dy] = [0, 1].map(|i| dest[i] - base.source.xyz[i].round());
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
        self.shift_at(anchor, ids, dest.map(|x| x as f64))
    }
    pub fn shift_at(
        &self,
        anchor: usize,
        ids: &BTreeSet<usize>,
        dest: [f64; 3],
    ) -> Result<Changes> {
        let moved = self.translated_at(anchor, ids, dest)?;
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
                    translated_pair(
                        self.selections[&object.no].source.xyz,
                        object.xyz,
                        self.selections[&other.no].source.xyz,
                        other.xyz
                    ) || (x - other.xyz[0]).hypot(y - other.xyz[1]) > object.radius + other.radius,
                    "設備 #{no} と #{} の間隔が狭すぎます",
                    other.no
                );
            }
            let t = &self.selections[&no];
            let levels = self.levels(no);
            let z = display_height(&levels, z);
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
            if z != display_height(&levels, source[2]) {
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

#[test]
fn journal_follows_models_not_positions() {
    let mut a = FloorPlan::default();
    a.identities.insert(1, ([1; 16], 123u128.to_be_bytes()));
    a.identities.insert(2, ([2; 16], [0; 16]));
    let mut b = FloorPlan::default();
    b.identities.insert(1, ([2; 16], [0; 16]));
    assert_eq!(a.expedition_number(123), Some(1));
    assert_eq!(a.expedition_number(0), None);
    assert_eq!(a.expedition_number(u128::from_be_bytes([1; 16])), None);
    a.identities.insert(3, ([3; 16], 123u128.to_be_bytes()));
    assert_eq!(a.expedition_number(123), None);
    assert_eq!(
        a.report_key("structures/move/2/z"),
        b.report_key("structures/move/1/z")
    );
    assert_ne!(
        a.report_key("structures/move/1/z"),
        b.report_key("structures/move/1/z")
    );
    assert_ne!(
        a.report_key("structures/move/2/z"),
        b.report_key("structures/move/1/x")
    );
    assert!(a.report_key("structures/lottery/1/2/3").is_none());
}
