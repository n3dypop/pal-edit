//! Compare visible values against a chosen member of the current selection.
use super::*;

#[derive(Default, Clone, Copy)]
pub(crate) struct Comparison {
    pub(super) page: usize,
    reference: Option<usize>,
    pub(super) differences: bool,
    pub(super) hp_details: bool,
}

impl Comparison {
    fn columns(self, marked: &BTreeSet<usize>) -> (Vec<usize>, usize) {
        let pages = marked.len().saturating_sub(1).div_ceil(3).max(1);
        let Some(&reference) = self
            .reference
            .as_ref()
            .filter(|i| marked.contains(i))
            .or_else(|| marked.first())
        else {
            return (Vec::new(), pages);
        };
        let others = marked
            .iter()
            .copied()
            .filter(|&i| i != reference)
            .skip(self.page.min(pages - 1) * 3)
            .take(3);
        (std::iter::once(reference).chain(others).collect(), pages)
    }
}

struct Metric {
    label: &'static str,
    value: String,
    score: Option<i64>,
}
fn hp_text(amount: Option<i64>, bonus: bool) -> String {
    let Some(amount) = amount else {
        return "—".into();
    };
    let sign = if amount < 0 {
        "−"
    } else if amount > 0 && bonus {
        "+"
    } else {
        ""
    };
    let n = amount.unsigned_abs();
    if n.is_multiple_of(1000) {
        format!("{sign}{}", n / 1000)
    } else {
        format!("{sign}{}.{:03}", n / 1000, n % 1000)
    }
}

#[derive(Clone, Copy)]
struct HpView<'a> {
    expanded: bool,
    pinned: &'a [&'static str],
}
impl HpView<'_> {
    fn total(self, hp: i64) -> i64 {
        if self.expanded { hp } else { hp / 1000 * 1000 }
    }
    fn includes(self, label: &'static str) -> bool {
        self.expanded || self.pinned.contains(&label)
    }
}

fn metrics(s: &Session, i: usize, g: Option<&Game>, view: HpView<'_>) -> Vec<Metric> {
    let p = &s.world.pals[i];
    let st = s.stats(i);
    let t = &st.training;
    let mut rows = vec![];
    let mut add = |label, value: String, score| {
        rows.push(Metric {
            label,
            value,
            score,
        })
    };
    add("種族", s.labels[i].clone(), None);
    add(
        "判定",
        match s.issues.get(&i) {
            _ if cheat_only(p) => "Extended mode 専用".into(),
            Some(v) => format!("要確認　{} 件", v.len()),
            None if g.is_some() => "指摘なし".into(),
            _ => "未検査".into(),
        },
        None,
    );
    add(
        "濃縮",
        format!("★{}　進捗 {}", t.rank.saturating_sub(1), t.progress),
        Some(t.rank.into()),
    );
    for (label, n) in ["ソウル・HP", "ソウル・攻撃", "ソウル・防御", "ソウル・作業"]
        .into_iter()
        .zip(t.souls)
    {
        add(label, n.to_string(), Some(n.into()));
    }
    add("覚醒", if t.awakened { "済" } else { "—" }.into(), None);
    add("希少", if p.rare { "希少" } else { "—" }.into(), None);
    add(
        "レベル",
        st.level.unwrap_or(1).to_string(),
        Some(i64::from(st.level.unwrap_or(1))),
    );
    add("性別", gender_name(&t.gender).into(), None);
    add(
        "経験値",
        st.exp.map_or_else(|| "—".into(), |v| v.to_string()),
        st.exp,
    );
    let skills = |ids: &[String], passive| {
        let list = ids
            .iter()
            .map(|id| g.map_or_else(|| id.clone(), |g| g.name(id, passive)))
            .collect::<Vec<_>>();
        if list.is_empty() {
            "—".into()
        } else {
            list.join("\n")
        }
    };
    add("装備技", skills(&st.equipped, false), None);
    add("パッシブ", skills(&st.passives, true), None);
    add(
        "信頼度",
        t.friendship.to_string(),
        Some(i64::from(t.friendship)),
    );
    let hp = g.and_then(|game| {
        let mut draft = p.clone();
        draft.stats = st.clone();
        game.estimated_hp_breakdown(&draft)
    });
    let total = hp.map(|h| view.total(h.total));
    add("最大HP（推定）", hp_text(total, false), total);
    for (i, (label, amount)) in [
        ("HP・基礎とLv.", hp.map(|h| h.base)),
        ("HP・覚醒", hp.map(|h| h.awakening)),
        ("HP・信頼度", hp.map(|h| h.trust)),
        ("HP・個体値", hp.map(|h| h.talent)),
        ("HP・濃縮", hp.map(|h| h.stars)),
        ("HP・ソウル", hp.map(|h| h.souls)),
        ("HP・パッシブ", hp.map(|h| h.passives)),
    ]
    .into_iter()
    .enumerate()
    {
        if view.includes(label) {
            add(label, hp_text(amount, i > 0), amount);
        }
    }
    for (i, _) in TALENTS {
        let n = st.iv[i];
        add(
            ["HP 個体値", "攻撃個体値", "防御個体値"][i],
            value(n),
            n.map(i64::from),
        );
    }
    let base = g.and_then(|g| g.growth(p)).map(|b| b.minimum(t.rank));
    for (j, label) in WORK_LABELS.iter().enumerate() {
        let level = base.map(|b| i64::from(b[j]) + i64::from(t.work[j]));
        add(
            label,
            level.map_or_else(|| "—".into(), |v| v.to_string()),
            level,
        );
    }
    add("習得技", skills(&st.learned, false), None);
    rows
}

