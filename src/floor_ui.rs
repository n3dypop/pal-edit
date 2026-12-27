//! The preview describes the loaded snapshot. The provider rechecks the whole batch.
use super::*;
use pal_edit::save::structures::{Floor, FloorObject};

pub(super) struct Group {
    pub anchor: usize,
    pub ids: BTreeSet<usize>,
    pub z: f64,
}

#[derive(Clone, Copy)]
pub(super) enum Region {
    Start,
    Corner([f64; 2]),
}

#[derive(Default)]
pub(super) struct Marks {
    pub dots: Vec<(usize, f32, f32, bool)>,
    preview: Vec<FloorObject>,
    selected: BTreeSet<usize>,
}

impl Console {
    fn stage_construction(&mut self, anchor: usize, row: usize, z: f64) -> Result<bool> {
        let (_, [x, y]) = self
            .destination()
            .context("Shift＋クリック、または地図で Enter を押して新設先を選択してください")?;
        let field = &self.fields[row];
        let height = format!("structures/move/{anchor}/z");
        ensure!(
            self.changes.keys().all(|key| *key == height),
            "新設はほかの変更を反映してから 1 台ずつ指定してください"
        );
        let value = format!("{x},{y},{z}");
        field.check(&value)?;
        if !confirm(&format!(
            "{}\nX {x}　Y {y}　接地Z {z} で新設を予定に加えますか？\n\n向きと収納分類を維持し、看板は空欄になります。素材消費や建築実績の加算は行いません。見本は移動しません。",
            field.name
        )) {
            return Ok(false);
        }
        // Selecting a different floor in single-object mode also stages a
        // height edit for the donor. Consume it only on explicit confirmation.
        self.changes.remove(&height);
        self.set(row, value)?;
        self.view.group = None;
        self.view.region = None;
        Ok(true)
    }

    pub(super) fn object_no(&self, i: usize) -> Option<usize> {
        self.fields[i]
            .key
            .strip_prefix("structures/move/")?
            .split_once('/')?
            .0
            .parse()
            .ok()
    }
    pub(super) fn floors(&self, i: usize) -> Option<(usize, Vec<f64>)> {
        let j = self.view.anchors.get(&i)?.z?;
        let plan = self.view.plan.as_ref()?;
        Some((j, plan.levels(self.object_no(i)?)))
    }
    pub(super) fn floor_preview(&self, i: usize) -> Option<Floor> {
        let z = self.view.anchors.get(&i)?.z?;
        let height = self
            .group()
            .map(|g| g.z)
            .or_else(|| self.value(z).parse().ok())?;
        self.view
            .plan
            .as_ref()?
            .floor_at(self.object_no(i)?, height)
    }
    pub(super) fn group(&self) -> Option<&Group> {
        let no = self.object_no(self.active?)?;
        self.view.group.as_ref().filter(|g| g.anchor == no)
    }
    pub(super) fn mark_member(&mut self, no: usize) {
        if let Some(g) = &mut self.view.group
            && g.anchor != no
            && !g.ids.remove(&no)
        {
            g.ids.insert(no);
        }
    }

    pub(super) fn add_region(&mut self, uv: [f64; 2], bounds: MapBounds) {
        let Some(Region::Corner(first)) = self.view.region.take() else {
            self.view.region = Some(Region::Corner(uv));
            return;
        };
        if let (Some(plan), Some(group)) = (&self.view.plan, &mut self.view.group) {
            for o in plan.layer(group.anchor) {
                if let Some(pt) = bounds.project(o.xyz)
                    && (0..2).all(|i| (uv[i].min(first[i])..=uv[i].max(first[i])).contains(&pt[i]))
                {
                    group.ids.insert(o.no);
                }
            }
        }
    }
    fn shift_destination(&self) -> Option<[f64; 3]> {
        let g = self.group()?;
        let [x, y] = self.destination()?.1;
        Some([x as f64, y as f64, g.z])
    }
    pub(super) fn marks(&self, p: Projection) -> Marks {
        let (Some(plan), Some(g)) = (&self.view.plan, self.group()) else {
            return Marks::default();
        };
        let mut marks = Marks {
            selected: g.ids.clone(),
            ..Default::default()
        };
        for ob in plan.layer(g.anchor) {
            if let Some(uv) = p.bounds.project(ob.xyz) {
                let pos = p.cam.place(uv);
                if p.cam.inside(pos) {
                    let [x, y] = pos.map(|v| v as f32 * p.side);
                    marks.dots.push((ob.no, x, y, g.ids.contains(&ob.no)));
                }
            }
        }
        if let Some(dest) = self.shift_destination() {
            marks.preview = plan
                .translated_at(g.anchor, &g.ids, dest)
                .unwrap_or_default();
        }
        marks
    }

