use super::*;
use pal_edit::save::transfer::{Operation, Order};

#[derive(Clone, Copy)]
pub(crate) struct Arrange {
    action: usize,
    dest: Location,
    first: u32,
    page: usize,
    copy: Draft,
}
impl Session {
    pub(super) fn selected_ids(&self) -> Vec<usize> {
        if self.multi {
            self.marked.iter().copied().collect()
        } else {
            vec![self.selected]
        }
    }
}

impl Editor {
    pub(super) fn start_multi(&mut self) {
        let s = self.data.as_mut().unwrap();
        s.multi = true;
        s.marked = BTreeSet::from([s.selected]);
        self.panel = Panel::Roster;
        self.notice =
            "一覧や手持ちで個体をクリックして選択を切り替えます。別ページの選択も残ります".into();
        self.warning = false;
    }

    pub(super) fn end_multi(&mut self) {
        if let Some(s) = self.data.as_mut() {
            s.multi = false;
            s.marked.clear();
        }
        self.panel = Panel::Roster;
    }

    pub(super) fn arrange(&mut self, action: usize, copy: Option<Draft>) {
        let s = self.data.as_ref().unwrap();
        let Some(&id) = s.selected_ids().first() else {
            self.warn("操作する個体を選択してください".into());
            return;
        };
        if action == 2
            && let Err(e) = self
                .labels
                .check_delete(s.selected_ids().into_iter().map(|i| &s.world.pals[i]))
        {
            return self.warn(format!("削除を中止しました　{e:#}"));
        }
        let dest = if s.world.global_only() {
            Location::Global
        } else if s.world.pals[id].location == Location::Box
            && action == 0
            && s.world.storage(Location::Dimension, s.player).is_some()
        {
            Location::Dimension
        } else {
            Location::Box
        };
        self.panel = Panel::Arrange(Arrange {
            action,
            dest,
            first: 0,
            page: 0,
            copy: copy.unwrap_or_default(),
        });
        self.filter.clear();
    }
    pub(super) fn multi_view(&self, s: &Session, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ids = self.selection_page(s);
        let mut pane = col()
            .h_full()
            .flex_none()
            .w(px(385.))
            .p_4()
            .gap_3()
            .bg(rgb(t.surface))
            .child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(bold("複数選択", 16., t.fg))
                    .child(t.badge(format!("{} 体", s.marked.len()), t.blue))
                    .child(gap())
                    .child(t.tool(
                        "end-multi",
                        Icon::Close,
                        "複数選択を終了",
                        t.fg,
                        cx,
                        |e, _| e.end_multi(),
                    )),
            );
        if matches!(self.panel, Panel::Roster) {
            pane = pane
                .child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(t.tool(
                            "add-page",
                            Icon::Grid,
                            "ページを選択",
                            t.fg,
                            cx,
                            move |e, _| {
                                let s = e.data.as_mut().unwrap();
                                s.marked.extend(
                                    ids.iter()
                                        .copied()
                                        .filter(|&i| s.world.may_edit(s.player, &s.world.pals[i])),
                                );
                            },
                        ))
                        .child(t.tool(
                            "all-results",
                            Icon::List,
                            "現在の検索結果を全ページ選択に追加",
                            t.fg,
                            cx,
                            |e, _| e.select_results(),
                        ))
                        .child(t.tool(
                            "clear-multi",
                            Icon::CircleCross,
                            "選択を解除",
                            t.dim,
                            cx,
                            |e, _| e.data.as_mut().unwrap().marked.clear(),
                        )),
                )
                .child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(t.tool(
                            "move-many",
                            Icon::Move,
                            "移動・入替",
                            t.fg,
                            cx,
                            |e, _| e.arrange(0, None),
                        ))
                        .child(
                            t.tool("copy-many", Icon::Duplicate, "複製", t.fg, cx, |e, _| {
                                e.arrange(1, None)
                            }),
                        )
                        .child(self.label_button(s, cx))
                        .when(s.marked.len() > 1, |d| {
                            d.child(t.tool(
                                "compare",
                                Icon::ArrowLeftArrowRight,
                                "個体を比較",
                                t.fg,
                                cx,
                                |e, _| e.panel = Panel::Compare(Comparison::default()),
                            ))
                        })
                        .child(gap())
                        .child(t.tool(
                            "delete-many",
                            Icon::Trash,
                            "選択個体を削除",
                            t.gold,
                            cx,
                            |e, _| e.arrange(2, None),
                        )),
                );
        }
        let mut rows = col()
            .id("selection")
            .min_h_0()
            .flex_1()
            .gap_1()
            .scroll_y("selection");
        if s.marked.is_empty() {
            rows = rows.child(note("手持ちや一覧から個体を選んでください。", t.dim));
        }
        for &i in s.marked.iter().take(150) {
            let p = &s.world.pals[i];
            rows = rows.child(
                act(("unmark", i), cx, move |e, _| {
                    e.data.as_mut().unwrap().marked.remove(&i);
                    e.panel = Panel::Roster;
                })
                .h(px(48.))
                .px_2()
                .gap_2()
                .bg(rgb(t.soft))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(self.icon(s, i, 34.))
                .child(
                    bold(s.labels[i].clone(), 13., t.fg)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(txt(
                    format!("{} / {}", place(p.location), s.world.slot_text(p)),
                    12.,
                    t.dim,
                ))
                .child(Icon::Close.view(16., t.dim))
                .hint(t, "選択を解除")
                .aria_label(tr(format!("{} の選択を解除", s.labels[i]))),
            );
        }
        if s.marked.len() > 150 {
            rows = rows.child(note(format!("ほか {} 体", s.marked.len() - 150), t.dim));
        }
        pane.child(t.line()).child(rows)
    }
    pub(super) fn finish_action(
        &mut self,
        mut next: Session,
        focus: Option<usize>,
        entry: JournalEntry,
    ) {
        let mut old = self.data.take().unwrap();
        old.rollback = None;
        next.initial = old.initial.clone();
        next.journal = old.journal.clone();
        if let Some(game) = &self.game {
            next.journal.extend(old.journal_edits(game));
        }
        let message = entry.title.clone();
        next.journal.push(entry);
        next.needs_cheat = old.needs_cheat || self.mode == Mode::Cheat;
        next.player = old.player;
        next.rollback = Some(Box::new(old));
        self.data = Some(next);
        self.panel = Panel::Roster;
        self.filter.clear();
        self.roster_filter.clear();
        let s = self.data.as_ref().unwrap();
        if let Some(i) = focus.or_else(|| s.world.pals.iter().position(|p| s.visible(p))) {
            self.reveal(i);
        }
        self.notice = format!("{message}　・　「変更」で確認し、保存してください");
        self.warning = false;
    }
    pub(super) fn rollback(&mut self) {
        let s = self.data.as_mut().unwrap();
        if !s.edits.is_empty() && !confirm("一括操作の後に行った個体編集も戻しますか？")
        {
            return;
        }
        let Some(old) = s.rollback.take() else {
            return;
        };
        self.data = Some(*old);
        let s = self.data.as_ref().unwrap();
        if !s.world.pals.is_empty() {
            self.select(s.selected);
        }
        self.panel = Panel::Roster;
        self.warning = false;
        self.notice = "直前の一括操作を取り消しました".into();
    }

    fn execute_order(&mut self, cx: &mut Context<Self>) {
        let Panel::Arrange(a) = self.panel else {
            return;
        };
        let s = self.data.as_ref().unwrap();
        let selected = s.selected_ids();
        let n = selected.len();
        let op = match a.action {
            0 => Operation::Move,
            1 => Operation::Copy {
                count: a.copy.count,
                variation: a.copy.random.then_some(a.copy.fields),
            },
            _ => Operation::Delete,
        };
        let name = if n == 1 {
            s.labels[selected[0]].clone()
        } else {
            format!("{n} 体")
        };
        let mut desc = match op {
            Operation::Move => format!("{name} を{}へ移動", place(a.dest)),
            Operation::Copy { count, .. } => {
                format!("{name} を{}に計 {} 体複製", place(a.dest), count * n)
            }
            Operation::Delete => format!("{name} を削除"),
        };
        if matches!(op, Operation::Delete) {
            if let Err(e) = self
                .labels
                .check_delete(selected.iter().map(|&i| &s.world.pals[i]))
            {
                return self.warn(format!("削除を中止しました　{e:#}"));
            }
            if !confirm(&format!(
                "選択した {n} 体を削除しますか？\n登録中の作業も解除します。保存するまで元のファイルは変更しません。"
            )) {
                return;
            }
        } else if a.first > 0 {
            // One pal goes to that very slot; several fill free slots
            // from it on.
            let placed = match op {
                Operation::Copy { count, .. } => count * n,
                _ => n,
            };
            desc.push_str(&if placed == 1 {
                format!("（{} 番へ）", a.first)
            } else {
                format!("（{} 番以降の空き枠へ）", a.first)
            });
            if a.action == 0
                && s.world
                    .pals
                    .iter()
                    .any(|p| s.visible(p) && p.location == a.dest && p.slot == a.first)
            {
                desc = format!("{name} と{} {} 番を入れ替え", place(a.dest), a.first);
                if !confirm(&format!("{desc}ますか？")) {
                    return;
                }
            }
        }
        let order = Order {
            player: s.player,
            selected,
            operation: op,
            destination: a.dest,
            first: a.first,
        };
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let game = self.game.clone().unwrap();
        let mode = self.mode;
        self.run(
            cx,
            "選択した個体と保管先を照合し、変更結果を再検査しています…",
            move || {
                let (next, focus) = world.transfer(&game, mode, &edits, order)?;
                Ok((Session::from_world(Some(&game), &dir, next, false)?, focus))
            },
            move |e, (next, focus)| e.finish_action(next, focus, desc.into()),
        );
    }

    pub(super) fn arrange_view(&self, s: &Session, a: Arrange, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ids = s.selected_ids();
        let n = ids.len();
        let title = ["移動・入れ替え", "複製先を指定", "個体を削除"][a.action];
        let mut panel = col().h_full().flex_1().min_w_0().p_4().gap_3().child(
            row()
                .flex_none()
                .gap_2()
                .child(bold(title, 17., t.fg))
                .child(t.badge(format!("{n} 体"), t.dim))
                .child(gap())
                .child(t.back(cx)),
        );
        let mut body = col()
            .id("arrange-view")
            .min_h_0()
            .flex_1()
            .gap_2()
            .scroll_y("arrange-view");
        if a.action == 2 {
            body=body.child(note("選択した個体を収納枠・所属先・作業割り当てから削除します。運搬中の品が残る場合は中止します。",t.gold).p_3().bg(rgb(t.warn_bg)).rounded_md());
            for &id in ids.iter().take(80) {
                let p = &s.world.pals[id];
                body = body.child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(self.icon(s, id, 38.))
                        .child(bold(s.labels[id].clone(), 14., t.fg))
                        .child(gap())
                        .child(txt(
                            format!("{} / {}", place(p.location), s.world.slot_text(p)),
                            13.,
                            t.dim,
                        )),
                );
            }
            if ids.len() > 80 {
                body = body.child(note(format!("ほか {} 体", ids.len() - 80), t.dim));
            }
            return panel.child(body).child(t.button(
                "confirm-delete",
                format!("{n} 体を削除…"),
                t.gold,
                cx,
                |e, cx| e.execute_order(cx),
            ));
        }
        let Some(game) = self.game.as_ref() else {
            return panel;
        };
        let targets = s.world.targets(game, s.player);
        let mut places = row().gap_1().flex_none().flex_wrap();
        for (i, target) in targets.iter().enumerate() {
            let loc = target.location;
            places = places.child(
                t.button(
                    ("dest", i),
                    place(loc),
                    if a.dest == loc { t.surface } else { t.fg },
                    cx,
                    move |e, _| {
                        if let Panel::Arrange(ref mut a) = e.panel {
                            a.dest = loc;
                            a.first = 0;
                            a.page = 0;
                        }
                    },
                )
                .when(a.dest == loc, |d| d.bg(rgb(t.fg)))
                .h(px(27.)),
            );
        }
        body = body.child(places);
        let Some(target) = targets.iter().find(|v| v.location == a.dest) else {
            return panel.child(body.child(note("操作できる保管先を選んでください。", t.dim)));
        };
        let capacity = target.capacity as usize;
        let first = target.free.first().copied().unwrap_or(1);
        let page = if a.page == 0 {
            (first as usize - 1) / 30
        } else {
            a.page - 1
        };
        let pages = capacity.div_ceil(30).max(1);
        let mut nav = row()
            .gap_1()
            .flex_none()
            .child(txt(
                format!("空き {} / {capacity}", target.free.len()),
                13.,
                t.dim,
            ))
            .child(gap());
        for (i, step) in [-10isize, -1, 1, 10].into_iter().enumerate() {
            if i == 2 {
                nav = nav.child(mono(format!("{} / {pages}", page + 1), 12., t.fg).mx_1());
            }
            nav = nav.child(
                t.button(
                    ("target-page", i),
                    format!("{step:+}"),
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Arrange(ref mut a) = e.panel {
                            a.page = page.saturating_add_signed(step).min(pages - 1) + 1;
                        }
                    },
                )
                // Whole sentences per direction, so each translates.
                .aria_label(tr(if step < 0 {
                    format!(
                        "移動先の枠のページを {} 戻す　現在 {} / {pages}",
                        step.abs(),
                        page + 1
                    )
                } else {
                    format!(
                        "移動先の枠のページを {} 進める　現在 {} / {pages}",
                        step.abs(),
                        page + 1
                    )
                }))
                .h(px(26.)),
            );
        }
        body = body.child(nav);
        let mut grid = col().gap_1().flex_none();
        for r in 0..5 {
            let mut line = row().gap_1();
            for c in 0..6 {
                let number = (page * 30 + r * 6 + c + 1) as u32;
                if number > target.capacity {
                    line = line.child(div().flex_1());
                    continue;
                }
                let available = target.free.binary_search(&number).is_ok();
                let pal = if !available {
                    s.world
                        .pals
                        .iter()
                        .position(|p| s.visible(p) && p.location == a.dest && p.slot == number)
                } else {
                    None
                };
                let enabled = available
                    || (n == 1 && a.action == 0 && pal.is_some() && pal != ids.first().copied());
                let on = a.first == number;
                let mut label = row().h(px(36.)).w_full().justify_center().gap_1();
                if let Some(id) = pal {
                    label = label.child(self.icon(s, id, 23.));
                }
                label = label.child(mono(
                    number.to_string(),
                    12.,
                    if on {
                        t.surface
                    } else if enabled {
                        t.fg
                    } else {
                        t.disabled
                    },
                ));
                let speech = format!(
                    "{number} 番{}{}",
                    pal.map(|id| format!("　{}", s.labels[id]))
                        .unwrap_or_default(),
                    if enabled {
                        ""
                    } else {
                        "　選択できません"
                    }
                );
                let slot = act(("dest-slot", number as usize), cx, move |e, _| {
                    if enabled && let Panel::Arrange(ref mut a) = e.panel {
                        a.first = number;
                    }
                })
                .aria_label(tr(speech))
                .aria_selected(on)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(if on { t.fg } else { t.surface }))
                .when(!enabled, |d| d.cursor_not_allowed())
                .when(enabled && !on, |d| {
                    d.hover(move |el| el.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                })
                .child(label);
                line = line.child(slot);
            }
            grid = grid.child(line);
            if (page * 30 + (r + 1) * 6) >= capacity {
                break;
            }
        }
        let swap = a.first != 0 && !target.free.contains(&a.first);
        let label = if swap {
            format!("{} 番と入れ替え", a.first)
        } else if a.first > 0 {
            format!("{} 番から空き順", a.first)
        } else {
            "空き枠を自動選択".into()
        };
        body = body.child(grid).child(
            row()
                .flex_none()
                .justify_between()
                .child(bold(label, 13., t.fg))
                .child(t.button("auto-slot", "自動", t.dim, cx, |e, _| {
                    if let Panel::Arrange(ref mut a) = e.panel {
                        a.first = 0;
                        a.page = 0;
                    }
                })),
        );
        if a.action == 1 {
            let mut amount = row()
                .gap_1()
                .flex_none()
                .child(bold("1 体あたり", 13., t.fg))
                .child(gap());
            for (i, step) in [-10isize, -1, 1, 10].into_iter().enumerate() {
                if i == 2 {
                    amount = amount.child(mono(format!("{} 体", a.copy.count), 13., t.fg).mx_2());
                }
                amount = amount.child(
                    t.button(("each", i), format!("{step:+}"), t.fg, cx, move |e, _| {
                        if let Panel::Arrange(ref mut a) = e.panel {
                            a.copy.count = a
                                .copy
                                .count
                                .saturating_add_signed(step)
                                .clamp(1, capacity.max(1));
                        }
                    })
                    .aria_label(tr(if step < 0 {
                        format!(
                            "1 体あたりの複製数を {} 減らす　現在 {} 体",
                            step.abs(),
                            a.copy.count
                        )
                    } else {
                        format!(
                            "1 体あたりの複製数を {} 増やす　現在 {} 体",
                            step.abs(),
                            a.copy.count
                        )
                    })),
                );
            }
            let mut opts = row().gap_1().flex_wrap().flex_none();
            for (i, (name, on)) in [
                ("ランダム", a.copy.random),
                ("順番", a.copy.fields.passives),
                ("性別", a.copy.fields.gender),
                ("個体値", a.copy.fields.iv),
            ]
            .into_iter()
            .enumerate()
            {
                if !a.copy.random && i > 0 {
                    break;
                }
                opts = opts.child(
                    t.button(
                        ("opt", i),
                        name,
                        if on { t.blue } else { t.dim },
                        cx,
                        move |e, _| {
                            if let Panel::Arrange(ref mut a) = e.panel {
                                let v = match i {
                                    0 => &mut a.copy.random,
                                    1 => &mut a.copy.fields.passives,
                                    2 => &mut a.copy.fields.gender,
                                    _ => &mut a.copy.fields.iv,
                                };
                                *v = !*v;
                            }
                        },
                    )
                    // On or off as a mark, not a character.
                    .checked(Role::CheckBox, on)
                    .gap_1()
                    .child(if on {
                        Icon::Check.view(14., t.blue)
                    } else {
                        Icon::Plus.view(14., t.dim)
                    }),
                );
            }
            body = body.child(t.line()).child(amount).child(opts);
            if a.copy.random {
                body = body.child(note(
                    "性別は配合、個体値は能力に影響します。100 と未設定は維持します。",
                    t.dim,
                ));
            }
        } else {
            body = body.child(note(
                "1 体の移動では、使用中の枠を選ぶと個体を入れ替えます。",
                t.dim,
            ));
        }
        let total = if a.action == 1 { n * a.copy.count } else { n };
        let enough = swap || target.free.iter().filter(|&&i| i >= a.first).count() >= total;
        panel = panel.child(body);
        if !enough {
            return panel.child(note(
                "空き枠が足りません。別の保管先・開始位置を選んでください。",
                t.gold,
            ));
        }
        let label = if swap {
            "入れ替える…".into()
        } else {
            format!(
                "{total} 体を{}へ{}",
                place(a.dest),
                if a.action == 1 { "複製" } else { "移動" }
            )
        };
        panel.child(
            t.button("transfer", label, t.surface, cx, |e, cx| {
                e.execute_order(cx)
            })
            .h(px(36.))
            .bg(rgb(t.fg)),
        )
    }
}
