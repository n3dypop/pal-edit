//! Compare a proposed species and form against one existing Pal.
use super::*;
use pal_edit::save::transform::{Change, Shape};
use roster_ui::fold;

struct Species {
    id: String,
    name: String,
    query: String,
    icon: Option<Arc<RenderImage>>,
}

impl Species {
    fn image(&self, n: f32, editor: &Editor) -> Div {
        let t = editor.colors;
        row()
            .size(px(n))
            .flex_none()
            .rounded_full()
            .justify_center()
            .bg(rgb(t.avatar))
            .border_1()
            .border_color(rgb(t.ring))
            .when(self.icon.is_none(), |d| {
                d.when_some(editor.unknown_pic(n * 0.7), |d, i| d.child(i))
            })
            .when_some(self.icon.as_ref(), |d, icon| {
                d.child(img(fitted(icon, n - 2.)).rounded_full().size(px(n - 2.)))
            })
    }
}

pub(crate) struct Transform {
    catalog: Vec<Species>,
    current: usize,
    selected: usize,
    shape: Shape,
    reset: bool,
}

fn label(s: Shape) -> &'static str {
    match s {
        Shape::Base => "通常",
        Shape::Alpha => "アルファパル",
        Shape::Lucky => "希少",
    }
}

impl Editor {
    pub(super) fn open_transform(&mut self, cx: &mut Context<Self>) {
        let (Some(s), Some(g)) = (&self.data, self.game.clone()) else {
            return;
        };
        let source = s.pal().clone();
        self.run(
            cx,
            "種族と形態を照合しています…",
            move || {
                let (base, shape) = g.transform_source(&source)?;
                let mut catalog =
                    g.transform_bases()
                        .into_iter()
                        .map(|c| Species {
                            id: c.id.clone(),
                            name: c.name.clone(),
                            query: fold(&format!("{} {}", c.id, c.name)),
                            icon: g.assets.portrait(&c.id, None).ok().map(|img| {
                                image_source(pal_edit::assets::icon_art::fit(&img, 128))
                            }),
                        })
                        .collect::<Vec<_>>();
                catalog.sort_by_cached_key(|c| (g.dex_order(&c.id), c.name.clone(), c.id.clone()));
                let current = catalog
                    .iter()
                    .position(|c| c.id == base)
                    .context("現在の種族を特定できません")?;
                Ok(Transform {
                    catalog,
                    current,
                    selected: current,
                    shape,
                    reset: false,
                })
            },
            |e, page| {
                e.filter.clear();
                e.panel = Panel::Transform(Box::new(page));
                e.notice = "変更先の種族と形態を選択してください".into();
            },
        );
    }
    pub(super) fn close_transform(&mut self) {
        self.filter.clear();
        self.panel = Panel::Roster;
        self.warning = false;
        self.notice = "パル一覧に戻りました".into();
    }

    fn apply_transform(&mut self, cx: &mut Context<Self>) {
        let Panel::Transform(v) = &self.panel else {
            return;
        };
        let s = self.data.as_ref().unwrap();
        let g = self.game.clone().unwrap();
        let c = &v.catalog[v.selected];
        let req = Change {
            player: s.player,
            index: s.selected,
            base: c.id.clone(),
            shape: v.shape,
            reset: v.reset,
        };
        let title = format!(
            "{} を {}（{}）に変更",
            s.labels[s.selected],
            c.name,
            label(v.shape)
        );
        if req.reset
            && !confirm(&format!(
                "{title}\n技とパッシブを変更先の初期状態に戻し、専門書による強化をリセットしますか？\n保存するまでは「変更」から取り消せます。"
            ))
        {
            return;
        }
        let mode = self.mode;
        let w = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let entry = JournalEntry {
            title: format!("種族・形態　{title}"),
            details: vec![Detail::new(
                "",
                format!("{} {} 番", place(s.pal().location), s.pal().slot),
                vec![
                    pal_edit::Change::set(
                        "種族・形態",
                        &s.labels[s.selected],
                        format!("{}（{}）", c.name, label(v.shape)),
                    ),
                    pal_edit::Change::note("個体ID・所有者を保持"),
                    pal_edit::Change::note(if v.reset {
                        "技・パッシブ・専門書による強化を再設定"
                    } else {
                        "育成値とスキルを引き継ぎ"
                    }),
                ],
            )]
            .into(),
        };
        self.run(
            cx,
            "所属・育成条件・編成を検査しています…",
            move || {
                let (next, index) = w.transform(&g, mode, &edits, req)?;
                Ok((Session::from_world(Some(&g), &dir, next, false)?, index))
            },
            move |e, (next, index)| e.finish_action(next, Some(index), entry),
        );
    }

