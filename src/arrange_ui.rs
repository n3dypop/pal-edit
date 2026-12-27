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
const SELECTION_ROWS: usize = 60;
impl Session {
    pub(super) fn pal_at(&self, i: usize) -> String {
        let p = &self.world.pals[i];
        format!(
            "{} / {}　{}",
            place(p.location),
            self.world.slot_text(p),
            self.labels[i]
        )
    }
    pub(super) fn target_name(&self, ids: &[usize]) -> String {
        let Some(&first) = ids.first() else {
            return String::new();
        };
        let name = self.pal_at(first);
        if ids.len() == 1 {
            name
        } else {
            format!("{name} ほか {} 体", ids.len() - 1)
        }
    }
    fn copy_block(&self, g: &Game, mode: Mode, ids: &[usize], draft: Draft) -> Option<String> {
        for &i in ids {
            if mode == Mode::Normal && self.issues.get(&i).is_some_and(|issues| !issues.is_empty())
            {
                return Some(format!(
                    "{}　要確認の項目があります。「判定を見る」で内容を確認してください。",
                    self.pal_at(i)
                ));
            }
            if draft.random
                && !draft
                    .fields
                    .available(g, &self.world.pals[i], self.stats(i))
                    .any()
            {
                return Some(format!(
                    "{}　変更できる項目を選ぶか「そのまま複製」を選択してください。",
                    self.pal_at(i)
                ));
            }
        }
        None
    }
    /// Keep normal operations portable across mode changes. Only retry an
    /// unsuccessful in-memory transaction when Extended mode was selected.
    pub(super) fn transfer_checked(
        world: &World,
        game: &Game,
        mode: Mode,
        edits: &Changes,
        order: Order,
        dir: &std::path::Path,
    ) -> Result<(Self, Option<usize>)> {
        let (next, focus, extended) = if mode == Mode::Normal {
            let (next, focus) = world.transfer(game, mode, edits, order)?;
            (next, focus, false)
        } else {
            match world.transfer(game, Mode::Normal, edits, order.clone()) {
                Ok((next, focus)) => (next, focus, false),
                Err(_) => {
                    let (next, focus) = world.transfer(game, mode, edits, order)?;
                    (next, focus, true)
                }
            }
        };
        let mut data = Self::from_world(Some(game), dir, next, false)?;
        data.needs_cheat = extended;
        Ok((data, focus))
    }
    fn blocked_selection(&self, mode: Mode) -> Option<String> {
        let mut blocked = self
            .marked
            .iter()
            .filter_map(|&i| {
                let p = &self.world.pals[i];
                let reason = self.world.edit_block(self.player, p).or_else(|| {
                    (mode == Mode::Normal && cheat_only(p)).then_some("Extended mode 専用")
                })?;
                Some((i, reason))
            })
            .collect::<Vec<_>>();
        if blocked.is_empty() {
            return None;
        }
        blocked.sort_unstable();
        let mut lines = vec![pal_edit::i18n::text(&format!(
            "閲覧のみ {} 体",
            blocked.len()
        ))];
        for &(i, reason) in blocked.iter().take(3) {
            let p = &self.world.pals[i];
            lines.push(format!(
                "{} #{}　{}",
                self.labels[i],
                self.world.slot_text(p),
                pal_edit::i18n::text(reason)
            ));
        }
        if blocked.len() > 3 {
            lines.push(pal_edit::i18n::text(&format!(
                "ほか {} 体",
                blocked.len() - 3
            )));
        }
        Some(lines.join("\n"))
    }
    pub(super) fn selected_ids(&self) -> Vec<usize> {
        if self.multi {
            self.marked.iter().copied().collect()
        } else {
            self.selection().into_iter().collect()
        }
    }
}