impl Editor {
    pub(super) fn comparison_dock(&self, s: &Session, cx: &mut Context<Self>) -> Option<Div> {
        let i = self.reference_id(s)?;
        let t = self.colors;
        let mut block = col().gap_1().flex_none().child(
            row()
                .gap_2()
                .child(self.icon(s, i, 24.))
                .child(bold(s.pal_at(i), 12., t.fg).min_w_0().flex_1().truncate())
                .child(
                    t.toggle_tool("undock", Icon::Dock, "比較を固定", true, cx, |e, _| {
                        e.studio.dock = None
                    }),
                ),
        );
        if i != s.selected {
            let hp = HpView {
                expanded: false,
                pinned: &self.studio.metrics,
            };
            let a = metrics(s, i, self.game.as_deref(), hp);
            let b = metrics(s, s.selected, self.game.as_deref(), hp);
            let mut pairs = a
                .iter()
                .zip(&b)
                .filter(|(a, b)| a.label == b.label && a.value != b.value)
                .collect::<Vec<_>>();
            pairs.sort_by_key(|(m, _)| !self.studio.metrics.contains(&m.label));
            if pairs.is_empty() {
                block = block.child(txt("変更なし", 12., t.dim));
            }
            for (a, b) in pairs.into_iter().take(3) {
                let text = format!("{} · {} → {}", tr(a.label), a.value, b.value);
                block = block.child(txt(text, 12., t.dim).truncate());
            }
        }
        Some(block)
    }
    pub(super) fn comparison(&self, s: &Session, view: Comparison, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let (ids, pages) = view.columns(&s.marked);
        let mut heading = row()
            .flex_none()
            .gap_2()
            .child(bold("個体を比較", 18., t.fg))
            .child(t.badge(format!("{} 体", s.marked.len()), t.dim))
            .child(gap());
        if let Some(&i) = ids.first() {
            let key = s.world.pal_key(&s.world.pals[i]);
            let pinned = self.studio.dock == Some(key);
            heading = heading.child(t.toggle_tool(
                "dock-reference",
                Icon::Dock,
                "比較を固定",
                pinned,
                cx,
                move |e, _| {
                    if !pinned
                        && e.data
                            .as_ref()
                            .is_none_or(|s| s.world.find_pal(key) != Some(i))
                    {
                        e.warn("個体IDを確認できません".into());
                        return;
                    }
                    e.studio.dock = (!pinned).then_some(key);
                },
            ));
        }
        if pages > 1 {
            for (pos, icon, label) in [
                (0usize, Icon::ChevronLeft, "前の組"),
                (1, Icon::ChevronRight, "次の組"),
            ] {
                if pos == 1 {
                    heading =
                        heading.child(mono(format!("{} / {pages}", view.page + 1), 12., t.dim));
                }
                heading = heading.child(t.tool(
                    ("compare-skip", pos),
                    icon,
                    label,
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Compare(v) = &mut e.panel {
                            v.page = (v.page + if pos == 0 { pages - 1 } else { 1 }) % pages;
                        }
                    },
                ));
            }
        }
        heading = heading
            .child(
                t.button(
                    "hp-breakdown",
                    "HP内訳",
                    if view.hp_details { t.surface } else { t.fg },
                    cx,
                    |e, _| {
                        if let Panel::Compare(v) = &mut e.panel {
                            v.hp_details = !v.hp_details;
                        }
                    },
                )
                .gap_1()
                .child(if view.hp_details {
                    Icon::ChevronUp.view(16., t.surface)
                } else {
                    Icon::ChevronDown.view(16., t.fg)
                })
                .when(view.hp_details, |d| d.bg(rgb(t.fg)))
                .hint(t, "最大HPの補正別の増減を表示")
                .aria_label(tr("HP内訳　最大HPの補正別の増減を表示")),
            )
            .child(
                t.button(
                    "differences",
                    "差分のみ",
                    if view.differences { t.surface } else { t.fg },
                    cx,
                    |e, _| {
                        if let Panel::Compare(v) = &mut e.panel {
                            v.differences = !v.differences;
                        }
                    },
                )
                .when(view.differences, |d| d.bg(rgb(t.fg))),
            );
        let pane = col()
            .flex_1()
            .w_full()
            .min_h_0()
            .px_5()
            .py_3()
            .gap_2()
            .child(heading);
        if ids.len() < 2 {
            return pane.child(note("2 体以上選択してください", t.dim));
        }
        let mut cards=row().flex_none().gap_2().child(col().w(px(118.)).gap_1()
            .child(txt("太字は行の最大値",12.,t.success)).child(t.help("compare-info","比較の見方","先頭を固定し、3 体ずつ切り替えます。差分と最大値は表示中の個体で比較します。作業適性は拠点補正を含みません。HP内訳は上から順に補正を加えた時の推定増減です。戦闘中の一時効果は含みません。",cx)));
        let mut columns = vec![];
        for &i in &ids {
            let pal = &s.world.pals[i];
            let label = if s.stats(i).training.nickname.is_empty() {
                s.labels[i].clone()
            } else {
                s.stats(i).training.nickname.clone()
            };
            columns.push(metrics(
                s,
                i,
                self.game.as_deref(),
                HpView {
                    expanded: view.hp_details,
                    pinned: &self.studio.metrics,
                },
            ));
            let card = row()
                .gap_1()
                .px(px(5.))
                .py_2()
                .min_w_0()
                .flex_1()
                .bg(rgb(t.surface))
                .rounded_md()
                .border_1()
                .border_color(rgb(t.line))
                .child(self.icon(s, i, 42.))
                .child(
                    col()
                        .gap_1()
                        .min_w_0()
                        .flex_1()
                        .child(
                            verbatim(
                                label.clone(),
                                if label.chars().count() >= 7 { 12. } else { 14. },
                                t.fg,
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                        )
                        .child(
                            txt(
                                format!("{}　{}", place(pal.location), s.world.slot_text(pal)),
                                12.,
                                t.dim,
                            )
                            .truncate(),
                        ),
                );
            let pinned = ids.first() == Some(&i);
            let hint = format!(
                "{}　{} / {}　{}",
                pal_edit::i18n::text("比較の基準"),
                pal_edit::i18n::text(&place(pal.location)),
                s.world.slot_text(pal),
                label
            );
            cards = cards.child(card.child(t.toggle_tool(
                ("compare-reference", i),
                Icon::Pin,
                hint,
                pinned,
                cx,
                move |e, _| {
                    if let Panel::Compare(v) = &mut e.panel
                        && !pinned
                    {
                        v.reference = Some(i);
                        v.page = 0;
                    }
                },
            )));
        }
        let mut table = col()
            .id((
                "compare-content",
                view.page * 4 + usize::from(view.differences) * 2 + usize::from(view.hp_details),
            ))
            .min_h_0()
            .scroll_y((view.reference, view.page, view.differences, view.hp_details))
            .flex_1();
        let mut lines = 0;
        let mut pinned = col().flex_none();
        for j in 0..columns[0].len() {
            let field = &columns[0][j];
            let label = field.label;
            let fixed = self.studio.metrics.contains(&label);
            let different = columns.iter().any(|c| c[j].value != field.value);
            if !fixed
                && !different
                && (view.differences
                    || WORK_LABELS.contains(&field.label) && field.score == Some(0))
            {
                continue;
            }
            let top = columns
                .iter()
                .filter_map(|c| c[j].score)
                .max()
                .filter(|_| different && columns.iter().all(|c| c[j].score.is_some()));
            let mut line = row()
                .items_start()
                .py_1()
                .gap_2()
                .flex_none()
                .border_b_1()
                .border_color(rgb(t.line))
                .child(
                    act(("pin-row", j), cx, move |e, _| {
                        let labels = &mut e.studio.metrics;
                        if fixed {
                            labels.retain(|&l| l != label);
                        } else {
                            if labels.len() == 3 {
                                labels.remove(0);
                            }
                            labels.push(label);
                        }
                    })
                    .w(px(118.))
                    .justify_start()
                    .gap_1()
                    .py_1()
                    .aria_selected(fixed)
                    .aria_label(format!("{} · {}", tr("ピン留め"), tr(label)))
                    .hint(t, "ピン留め")
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .when(fixed, |d| d.child(Icon::Pin.view(13., t.fg)))
                    .child(txt(label, 13., t.dim).min_w_0().truncate()),
                );
            for (c, &idx) in columns.iter().zip(&ids) {
                let v = &c[j];
                let stats = s.stats(idx);
                let skills = match v.label {
                    "パッシブ" => Some((&stats.passives, true)),
                    "装備技" => Some((&stats.equipped, false)),
                    "習得技" => Some((&stats.learned, false)),
                    _ => None,
                };
                if let Some((items, passive)) = skills {
                    line = line.child(self.skill_list(items, passive).flex_1().min_w_0().px_2());
                    continue;
                }
                line = line.child(
                    note(v.value.clone(), t.fg)
                        .when(top.is_some() && top == v.score, |d| {
                            d.font_weight(FontWeight::BOLD)
                        })
                        .flex_1()
                        .min_w_0()
                        .px_2(),
                );
            }
            lines += 1;
            if fixed {
                pinned = pinned.child(line);
            } else {
                table = table.child(line);
            }
        }
        if lines == 0 {
            table = table.child(note("表示中の項目に差はありません", t.dim));
        }
        pane.child(cards)
            .when(!self.studio.metrics.is_empty(), |p| {
                p.child(
                    pinned
                        .id("pinned-metrics")
                        .max_h(px(126.))
                        .overflow_y_scroll(),
                )
            })
            .child(table)
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Comparison};

