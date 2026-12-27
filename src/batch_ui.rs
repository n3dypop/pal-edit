//! Batch preview owns its plan. Search and paging only project rows from it.
use super::*;
use pal_edit::i18n::format as phrase;
use pal_edit::labels::Book;

fn labels_current(cached: &Book, disk: Result<Book>) -> bool {
    disk.is_ok_and(|book| &book == cached)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Review,
    Locked,
    Ready,
    Same,
}

impl Group {
    const FILTERS: [Self; 4] = [Self::Ready, Self::Same, Self::Locked, Self::Review];

    fn of(result: &Outcome) -> Self {
        match result {
            Outcome::Ready(_) => Self::Ready,
            Outcome::Same => Self::Same,
            Outcome::Locked | Outcome::ReadOnly => Self::Locked,
            Outcome::Blocked(_) => Self::Review,
        }
    }

    fn label(self, has_read_only: bool) -> &'static str {
        match self {
            Self::Ready => "反映予定",
            Self::Same => "変更なし",
            Self::Locked if has_read_only => "保護・権限外",
            Self::Locked => "保護中",
            Self::Review => "要確認",
        }
    }
}

#[derive(Default)]
struct Summary {
    counts: BTreeMap<Group, usize>,
    has_read_only: bool,
}

impl Summary {
    fn new(rows: &[(usize, Outcome)]) -> Self {
        let mut summary = Self::default();
        for (_, outcome) in rows {
            *summary.counts.entry(Group::of(outcome)).or_default() += 1;
            summary.has_read_only |= matches!(outcome, Outcome::ReadOnly);
        }
        summary
    }

    fn count(&self, group: Group) -> usize {
        self.counts.get(&group).copied().unwrap_or_default()
    }
}

struct Plan {
    op: ops::Batch,
    selection: Vec<usize>,
    generation: Arc<()>,
    game: std::sync::Weak<Game>,
    player: usize,
    mode: Mode,
    rows: Vec<(usize, Outcome)>,
    summary: Summary,
}

impl Plan {
    fn includes_hidden_changes(&self, shown: &[usize]) -> bool {
        !shown.is_empty()
            && shown.len() < self.rows.len()
            && shown
                .iter()
                .filter(|&&i| matches!(self.rows[i].1, Outcome::Ready(_)))
                .count()
                < self.summary.count(Group::Ready)
    }

    fn current(&self, e: &Editor, s: &Session, g: &Arc<Game>) -> bool {
        if !Arc::ptr_eq(&self.generation, &s.generation)
            || !std::ptr::eq(self.game.as_ptr(), Arc::as_ptr(g))
            || self.player != s.player
            || self.mode != e.mode
        {
            return false;
        }
        let selected = self.rows.iter().map(|r| r.0).collect::<Vec<_>>();
        // Re-run the whole operation in the original order. Skipping even one
        // protected or unchanged row can change all following serial numbers.
        self.selection == s.selected_ids()
            && self.rows
                == self
                    .op
                    .preview(g, &s.world, &s.edits, &scope(e, s), &selected)
            // A different window can add protection while this sheet is open.
            // Recheck after computing the potentially lengthy preview.
            && labels_current(&e.labels, Book::load())
    }
}

pub(super) struct Review {
    plan: Arc<Plan>,
    filter: Option<Group>,
    original: bool,
    pub(super) selected_focus: std::cell::RefCell<Option<FocusHandle>>,
}

impl Review {
    pub(super) fn project(&self, shown: &mut Vec<usize>) {
        let group = |i: &usize| Group::of(&self.plan.rows[*i].1);
        if let Some(filter) = self.filter {
            shown.retain(|i| group(i) == filter);
        } else if !self.original {
            // Stable within a group. The plan itself is never reordered.
            shown.sort_by_key(group);
        }
    }

