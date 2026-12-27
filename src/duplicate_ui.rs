use super::*;

#[derive(Clone, Copy)]
pub(crate) struct Draft {
    replacing: bool,
    pub(super) count: usize,
    pub(super) random: bool,
    pub(super) fields: Variation,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            replacing: false,
            count: 1,
            random: false,
            fields: Variation {
                passives: true,
                gender: true,
                iv: true,
            },
        }
    }
}

impl Editor {
    pub(super) fn adjustable_copy(&self) -> Option<(usize, Draft)> {
        let s = self.data.as_ref()?;
        let (target, draft) = self.studio.last_copy.as_ref()?;
        let batch = s.batches.last()?;
        if !target.current(s, self.mode)
            || s.multi
            || batch.len() != draft.count
            || batch.end != s.world.pals.len()
            || target.id >= batch.start
            || batch.clone().any(|i| {
                s.edits.get(&i) != Some(&s.world.pals[i].stats)
                    || self.labels.labels(&s.world.pals[i]).is_some()
            })
        {
            return None;
        }
        Some((target.id, *draft))
    }
    pub(super) fn readjust_copies(&mut self) {
        if let Some((source, mut draft)) = self.adjustable_copy() {
            self.select(source);
            draft.replacing = true;
            self.panel = Panel::Duplicate(draft);
        }
    }
    fn create_copies(&mut self) -> Result<()> {
        let Panel::Duplicate(draft) = self.panel else {
            return Ok(());
        };
        let previous = self.data.as_ref().context("セーブを開いてください")?;
        let mut candidate = previous.clone();
        let s = &mut candidate;
        if draft.replacing {
            let (source, old) = self.adjustable_copy().context("要確認")?;
            anyhow::ensure!(source == s.selected, "要確認");
            if !confirm(&format!(
                "{}  ·  {}\n{} → {}",
                tr("複製"),
                tr("調整し直す"),
                old.count,
                draft.count
            )) {
                return Ok(());
            }
            let from = s.batches.last().context("要確認")?.start;
            s.trim_copies(from);
        }
        let game = self.game.as_deref().context("ゲーム本体を開いてください")?;
        let source = s.selected;
        let stats = s.current().clone();
        let world = Arc::make_mut(&mut s.world);
        let batch = game.duplicate(
            world,
            CopyRequest {
                source,
                player: s.player,
                stats: &stats,
                count: draft.count,
                variation: draft.random.then_some(draft.fields),
            },
            self.mode,
        )?;

        let first = batch.start;
        for i in batch.clone() {
            let pal = &world.pals[i];
            s.icons.push(s.icons[source].clone());
            s.labels.push(s.labels[source].clone());
            s.search_index
                .push(search_entry(Some(game), pal, &s.labels[i], &pal.stats));
            let issues = game.audit(pal, &pal.stats).issues;
            if !issues.is_empty() {
                s.issues.insert(i, issues);
            }
            s.edits.insert(i, pal.stats.clone());
            // A reused index after undo has a new identity even with the same stats.
            s.written.remove(&i);
        }
        s.batches.push(batch);
        s.generation = Arc::new(());
        self.studio.last_copy = Some((PalTarget::new(s, source, self.mode), draft));
        self.timeline
            .snapshot(self.data.replace(candidate).unwrap());
        self.settings_cache = None;
        self.reveal(first);
        self.warning = false;
        self.notice = format!(
            "{} 体を複製しました。「変更」で取り消せます。保存するまでファイルは変更されません",
            draft.count
        );
        Ok(())
    }

