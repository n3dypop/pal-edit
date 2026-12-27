//! Clearing 要確認 in one go. Each flagged pal gets the stats the gate
//! would accept: the skills with no confirmed way of being obtained are
//! taken away, and inherited moves are cut to what parents can pass on.
//! A list shows every pal with what would be removed, each with a box to
//! leave it out, before anything changes. Pals whose other issues (training,
//! ranks) cannot be settled this way are shown greyed with the reason.
use super::*;

/// One pal's proposed fix.
pub(crate) struct Fix {
    pal: usize,
    /// The world and the pal's stats the fix was worked out from.
    generation: Arc<()>,
    player: usize,
    mode: Mode,
    before: Stats,
    stats: Stats,
    removed: Vec<String>,
    /// What is still wrong after the fix; such a pal is not changed.
    left: Vec<String>,
    keep: bool,
}

impl Editor {
    /// Works out the fixes and opens the list.
    pub(crate) fn plan_resolve(&mut self) {
        let (Some(game), Some(s)) = (&self.game, &self.data) else {
            return;
        };
        self.labels = match pal_edit::labels::Book::load() {
            Ok(book) => book,
            Err(err) => return self.warn(format!("削除保護とタグの設定を読めません　{err:#}")),
        };
        let mut fixes = vec![];
        for &i in s.issues.keys() {
            let pal = &s.world.pals[i];
            if !s.world.may_edit(s.player, pal) || (cheat_only(pal) && self.mode == Mode::Normal) {
                continue;
            }
            let base = &s.world.pals[s.world.origin(i)];
            let (stats, removed) = game.repair(base, s.stats(i));
            let mut left = match game.validate_change(&s.world, i, &stats, self.mode) {
                Ok(report) => report.issues,
                Err(e) => vec![e.to_string()],
            };
            if self.labels.labels(pal).is_some_and(|v| v.protected) {
                left.insert(0, "削除保護中".to_owned());
            }
            let keep = left.is_empty() && !removed.is_empty();
            fixes.push(Fix {
                pal: i,
                generation: s.generation.clone(),
                player: s.player,
                mode: self.mode,
                before: s.stats(i).clone(),
                stats,
                removed,
                left,
                keep,
            });
        }
        if fixes.is_empty() {
            return self.warn("一括で解消できる個体はありません".into());
        }
        fixes.sort_by_key(|f| !f.keep);
        self.resolve = Some(fixes);
    }

    /// Whether the list still describes the opened world: a pal added,
    /// removed or edited since it was worked out makes it stale.
    fn resolve_fresh(fixes: &[Fix], s: &Session, mode: Mode) -> bool {
        fixes.iter().all(|f| {
            Arc::ptr_eq(&f.generation, &s.generation)
                && f.mode == mode
                && f.player == s.player
                && f.pal < s.world.pals.len()
                && *s.stats(f.pal) == f.before
        })
    }

    fn apply_resolve(&mut self) {
        if !self.resolve.iter().flatten().any(|f| f.keep) {
            return;
        }
        let Some(fixes) = self.resolve.take() else {
            return;
        };
        let Some(s) = self.data.as_mut() else { return };
        let Some(g) = &self.game else { return };
        if !Self::resolve_fresh(&fixes, s, self.mode)
            || !pal_edit::labels::Book::load().is_ok_and(|book| book == self.labels)
            || fixes.iter().filter(|f| f.keep).any(|f| {
                let p = &s.world.pals[f.pal];
                !s.world.may_edit(s.player, p)
                    || (cheat_only(p) && self.mode == Mode::Normal)
                    || !g
                        .validate_change(&s.world, f.pal, &f.stats, self.mode)
                        .is_ok_and(|report| report.issues.is_empty())
            })
        {
            return self.warn(
                "一覧を作った後に個体が変わりました。もう一度「要確認を一括で解消」を開いてください"
                    .into(),
            );
        }
        self.timeline
            .fields(s, fixes.iter().filter(|f| f.keep).map(|f| f.pal));
        let mut n = 0;
        for f in fixes.into_iter().filter(|f| f.keep) {
            if f.stats == s.world.pals[f.pal].stats && f.pal < s.world.original_count() {
                s.edits.remove(&f.pal);
            } else {
                s.edits.insert(f.pal, f.stats);
            }
            s.issues.remove(&f.pal);
            n += 1;
        }
        if let Some(i) = s.selection() {
            self.report = g.audit(&s.world.pals[i], s.stats(i));
        }
        self.preset_view = None;
        self.warning = false;
        self.notice =
            format!("{n} 体の要確認を解消しました　・　「変更」で確認し、保存してください");
    }