    pub(super) fn controls(&self, t: Palette, shown: &[usize], cx: &mut Context<Editor>) -> Div {
        let mut controls = row().gap_2();
        if self.filter.is_none() {
            controls = controls.child(t.toggle_tool(
                "source-order",
                Icon::List,
                "元の順序",
                self.original,
                cx,
                |e, _| {
                    if let Some(b) = e.studio.pages.last_mut().and_then(|s| s.batch.as_mut()) {
                        b.original = !b.original;
                        e.studio.cursor = 0;
                    }
                },
            ));
        }
        if !shown.is_empty() && shown.len() < self.plan.rows.len() {
            let plan = self.plan.clone();
            controls = controls.child(t.tool(
                "recalculate",
                Icon::Filter,
                format!("{} · {}", trn("表示分で再計算"), shown.len()),
                t.fg,
                cx,
                move |e, _| {
                    if e.filter.composing() {
                        return;
                    }
                    let (Some(s), Some(g), Some(page)) = (&e.data, &e.game, e.studio.pages.last())
                    else {
                        return;
                    };
                    if !page
                        .batch
                        .as_ref()
                        .is_some_and(|b| Arc::ptr_eq(&plan, &b.plan))
                    {
                        return;
                    }
                    if !plan.current(e, s, g) {
                        e.warn("対象が変わりました。一括編集をやり直してください".into());
                        return;
                    }
                    let mut rows = page.view(&e.filter.text);
                    rows.sort_unstable();
                    let selected = rows.iter().map(|&i| plan.rows[i].0).collect::<Vec<_>>();
                    if !selected.is_empty() && selected.len() < plan.rows.len() {
                        e.preview_subset(plan.op.clone(), selected, Some(&plan));
                    }
                },
            ));
        }
        controls
    }

    pub(super) fn caption(&self, s: &Session, index: usize) -> Option<&'static str> {
        let (i, result) = &self.plan.rows[index];
        match result {
            Outcome::Blocked(_)
                if self.plan.mode == Mode::Normal
                    && pal_edit::gate::cheat_only(&s.world.pals[*i]) =>
            {
                Some("Extended mode 専用")
            }
            Outcome::Blocked(_) => Some("要確認"),
            Outcome::ReadOnly => Some("読み取り専用"),
            _ => None,
        }
    }

    pub(super) fn count(&self, shown: usize) -> String {
        let total = self.plan.rows.len();
        if shown == total {
            total.to_string()
        } else {
            format!("{shown} / {total}")
        }
    }

    pub(super) fn filters(&self, t: Palette, cx: &mut Context<Editor>) -> Div {
        let mut bar = row().w_full().flex_none().flex_wrap().gap_1();
        let summary = &self.plan.summary;
        for (n, group) in std::iter::once(None)
            .chain(Group::FILTERS.map(Some))
            .enumerate()
        {
            let (label, count) = group.map_or(("すべて", self.plan.rows.len()), |g| {
                (g.label(summary.has_read_only), summary.count(g))
            });
            bar = bar.child(t.count_chip(
                ("batch-group", n),
                (trn(label), count),
                self.filter == group,
                None,
                cx,
                move |e, _| {
                    if let Some(review) = e.studio.pages.last_mut().and_then(|p| p.batch.as_mut()) {
                        review.filter = group;
                        e.studio.cursor = 0;
                        e.studio.query = e.filter.text.clone();
                    }
                },
            ));
        }
        bar
    }

    pub(super) fn action(&self, t: Palette, shown: &[usize], cx: &mut Context<Editor>) -> Div {
        let total = self.plan.rows.len();
        let ready = self.plan.summary.count(Group::Ready);
        let title = phrase(
            "全{0}体中{1}体に反映",
            &[&total.to_string(), &ready.to_string()],
        );
        let plan = Arc::clone(&self.plan);
        let mut area = col().w_full().flex_none().gap_2();
        let includes_hidden = plan.includes_hidden_changes(shown);
        if includes_hidden {
            area = area.child(txt("表示外の個体も対象です", 12., t.dim).whitespace_normal());
        }
        if ready == 0 || shown.is_empty() {
            return area.child(
                row()
                    .w_full()
                    .justify_center()
                    .rounded(px(6.))
                    .p_2()
                    .bg(rgb(t.soft))
                    .child(txt(title, 13., t.dim).whitespace_normal()),
            );
        }
        area.child(
            act("batch-apply", cx, move |e, _| e.apply_plan(&plan))
                .aria_label(if includes_hidden {
                    format!("{title}　{}", trn("表示外の個体も対象です"))
                } else {
                    title.clone()
                })
                .w_full()
                .gap_2()
                .p_2()
                .bg(rgb(t.fg))
                .hover(move |d| d.bg(rgb(t.primary_hover)))
                .child(Icon::Check.view(16., t.surface))
                .child(bold(title, 13., t.surface).min_w_0().whitespace_normal()),
        )
    }
}

