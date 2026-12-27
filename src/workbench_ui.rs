//! Read-only navigation and explicit proposals share the existing studio sheet.
use super::*;

pub(super) struct Bookmark {
    grid: Grid,
    query: String,
    focus: Option<pal_edit::save::PalKey>,
    player: usize,
    single_page: bool,
    density: u8,
}

impl Bookmark {
    fn restore(self, workspace: &mut Workspace, grid: &mut Grid) -> String {
        *grid = self.grid;
        workspace.single_page = self.single_page;
        workspace.density = self.density;
        self.query
    }
}

#[::core::prelude::v1::test]
fn back_restores_the_panes_density_and_query_together() {
    let mut workspace = Workspace {
        single_page: true,
        density: 0,
        ..Default::default()
    };
    let mut grid = Grid::new(Location::Global);
    let saved = Bookmark {
        grid: Grid::new(Location::Box),
        query: "#workers".into(),
        focus: None,
        player: 0,
        single_page: false,
        density: 2,
    };
    let expected = saved.grid.snapshot(&saved.query);
    let query = saved.restore(&mut workspace, &mut grid);
    assert_eq!(grid.snapshot(&query), expected);
    assert_eq!((workspace.single_page, workspace.density), (false, 2));
}

fn located(s: &Session, i: usize, detail: String, action: Cmd) -> Item {
    let p = &s.world.pals[i];
    let mut item = pal_line(s, i, detail, action);
    item.name = format!(
        "{} / {}　{}",
        trn(&place(p.location)),
        s.world.slot_text(p),
        item.name
    );
    item
}
impl Editor {
    pub(in crate::ui) fn begin_batch(&mut self, cx: &mut Context<Self>) {
        self.studio.pages.clear();
        self.execute_studio(Cmd::Batch, cx);
    }
    pub(in crate::ui) fn selection_breakdown(&mut self) {
        let Some(s) = &self.data else { return };
        let mut counts = BTreeMap::new();
        for &i in &s.marked {
            *counts.entry(s.world.pals[i].location).or_insert(0usize) += 1;
        }
        let mut rows = vec![line(
            Icon::List,
            "すべて",
            s.marked.len().to_string(),
            Cmd::Range(None),
        )];
        rows.extend(counts.into_iter().map(|(loc, n)| {
            line(
                Icon::Grid,
                &place(loc),
                n.to_string(),
                Cmd::Range(Some(loc)),
            )
        }));
        if !matches!(self.panel, Panel::Studio) {
            self.studio.pages.clear();
        }
        self.push_sheet(Sheet::new("選択の内訳", rows));
    }
    pub(super) fn scope_details(&mut self, loc: Option<Location>) {
        let Some(s) = &self.data else { return };
        let ids: Vec<_> = s
            .marked
            .iter()
            .copied()
            .filter(|&i| loc.is_none_or(|l| l == s.world.pals[i].location))
            .collect();
        let mut rows = ids
            .iter()
            .map(|&i| located(s, i, summary(s, i), Cmd::None))
            .collect::<Vec<_>>();
        if let Some(l) = loc {
            let before = s.marked.len();
            let remaining = s
                .marked
                .iter()
                .copied()
                .filter(|&i| s.world.pals[i].location != l)
                .collect::<Vec<_>>();
            rows.push(line(
                Icon::CircleCross,
                "選択を解除",
                format!("{}  ·  {before} → {}", trn(&place(l)), remaining.len()),
                Cmd::Mark(Arc::new(remaining)),
            ));
        }
        self.push_sheet(Sheet::new("選択した個体", rows));
    }
    pub(super) fn context_commands(&self, s: &Session, rows: &mut Vec<Item>) {
        if s.multi && !s.marked.is_empty() {
            rows.push(line(
                Icon::List,
                "選択の内訳",
                s.marked.len().to_string(),
                Cmd::Scope,
            ));
        }
        if let Some((_, d)) = self.adjustable_copy() {
            rows.push(line(
                Icon::Duplicate,
                "調整し直す",
                format!("{} · {}", tr("複製"), d.count),
                Cmd::Readjust,
            ));
        }
        if !self.studio.history.is_empty() {
            rows.push(line(Icon::ArrowLeft, "前の表示に戻る", "Alt+←", Cmd::Back));
        }
        if let Some(i) = self.reference_id(s) {
            rows.push(
                line(
                    Icon::Duplicate,
                    "項目を転写",
                    s.labels[i].clone(),
                    Cmd::Transfer(i, 0),
                )
                .pal(i),
            );
        }
        if !s.issues.is_empty() {
            rows.push(line(
                Icon::Proof,
                "問題を確認",
                s.issues.len().to_string(),
                Cmd::Issues,
            ));
        }
        if !s.edits.is_empty() || s.world.pending() {
            rows.push(line(
                Icon::Folder,
                "変更ファイル",
                trn("関連項目"),
                Cmd::Related,
            ));
        }
        if !self.studio.warnings.is_empty() {
            rows.push(line(
                Icon::List,
                "通知履歴",
                self.studio.warnings.len().to_string(),
                Cmd::Alerts,
            ));
        }
        rows.sort_by_key(|row| match row.action {
            Cmd::Batch | Cmd::Scope if s.multi => 0,
            Cmd::Proof | Cmd::Parents if !s.multi => 0,
            Cmd::Transfer(..) | Cmd::Related | Cmd::Back => 1,
            _ => 2,
        });
    }
    pub(super) fn bookmark(&mut self) {
        if let Some(s) = &self.data {
            let h = &mut self.studio.history;
            if h.len() >= 20 {
                h.remove(0);
            }
            h.push(Bookmark {
                grid: s.grid.clone(),
                query: self.roster_filter.text.clone(),
                focus: s.selection().map(|i| s.world.pal_key(&s.world.pals[i])),
                player: s.player,
                single_page: self.studio.workspace.single_page,
                density: self.studio.workspace.density,
            });
        }
    }
    pub(in crate::ui) fn previous_roster(&mut self) {
        if let Some(saved) = self.studio.history.pop()
            && let Some(s) = &mut self.data
            && saved.player == s.player
        {
            let focus = saved.focus.and_then(|key| s.world.find_pal(key));
            self.roster_filter.clear();
            self.roster_filter.text = saved.restore(&mut self.studio.workspace, &mut s.grid);
            self.filter.clear();
            self.panel = Panel::Roster;
            self.studio.pages.clear();
            self.resume_roster(focus);
        }
    }
    pub(in crate::ui) fn reference_id(&self, s: &Session) -> Option<usize> {
        let i = s.world.find_pal(self.studio.dock?)?;
        s.visible(&s.world.pals[i]).then_some(i)
    }
    pub(super) fn transfer_sheet(&mut self, i: usize, mask: u8) {
        let Some(s) = &self.data else { return };
        if self.reference_id(s) != Some(i) {
            self.warn("対象が変わりました。一括編集をやり直してください".into());
            return;
        }
        let mut rows = vec![];
        for (n, name) in ["パッシブ", "装備技", "個体値", "パルソウル", "作業適性"]
            .into_iter()
            .enumerate()
        {
            let on = mask & (1 << n) != 0;
            let mut item = located(
                s,
                i,
                if n == 1 {
                    trn("習得技")
                } else {
                    String::new()
                },
                Cmd::Transfer(i, mask ^ (1 << n)),
            );
            item.detail = if n == 1 {
                format!("{} · {}", item.name, trn("習得技"))
            } else {
                item.name
            };
            item.name = format!("{} {}", if on { "✓" } else { "○" }, trn(name));
            item.icon = if on { Icon::Check } else { Icon::List };
            rows.push(item);
        }
        if mask != 0 {
            rows.push(line(
                Icon::Batch,
                "プレビュー",
                s.selected_ids().len().to_string(),
                Cmd::Evaluate(BatchOp::Transfer(i, mask)),
            ));
        }
        if self
            .studio
            .pages
            .last()
            .is_some_and(|p| matches!(p.items.first().map(|i| &i.action), Some(Cmd::Transfer(..))))
        {
            self.studio.pages.pop();
        }
        self.push_sheet(Sheet::new("項目を転写", rows));
    }
    pub(super) fn alerts_sheet(&mut self) {
        let items = self
            .studio
            .warnings
            .iter()
            .rev()
            .enumerate()
            .map(|(n, m)| {
                line(
                    Icon::Proof,
                    &format!("#{}", self.studio.warnings.len() - n),
                    trn(m),
                    Cmd::None,
                )
            })
            .collect();
        self.push_sheet(Sheet::new("通知履歴", items));
    }
    pub(super) fn issue_sheet(&mut self) {
        let Some(s) = &self.data else { return };
        let mut buckets = BTreeMap::<String, Vec<usize>>::new();
        for (&i, reasons) in &s.issues {
            if s.visible(&s.world.pals[i]) {
                for reason in reasons {
                    buckets.entry(trn(reason)).or_default().push(i);
                }
            }
        }
        let mut rows = vec![];
        for (reason, ids) in buckets {
            let count = ids.len();
            for (n, i) in ids.into_iter().enumerate() {
                rows.push(located(
                    s,
                    i,
                    format!("{} / {}  ·  {}", n + 1, count, reason),
                    Cmd::Pal(i),
                ));
            }
        }
        self.push_sheet(Sheet::new("問題を確認", rows));
    }
    pub(super) fn impact_sheet(&mut self) {
        let (Some(s), Some(g)) = (&self.data, &self.game) else {
            return;
        };
        let mut files = BTreeMap::<String, Vec<Item>>::new();
        for p in s.world.pending_files() {
            files
                .entry(p.to_string_lossy().into_owned())
                .or_default()
                .push(line(
                    Icon::Globe,
                    "プレイヤー・世界",
                    trn("変更一覧"),
                    Cmd::File(FileAction::Review),
                ));
        }
        for (&i, st) in &s.edits {
            let p = &s.world.pals[i];
            let file = match p.location {
                Location::Global => "GlobalPalStorage.sav",
                Location::Dimension => s
                    .world
                    .storage(Location::Dimension, p.player.unwrap_or(s.player))
                    .and_then(|store| store.relative_path())
                    .and_then(|p| p.to_str())
                    .unwrap_or("*_dps.sav"),
                _ => "Level.sav",
            };
            files.entry(file.to_owned()).or_default().push(located(
                s,
                i,
                if i >= s.world.original_count() {
                    format!("{} · {}", trn("複製"), s.pal_at(s.world.origin(i)))
                } else {
                    ops::stat_diff(g, &p.stats, st)
                },
                Cmd::Pal(i),
            ));
        }
        let mut items = vec![];
        for (path, group) in files {
            items.push(line(Icon::Folder, &path, trn("関連項目"), Cmd::None));
            items.extend(group);
        }
        for entry in s.journal.iter().rev() {
            items.push(line(
                Icon::ListTree,
                &entry.title,
                trn("指定・連動の内訳"),
                Cmd::File(FileAction::Review),
            ));
        }
        self.push_sheet(Sheet::new("変更ファイル", items));
    }
}