    /// The list of fixes, over the review.
    pub(super) fn resolve_view(&self, s: &Session, cx: &mut Context<Self>) -> Option<Div> {
        let fixes = self.resolve.as_ref()?;
        if !Self::resolve_fresh(fixes, s, self.mode) {
            return None;
        }
        let t = self.colors;
        let chosen = fixes.iter().filter(|f| f.keep).count();
        let mut rows = col()
            .id("resolve-list")
            .min_h_0()
            .flex_1()
            .scroll_y("resolve-list")
            .gap_2();
        for (k, f) in fixes.iter().enumerate() {
            let ok = f.left.is_empty() && !f.removed.is_empty();
            let name = s.labels[f.pal].clone();
            let what = if f.removed.is_empty() {
                "外す技・パッシブはありません".to_string()
            } else {
                format!("外す　{}", f.removed.join("・"))
            };
            let mut line = act(("resolve", k), cx, move |e, _| {
                if let Some(f) = e.resolve.as_mut().and_then(|v| v.get_mut(k))
                    && f.left.is_empty()
                    && !f.removed.is_empty()
                {
                    f.keep = !f.keep;
                }
            })
            .checked(Role::CheckBox, f.keep)
            .aria_label(tr(format!(
                "{name}　{} / {}　{what}",
                place(s.world.pals[f.pal].location),
                s.world.slot_text(&s.world.pals[f.pal])
            )))
            .gap_3()
            .p_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .when(ok, |d| d.hover(move |d| d.bg(rgb(t.hover))))
            .when(!ok, |d| d.opacity(0.55))
            .child(
                div()
                    .size(px(18.))
                    .flex_none()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(if f.keep { t.fg } else { t.border }))
                    .bg(rgb(if f.keep { t.fg } else { t.surface }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(f.keep, |d| d.child(Icon::Check.view(13., t.surface))),
            )
            .child(self.icon(s, f.pal, 36.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(bold(name, 13., t.fg).truncate())
                            .child(txt(
                                format!(
                                    "{} / {}",
                                    place(s.world.pals[f.pal].location),
                                    s.world.slot_text(&s.world.pals[f.pal])
                                ),
                                11.,
                                t.dim,
                            )),
                    )
                    .child(note(what, if ok { t.fg } else { t.dim })),
            );
            if !f.left.is_empty() {
                line = line.child(
                    note(
                        format!("自動では解消できません　{}", f.left.join("　")),
                        t.gold,
                    )
                    .w(px(300.))
                    .flex_none(),
                );
            }
            rows = rows.child(line);
        }
        Some(
            col()
                .gap_3()
                .flex_1()
                .min_h_0()
                .child(
                    row()
                        .gap_2()
                        .flex_none()
                        .child(bold("要確認の一括解消", 17., t.fg))
                        .child(gap())
                        .child(t.button("resolve-all-on", "すべて選択", t.fg, cx, |e, _| {
                            for f in e.resolve.iter_mut().flatten() {
                                f.keep = f.left.is_empty() && !f.removed.is_empty();
                            }
                        }))
                        .child(t.button("resolve-all-off", "すべて解除", t.fg, cx, |e, _| {
                            for f in e.resolve.iter_mut().flatten() {
                                f.keep = false;
                            }
                        }))
                        .child(t.button("resolve-cancel", "やめる", t.fg, cx, |e, _| {
                            e.resolve = None
                        }))
                        .when(chosen==0, |d|d.child(txt("適用する個体を選択してください",12.,t.dim).id("resolve-empty").role(Role::Group).aria_label(tr("適用する個体を選択してください"))))
                    .when(chosen>0,|d| d.child(
                        t.button(
                            "resolve-apply",
                                format!("{chosen} 体に適用"),
                                if chosen > 0 { t.fg } else { t.disabled },
                                cx,
                                |e, _| e.apply_resolve(),
                            )
                            .bg(rgb(t.soft)),
                    )),
            )
            .child(note(
                    "取得経路を確認できない技・パッシブを外し、配合で引き継げる数を超えた技を減らします。チェックを外した個体は変更しません。「変更」で個体を戻すと、一括解消より前の未保存の編集も取り消されます。",
                    t.dim,
                ))
                .child(rows),
        )
    }
}
