//! The breeding simulator's child slot and parent filters: every pair of
//! parents that gives the chosen child, or every partner that gives it with
//! the one parent chosen.
use super::*;
use pal_edit::dex::fmt_num;

/// Keep just the two lists for the current child. The ownership data and
/// localized names belong to this DexPage and are replaced on resume.
const PER_PAGE: usize = 24;
#[derive(Clone, Debug, PartialEq, Eq)]
struct ParentsKey {
    child: String,
    fixed: Option<String>,
    ancient: bool,
    owned_only: bool,
    wild_only: bool,
    no_rare: bool,
    order: usize,
}
impl ParentsKey {
    fn new(child: &str, s: &BreedState, saved: bool, mutation: bool) -> Self {
        Self {
            child: child.into(),
            fixed: s.breed.iter().flatten().next().cloned(),
            ancient: mutation && s.ancient,
            owned_only: saved && s.owned_only,
            wild_only: s.wild_only,
            no_rare: s.no_rare,
            order: if mutation {
                s.mutation_pair_order
            } else {
                s.pair_order
            },
        }
    }
}
type Parents<T> = Arc<Vec<(String, String, T)>>;
#[derive(Default)]
struct PairList<T> {
    key: Option<ParentsKey>,
    rows: Parents<T>,
    page: usize,
}
impl<T> PairList<T> {
    fn get(
        &mut self,
        key: ParentsKey,
        load: impl FnOnce() -> Vec<(String, String, T)>,
    ) -> (Parents<T>, usize) {
        if self.key.as_ref() != Some(&key) {
            self.rows = Arc::new(load());
            self.key = Some(key);
            self.page = 0;
        }
        (self.rows.clone(), self.page)
    }
    fn step(&mut self, forward: bool) {
        let last = self.rows.len().saturating_sub(1) / PER_PAGE;
        self.page = if forward {
            (self.page + 1).min(last)
        } else {
            self.page.saturating_sub(1)
        };
    }
}
#[derive(Default)]
pub(super) struct PairLists {
    normal: std::cell::RefCell<PairList<bool>>,
    mutation: std::cell::RefCell<PairList<f64>>,
}

#[::core::prelude::v1::test]
fn parent_pages_keep_every_pair_and_only_repeat_identical_queries() {
    let mut rows = PairList::<bool>::default();
    let mut s = BreedState::default();
    let first = ParentsKey::new("a", &s, true, false);
    let load = || {
        (0..49)
            .map(|n| (n.to_string(), "b".into(), false))
            .collect()
    };
    let _ = rows.get(first.clone(), load);
    let mut hits = Vec::new();
    for n in 0..3 {
        let (all, page) = rows.get(first.clone(), || panic!("recalculated"));
        assert_eq!(page, n);
        hits.extend(
            all.iter()
                .skip(page * PER_PAGE)
                .take(PER_PAGE)
                .map(|v| v.0.clone()),
        );
        rows.step(true);
    }
    assert_eq!(hits, (0..49).map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(rows.page, 2);
    rows.step(false);
    assert_eq!(rows.page, 1);
    s.owned_only = true;
    assert_eq!(rows.get(ParentsKey::new("a", &s, true, false), load).1, 0);
    assert_ne!(ParentsKey::new("a", &s, true, false), first);
    let m = ParentsKey::new("a", &s, true, true);
    s.ancient = true;
    assert_ne!(ParentsKey::new("a", &s, true, true), m);
    s.ancient = false;
    s.breed[1] = Some("b".into());
    assert_ne!(ParentsKey::new("a", &s, true, true), m);
}

impl Editor {
    fn parent_pages(
        &self,
        mutation: bool,
        page: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let pages = total.div_ceil(PER_PAGE);
        let button = |forward: bool, cx: &mut Context<Self>| {
            let icon = if forward {
                Icon::ChevronRight
            } else {
                Icon::ChevronLeft
            };
            let enabled = if forward { page + 1 < pages } else { page > 0 };
            if !enabled {
                return div()
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.35)
                    .child(icon.view(Icon::TOOL, t.dim))
                    .into_any_element();
            }
            t.tool(
                (
                    "breed-page",
                    usize::from(mutation) * 2 + usize::from(forward),
                ),
                icon,
                format!(
                    "{}　{} / {pages} ページへ",
                    tr(if mutation { "突然変異" } else { "配合" }),
                    if forward { page + 2 } else { page }
                ),
                t.fg,
                cx,
                move |e, cx| {
                    if let Panel::Dex(p) = &mut e.panel {
                        if mutation {
                            p.parent_lists.mutation.get_mut().step(forward);
                        } else {
                            p.parent_lists.normal.get_mut().step(forward);
                        }
                        cx.notify();
                    }
                },
            )
            .into_any_element()
        };
        row()
            .justify_end()
            .gap_1()
            .child(button(false, cx))
            .child(txt(format!("{} / {pages}", page + 1), 12., t.dim))
            .child(button(true, cx))
    }
}