    fn stage_group(&mut self) -> Result<usize> {
        let plan = self.view.plan.as_ref().context("移設図がありません")?;
        let g = self.group().context("基準の設備を選択してください")?;
        let dest = self
            .shift_destination()
            .context("移設先を指定してください")?;
        let n = g.ids.len();
        ensure!(n > 1, "同じ階で移設する設備を追加してください");
        let values = plan.shift_at(g.anchor, &g.ids, dest)?;
        self.stage_positions(values)
    }

    fn stage_positions(&mut self, values: Values) -> Result<usize> {
        let g = self.group().context("移設対象を選択してください")?;
        let n = g.ids.len();
        // Do not silently merge with a prior position or swap. Stage
        // atomically, then rebuild the changed-fields tab just once.
        for no in &g.ids {
            ensure!(
                !self.changes.contains_key(&format!("structures/swap/{no}"))
                    && ["x", "y", "z"].iter().all(|a| !self
                        .changes
                        .contains_key(&format!("structures/move/{no}/{a}"))),
                "設備 #{no} に移設・交換の変更予定があります"
            );
        }
        for (key, value) in &values {
            let i = self.view.keys.get(key).context("移設先の軸がありません")?;
            self.fields[*i].check(value)?;
        }
        self.changes.extend(values.clone());
        self.view.last_shift = Some(values);
        self.view.group = None;
        self.view.region = None;
        if let Some(cam) = &mut self.view.camera {
            cam.cursor = None
        }
        self.refresh();
        Ok(n)
    }

    fn layout_file(&mut self, import: bool) -> Result<Option<String>> {
        let plan = self.view.plan.as_ref().context("階層図を取得できません")?;
        let group = self.group().context("基準を選んでください")?;
        ensure!(group.ids.len() > 1, "同じ階から 2 台以上を選択してください");
        let dialog =
            FileDialog::new().add_filter(pal_edit::i18n::text("Pal Edit 配置図"), &["json"]);
        if !import {
            let Some(path) = dialog.set_file_name("pal-layout.json").save_file() else {
                return Ok(None);
            };
            plan.export_layout(&path, group.anchor, &group.ids)?;
            return Ok(Some(format!(
                "{} 台の種類と読み込み時の相対位置を保存しました",
                group.ids.len()
            )));
        }
        let dest = self
            .shift_destination()
            .context("Shift＋クリックで基準設備の移設先を指定してください")?;
        let Some(path) = dialog.pick_file() else {
            return Ok(None);
        };
        let changes = plan.import_layout_at(&path, group.anchor, &group.ids, dest)?;
        let [x, y, z] = dest;
        let mut text = format!(
            "基準 #{} を X {x}　Y {y}　接地Z {z} に合わせ、{} 台の相対配置を変更予定に追加しますか？\n\n基準以外は同じ種類ごとに設備番号順で対応します。向き・内容物は各設備に残ります。\n",
            group.anchor,
            group.ids.len()
        );
        for no in group.ids.iter().take(10) {
            let pos = ["x", "y"].map(|axis| {
                let key = format!("structures/move/{no}/{axis}");
                changes.get(&key).map_or("維持".to_string(), |v| {
                    format!("{:.1}", v.parse::<f64>().unwrap_or_default())
                })
            });
            text.push_str(&format!("\n#{no}　X {}　Y {}", pos[0], pos[1]));
        }
        if group.ids.len() > 10 {
            text.push_str(&format!("\nほか {} 台", group.ids.len() - 10));
        }
        if !confirm(&text) {
            return Ok(None);
        }
        let n = self.stage_positions(changes)?;
        Ok(Some(format!(
            "{n} 台の配置図を取り込みました。変更予定で確認し、検査して反映してください"
        )))
    }
}
#[derive(Clone, Copy)]
pub(super) struct Projection {
    pub cam: Camera,
    pub bounds: MapBounds,
    pub side: f32,
}
impl Projection {
    fn pixel(&self, p: WorldPoint) -> Option<gpui::Point<Pixels>> {
        let [u, v] = self.cam.place(self.bounds.project(p)?);
        Some(point(px(u as f32 * self.side), px(v as f32 * self.side)))
    }
    fn scale(&self) -> f32 {
        self.side * (self.cam.zoom / (self.bounds.max[0] - self.bounds.min[0])) as f32
    }

