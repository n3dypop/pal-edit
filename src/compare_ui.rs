//! Compare visible values. The first selected slot remains pinned across pages.
use super::*;

#[derive(Default, Clone, Copy)]
pub(crate) struct Comparison {
    pub(super) page: usize,
    pub(super) differences: bool,
    pub(super) hp_details: bool,
}

impl Comparison {
    fn columns(self, marked: &BTreeSet<usize>) -> (Vec<usize>, usize) {
        let pages = marked.len().saturating_sub(1).div_ceil(3).max(1);
        let others = marked.iter().skip(1 + self.page.min(pages - 1) * 3).take(3);
        (
            marked.first().into_iter().chain(others).copied().collect(),
            pages,
        )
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

fn metrics(s: &Session, i: usize, g: Option<&Game>, hp_details: bool) -> Vec<Metric> {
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
    add("性別", gender_name(&t.gender).into(), None);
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
        "レベル",
        st.level.unwrap_or(1).to_string(),
        Some(i64::from(st.level.unwrap_or(1))),
    );
    let hp = g.and_then(|game| {
        let mut draft = p.clone();
        draft.stats = st.clone();
        game.estimated_hp_breakdown(&draft)
    });
    let total = hp.map(|h| {
        if hp_details {
            h.total
        } else {
            h.total / 1000 * 1000
        }
    });
    add("最大HP（推定）", hp_text(total, false), total);
    if hp_details {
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
            add(label, hp_text(amount, i > 0), amount);
        }
    }
    add(
        "経験値",
        st.exp.map_or_else(|| "—".into(), |v| v.to_string()),
        st.exp,
    );
    add(
        "濃縮",
        format!("★{}　進捗 {}", t.rank.saturating_sub(1), t.progress),
        Some(t.rank.into()),
    );
    add("覚醒", if t.awakened { "済" } else { "—" }.into(), None);
    add("希少", if p.rare { "希少" } else { "—" }.into(), None);
    add(
        "信頼度",
        t.friendship.to_string(),
        Some(i64::from(t.friendship)),
    );
    for (label, n) in ["HP 個体値", "攻撃個体値", "防御個体値"]
        .into_iter()
        .zip(st.iv)
    {
        add(label, value(n), n.map(i64::from));
    }
    for (label, n) in ["ソウル・HP", "ソウル・攻撃", "ソウル・防御", "ソウル・作業"]
        .into_iter()
        .zip(t.souls)
    {
        add(label, n.to_string(), Some(n.into()));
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
    for (label, ids, passive) in [
        ("装備技", &st.equipped, false),
        ("パッシブ", &st.passives, true),
        ("習得技", &st.learned, false),
    ] {
        let list = ids
            .iter()
            .map(|id| g.map_or_else(|| id.clone(), |g| g.name(id, passive)))
            .collect::<Vec<_>>();
        add(
            label,
            if list.is_empty() {
                "—".into()
            } else {
                list.join("\n")
            },
            None,
        );
    }
    rows
}

impl Editor {
    pub(super) fn comparison(&self, s: &Session, view: Comparison, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let (ids, pages) = view.columns(&s.marked);
        let mut heading = row()
            .flex_none()
            .gap_2()
            .child(bold("個体を比較", 18., t.fg))
            .child(t.badge(format!("{} 体", s.marked.len()), t.dim))
            .child(gap());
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
            columns.push(metrics(s, i, self.game.as_deref(), view.hp_details));
            let card = row()
                .gap_2()
                .p_2()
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
                        .child(bold(label, 14., t.fg).truncate())
                        .child(
                            txt(format!("{}　{}", place(pal.location), pal.slot), 12., t.dim)
                                .truncate(),
                        ),
                );
            cards = cards.child(card);
        }
        let mut table = col()
            .id((
                "compare-content",
                view.page * 4 + usize::from(view.differences) * 2 + usize::from(view.hp_details),
            ))
            .min_h_0()
            .scroll_y((view.page, view.differences, view.hp_details))
            .flex_1();
        let mut lines = 0;
        for j in 0..columns[0].len() {
            let field = &columns[0][j];
            let different = columns.iter().any(|c| c[j].value != field.value);
            if !different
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
                .child(txt(field.label, 13., t.dim).w(px(118.)));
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
            table = table.child(line);
        }
        if lines == 0 {
            table = table.child(note("表示中の項目に差はありません", t.dim));
        }
        pane.child(cards).child(table)
    }
}
