//! Editor-only metadata. Saving a label does not stage a game edit.
use super::*;
use pal_edit::labels::{Book, Labels, Update};

pub(super) fn terms(v: &Labels) -> String {
    let mut parts = vec![];
    if v.protected {
        parts.push("削除保護中".to_owned());
        parts.extend(pal_edit::i18n::tr("削除保護中"));
    }
    parts.extend(v.tags.iter().map(|s| format!("#{s}")));
    parts.join("　")
}

impl Editor {
    pub(super) fn label_button(&self, s: &Session, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let on = s.selected_ids().iter().any(|&i| {
            self.labels
                .labels(&s.world.pals[i])
                .is_some_and(|v| v.protected)
        });
        t.tool(
            "tags",
            Icon::LockClosed,
            "タグ・削除保護",
            if on { t.blue } else { t.fg },
            cx,
            |e, _| e.open_labels(),
        )
        .popup_trigger(PopupKind::Labels)
    }

    pub(super) fn open_labels(&mut self) {
        if self
            .data
            .as_ref()
            .is_none_or(|s| s.selected_ids().is_empty())
        {
            return self.warn("個体を選択してください".into());
        }
        match Book::load() {
            Ok(book) => {
                self.labels_error = None;
                self.labels = book;
                self.open_popup(PopupKind::Labels);
                self.notice = "このPCの個体別設定です。変更はすぐに保存されます".into();
                self.warning = false;
            }
            Err(e) => {
                let path = pal_edit::labels::path().unwrap_or_default();
                let message = format!("タグと削除保護を読み込めません　{}　{e:#}", path.display());
                if confirm(&format!(
                    "{message}\n元のファイルを退避し、空の設定を作り直しますか？ 既存の削除保護は引き継がれません。"
                )) {
                    match Book::recover() {
                        Ok(saved) => {
                            self.labels_error = None;
                            self.labels = Book::default();
                            self.open_popup(PopupKind::Labels);
                            self.warn(format!(
                                "タグと削除保護を作り直しました。退避先　{}",
                                saved.display()
                            ));
                        }
                        Err(e) => self.warn(format!("{message}\n{e:#}")),
                    }
                } else {
                    self.warn(message)
                }
            }
        }
    }

    pub(crate) fn add_tags(&mut self) {
        let input = self.popup.input.text.clone();
        self.update_labels(Update::Add(&input), true);
    }

    fn change_labels(&mut self, op: Update<'_>) {
        self.update_labels(op, false);
    }
    fn update_labels(&mut self, op: Update<'_>, clear: bool) {
        if !self.popup.is(PopupKind::Labels) || self.popup.input.composing() {
            return;
        }
        let Some(s) = &self.data else {
            return;
        };
        let ids = s.selected_ids();
        let count = ids.len();
        match self
            .labels
            .update(ids.into_iter().map(|i| &s.world.pals[i]), op)
        {
            Ok(()) => {
                if clear {
                    self.popup.input.clear();
                }
                self.warning = false;
                self.notice = format!("{count} 体の設定をこのPCに保存しました");
            }
            Err(e) => self.warn(format!("{e:#}")),
        }
    }
    pub(super) fn labels_view(&self, s: &Session, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ids = s.selected_ids();
        let n = ids.len();
        let mut count = 0;
        let mut tags = BTreeMap::new();
        for &idx in &ids {
            if let Some(entry) = self.labels.labels(&s.world.pals[idx]) {
                count += usize::from(entry.protected);
                for tag in &entry.tags {
                    *tags.entry(tag.clone()).or_insert(0usize) += 1;
                }
            }
        }
        let mut rows = col()
            .id("label-rows")
            .min_h_0()
            .flex_1()
            .scroll_y("label-rows")
            .gap_2();
        if tags.is_empty() {
            rows = rows.child(note(
                "タグを付けると、一覧で #タグ名 を検索できます。",
                t.dim,
            ));
        }
        for (i, (tag, total)) in tags.into_iter().enumerate() {
            let query = format!("#{tag}");
            let copy = tag.clone();
            rows = rows.child(
                row()
                    .gap_2()
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .py_1()
                    .child(
                        verbatim(query.clone(), 13., t.fg)
                            .truncate()
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(t.badge(format!("{total} 体"), t.dim))
                    .child(t.tool(
                        ("find-label", i),
                        Icon::Search,
                        format!("#{tag}　このタグで一覧を検索"),
                        t.fg,
                        cx,
                        move |e, _| {
                            e.panel = Panel::Roster;
                            e.close_popup();
                            e.filter.clear();
                            e.roster_filter.clear();
                            e.roster_filter.text = query.clone();
                            e.query_changed();
                        },
                    ))
                    .when(total < n, |d| {
                        d.child(t.tool(
                            ("spread-label", i),
                            Icon::Plus,
                            format!("#{tag}　選択した全員に付ける"),
                            t.fg,
                            cx,
                            move |e, _| e.change_labels(Update::Add(&copy)),
                        ))
                    })
                    .child(t.tool(
                        ("untag", i),
                        Icon::Close,
                        format!("#{tag}　選択した個体からタグを外す"),
                        t.dim,
                        cx,
                        move |e, _| e.change_labels(Update::Remove(&tag)),
                    )),
            );
        }
        col().min_h_0().flex_1().min_w_0().gap_2()
            .child(row().gap_2().flex_none().child(Icon::LockClosed.view(16.,t.blue)).child(bold(format!("保護中  {count} / {n}"),13.,t.fg)).child(gap())
                .when(count<n,|d|d.child(t.button("protect","保護する",t.fg,cx,|e,_|e.change_labels(Update::Protect(true)))))
                .when(count>0,|d|d.child(t.button("unprotect","解除",t.gold,cx,move|e,_|{
                    if count==1||confirm(&format!("{count} 体の削除保護を解除しますか？")){e.change_labels(Update::Protect(false));}
                }))))
            .child(t.help("label-help","削除保護の範囲","保護中の個体を含む削除は一括で中止します。移動・編集は可能です。同じ個体IDの別の保管先にも適用され、複製した新しい個体には引き継ぎません。",cx))
            .child(t.line())
            .child(row().gap_2().flex_none().child(self.popup.input.view(w,t,false,"タグを追加　例　採掘 配合用",cx))
                .child(t.tool("tag-add",Icon::Plus,"選択した個体にタグを追加",t.fg,cx,|e,_|{e.add_tags();})))
            .child(rows)
            .child(note("このPCの個体別設定です。変更はすぐに保存されます",t.dim))
    }
}