    pub(super) fn draw(self, floor: Floor, position: WorldPoint, marks: Marks) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let scale = self.scale();
                let draw = |path: PathBuilder, fill: u32, w: &mut Window| {
                    if let Ok(path) = path.build() {
                        w.paint_path(path, rgba(fill))
                    }
                };
                let rectangle = |p, yaw: f64, [a, d]: [f64; 2], color, border, w: &mut Window| {
                    let Some(pt) = self.pixel(p) else { return };
                    let reach = px(a.hypot(d) as f32 * scale);
                    if pt.x < -reach
                        || pt.y < -reach
                        || pt.x > px(self.side) + reach
                        || pt.y > px(self.side) + reach
                    {
                        return;
                    }
                    let points = [[-a, -d], [a, -d], [a, d], [-a, d]].map(|[x, y]| {
                        let (s, c) = yaw.sin_cos();
                        b.origin
                            + pt
                            + point(
                                px((x * s + y * c) as f32 * scale),
                                px((y * s - x * c) as f32 * scale),
                            )
                    });
                    for (mut path, col) in [
                        (PathBuilder::fill(), color),
                        (PathBuilder::stroke(px(1.)), border),
                    ] {
                        path.move_to(points[0]);
                        for &pt in &points[1..] {
                            path.line_to(pt);
                        }
                        path.close();
                        draw(path, col, w);
                    }
                };
                let circle = |p, r: f64, fill, outline, w: &mut Window| {
                    let Some(pt) = self.pixel(p) else { return };
                    let radius = r as f32 * scale;
                    let reach = px(radius + 1.);
                    if pt.x < -reach
                        || pt.y < -reach
                        || pt.x > px(self.side) + reach
                        || pt.y > px(self.side) + reach
                    {
                        return;
                    }
                    let center = pt + b.origin;
                    for (mut path, col) in [
                        (PathBuilder::fill(), fill),
                        (PathBuilder::stroke(px(1.4)), outline),
                    ] {
                        if col == 0 {
                            continue;
                        }
                        let segments = if radius > 300. { 160 } else { 36 };
                        for k in 0..segments {
                            let (y, x) =
                                (std::f32::consts::TAU * k as f32 / segments as f32).sin_cos();
                            let v = center + point(px(x * radius), px(y * radius));
                            if k == 0 {
                                path.move_to(v);
                            } else {
                                path.line_to(v);
                            }
                        }
                        path.close();
                        draw(path, col, w);
                    }
                };
                for tile in floor.tiles {
                    rectangle(tile.xyz, tile.yaw, [200., 200.], 0x154c56da, 0x84c9caac, w);
                }
                circle(
                    [floor.center[0], floor.center[1], 0.],
                    floor.radius,
                    0,
                    0xb3eaffd0,
                    w,
                );
                for ob in floor.objects {
                    if marks.selected.contains(&ob.no) {
                        circle(ob.xyz, ob.radius, 0x197bd77a, 0x82caffff, w);
                        continue;
                    }
                    if let Some(size) = ob.half_extents {
                        rectangle(ob.xyz, ob.yaw, size, 0x582b3f91, 0xff969c99, w);
                    } else {
                        circle(ob.xyz, ob.radius, 0x8728378a, 0xff969cd0, w);
                    }
                }
                circle(position, floor.target.radius, 0x1dabc977, 0xc2fbffff, w);
                if !marks.preview.is_empty() {
                    for o in marks.preview {
                        circle(o.xyz, o.radius, 0xffbe4144, 0xffdd71ff, w);
                    }
                } else if let Some([x, y]) = self.cam.cursor {
                    circle(
                        [x as f64, y as f64, 0.],
                        floor.target.radius,
                        0xffbe4144,
                        0xffdd71ff,
                        w,
                    );
                }
            },
        )
        .absolute()
        .size_full()
    }
}