impl Editor {
    pub(super) fn clear_batch_filter(&mut self) {
        if let Some(review) = self.studio.pages.last_mut().and_then(|p| p.batch.as_mut()) {
            review.filter = None;
            self.filter.clear();
            self.studio.query.clear();
            self.studio.cursor = 0;
        }
    }

    pub(super) fn batch_sheet(&mut self, kind: BatchOp) {
        let Some(s) = &self.data else {
            return;
        };
        match Book::load() {
            Ok(book) => {
                self.labels = book;
                self.labels_error = None;
            }
            Err(err) => {
                self.warn(format!("削除保護とタグの設定を読めません　{err:#}"));
                return;
            }
        }
        let op = ops::Batch {
            kind,
            arg: self.filter.text.clone(),
        };
        self.preview_subset(op, s.selected_ids(), None);
    }
    fn preview_subset(&mut self, op: ops::Batch, selected: Vec<usize>, previous: Option<&Plan>) {
        let (Some(s), Some(g)) = (&self.data, &self.game) else {
            return;
        };
        let kind = op.kind;
        let old = previous.map(|p| {
            p.rows
                .iter()
                .map(|(i, r)| (*i, r))
                .collect::<BTreeMap<_, _>>()
        });
        let rows = op.preview(g, &s.world, &s.edits, &scope(self, s), &selected);
        if rows.len() != selected.len() {
            self.warn("対象が変わりました。一括編集をやり直してください".into());
            return;
        }
        let items = rows
            .iter()
            .map(|(i, result)| {
                let detail = match result {
                    Outcome::Ready(v) => ops::stat_diff(g, s.stats(*i), v),
                    Outcome::Same => trn("変更なし"),
                    Outcome::Locked => trn("保護中"),
                    Outcome::ReadOnly => {
                        trn("この個体は読み取り専用です。所属と操作権限を確認してください")
                    }
                    Outcome::Blocked(reason) => trn(reason),
                };
                let detail = if let Some(Outcome::Ready(before)) =
                    old.as_ref().and_then(|o| o.get(i).copied())
                    && let Outcome::Ready(after) = result
                    && before != after
                {
                    format!(
                        "{}  ·  {}  ⇒  {}",
                        trn("表示分で再計算"),
                        ops::stat_diff(g, s.stats(*i), before),
                        detail
                    )
                } else {
                    detail
                };
                let mut item = pal_line(s, *i, detail, Cmd::None);
                let p = &s.world.pals[*i];
                item.name = format!(
                    "{} / {}　{}",
                    trn(&place(p.location)),
                    s.world.slot_text(p),
                    item.name
                );
                item
            })
            .collect();
        let mut page = Sheet::new(action_label(kind).0, items);
        if let Some(p) = previous {
            page.title = format!(
                "{}  ·  {} → {}",
                trn("表示分で再計算"),
                p.rows.len(),
                rows.len()
            );
        }
        page.batch = Some(Review {
            plan: Arc::new(Plan {
                op,
                selection: s.selected_ids(),
                generation: s.generation.clone(),
                game: Arc::downgrade(g),
                player: s.player,
                mode: self.mode,
                summary: Summary::new(&rows),
                rows,
            }),
            filter: None,
            original: false,
            selected_focus: Default::default(),
        });
        self.push_sheet(page)
    }