impl Editor {
    pub(super) fn start_multi(&mut self) {
        let s = self.data.as_mut().unwrap();
        s.multi = true;
        s.marked = s.selection().into_iter().collect();
        s.marked_page = 0;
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
        if s.multi
            && let Some(reason) = s.blocked_selection(self.mode)
        {
            return self.warn(reason);
        }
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
    fn marked_nav(&self, page: usize, pages: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut bar = row()
            .flex_none()
            .gap_2()
            .child(mono(format!("{} / {pages}", page + 1), 12., t.dim))
            .child(gap());
        for (delta, icon, label) in [
            (-1, Icon::ChevronLeft, "選択個体の前のページ"),
            (1, Icon::ChevronRight, "選択個体の次のページ"),
        ] {
            bar = bar.child(t.mini(label, icon, label, t.fg, cx, move |e, _| {
                if let Some(s) = &mut e.data {
                    s.marked_page = roster_ui::step_page(page, pages, delta);
                }
            }));
        }
        bar
    }
    pub(super) fn multi_view(&self, s: &Session, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let (ids, page_label) = self.selection_page(s);
        // Party members remain visible independently of filters on the two grids.
        let hidden = outside_selection(
            &s.marked,
            ids.iter().copied().chain(
                s.world
                    .pals
                    .iter()
                    .enumerate()
                    .take_while(|(_, p)| p.location == Location::Party)
                    .filter(|(_, p)| !s.world.global_only() && s.visible(p))
                    .map(|(i, _)| i),
            ),
        );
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
                    .id("selection-summary")
                    .role(Role::Group)
                    .aria_label(format!(
                        "{}　{}　{}",
                        pal_edit::i18n::text("複数選択"),
                        pal_edit::i18n::text(&format!("{} 体", s.marked.len())),
                        pal_edit::i18n::format("表示外 {0}", &[&hidden.to_string()])
                    ))
                    .child(bold("複数選択", 16., t.fg).min_w_0().truncate())
                    .child(
                        act("open-scope", cx, |e, _| e.selection_breakdown())
                            .aria_label(tr("選択の内訳"))
                            .hint(t, "選択の内訳")
                            .child(t.badge(format!("{} 体", s.marked.len()), t.blue)),
                    )
                    .when(hidden > 0, |d| {
                        d.child(
                            txt(
                                pal_edit::i18n::format("表示外 {0}", &[&hidden.to_string()]),
                                12.,
                                t.dim,
                            )
                            .flex_none(),
                        )
                    })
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
            let extra = ids
                .iter()
                .filter(|&&i| {
                    !s.marked.contains(&i) && s.world.may_edit(s.player, &s.world.pals[i])
                })
                .count();
            pane = pane
                .child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(t.tool(
                            "add-page",
                            Icon::SelectPage,
                            format!("{page_label}  +{extra}"),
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
                            Icon::SelectResults,
                            self.all_results_label(s),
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
                        .child(t.tool(
                            "edit-many",
                            Icon::Batch,
                            "一括編集",
                            t.fg,
                            cx,
                            Editor::begin_batch,
                        ))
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
        if let Some(reason) = s.blocked_selection(self.mode) {
            pane = pane.child(note(reason, t.gold).max_h(px(142.)).overflow_hidden());
        }
        let pages = s.marked.len().div_ceil(SELECTION_ROWS).max(1);
        let page = s.marked_page.min(pages - 1);
        if pages > 1 {
            pane = pane.child(self.marked_nav(page, pages, cx));
        }
        let mut rows = col()
            .id(("selection", page))
            .role(Role::List)
            .aria_label(tr("選択した個体"))
            .min_h_0()
            .flex_1()
            .gap_1()
            .scroll_y(("selection", page));
        if s.marked.is_empty() {
            rows = rows.child(note("手持ちや一覧から個体を選んでください。", t.dim));
        }
        for &i in s
            .marked
            .iter()
            .skip(page * SELECTION_ROWS)
            .take(SELECTION_ROWS)
        {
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
                .aria_label(tr(format!("{} の選択を解除", s.pal_at(i)))),
            );
        }
        pane.child(t.line()).child(rows)
    }
    pub(super) fn finish_action(
        &mut self,
        next: Session,
        focus: Option<usize>,
        entry: JournalEntry,
    ) {
        self.complete_action(next, focus, entry, false)
    }
    pub(super) fn complete_action(
        &mut self,
        mut next: Session,
        focus: Option<usize>,
        entry: JournalEntry,
        stay: bool,
    ) {
        let old = self.data.take().unwrap();
        next.initial = old.initial.clone();
        next.journal = old.journal.clone();
        if let Some(game) = &self.game {
            next.journal.extend(old.journal_edits(game));
        }
        let message = entry.title.clone();
        next.journal.push(entry);

        next.needs_cheat |= old.needs_cheat || (!stay && self.mode == Mode::Cheat);
        next.player = old.player;
        next.grid = old.grid.clone();
        next.selection_active = false;
        self.timeline.snapshot(old);
        self.data = Some(next);
        self.preset_view = None;
        self.panel = Panel::Roster;
        self.filter.clear();
        let s = self.data.as_ref().unwrap();
        if stay {
            self.resume_roster(focus);
            if let Some(i) = self.data.as_ref().and_then(Session::selection) {
                self.effects.show(Cue::Pal(i), self.animate);
            }
        } else if let Some(i) = focus.filter(|&i| s.world.pals.get(i).is_some_and(|p| s.visible(p)))
        {
            self.reveal(i);
        } else {
            self.report = Report::default();
        }
        self.notice = format!("{message}　・　「変更」で確認し、保存してください");
        self.warning = false;
    }
    fn execute_order(&mut self, cx: &mut Context<Self>) {
        let Panel::Arrange(a) = self.panel else {
            return;
        };
        let s = self.data.as_ref().unwrap();
        let selected = s.selected_ids();
        let n = selected.len();
        if n == 0 {
            return;
        }
        if a.action == 1
            && let Some(g) = self.game.as_deref()
            && let Some(why) = s.copy_block(g, self.mode, &selected, a.copy)
        {
            return self.warn(why);
        }
        let op = match a.action {
            0 => Operation::Move,
            1 => Operation::Copy {
                count: a.copy.count,
                variation: a.copy.random.then_some(a.copy.fields),
            },
            _ => Operation::Delete,
        };
        let name = s.target_name(&selected);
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
                "{name} を削除しますか？\n登録中の作業も解除します。保存するまで元のファイルは変更しません。"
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
                format!("（{} 番から後の空き枠へ）", a.first)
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
            move || Session::transfer_checked(&world, &game, mode, &edits, order, &dir),
            move |e, (next, focus)| e.complete_action(next, focus, desc.into(), true),
        );
    }

    pub(super) fn arrange_view(&self, s: &Session, a: Arrange, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ids = s.selected_ids();
        let n = ids.len();
        let pages = n.div_ceil(SELECTION_ROWS).max(1);
        let page = s.marked_page.min(pages - 1);
        let title = ["移動・入れ替え", "複製先を指定", "個体を削除"][a.action];
        let mut panel = col().h_full().flex_1().min_w_0().p_4().gap_3().child(
            row()
                .flex_none()
                .gap_2()
                .child(bold(title, 17., t.fg))
                .child(t.badge(format!("{n} 体"), t.dim))
                .when(a.action == 0 && n > 0, |bar| {
                    bar.child(t.tool(
                        "select-destination",
                        Icon::Grid,
                        "移動先を選択",
                        t.fg,
                        cx,
                        |e, _| {
                            let Some(s) = &e.data else {
                                return;
                            };
                            if let Some(&id) = s.selected_ids().first() {
                                e.interaction.destination = Some((
                                    PalTarget::new(s, id, e.mode),
                                    s.multi.then(|| std::rc::Rc::new(s.marked.clone())),
                                ));
                                e.panel = Panel::Roster;
                                e.notice = "移動先を選択中。Escで中止".into();
                                e.warning = false;
                            }
                        },
                    ))
                })
                .child(gap())
                .child(t.back(cx)),
        );
        let mut body = col()
            .id(("arrange-view", page))
            .min_h_0()
            .flex_1()
            .gap_2()
            .scroll_y(("arrange-view", page));
        if a.action == 2 {
            let warning = "選択した個体を収納枠・所属先・作業割り当てから削除します。運搬中の品が残る場合は中止します。";
            if pages > 1 {
                panel = panel.child(self.marked_nav(page, pages, cx));
            }
            body = body
                .role(Role::List)
                .aria_label(tr(format!("削除対象　{n} 体")))
                .child(note(warning, t.gold));
            for &id in ids.iter().skip(page * SELECTION_ROWS).take(SELECTION_ROWS) {
                let p = &s.world.pals[id];
                body = body.child(
                    row()
                        .id(("delete-target", id))
                        .role(Role::ListItem)
                        .aria_label(tr(s.pal_at(id)))
                        .flex_none()
                        .gap_2()
                        .child(self.icon(s, id, 38.))
                        .child(bold(s.labels[id].clone(), 14., t.fg).min_w_0().truncate())
                        .child(gap())
                        .child(txt(
                            format!("{} / {}", place(p.location), s.world.slot_text(p)),
                            13.,
                            t.dim,
                        )),
                );
            }
            return panel.child(body).child(
                t.button(
                    "confirm-delete",
                    format!("{n} 体を削除…"),
                    t.surface,
                    cx,
                    |e, cx| e.execute_order(cx),
                )
                .bg(rgb(t.fg))
                .h(px(36.))
                .aria_description(tr(format!("{}　{warning}", s.target_name(&ids)))),
            );
        }
        let Some(game) = self.game.as_ref() else {
            return panel;
        };
        let targets = s.world.targets(game, s.player);
        let operation = if a.action == 1 {
            "複製先"
        } else {
            "移動先"
        };
        let mut places = row()
            .id("destinations")
            .role(Role::RadioGroup)
            .aria_label(tr(operation))
            .gap_1()
            .flex_none()
            .flex_wrap();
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
                .checked(Role::RadioButton, a.dest == loc)
                .when(a.dest == loc, |d| d.bg(rgb(t.fg)))
                .h(px(27.)),
            );
        }
        body = body.child(places);
        let Some(target) = targets.iter().find(|v| v.location == a.dest) else {
            return panel.child(body.child(note("操作できる保管先を選んでください。", t.dim)));
        };
        let capacity = target.capacity as usize;
        let cols = if matches!(a.dest, Location::Camp(_)) {
            5
        } else {
            6
        };
        let slots = cols * 5;
        let span = if cols == 5 {
            let max = game
                .camp_caps()
                .and_then(|v| v.last().copied())
                .unwrap_or(capacity);
            max.min(s.world.slot_count(a.dest, s.player).unwrap_or(max))
                .max(capacity)
        } else {
            capacity
        };
        let first = target.free.first().copied().unwrap_or(1);
        let page = if a.page == 0 {
            (first as usize - 1) / slots
        } else {
            a.page - 1
        };
        let pages = span.div_ceil(slots).max(1);
        let page = page.min(pages - 1);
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
                            a.page = roster_ui::step_page(page, pages, step) + 1;
                        }
                    },
                )
                // Whole sentences per direction, so each translates.
                .aria_label(tr(if step < 0 {
                    format!(
                        "{operation}の枠のページを {} 戻す　現在 {} / {pages}",
                        step.abs(),
                        page + 1
                    )
                } else {
                    format!(
                        "{operation}の枠のページを {} 進める　現在 {} / {pages}",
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
            for c in 0..cols {
                let number = (page * slots + r * cols + c + 1) as u32;
                if number > target.capacity && number as usize <= span {
                    line = line.child(
                        row()
                            .id(("closed-dest", number as usize))
                            .role(Role::Group)
                            .flex_1()
                            .justify_center()
                            .h(px(36.))
                            .cursor_not_allowed()
                            .hint(t, format!("{number} 番　拠点レベルで未解放の枠"))
                            .child(Icon::LockClosed.view(16., t.disabled)),
                    );
                    continue;
                }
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
            if (page * slots + (r + 1) * cols) >= span {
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
                .child(
                    t.button("auto-slot", "自動", t.dim, cx, |e, _| {
                        if let Panel::Arrange(ref mut a) = e.panel {
                            a.first = 0;
                            a.page = 0;
                        }
                    })
                    .aria_label(tr(format!("{operation}　空き枠を自動選択")))
                    .aria_selected(a.first == 0),
                ),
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
                    "性別は配合、個体値は能力に影響します。個体値は 0〜99 の別の値に変え、100 と未設定は維持します。",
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
        if a.action == 1
            && let Some(why) = s.copy_block(game, self.mode, &ids, a.copy)
        {
            return panel.child(note(why, t.gold));
        }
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

fn outside_selection(marked: &BTreeSet<usize>, visible: impl Iterator<Item = usize>) -> usize {
    let on_screen: BTreeSet<_> = visible.filter(|i| marked.contains(i)).collect();
    marked.len() - on_screen.len()
}

#[cfg(test)]
mod selection_tests {
    use super::outside_selection;
    #[test]
    fn counts_unique_visible_selection_including_identical_pages() {
        let selected = (1..=73).collect();
        assert_eq!(
            outside_selection(&selected, [1, 2, 1, 2, 74].into_iter()),
            71
        );
        assert_eq!(outside_selection(&selected, std::iter::empty()), 73);
        assert_eq!(outside_selection(&selected, 1..=80), 0);
    }
}