impl Editor {
    pub(super) fn floor_buttons(
        &self,
        c: &Console,
        anchor: usize,
        z: f64,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let group = c.group();
        let mut bar = row().flex_none().gap_1().flex_wrap();
        let active = group.is_some();
        bar = bar.child(t.tool(
            "group-move",
            if active {
                Icon::Close
            } else {
                Icon::PlusMinusSquare
            },
            if active {
                "複数選択をやめる"
            } else {
                "同じ階で複数選択"
            },
            if active { t.blue } else { t.fg },
            cx,
            move |e, _| {
                let Panel::Settings(c) = &mut e.panel else {
                    return;
                };
                c.view.region = None;
                if active {
                    c.view.group = None;
                } else {
                    c.view.group = Some(Group {
                        anchor,
                        ids: BTreeSet::from([anchor]),
                        z,
                    });
                    if let Some(cam) = &mut c.view.camera {
                        cam.cursor = None;
                    }
                }
            },
        ));
        if let Some(group) = group {
            let picking = c.view.region.is_some();
            bar = bar
                .child(t.badge(format!("{} 台", group.ids.len()), t.blue))
                .child(t.tool(
                    "shift-box",
                    Icon::Square,
                    if picking {
                        "範囲選択をやめる"
                    } else {
                        "対角の 2 点で設備を追加"
                    },
                    if picking { t.blue } else { t.fg },
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.region = (!picking).then_some(Region::Start);
                        }
                    },
                ))
                .child(t.tool(
                    "shift-visible",
                    Icon::ShiftArea,
                    "表示範囲の移設候補を追加",
                    t.fg,
                    cx,
                    |e, _| {
                        let Panel::Settings(c) = &mut e.panel else {
                            return;
                        };
                        let Some(cam) = c.camera() else { return };
                        let marks = c.marks(Projection {
                            cam,
                            bounds: c.view.art.maps[cam.sheet].0,
                            side: 1.,
                        });
                        if let Some(g) = &mut c.view.group {
                            c.view.region = None;
                            g.ids.extend(marks.dots.into_iter().map(|d| d.0));
                        }
                    },
                ))
                .child(t.tool(
                    "shift-reset",
                    Icon::Reset,
                    "基準の設備だけ選択",
                    t.dim,
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel
                            && let Some(g) = &mut c.view.group
                        {
                            g.ids = BTreeSet::from([anchor]);
                            c.view.region = None;
                        }
                    },
                ));
            for (id, icon, label, import) in [
                (
                    "layout-save",
                    Icon::File,
                    "選択設備の相対配置をJSONで保存",
                    false,
                ),
                (
                    "layout-open",
                    Icon::Import,
                    "配置図を読み込み　同じ種類と台数を選び、Shift＋クリックで移設先を指定",
                    true,
                ),
            ] {
                bar = bar.child(t.tool(id, icon, label, t.fg, cx, move |e, _| {
                    let Panel::Settings(c) = &mut e.panel else {
                        return;
                    };
                    match c.layout_file(import) {
                        Ok(Some(msg)) => {
                            e.notice = msg;
                            e.warning = false;
                        }
                        Ok(None) => (),
                        Err(err) => e.warn(format!("{err:#}")),
                    }
                }));
            }
        }
        if self.mode == Mode::Cheat && group.is_none_or(|g| g.ids.len() == 1) {
            let key = format!("structures/build/{anchor}");
            if let Some(&field) = c
                .tabs
                .iter()
                .find(|(tab, _)| tab == "設備の新設")
                .and_then(|(_, indices)| indices.iter().find(|&&i| c.fields[i].key == key))
            {
                let height = group.map_or(z, |g| g.z);
                bar=bar.child(t.tool("floor-build",Icon::Plus,"同型の設備を指定地点に新設",t.dim,cx,move|e,_|{
                    let Panel::Settings(c)=&mut e.panel else {return};
                    match c.stage_construction(anchor,field,height) {
                        Ok(true)=>{e.warning=false;e.notice="新設を変更予定に追加しました。反映時に接続と空き領域を検査します".into();},
                        Ok(false)=>(),
                        Err(err)=>e.warn(format!("{err:#}")),
                    }
                }));
            }
            let key = format!("structures/dismantle/{anchor}");
            if let Some(&index) = c
                .tabs
                .iter()
                .find(|(tab, _)| tab == "設備の解体")
                .and_then(|(_, indices)| indices.iter().find(|&&i| c.fields[i].key == key))
            {
                bar = bar.child(t.tool(
                    "floor-dismantle",
                    Icon::Trash,
                    "選択した設備を解体",
                    t.dim,
                    cx,
                    move |e, _| {
                        let Panel::Settings(c) = &mut e.panel else {
                            return;
                        };
                        if !c.changes.is_empty() {
                            e.warn(
                                "解体はほかの変更を反映してから 1 台ずつ指定してください".into(),
                            );
                            return;
                        }
                        let row = &c.fields[index];
                        let Control::Choice(options) = &row.control else {
                            return;
                        };
                        let Some((id, _)) = options.get(1) else {
                            return;
                        };
                        if !confirm(&format!(
                            "{} を解体予定に追加しますか？\n\n{}",
                            row.name, row.detail
                        )) {
                            return;
                        }
                        match c.set(index, id.clone()) {
                            Ok(()) => {
                                e.warning = false;
                                e.notice =
                                    "解体を変更予定に追加しました。検査して反映してください".into();
                            }
                            Err(err) => e.warn(format!("{err:#}")),
                        }
                    },
                ));
            }
        }
        if let Some(last) = &c.view.last_shift
            && last.iter().all(|(k, v)| c.changes.get(k) == Some(v))
        {
            bar = bar.child(t.tool(
                "shift-undo",
                Icon::ArrowLeft,
                "直前の一括移設を変更予定から外す",
                t.dim,
                cx,
                |e, _| {
                    if let Panel::Settings(c) = &mut e.panel
                        && let Some(last) = c.view.last_shift.take()
                        && last.iter().all(|(k, v)| c.changes.get(k) == Some(v))
                    {
                        c.changes.retain(|k, _| !last.contains_key(k));
                        c.refresh();
                        e.warning = false;
                        e.notice = "直前の一括移設を変更予定から外しました".into();
                    }
                },
            ));
        }
        bar.child(gap()).child(t.tool(
            "floor-svg",
            Icon::Export,
            "読み込み時の階層図をSVGで保存",
            t.fg,
            cx,
            move |e, _| {
                let Panel::Settings(c) = &e.panel else { return };
                let Some(plan) = &c.view.plan else { return };
                let ids = c
                    .group()
                    .map(|g| g.ids.clone())
                    .unwrap_or_else(|| BTreeSet::from([anchor]));
                let Some(path) = FileDialog::new()
                    .add_filter(pal_edit::i18n::text("階層図"), &["svg"])
                    .set_file_name("pal-floor.svg")
                    .save_file()
                else {
                    return;
                };
                match plan.export_diagram(&path, anchor, &ids) {
                    Ok(()) => {
                        e.warning = false;
                        e.notice = "読み込み時の階層図を保存しました".into();
                    }
                    Err(err) => e.warn(format!("{err:#}")),
                }
            },
        ))
    }

    pub(super) fn set_floor(&mut self, axis: usize, height: f64) {
        if let Panel::Settings(c) = &mut self.panel
            && c.group().is_some()
            && let Some(g) = &mut c.view.group
        {
            g.z = height;
        } else {
            self.setting_value(axis, height.to_string());
        }
    }

    pub(super) fn shift_group(&mut self) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        match c.stage_group() {
            Ok(n) => {
                self.notice =
                    format!("{n} 台を移設予定に追加しました。反映時に空きと接続を検査します");
                self.warning = false;
            }
            Err(err) => self.warn(format!("{err:#}")),
        }
    }
}