impl Editor {
    /// Toggles that narrow the parents the simulator suggests.
    pub(super) fn breed_filters(&self, p: &DexPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let save = self.data.is_some();
        let mut chips = row()
            .gap_1()
            .flex_none()
            .flex_wrap()
            .child(txt("親の条件", 12., t.dim).mr_1());
        let rows: [(&str, &str, bool, bool); 3] = [
            (
                "所持しているパルだけ",
                "開いているワールドで自分が持っているパルだけを親にします",
                p.simulation.owned_only,
                save,
            ),
            (
                "野生で出会えるパルだけ",
                "フィールドの出現表か釣りで出会えるパルだけを親にします",
                p.simulation.wild_only,
                true,
            ),
            (
                "伝説・襲撃ボスを除く",
                "レア度 20 以上のパルと襲撃ボスのパルを親にしません",
                p.simulation.no_rare,
                true,
            ),
        ];
        // Owned Pals are known only with a world open.
        for (k, (label, hint, on, _)) in rows.into_iter().enumerate().filter(|r| r.1.3) {
            let chip = act(("breed-filter", k), cx, move |e, _| {
                if let Panel::Dex(p) = &mut e.panel {
                    let flag = match k {
                        0 => &mut p.simulation.owned_only,
                        1 => &mut p.simulation.wild_only,
                        _ => &mut p.simulation.no_rare,
                    };
                    *flag = !*flag;
                    p.detail = ScrollHandle::new();
                }
            })
            .checked(Role::CheckBox, on)
            .h(px(28.))
            .px_2()
            .gap_1()
            .border_1()
            .border_color(rgb(if on { t.fg } else { t.line }))
            .bg(rgb(if on { t.soft } else { t.surface }))
            .hover(move |d| d.bg(rgb(t.hover)))
            .hint(t, hint)
            .aria_label(tr(label))
            .child(if on {
                Icon::Check.view(13., t.fg)
            } else {
                div().size(px(13.))
            })
            .child(txt(label, 12., if on { t.fg } else { t.dim }));
            chips = chips.child(chip);
        }
        chips
    }