    fn apply_plan(&mut self, plan: &Arc<Plan>) {
        let (Some(s), Some(g), Some(page)) = (&self.data, &self.game, self.studio.pages.last())
        else {
            return;
        };
        if !matches!(self.panel, Panel::Studio)
            || !page
                .batch
                .as_ref()
                .is_some_and(|r| Arc::ptr_eq(&r.plan, plan))
            || self.filter.composing()
            || page.view(&self.filter.text).is_empty()
        {
            return;
        }
        if !plan.current(self, s, g) {
            self.studio_back();
            self.warn("対象が変わりました。一括編集をやり直してください".into());
            return;
        }
        let changes: Changes = plan
            .rows
            .iter()
            .filter_map(|(i, result)| match result {
                Outcome::Ready(v) => Some((*i, v.as_ref().clone())),
                _ => None,
            })
            .collect();
        if !changes.is_empty() {
            self.batch_commit(plan.op.kind, &changes);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_changed_or_unreadable_label_file_invalidates_preview() {
        let empty = super::Book::default();
        let protected: super::Book = serde_json::from_value(serde_json::json!({
            "pals": {"00000000000000000000000000000001": {"protected":true,"tags":[]}}
        }))
        .unwrap();
        assert!(super::labels_current(&empty, Ok(empty.clone())));
        assert!(!super::labels_current(&empty, Ok(protected.clone())));
        assert!(!super::labels_current(&protected, Ok(empty)));
        assert!(!super::labels_current(
            &protected,
            Err(anyhow::anyhow!("unreadable"))
        ));
    }
    use super::{
        Arc, BatchOp, Cmd, Group, Icon, Mode, Outcome, Plan, Review, Sheet, Stats, Summary, line,
        ops,
    };
    use pal_edit::save::Training;

    fn stats(level: u8) -> Stats {
        Stats {
            training: Training {
                nickname: String::new(),
                gender: String::new(),
                rank: 1,
                progress: 0,
                souls: [0; 4],
                awakened: false,
                sealed: false,
                work: Default::default(),
                friendship: 0,
                favorite: 0,
                health: 0,
                hunger: 0,
                sick: None,
            },
            level: Some(level),
            exp: None,
            iv: [None; 3],
            passives: vec![],
            learned: vec![],
            equipped: vec![],
        }
    }

    fn sample() -> Vec<(usize, Outcome)> {
        vec![
            (0, Outcome::Locked),
            (1, Outcome::Locked),
            (2, Outcome::Ready(Box::new(stats(20)))),
            (3, Outcome::Blocked("test".into())),
            (4, Outcome::Ready(Box::new(stats(30)))),
            (5, Outcome::Ready(Box::new(stats(40)))),
        ]
    }

    #[test]
    fn labels_and_counts_stay_together_independent_of_row_order() {
        let mut rows = sample();
        for _ in 0..rows.len() {
            rows.rotate_left(1);
            let counts = Summary::new(&rows);
            assert_eq!(
                Group::FILTERS.map(|g| (g.label(counts.has_read_only), counts.count(g))),
                [
                    ("反映予定", 3),
                    ("変更なし", 0),
                    ("保護中", 2),
                    ("要確認", 1)
                ]
            );
        }
        let counts = Summary::new(&[(2, Outcome::ReadOnly), (4, Outcome::Same)]);
        assert_eq!(Group::Locked.label(counts.has_read_only), "保護・権限外");
        assert_eq!(counts.count(Group::Locked), 1);
        assert_eq!(counts.count(Group::Same), 1);
        assert_eq!(counts.count(Group::Ready), 0);
    }

    #[test]
    fn filtering_and_ordering_do_not_change_the_plan_or_add_an_action_row() {
        let rows = sample();
        let plan = Arc::new(Plan {
            selection: (0..6).collect(),
            op: ops::Batch {
                kind: BatchOp::Name,
                arg: "test".into(),
            },
            generation: Arc::new(()),
            game: std::sync::Weak::new(),
            player: 0,
            mode: Mode::Normal,
            summary: Summary::new(&rows),
            rows,
        });
        let mut sheet = Sheet::new(
            "",
            (0..6)
                .map(|n| {
                    line(
                        Icon::Pal,
                        if n == 0 || n == 5 { "same" } else { "other" },
                        "",
                        Cmd::None,
                    )
                })
                .collect(),
        );
        sheet.batch = Some(Review {
            plan: plan.clone(),
            filter: None,
            original: false,
            selected_focus: Default::default(),
        });
        assert_eq!(sheet.view(""), vec![3, 0, 1, 2, 4, 5]);
        sheet.batch.as_mut().unwrap().original = true;
        assert_eq!(sheet.view(""), (0..6).collect::<Vec<_>>());
        sheet.batch.as_mut().unwrap().original = false;
        assert_eq!(sheet.view("same"), vec![0, 5]);
        assert!(sheet.view("absent").is_empty());
        assert!(plan.includes_hidden_changes(&sheet.view("same")));
        assert!(!plan.includes_hidden_changes(&sheet.view("absent")));
        assert!(!plan.includes_hidden_changes(&sheet.view("")));
        for group in Group::FILTERS {
            sheet.batch.as_mut().unwrap().filter = Some(group);
            let indices = sheet.view("");
            assert_eq!(indices.len(), plan.summary.count(group));
            assert_eq!(
                plan.includes_hidden_changes(&indices),
                matches!(group, Group::Locked | Group::Review)
            );
            assert!(indices.iter().all(|&i| Group::of(&plan.rows[i].1) == group));
        }
        assert!(plan.rows == sample());
    }
}