    pub(super) fn cancel_copies(&mut self, all: bool) {
        let Some(s) = self.data.as_mut() else {
            return;
        };
        let Some(batch) = s.batches.last() else {
            return;
        };
        let from = if all {
            s.world.original_count()
        } else {
            batch.start
        };
        let focus = s
            .selection()
            .map(|i| if i >= from { s.world.origin(i) } else { i });
        if !all
            && s.edits
                .range(from..)
                .any(|(&i, st)| st != &s.world.pals[i].stats)
            && !confirm("複製後に編集した個体も含まれます。直前の複製を取り消しますか？")
        {
            return;
        }
        if !all {
            self.timeline.snapshot(s.clone());
        }
        s.trim_copies(from);
        self.settings_cache = None;
        if let Some(i) = focus {
            self.reveal(i);
        }
        if !all {
            self.panel = Panel::Summary;
        }
        self.warning = false;
        self.notice = "複製を取り消しました".into();
    }
}
impl Session {
    fn trim_copies(&mut self, from: usize) {
        let s = self;
        Arc::make_mut(&mut s.world).undo_copies(from);
        s.generation = Arc::new(());
        s.written.split_off(&from);
        s.summary_validation.get_mut().split_off(&from);
        s.batches.retain(|r| r.start < from);
        s.marked.retain(|&i| i < from);
        s.icons.truncate(from);
        s.labels.truncate(from);
        s.search_index.truncate(from);
        s.edits.split_off(&from);
        s.issues.split_off(&from);
    }
}
impl Editor {
    pub(super) fn duplicate_view(&self, s: &Session, draft: Draft, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut panel = col().h_full().flex_1().min_w_0().p_4().gap_3().child(
            row()
                .justify_between()
                .flex_none()
                .child(bold(
                    if draft.replacing {
                        "調整し直す"
                    } else {
                        "個体を複製"
                    },
                    17.,
                    t.fg,
                ))
                .child(gap())
                .when(!draft.replacing, |d| {
                    d.child(t.button(
                        "copy-elsewhere",
                        "複製先を指定",
                        t.fg,
                        cx,
                        move |e, _| e.arrange(1, Some(draft)),
                    ))
                })
                .child(t.back(cx)),
        );
        let (place_id, mut slots) = match s.world.copy_slots(s.selected, s.player) {
            Ok(pair) => pair,
            Err(e) => return panel.child(note(e.to_string(), t.gold)),
        };
        if draft.replacing {
            if self
                .adjustable_copy()
                .is_none_or(|(source, _)| s.selected != source)
            {
                return panel.child(note("要確認", t.gold));
            }
            slots.extend(
                s.batches
                    .last()
                    .unwrap()
                    .clone()
                    .map(|i| s.world.pals[i].slot),
            );
            slots.sort_unstable();
            slots.dedup();
        }
        let st = s.current();
        let game = self.game.as_deref().unwrap();
        let all = Draft::default().fields.available(game, s.pal(), st);
        let active = draft.fields.available(game, s.pal(), st);
        let count = draft.count;
        let free = slots.len();
        let name = if place_id == Location::Global || s.world.players.len() < 2 {
            place(place_id)
        } else {
            format!("P{} の{}", s.player + 1, place(place_id))
        };
        let card = || {
            col()
                .p_3()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(t.line))
                .bg(rgb(t.surface))
                .flex_none()
        };
        let mut body = col()
            .id(("duplicate-view", s.selected))
            .flex_1()
            .min_h_0()
            .gap_3()
            .scroll_y(("duplicate-view", s.selected))
            .child(
                row()
                    .gap_3()
                    .flex_none()
                    .child(self.icon(s, s.selected, 50.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(bold(s.labels[s.selected].clone(), 15., t.fg).truncate())
                            .child(
                                row()
                                    .id("copy-route")
                                    .role(Role::Group)
                                    .aria_label(tr(format!(
                                        "{} / {} から {name} へ複製",
                                        place(s.pal().location),
                                        s.world.slot_text(s.pal())
                                    )))
                                    .gap_2()
                                    .min_w_0()
                                    .child(Icon::MapPin.view(14., t.dim))
                                    .child(
                                        txt(
                                            format!(
                                                "{} / {}",
                                                place(s.pal().location),
                                                s.world.slot_text(s.pal())
                                            ),
                                            13.,
                                            t.dim,
                                        )
                                        .flex_none(),
                                    )
                                    .child(symbol(FLOW, 16., t.dim))
                                    .child(Icon::Duplicate.view(14., t.fg))
                                    .child(txt(name.clone(), 13., t.fg).truncate()),
                            ),
                    )
                    .child(t.badge(format!("空き {free} 枠"), t.dim)),
            );
        if free == 0 {
            return panel.child(body.child(note("複製先に空き枠がありません。", t.gold)));
        }
        let mut modes = row()
            .id("duplicate_ui-modes")
            .role(Role::RadioGroup)
            .aria_label(tr("複製"))
            .gap_2()
            .flex_none();
        for (random, name) in [(false, "そのまま複製"), (true, "ランダム複製")] {
            let on = draft.random == random;
            modes = modes.child(
                act(("copy-mode", random as usize), cx, move |e, _| {
                    if let Panel::Duplicate(ref mut d) = e.panel {
                        d.random = random;
                    }
                })
                .checked(Role::RadioButton, on)
                .aria_label(tr(name))
                .h(px(34.))
                .flex_1()
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.border }))
                .bg(rgb(if on { t.fg } else { t.surface }))
                .hover(move |el| el.bg(rgb(if on { t.primary_hover } else { t.hover })))
                .child(bold(name, 13., if on { t.surface } else { t.fg })),
            );
        }
        body = body.child(modes);
        if draft.random {
            let mut opts = card().child(bold("個体ごとに変える項目", 13., t.fg));
            let rows = [
                (
                    "パッシブの順番",
                    all.passives,
                    draft.fields.passives,
                    "種類と数は維持",
                    "並べ替えできる組み合わせなし",
                ),
                (
                    "性別",
                    all.gender,
                    draft.fields.gender,
                    "種族の比率で抽選・配合に影響",
                    "性別固定・性別なし・比率不明",
                ),
                (
                    "個体値",
                    all.iv,
                    draft.fields.iv,
                    "100 は維持・0〜99 で再抽選・能力に影響",
                    "最大値・未設定のため維持",
                ),
            ];
            for (i, (name, allowed, enabled, help, why)) in rows.into_iter().enumerate() {
                let on = allowed && enabled;
                let check = row()
                    .flex_none()
                    .size(px(16.))
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(if on { t.fg } else { t.border }))
                    .bg(rgb(if on { t.fg } else { t.surface }))
                    .when(on, |el| el.child(symbol(CHECK, 12., t.surface)));
                let content = row()
                    .flex_1()
                    .gap_2()
                    .child(check)
                    .child(txt(name, 13., if allowed { t.fg } else { t.dim }).w(px(112.)))
                    .child(note(if allowed { help } else { why }, t.dim).flex_1());
                if allowed {
                    opts = opts.child(
                        act(("variation", i), cx, move |e, _| {
                            if let Panel::Duplicate(ref mut d) = e.panel {
                                let field = match i {
                                    0 => &mut d.fields.passives,
                                    1 => &mut d.fields.gender,
                                    _ => &mut d.fields.iv,
                                };
                                *field = !*field;
                            }
                        })
                        .checked(Role::CheckBox, on)
                        .aria_label(tr(format!("{name}　{help}")))
                        .py_1()
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(content),
                    );
                } else {
                    opts = opts.child(content.py_1().flex_none());
                }
            }
            body = body.child(opts);
        } else {
            body = body.child(
                card()
                    .child(bold("編集中の値をそのまま使用", 13., t.fg))
                    .child(note(
                        "性別、個体値、パッシブの順番、技、育成状態、ニックネームを引き継ぎます。",
                        t.dim,
                    )),
            );
        }
        let mut stepper = row()
            .gap_1()
            .flex_wrap()
            .child(bold("複製数", 13., t.fg))
            .child(gap());
        for (i, delta) in [-10isize, -1, 1, 10].into_iter().enumerate() {
            if i == 2 {
                stepper =
                    stepper.child(mono(format!("{count}"), 16., t.fg).text_center().w(px(56.)));
            }
            stepper = stepper.child(
                t.button(
                    ("amount-step", i),
                    format!("{delta:+}"),
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Duplicate(ref mut d) = e.panel {
                            d.count = d.count.saturating_add_signed(delta).clamp(1, free);
                        }
                    },
                )
                .aria_label(tr(if delta < 0 {
                    format!("複製数を {} 減らす　現在 {count}", delta.abs())
                } else {
                    format!("複製数を {} 増やす　現在 {count}", delta.abs())
                })),
            );
        }
        let mut presets = row().gap_1().flex_wrap().justify_end();
        for n in [1, 5, 10, 30, 100].into_iter().filter(|&n| n <= free) {
            presets = presets.child(
                t.button(
                    ("amount", n),
                    format!("{n} 体"),
                    if n == count { t.blue } else { t.dim },
                    cx,
                    move |e, _| {
                        if let Panel::Duplicate(ref mut d) = e.panel {
                            d.count = n;
                        }
                    },
                )
                .h(px(26.)),
            );
        }
        let first = slots[0];
        let last = slots[count.min(free) - 1];
        let range = if count == 1 {
            format!("{first} 番")
        } else if last - first + 1 == count as u32 {
            format!("{first}〜{last} 番")
        } else {
            format!("{first}〜{last} 番の空き枠")
        };
        body = body.child(
            card().child(stepper).child(presets).child(t.line()).child(
                row()
                    .justify_between()
                    .child(txt(range, 13., t.dim))
                    .child(bold(
                        format!("残り {} 枠", free.saturating_sub(count)),
                        13.,
                        t.fg,
                    )),
            ),
        );
        body = body.child(t.help(
            "dup-hint",
            "保管先と引き継ぎ",
            "新しい個体IDで空き枠に順番に配置します。作業先や持ち物の参照は引き継ぎません。",
            cx,
        ));
        let error = if self.mode == Mode::Normal && !self.report.issues.is_empty() {
            Some("要確認の項目があります。「判定を見る」で内容を確認してください。")
        } else if draft.random && !active.any() {
            Some("変更できる項目を選ぶか「そのまま複製」を選択してください。")
        } else {
            None
        };
        if let Some(reason) = error {
            return panel.child(body).child(note(reason, t.gold));
        }
        panel = panel.child(body).child(
            act("make-copies", cx, |e, _| {
                if let Err(err) = e.create_copies() {
                    e.warn(err.to_string());
                }
            })
            .aria_label(tr(format!("{count} 体を複製")))
            .gap_2()
            .bg(rgb(t.fg))
            .h(px(36.))
            .hover(move |el| el.bg(rgb(t.primary_hover)))
            .child(Icon::Duplicate.view(16., t.surface))
            .child(bold(format!("{count} 体を複製"), 14., t.surface)),
        );
        panel
    }
}