    pub(super) fn transform_body(
        &self,
        v: &Transform,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.data.as_ref().unwrap();
        let g = self.game.as_ref().unwrap();
        let t = self.colors;
        let q = fold(&self.filter.text);
        let matches = v
            .catalog
            .iter()
            .enumerate()
            .filter(|(_, c)| q.split_whitespace().all(|word| c.query.contains(word)))
            .collect::<Vec<_>>();
        let mut list = col()
            .id(("species-list", matches.len()))
            .flex_1()
            .min_h_0()
            .scroll_y(("species-list", matches.len()))
            .gap_2();
        if matches.is_empty() {
            list = list.child(note("該当する種族はありません", t.dim));
        }
        let cols = if f32::from(window.viewport_size().width) >= 1170. {
            3
        } else {
            2
        };
        for group in matches.chunks(cols) {
            let mut line = row().w_full().gap_2().flex_none();
            for &(i, c) in group {
                let active = i == v.selected;
                line = line.child(
                    act(("species", i), cx, move |e, _| {
                        if let Panel::Transform(v) = &mut e.panel {
                            v.selected = i;
                        }
                    })
                    .aria_label(tr(format!("{}　{}", c.name, c.id)))
                    .aria_selected(active)
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .h(px(62.))
                    .px_2()
                    .border_1()
                    .bg(rgb(if active { t.soft } else { t.surface }))
                    .border_color(rgb(if active { t.fg } else { t.line }))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(c.image(42., self))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap_1()
                            .child(bold(c.name.clone(), 13., t.fg).truncate())
                            .child(txt(c.id.clone(), 11., t.dim).truncate()),
                    )
                    .when(i == v.current, |d| d.child(t.badge("現在", t.dim))),
                );
            }
            for _ in group.len()..cols {
                line = line.child(gap());
            }
            list = list.child(line);
        }
        let source = s.pal();
        let current = s.current();
        let c = &v.catalog[v.selected];
        let preview = g.transform_preview(source, current, &c.id, v.shape, v.reset);
        let mut forms = row().w_full().gap_1();
        for (i, shape) in [Shape::Base, Shape::Alpha, Shape::Lucky]
            .into_iter()
            .enumerate()
        {
            let active = v.shape == shape;
            forms = forms.child(
                t.button(
                    ("shape", i),
                    label(shape),
                    if active { t.surface } else { t.fg },
                    cx,
                    move |e, _| {
                        if let Panel::Transform(v) = &mut e.panel {
                            v.shape = shape;
                        }
                    },
                )
                .checked(Role::RadioButton, active)
                .flex_1()
                .when(active, |d| d.bg(rgb(t.fg))),
            );
        }
        let from = row()
            .gap_3()
            .flex_none()
            .child(self.icon(s, s.selected, 46.))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(bold(s.labels[s.selected].clone(), 14., t.fg).truncate())
                    .child(txt(
                        format!(
                            "{}　{} 番　・　Lv.{}",
                            place(source.location),
                            source.slot,
                            current.level.unwrap_or(1)
                        ),
                        12.,
                        t.dim,
                    )),
            );
        let to = row().gap_3().flex_none().child(c.image(46., self)).child(
            col()
                .min_w_0()
                .flex_1()
                .child(bold(c.name.clone(), 15., t.fg).truncate())
                .child(
                    txt(
                        preview.as_ref().map(|p| &p.id).unwrap_or(&c.id).clone(),
                        12.,
                        t.dim,
                    )
                    .truncate(),
                ),
        );
        let reset = act("transform-reset", cx, |e, _| {
            if let Panel::Transform(v) = &mut e.panel {
                v.reset = !v.reset;
            }
        })
        .checked(Role::CheckBox, v.reset)
        .aria_label(tr("技・パッシブ・専門書による強化をリセット"))
        .min_h(px(34.))
        .py_1()
        .flex_none()
        .w_full()
        .gap_2()
        .px_2()
        .border_1()
        .border_color(rgb(t.line))
        .hover(move |d| d.bg(rgb(t.hover)))
        .child(
            if v.reset {
                Icon::CircleCheckFilled
            } else {
                Icon::Square
            }
            .view(16., if v.reset { t.gold } else { t.dim }),
        )
        .child(
            txt(
                "技・パッシブ・専門書による強化をリセット",
                13.,
                if v.reset { t.gold } else { t.fg },
            )
            .min_w_0()
            .flex_1()
            .whitespace_normal(),
        );
        let help=t.help("transform-help","変更時の扱い",
            "個体ID・所有者・保管枠・レベル・個体値は維持します。HPと満腹度は変更先の推定上限までに制限します。希少形態は専用パッシブを追加します。",cx);
        let mut detail = col()
            .id("transform-detail")
            .flex_1()
            .min_h_0()
            .scroll_y("transform-detail")
            .gap_3()
            .child(from)
            .child(t.line())
            .child(to)
            .child(
                forms
                    .id("shapes")
                    .role(Role::RadioGroup)
                    .aria_label(tr("種族・形態")),
            )
            .child(reset)
            .child(help);
        let visible = matches.iter().any(|(id, _)| *id == v.selected);
        let can_apply = preview.is_ok() && self.mode == Mode::Cheat && visible;
        match preview {
            Err(e) => {
                detail = detail.child(note(
                    format!("{e:#}"),
                    if v.selected == 0 && source.rare == (v.shape == Shape::Lucky) {
                        t.dim
                    } else {
                        t.gold
                    },
                ));
            }
            Ok(next) => {
                let stats = &next.stats;
                let hp = g
                    .estimated_hp(&next)
                    .map_or_else(|| "—".into(), |v| (v / 1000).to_string());
                let mut summary = row()
                    .flex_none()
                    .gap_1()
                    .flex_wrap()
                    .child(t.badge(gender_name(&stats.training.gender), t.fg))
                    .child(t.badge(format!("最大HP ≈ {hp}"), t.fg))
                    .child(t.badge(format!("習得 {} 技", stats.learned.len()), t.dim));
                if next.rare {
                    summary = summary.child(Icon::Star.view(16., t.gold));
                }
                detail = detail.child(summary);
                for (title, ids, passive) in [
                    ("装備技", &stats.equipped, false),
                    ("パッシブ", &stats.passives, true),
                ] {
                    detail = detail.child(
                        col()
                            .gap_1()
                            .flex_none()
                            .child(bold(title, 12., t.dim))
                            .child(self.skill_list(ids, passive)),
                    );
                }
                if !stats.learned.is_empty() {
                    let names = stats
                        .learned
                        .iter()
                        .map(|id| g.name(id, false))
                        .collect::<Vec<_>>()
                        .join("・");
                    detail = detail.child(t.help("transform-moves", "習得技", names, cx));
                }
                let mut jobs = vec![];
                if let Some(growth) = g.growth(&next) {
                    for (i, n) in growth.minimum(stats.training.rank).into_iter().enumerate() {
                        if n > 0 {
                            jobs.push(format!(
                                "{} {}",
                                WORK_LABELS[i],
                                i32::from(n) + stats.training.work[i]
                            ));
                        }
                    }
                }
                if !jobs.is_empty() {
                    detail =
                        detail.child(t.help("transform-work", "作業適性", jobs.join("　"), cx));
                }
            }
        }
        let mut right = col()
            .w(px(352.))
            .h_full()
            .flex_none()
            .bg(rgb(t.surface))
            .p_4()
            .gap_3()
            .child(detail);
        if !visible {
            right = right.child(note("検索結果から変更先を選択してください", t.dim));
        } else if can_apply {
            right = right.child(
                t.tool(
                    "apply-transform",
                    Icon::Check,
                    "検査して反映",
                    t.surface,
                    cx,
                    Self::apply_transform,
                )
                .w_full()
                .bg(rgb(t.fg)),
            );
        } else if self.mode == Mode::Normal {
            right = right.child(note("変更には Extended mode が必要です", t.gold));
        }
        row()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .p_4()
                    .gap_3()
                    .child(
                        row()
                            .flex_none()
                            .gap_2()
                            .child(Icon::ComponentVariant.view(20., t.fg))
                            .child(bold("種族・形態", 17., t.fg))
                            .child(t.badge(format!("{} 種", matches.len()), t.dim)),
                    )
                    .child(self.filter_row(window, cx))
                    .child(list),
            )
            .child(right)
    }
}
