//! Map gestures stage typed changes, then the normal settings transaction
//! validates the original pins and the final mask before committing anything.
use super::*;

impl Console {
    pub(super) fn marker_plan(&self) -> Result<(usize, Pins)> {
        let i = *self
            .view
            .keys
            .get(pins::FIELD)
            .context("個人ピンを編集できません")?;
        let pins = Pins::parse(self.value(i), self.view.marker_count)?;
        Ok((i, pins))
    }
    pub(super) fn pin_no(&self, i: usize) -> Option<usize> {
        self.fields[i]
            .key
            .strip_prefix("exploration/local/marker/")?
            .split('/')
            .next()?
            .parse()
            .ok()
    }
    pub(super) fn change_pins(&mut self, i: usize, command: &str) -> Result<()> {
        let current = self.value(i);
        let next = if command.is_empty() {
            current
                .rsplit_once(' ')
                .map(|(before, _)| before)
                .unwrap_or_default()
                .to_owned()
        } else {
            ensure!(
                !self
                    .changes
                    .keys()
                    .any(|k| k.starts_with("exploration/local/marker/")),
                "先に既存ピンの変更を反映してください"
            );
            format!("{current} {command}").trim().to_owned()
        };
        if !command.is_empty() {
            let plan = Pins::parse(&next, self.view.marker_count)?;
            for (&j, &a) in &self.view.anchors {
                if a.x == j
                    && let Some(id) = self.pin_no(j)
                    && !plan.remove.contains(&id)
                    && let Some(p) = self.pin(a)
                {
                    ensure!(
                        !plan
                            .add
                            .iter()
                            .any(|&[x, y, _]| p.at[0] == x as f64 && p.at[1] == y as f64),
                        "同じ位置に既存のピンがあります"
                    );
                }
            }
        }
        self.set(i, next)?;
        self.active = Some(i);
        if let Some(cam) = &mut self.view.camera {
            cam.cursor = None;
        }
        Ok(())
    }
    pub(super) fn trace(&mut self, i: usize, pos: [f64; 2], n: usize, start: bool) {
        let Some(cam) = self.camera() else { return };
        if !matches!(cam.area, Some(Area::Brush(..))) || self.active != Some(i) {
            return;
        }
        let pt = cam
            .uv(pos)
            .map(|v| ((v * n as f64).floor() as usize).min(n - 1));
        if start {
            self.view.trace.clear();
        }
        let path = &mut self.view.trace;
        if (start || !path.is_empty()) && path.last() != Some(&pt) && path.len() <= 1024 {
            path.push(pt);
        }
    }
}

impl Editor {
    fn queue_pin(&mut self, i: usize, value: &str) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        match c.change_pins(i, value) {
            Ok(()) => {
                self.notice = if value.is_empty() {
                    "直前のピン操作を戻しました"
                } else if value.contains(',') {
                    "ピンの追加を予約しました"
                } else {
                    "ピンの削除を予約しました"
                }
                .into();
                self.warning = false;
            }
            Err(e) => self.warn(e.to_string()),
        }
    }
    pub(super) fn pin_tools(
        &self,
        c: &Console,
        mut strip: Div,
        cam: Camera,
        cx: &mut Context<Self>,
    ) -> Div {
        let Ok((i, plan)) = c.marker_plan() else {
            return strip;
        };
        let t = self.colors;
        if let Some([x, y]) = cam.cursor {
            let kind = c.view.marker_kind;
            strip = strip
                .child(t.tool(
                    "marker-kind",
                    Icon::Recent,
                    format!("ピンの種類　{kind}（次に切り替え）"),
                    t.dim,
                    cx,
                    |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.view.marker_kind = (c.view.marker_kind + 1) % 7;
                        }
                    },
                ))
                .child(mono(kind.to_string(), 12., t.fg))
                .child(t.tool(
                    "marker-add",
                    Icon::MapPin,
                    "指定地点にピンを追加",
                    t.blue,
                    cx,
                    move |e, _| e.queue_pin(i, &format!("{x},{y},{kind}")),
                ));
        } else if let Some(id) = c.active.and_then(|n| c.pin_no(n))
            && !plan.remove.contains(&id)
        {
            strip = strip.child(gap()).child(t.tool(
                "marker-remove",
                Icon::Trash,
                format!("ピン {id} を削除予定に追加"),
                t.gold,
                cx,
                move |e, _| e.queue_pin(i, &format!("-{id}")),
            ));
        }
        if !c.value(i).is_empty() {
            strip = strip.child(t.tool(
                "marker-pop",
                Icon::Reset,
                "直前のピン操作を戻す",
                t.fg,
                cx,
                move |e, _| e.queue_pin(i, ""),
            ));
        }
        strip
    }
    pub(super) fn brush_controls(&self, cam: Camera, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let state = cam.area.and_then(|v| {
            if let Area::Brush(a, b) = v {
                Some((a, b))
            } else {
                None
            }
        });
        let (reveal, r) = state.unwrap_or((true, 8));
        let mut tools = row().flex_none().gap_1();
        for (id, icon, title, on) in [
            ("brush-reveal", Icon::Eye, "ブラシで晴らす", true),
            ("brush-cover", Icon::Hidden, "ブラシで覆う", false),
        ] {
            let active = state.is_some() && reveal == on;
            tools = tools.child(t.tool(
                id,
                icon,
                title,
                if active { t.blue } else { t.dim },
                cx,
                move |e, _| {
                    let mut next = cam;
                    next.cursor = None;
                    next.area = (!active).then_some(Area::Brush(on, r));
                    e.set_camera(next);
                },
            ));
        }
        if state.is_some() {
            tools = tools.child(gap()).child(txt("半径", 12., t.dim));
            for (id, icon, delta, label) in [
                ("brush-smaller", Icon::Minus, -1, "細く"),
                ("brush-larger", Icon::Plus, 1, "太く"),
            ] {
                if delta == 1 {
                    tools = tools.child(mono(format!("{r}px"), 12., t.blue));
                }
                tools = tools.child(t.tool(id, icon, label, t.fg, cx, move |e, _| {
                    let mut next = cam;
                    next.area = Some(Area::Brush(
                        reveal,
                        r.saturating_add_signed(delta).clamp(1, 32),
                    ));
                    e.set_camera(next);
                }));
            }
        } else {
            tools = tools.child(txt("ブラシ", 12., t.dim));
        }
        tools
    }
    pub(super) fn finish_stroke(&mut self, i: usize, cx: &mut Context<Self>) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let path = std::mem::take(&mut c.view.trace);
        if self.busy || self.filter.naming || path.is_empty() || c.active != Some(i) {
            return;
        }
        let Some(Area::Brush(reveal, radius)) = c.view.camera.and_then(|v| v.area) else {
            return;
        };
        let Control::Fog(mask) = &c.fields[i].control else {
            return;
        };
        match mask.stroke(c.value(i), &path, radius, reveal) {
            Ok(next) => self.replace_preview(i, next, cx),
            Err(error) => self.warn(error.to_string()),
        }
    }
}