    /// Parents for `child`: every pair, or the partners of the one parent
    /// chosen, as cards that fill both parent slots when chosen.
    pub(super) fn breed_for_child(
        &self,
        p: &DexPage,
        child: &str,
        fit: &dyn Fn(&str) -> bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let dex = p.dex.clone();
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let owned = &p.owned;
        let fixed = p.simulation.breed.iter().flatten().next().cloned();
        let have = |id: &str| owned.contains_key(id);
        let key = ParentsKey::new(child, &p.simulation, self.data.is_some(), false);
        let (pairs, page) = p.parent_lists.normal.borrow_mut().get(key, || {
            let mut pairs: Vec<(String, String, bool)> = vec![];
            for pair in dex.parents_of(child) {
                let (a, b) = match &fixed {
                    Some(f) if &pair.a == f => (pair.a.clone(), pair.b.clone()),
                    Some(f) if &pair.b == f => (pair.b.clone(), pair.a.clone()),
                    Some(_) => continue,
                    None if pair.a <= pair.b => (pair.a.clone(), pair.b.clone()),
                    None => (pair.b.clone(), pair.a.clone()),
                };
                let free = fixed.is_none();
                if (free && !fit(&a))
                    || !fit(&b)
                    || (p.simulation.owned_only && self.data.is_some() && !has_pair(owned, &a, &b))
                {
                    continue;
                }
                if !pairs.iter().any(|(x, y, _)| *x == a && *y == b) {
                    pairs.push((a, b, pair.special));
                }
            }

            let rarity = |id: &str| dex.traits.get(id).map_or(0., |x| x.rarity);
            match p.simulation.pair_order {
                // By name.
                1 => pairs.sort_by_cached_key(|(a, b, _)| (name(a), name(b))),
                // Parents easiest to meet first: the rarer parent decides.
                2 => pairs.sort_by(|x, y| {
                    let r = |(a, b, _): &(String, String, bool)| rarity(a).max(rarity(b));
                    r(x).total_cmp(&r(y)).then_with(|| {
                        (rarity(&x.0) + rarity(&x.1)).total_cmp(&(rarity(&y.0) + rarity(&y.1)))
                    })
                }),
                // Pairs the player can make now first, then by name.
                _ => pairs.sort_by_cached_key(|(a, b, _)| {
                    (
                        !has_pair(owned, a, b),
                        !(have(a) || have(b)),
                        name(a),
                        name(b),
                    )
                }),
            }
            pairs
        });
        let mut orders = row()
            .id("breed-pair-order")
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr("並び順"))
            .child(txt("並び順", 12., t.dim).mr_1());
        for (k, label) in ["所持を優先", "名前順", "レア度の低い順"]
            .into_iter()
            .enumerate()
        {
            let on = p.simulation.pair_order == k;
            orders = orders.child(
                act(("breed-pair-order", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.simulation.pair_order = k;
                    }
                })
                .checked(Role::RadioButton, on)
                .aria_label(tr(label))
                .h(px(28.))
                .px_2()
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(if on { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(label, 12., if on { t.fg } else { t.dim })),
            );
        }
        let title = match &fixed {
            Some(f) => format!(
                "{} と組み合わせて {} が生まれる相手　{} 種",
                name(f),
                name(child),
                pairs.len()
            ),
            None => format!(
                "{} が生まれる親の組み合わせ　{} 組",
                name(child),
                pairs.len()
            ),
        };
        let mut grid = row().gap_2().flex_wrap().items_start();
        for (n, (a, b, special)) in pairs
            .iter()
            .enumerate()
            .skip(page * PER_PAGE)
            .take(PER_PAGE)
        {
            grid = grid.child(self.breed_pick_card(
                &dex,
                (a, b),
                *special,
                (
                    have(a),
                    if a == b {
                        has_pair(owned, a, b)
                    } else {
                        have(b)
                    },
                ),
                ("breed-pick", n),
                None,
                cx,
            ));
        }
        let mut block = col()
            .gap_2()
            .flex_none()
            .child(bold(title, 14., t.fg))
            .child(note(
                "組み合わせを選ぶと、親 1 と親 2 に入れて性別の条件を表示します。",
                t.dim,
            ))
            .when(pairs.len() > 1, |d| d.child(orders));
        if pairs.is_empty() {
            block = block.child(note(
                match &fixed {
                    _ if p.simulation.owned_only || p.simulation.wild_only || p.simulation.no_rare => {
                        "条件に合う組み合わせがありません。親の条件を外すと見つかる場合があります。".to_owned()
                    }
                    Some(f) => format!(
                        "{} からは {} は生まれません。親を外すと、{} が生まれる組み合わせをすべて表示します。",
                        name(f),
                        name(child),
                        name(child)
                    ),
                    None => "この子が生まれる組み合わせはありません。".to_owned(),
                },
                t.dim,
            ));
        }
        if pairs.len() > PER_PAGE {
            block = block.child(self.parent_pages(false, page, pairs.len(), cx));
        }
        block.child(grid)
    }

    /// Two parent portraits joined by a plus; choosing it fills both slots.
    /// `extra` is a figure shown at the end and read with the name.
    #[allow(clippy::too_many_arguments)]
    fn breed_pick_card(
        &self,
        dex: &Arc<Dex>,
        (a, b): (&str, &str),
        special: bool,
        (own_a, own_b): (bool, bool),
        id: (&'static str, usize),
        extra: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let mut label = format!("{}と{}を親にする", name(a), name(b));
        if special {
            label.push_str("（特殊配合）");
        }
        match (own_a, own_b) {
            (true, true) => label.push_str("　両方所持"),
            (true, false) | (false, true) => label.push_str("　片方所持"),
            _ => {}
        }
        if let Some((_, read)) = &extra {
            label.push('　');
            label.push_str(read);
        }
        let parent = |id: &str, own: bool| {
            col()
                .items_center()
                .gap(px(2.))
                .w(px(64.))
                .child(
                    div()
                        .relative()
                        .child(self.dex_art(dex, Cat::Pal, id, 36.))
                        .when(own, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .bottom(px(-2.))
                                    .right(px(-4.))
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::Check.view(14., t.fg)),
                            )
                        }),
                )
                .child(
                    txt(name(id), 11., t.fg)
                        .w(px(64.))
                        .whitespace_normal()
                        .text_center(),
                )
        };
        let (x, y) = (a.to_owned(), b.to_owned());
        act(id, cx, move |e, _| {
            if let Panel::Dex(p) = &mut e.panel {
                p.simulation.breed = [Some(x.clone()), Some(y.clone())];
                p.detail = ScrollHandle::new();
            }
        })
        .gap_1()
        .p_1()
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(if own_a && own_b { t.fg } else { t.line }))
        .bg(rgb(t.surface))
        .hover(move |d| d.bg(rgb(t.hover)))
        .role(Role::Button)
        .aria_label(tr(label.clone()))
        .hint(t, label)
        .child(parent(a, own_a))
        .child(Icon::Plus.view(14., t.dim))
        .child(parent(b, own_b))
        .when(special, |d| d.child(symbol(SPARKLE, 13., t.fg)))
        .when_some(extra, |d, (shown, _)| {
            d.child(mono(shown, 13., t.fg).px_1().flex_none())
        })
    }

    /// The mutation odds of an egg with the chosen facility, cake and base
    /// passive, what a mutated Pal is born with, and the passives only a
    /// mutation gives.
    pub(super) fn breed_mutation(
        &self,
        p: &DexPage,
        fit: &dyn Fn(&str) -> bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let dex = p.dex.clone();
        let rules = &dex.mutation.rules;
        let chip = |id: (&'static str, usize),
                    label: String,
                    on: bool,
                    role: Role,
                    cx: &mut Context<Self>,
                    f: Box<dyn Fn(&mut DexPage)>| {
            act(id, cx, move |e, _| {
                if let Panel::Dex(p) = &mut e.panel {
                    f(p);
                }
            })
            .checked(role, on)
            .aria_label(tr(label.clone()))
            .h(px(28.))
            .px_2()
            .border_1()
            .border_color(rgb(if on { t.fg } else { t.line }))
            .bg(rgb(if on { t.soft } else { t.surface }))
            .hover(move |d| d.bg(rgb(t.hover)))
            .child(txt(label, 12., if on { t.fg } else { t.dim }))
        };
        let named = |cats: &[Cat], id: &str, fallback: &str| {
            cats.iter()
                .find_map(|&c| dex.resolve(c, id))
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| fallback.to_owned())
        };
        let farm = named(&[Cat::Build], "BreedFarm", "配合牧場");
        let ancient = named(
            &[Cat::Build],
            "MultiElectricHatchingPalEggWithBreed",
            "古代文明の配合器",
        );
        let mut places = row()
            .id("breed-facility")
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr("施設"))
            .child(txt("施設", 12., t.dim).w(px(96.)).flex_none());
        for (k, label) in [farm, ancient.clone()].into_iter().enumerate() {
            places = places.child(
                chip(
                    ("breed-facility", k),
                    label,
                    p.simulation.ancient == (k == 1),
                    Role::RadioButton,
                    cx,
                    Box::new(move |p| p.simulation.ancient = k == 1),
                )
                .child(self.dex_art(
                    &dex,
                    Cat::Build,
                    if k == 0 {
                        "BreedFarm"
                    } else {
                        "MultiElectricHatchingPalEggWithBreed"
                    },
                    20.,
                )),
            );
        }
        // The plain cake has no entry in the game's breeding items.
        let items = &dex.calc.settings.breeding_items;
        let cake = p.simulation.cake.checked_sub(1).and_then(|k| items.get(k));
        let mut cakes = row()
            .id("breed-cake")
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr("ケーキ"))
            .child(txt("ケーキ", 12., t.dim).w(px(96.)).flex_none());
        // What a cake does shows on hover, as an effect does elsewhere.
        let effects = |c: Option<&pal_edit::assets::BreedingItem>| {
            let mut out = vec![];
            if let Some(c) = c {
                if let Some((lo, hi)) = c.talent {
                    out.push(format!("受け継ぐ個体値 +{lo}〜{hi}"));
                }
                if c.mutation > 0. {
                    out.push(format!("突然変異 +{}%", fmt_num(c.mutation)));
                }
                if c.all_actives {
                    out.push("両親の技をすべて受け継ぐ".to_owned());
                }
                if let Some(n) = c.passives {
                    out.push(format!("パッシブを {n} 個受け継ぐ"));
                }
            }
            out.push(format!("タマゴ {} 個", c.map_or(1, |c| c.eggs)));
            out.join("・")
        };
        let labels = std::iter::once((named(&[Cat::Item], "Cake", "ケーキ"), None)).chain(
            items
                .iter()
                .map(|b| (named(&[Cat::Item], &b.item, &b.item), Some(b))),
        );
        for (k, (label, item)) in labels.enumerate() {
            let effect = effects(item);
            cakes = cakes.child(
                chip(
                    ("breed-cake", k),
                    label.clone(),
                    p.simulation.cake == k || (k == 0 && cake.is_none()),
                    Role::RadioButton,
                    cx,
                    Box::new(move |p| p.simulation.cake = k),
                )
                .child(self.dex_art(
                    &dex,
                    Cat::Item,
                    item.map_or("Cake", |b| b.item.as_str()),
                    20.,
                ))
                .hint(t, effect.clone())
                .aria_label(tr(format!("{label}　{effect}"))),
            );
        }
        let boost = dex.calc.mutation_boosts.first().cloned();
        let booster = boost.as_ref().map(|(name, v)| {
            row()
                .gap_1()
                .child(txt("拠点", 12., t.dim).w(px(96.)).flex_none())
                .child({
                    let label = format!("パッシブ「{name}」のパルを配置");
                    let effect = format!("突然変異 +{}%", fmt_num(*v));
                    chip(
                        ("breed-booster", 0),
                        label.clone(),
                        p.simulation.booster,
                        Role::CheckBox,
                        cx,
                        Box::new(|p| p.simulation.booster = !p.simulation.booster),
                    )
                    .hint(t, effect.clone())
                    .aria_label(tr(format!("{label}　{effect}")))
                })
        });
        let cake_bonus = cake.map_or(0., |c| c.mutation);
        let passive_bonus = boost.filter(|_| p.simulation.booster).map_or(0., |b| b.1);
        let chance = 100. * rules.chance(cake_bonus, passive_bonus);
        let eggs = cake.map_or(1, |c| c.eggs);
        let per_cake = 100. * (1. - (1. - chance / 100.).powi(eggs as i32));
        let summary = row()
            .id("breed-mutation-chance")
            .gap_3()
            .flex_wrap()
            .role(Role::Group)
            .aria_label(tr(format!("タマゴ 1 個あたり {}%", fmt_share(chance))))
            .child(
                col()
                    .p_3()
                    .w(px(170.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .child(txt("タマゴ 1 個あたり", 11., t.dim))
                    .child(mono(format!("{}%", fmt_share(chance)), 20., t.fg)),
            )
            .when(eggs > 1, |d| {
                d.child(
                    col()
                        .p_3()
                        .w(px(170.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .child(txt(format!("ケーキ 1 個（タマゴ {eggs} 個）"), 11., t.dim))
                        .child(mono(pal_edit::dex::percent(per_cake), 20., t.fg)),
                )
            });
        let mut passives = row().gap_1().flex_wrap();
        for (k, (id, name)) in p.dex.calc.mutation_passives.iter().enumerate() {
            let hint = p.dex.entries[&Cat::Passive]
                .iter()
                .find(|e| e.id.eq_ignore_ascii_case(id))
                .map(|e| e.subtitle.clone())
                .unwrap_or_default();
            passives = passives.child(
                t.badge(name.clone(), t.fg)
                    .id(("breed-mutation-passive", k))
                    .border_1()
                    .border_color(rgb(t.line))
                    .rounded(px(6.))
                    .hint(t, hint.clone())
                    .aria_label(tr(format!("{name}　{hint}"))),
            );
        }
        let stars = |rank: u8| rank.saturating_sub(1);
        let mut out = col()
            .gap_2()
            .flex_none()
            .child(bold("突然変異", 14., t.fg))
            .child(places)
            .child(cakes)
            .when_some(booster, |d, b| d.child(b))
            .child(summary)
            .child(note(
                format!(
                    "突然変異で生まれる子は、親より配合ランクの高い種族のアルファパルです。個体値（HP・攻撃・防御）が {}〜100、濃縮 ★{} で生まれます。",
                    rules.min_talent,
                    stars(rules.initial_rank)
                ),
                t.dim,
            ));
        if dex.hatch.boss_rate > 0. {
            out = out.child(note(
                format!(
                    "突然変異でない通常の配合でも、{}% で子がアルファパルになります。",
                    fmt_num(100. * dex.hatch.boss_rate)
                ),
                t.dim,
            ));
        }
        if p.simulation.ancient {
            let gold = rules
                .extra
                .iter()
                .map(|(id, w)| {
                    // A variant with no entry of its own shares its
                    // species' name, so its ID tells them apart.
                    let pal = match id.rsplit_once('_') {
                        _ if dex.resolve(Cat::Pal, id).is_some() => named(&[Cat::Pal], id, id),
                        Some((base, _)) if dex.resolve(Cat::Pal, base).is_some() => {
                            format!("{}（{id}）", named(&[Cat::Pal], base, base))
                        }
                        _ => id.clone(),
                    };
                    format!("{pal} は {w} 倍")
                })
                .collect::<Vec<_>>();
            out = out.child(note(
                format!(
                    "{ancient}では、突然変異で生まれる子の配合ランクが {} 以下のとき、{}% で特別な突然変異になります。全種族から抽選したアルファパルが、個体値 100・濃縮 ★{} で生まれます{}。",
                    rules.special_threshold,
                    fmt_num(100. * rules.special_rate),
                    stars(rules.max_rank),
                    if gold.is_empty() {
                        String::new()
                    } else {
                        format!("（{}出やすくなります）", gold.join("、"))
                    }
                ),
                t.dim,
            ));
        }
        if !p.dex.calc.mutation_passives.is_empty() {
            out = out
                .child(txt("突然変異でだけ付くパッシブ（どれか 1 つ）", 12., t.dim))
                .child(passives)
                .child(note(
                    "さらに、野生でも付くランク 4 のパッシブから 1 つが付きます。両親から受け継いだパッシブと合わせて 4 つを超える分は付きません。",
                    t.dim,
                ));
        }
        let both = p.simulation.breed[0].is_some() && p.simulation.breed[1].is_some();
        if let [Some(a), Some(b)] = &p.simulation.breed {
            out = out.child(self.mutation_outcomes(p, a, b, chance, cx));
        } else if let Some(c) = &p.simulation.child {
            out = out.child(self.mutation_parents(p, c, chance, fit, cx));
        }
        if !both && p.simulation.child.is_none() {
            out = out.child(note(
                "親を 2 体選ぶと突然変異で生まれるパルを、子だけを選ぶと突然変異でその子が生まれる親の組み合わせを表示します。",
                t.dim,
            ));
        }
        out
    }

    /// A row of order choices for a mutation list.
    fn mutation_orders(
        &self,
        id: &'static str,
        labels: [&'static str; 3],
        on: usize,
        set: fn(&mut DexPage, usize),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let mut orders = row()
            .id(id)
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr("並び順"))
            .child(txt("並び順", 12., t.dim).mr_1());
        for (k, label) in labels.into_iter().enumerate() {
            let chosen = on == k;
            orders = orders.child(
                act((id, k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        set(p, k);
                    }
                })
                .checked(Role::RadioButton, chosen)
                .aria_label(tr(label))
                .h(px(28.))
                .px_2()
                .border_1()
                .border_color(rgb(if chosen { t.fg } else { t.line }))
                .bg(rgb(if chosen { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(label, 12., if chosen { t.fg } else { t.dim })),
            );
        }
        orders
    }

    /// What a mutation of parents `a` and `b` gives, each with its share.
    fn mutation_outcomes(
        &self,
        p: &DexPage,
        a: &str,
        b: &str,
        chance: f64,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let dex = p.dex.clone();
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        // A mutation hatches the species' alpha form.
        let born = |id: &str| {
            if dex.hatch.mutation_form(id) == id {
                name(id)
            } else {
                format!("{}（アルファパル）", name(id))
            }
        };
        let mut list = dex.mutation.outcomes_at(a, b, p.simulation.ancient);
        match p.simulation.mutation_order {
            1 => list.sort_by(|x, y| x.rank.total_cmp(&y.rank)),
            2 => list.sort_by_cached_key(|o| name(o.id)),
            _ => {}
        }
        let mut block = col().gap_2().flex_none().child(bold(
            format!(
                "{} と {} の子が突然変異したとき　{} 種",
                name(a),
                name(b),
                list.len()
            ),
            13.,
            t.fg,
        ));
        if list.is_empty() {
            return block.child(note(
                "この組み合わせでは突然変異で生まれるパルがありません。",
                t.dim,
            ));
        }
        if list.len() > 1 {
            block = block.child(self.mutation_orders(
                "breed-mutation-order",
                ["確率順", "強い順", "名前順"],
                p.simulation.mutation_order,
                |p, k| p.simulation.mutation_order = k,
                cx,
            ));
        }
        let mut grid = row().gap_2().flex_wrap().items_start();
        for (n, o) in list.iter().enumerate() {
            let share = 100. * o.share;
            let egg = share * chance / 100.;
            let wanted = p.simulation.child.as_deref() == Some(o.id);
            let label = pal_edit::i18n::format(
                "{0}　変異したとき {1}%　タマゴ 1 個あたり {2}%",
                &[
                    &pal_edit::i18n::text(&born(o.id)),
                    &fmt_share(share),
                    &fmt_share(egg),
                ],
            );
            grid = grid.child(
                row()
                    .id(("breed-mutation-outcome", n))
                    .gap_2()
                    .p_1()
                    .pr_3()
                    .w(px(232.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(if wanted { t.fg } else { t.line }))
                    .bg(rgb(t.surface))
                    .role(Role::ListItem)
                    .aria_label(tr(label.clone()))
                    .hint(t, label)
                    .child(self.dex_art(&dex, Cat::Pal, o.id, 36.))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(txt(born(o.id), 12., t.fg).truncate())
                            .child(
                                txt(format!("タマゴ 1 個あたり {}%", fmt_share(egg)), 11., t.dim)
                                    .truncate(),
                            ),
                    )
                    .child(mono(format!("{}%", fmt_share(share)), 14., t.fg).flex_none()),
            );
        }
        block
            .child(
                grid.id("breed-mutation-outcomes")
                    .role(Role::List)
                    .aria_label(tr("突然変異で生まれるパル")),
            )
            .child(note(
                "大きい数字は突然変異が起きたときの割合です。古代文明の配合器では特別な突然変異も含みます。",
                t.dim,
            ))
    }

    /// Every pair of parents whose mutation gives `child`, most likely first.
    fn mutation_parents(
        &self,
        p: &DexPage,
        child: &str,
        chance: f64,
        fit: &dyn Fn(&str) -> bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let dex = p.dex.clone();
        let name = |id: &str| {
            dex.resolve(Cat::Pal, id)
                .map(|(c, i)| dex.entries[&c][i].name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let block = col().gap_2().flex_none();
        if !dex.mutation.eligible_for_rank(child)
            && !(p.simulation.ancient
                && dex
                    .mutation
                    .special_draw()
                    .iter()
                    .any(|(id, w)| *id == child && *w > 0.))
        {
            return block.child(note(
                format!(
                    "{} は突然変異では生まれません。アルファパルと、配合ランクの対象外のパル（伝説・塔ボス・襲撃など）は対象外です。",
                    name(child)
                ),
                t.dim,
            ));
        }
        let owned = &p.owned;
        let have = |id: &str| owned.contains_key(id);
        let fixed = p.simulation.breed.iter().flatten().next().cloned();
        let key = ParentsKey::new(child, &p.simulation, self.data.is_some(), true);
        let (pairs, page) = p.parent_lists.mutation.borrow_mut().get(key, || {
            let all = dex.mutation.couples_at(child, p.simulation.ancient);
            let mut pairs: Vec<(String, String, f64)> = all
                .iter()
                .filter_map(|c| {
                    let (a, b) = match &fixed {
                        Some(f) if c.a == f => (c.a, c.b),
                        Some(f) if c.b == f => (c.b, c.a),
                        Some(_) => return None,
                        None => (c.a, c.b),
                    };
                    ((fixed.is_some() || fit(a))
                        && fit(b)
                        && (!p.simulation.owned_only
                            || self.data.is_none()
                            || has_pair(owned, a, b)))
                    .then(|| (a.to_owned(), b.to_owned(), c.share))
                })
                .collect();
            match p.simulation.mutation_pair_order {
                1 => pairs.sort_by(|x, y| {
                    let rank = |(a, b, _): &(String, String, f64)| {
                        (!has_pair(owned, a, b), !(have(a) || have(b)))
                    };
                    rank(x).cmp(&rank(y)).then(y.2.total_cmp(&x.2))
                }),
                2 => pairs.sort_by_cached_key(|(a, b, _)| (name(a), name(b))),
                _ => {}
            }
            pairs
        });
        if pairs.is_empty()
            && fixed.is_none()
            && !p.simulation.wild_only
            && !p.simulation.no_rare
            && !p.simulation.owned_only
        {
            return block.child(note(
                format!(
                    "突然変異では親より強いパルだけが生まれるため、{} はどの親からも突然変異では生まれません。",
                    name(child)
                ),
                t.dim,
            ));
        }
        let title = match &fixed {
            Some(f) => format!(
                "{} と配合して子が突然変異すると {}（アルファパル）が生まれる相手　{} 種",
                name(f),
                name(child),
                pairs.len()
            ),
            None => format!(
                "子が突然変異すると {}（アルファパル）が生まれる親の組み合わせ　{} 組",
                name(child),
                pairs.len()
            ),
        };
        let mut block = block.child(bold(title, 13., t.fg));
        if pairs.len() > 1 {
            block = block.child(self.mutation_orders(
                "breed-mutation-pair-order",
                ["確率順", "所持を優先", "名前順"],
                p.simulation.mutation_pair_order,
                |p, k| p.simulation.mutation_pair_order = k,
                cx,
            ));
        }
        if pairs.is_empty() {
            return block.child(note(
                "条件に合う組み合わせがありません。親の条件を外すと見つかる場合があります。",
                t.dim,
            ));
        }
        let mut grid = row().gap_2().flex_wrap().items_start();
        for (n, (a, b, share)) in pairs
            .iter()
            .enumerate()
            .skip(page * PER_PAGE)
            .take(PER_PAGE)
        {
            let share = 100. * share;
            let egg = share * chance / 100.;
            let estimate = if egg > 0. && (100. / egg).is_finite() {
                format!("約 {} 個に 1 体", fmt_num((100. / egg).ceil()))
            } else {
                "出現しません".to_owned()
            };
            grid = grid.child(self.breed_pick_card(
                &dex,
                (a, b),
                false,
                (
                    have(a),
                    if a == b {
                        has_pair(owned, a, b)
                    } else {
                        have(b)
                    },
                ),
                ("breed-mutation-pick", n),
                Some((
                    format!("{}%", fmt_share(share)),
                    pal_edit::i18n::format(
                        "変異したとき {0}%　タマゴ 1 個あたり {1}%　{2}",
                        &[
                            &fmt_share(share),
                            &fmt_share(egg),
                            &pal_edit::i18n::text(&estimate),
                        ],
                    ),
                )),
                cx,
            ));
        }
        if pairs.len() > PER_PAGE {
            block = block.child(self.parent_pages(true, page, pairs.len(), cx));
        }
        block.child(grid).child(note(
            "数字は、突然変異が起きたときにこの子になる割合です。タマゴ 1 個あたりの確率と必要なタマゴの目安は、組み合わせにカーソルを合わせると表示します。",
            t.dim,
        ))
    }
}

/// A percentage with two significant digits below 10, else one decimal.
fn fmt_share(v: f64) -> String {
    if v > 0. && v < 0.001 {
        "<0.001".into()
    } else if v > 99.9 && v < 100. {
        ">99.9".into()
    } else if v >= 100. {
        "100".to_owned()
    } else if v >= 10. {
        format!("{v:.1}")
    } else if v >= 1. {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}