    #[test]
    fn dock_keeps_pinned_hp_components_and_rounds_only_the_total() {
        let dock = super::HpView {
            expanded: false,
            pinned: &["HP・濃縮", "HP・覚醒", "HP・個体値"],
        };
        assert_eq!(dock.total(922_333), 922_000);
        assert!(dock.pinned.iter().all(|label| dock.includes(label)));
        assert!(!dock.includes("HP・ソウル"));
        let full = super::HpView {
            expanded: true,
            ..dock
        };
        assert!(full.includes("HP・ソウル"));
        assert_eq!(full.total(922_333), 922_333);
        assert!(
            !super::HpView {
                expanded: false,
                pinned: &[]
            }
            .includes("HP・濃縮")
        );
    }

    #[test]
    fn each_reference_keeps_the_remaining_columns_once_across_pages() {
        for count in [1, 2, 4, 5, 8, 10] {
            let ids: BTreeSet<_> = (4..4 + count).collect();
            for reference in 0..4 + count {
                let mut view = Comparison {
                    reference: Some(reference),
                    ..Default::default()
                };
                let first = reference.max(4);
                let (_, pages) = view.columns(&ids);
                let mut rest = Vec::new();
                for page in 0..pages {
                    view.page = page;
                    let (cols, _) = view.columns(&ids);
                    assert_eq!(cols[0], first);
                    assert!(cols.len() <= 4);
                    rest.extend_from_slice(&cols[1..]);
                }
                assert_eq!(
                    rest,
                    ids.iter()
                        .copied()
                        .filter(|&id| id != first)
                        .collect::<Vec<_>>()
                );
            }
        }
        assert_eq!(Comparison::default().columns(&BTreeSet::new()), (vec![], 1));
    }
}
