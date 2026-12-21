//! The breeding simulator's child slot and parent filters: every pair of
//! parents that gives the chosen child, or every partner that gives it with
//! the one parent chosen.
use super::*;
use pal_edit::dex::fmt_num;

/// Pairs shown at once; the rest are counted.
const MAX_PAIRS: usize = 240;
/// Mutation parent pairs shown at once.
const MAX_MUTATION_PAIRS: usize = 60;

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
                p.owned_only,
                save,
            ),
            (
                "野生で出会えるパルだけ",
                "フィールドの出現表か釣りで出会えるパルだけを親にします",
                p.wild_only,
                true,
            ),
            (
                "伝説・襲撃ボスを除く",
                "レア度 20 以上のパルと襲撃ボスのパルを親にしません",
                p.no_rare,
                true,
            ),
        ];
        // Owned Pals are known only with a world open.
        for (k, (label, hint, on, _)) in rows.into_iter().enumerate().filter(|r| r.1.3) {
            let chip = act(("breed-filter", k), cx, move |e, _| {
                if let Panel::Dex(p) = &mut e.panel {
                    let flag = match k {
                        0 => &mut p.owned_only,
                        1 => &mut p.wild_only,
                        _ => &mut p.no_rare,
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
        let owned = self.owned_species();
        let fixed = p.breed.iter().flatten().next().cloned();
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
            if (free && !fit(&a)) || !fit(&b) {
                continue;
            }
            if !pairs.iter().any(|(x, y, _)| *x == a && *y == b) {
                pairs.push((a, b, pair.special));
            }
        }
        let have = |id: &str| owned.contains_key(id);
        let rarity = |id: &str| dex.traits.get(id).map_or(0., |x| x.rarity);
        match p.pair_order {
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
                    !(have(a) && have(b)),
                    !(have(a) || have(b)),
                    name(a),
                    name(b),
                )
            }),
        }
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
            let on = p.pair_order == k;
            orders = orders.child(
                act(("breed-pair-order", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        p.pair_order = k;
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
        for (n, (a, b, special)) in pairs.iter().take(MAX_PAIRS).enumerate() {
            grid = grid.child(self.breed_pick_card(
                &dex,
                (a, b),
                *special,
                (have(a), have(b)),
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
                    _ if p.owned_only || p.wild_only || p.no_rare => {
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
        if pairs.len() > MAX_PAIRS {
            block = block.child(note(
                format!(
                    "先頭の {MAX_PAIRS} 組を表示しています（全 {} 組）。親の条件で絞り込めます。",
                    pairs.len()
                ),
                t.dim,
            ));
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
                                    .rounded_full()
                                    .bg(rgb(t.fg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::Check.view(10., t.surface)),
                            )
                        }),
                )
                .child(txt(name(id), 11., t.fg).max_w(px(64.)).truncate())
        };
        let (x, y) = (a.to_owned(), b.to_owned());
        act(id, cx, move |e, _| {
            if let Panel::Dex(p) = &mut e.panel {
                p.breed = [Some(x.clone()), Some(y.clone())];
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
            places = places.child(chip(
                ("breed-facility", k),
                label,
                p.ancient == (k == 1),
                Role::RadioButton,
                cx,
                Box::new(move |p| p.ancient = k == 1),
            ));
        }
        // The plain cake has no entry in the game's breeding items.
        let items = &dex.calc.settings.breeding_items;
        let cake = p.cake.checked_sub(1).and_then(|k| items.get(k));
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
                    p.cake == k || (k == 0 && cake.is_none()),
                    Role::RadioButton,
                    cx,
                    Box::new(move |p| p.cake = k),
                )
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
                        p.booster,
                        Role::CheckBox,
                        cx,
                        Box::new(|p| p.booster = !p.booster),
                    )
                    .hint(t, effect.clone())
                    .aria_label(tr(format!("{label}　{effect}")))
                })
        });
        let cake_bonus = cake.map_or(0., |c| c.mutation);
        let passive_bonus = boost.filter(|_| p.booster).map_or(0., |b| b.1);
        let chance = 100. * rules.chance(cake_bonus, passive_bonus);
        let eggs = cake.map_or(1, |c| c.eggs);
        let per_cake = 100. * (1. - (1. - chance / 100.).powi(eggs as i32));
        let summary = row()
            .id("breed-mutation-chance")
            .gap_3()
            .flex_wrap()
            .role(Role::Group)
            .aria_label(tr(format!("タマゴ 1 個あたり {}%", fmt_num(chance))))
            .child(
                col()
                    .p_3()
                    .w(px(170.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .child(txt("タマゴ 1 個あたり", 11., t.dim))
                    .child(mono(format!("{}%", fmt_num(chance)), 20., t.fg)),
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
                        .child(mono(format!("{per_cake:.2}%"), 20., t.fg)),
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
                    .aria_label(tr(format!("{name}　{hint}")))
                    .hint(t, hint),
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
                    "突然変異で生まれたパルは、親より配合ランクの高いパルのボス個体で、個体値（HP・攻撃・防御）が {}〜100、濃縮 ★{} で生まれます。",
                    rules.min_talent,
                    stars(rules.initial_rank)
                ),
                t.dim,
            ));
        if dex.hatch.boss_rate > 0. {
            out = out.child(note(
                format!(
                    "突然変異でない通常の配合でも、{}% で子がボス個体になります。",
                    fmt_num(100. * dex.hatch.boss_rate)
                ),
                t.dim,
            ));
        }
        if p.ancient {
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
                    "{ancient}では、突然変異で生まれる子の配合ランクが {} 以下のとき、{}% で特別な突然変異になります。すべてのパルから抽選したパルのボス個体が、個体値 100・濃縮 ★{} で生まれます{}。",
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
        let both = p.breed[0].is_some() && p.breed[1].is_some();
        if let [Some(a), Some(b)] = &p.breed {
            out = out.child(self.mutation_outcomes(p, a, b, chance, cx));
        } else if let Some(c) = &p.child {
            out = out.child(self.mutation_parents(p, c, chance, fit, cx));
        }
        if !both && p.child.is_none() {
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
                format!("{}（ボス個体）", name(id))
            }
        };
        let mut list = dex.mutation.outcomes(a, b);
        // In the 古代文明の配合器 a special mutation takes its share from
        // every child it can replace.
        let special_rate = if p.ancient {
            dex.mutation.rules.special_rate
        } else {
            0.
        };
        let special: f64 = list
            .iter()
            .filter(|o| o.special)
            .map(|o| o.share * special_rate)
            .sum();
        for o in &mut list {
            if o.special {
                o.share *= 1. - special_rate;
            }
        }
        list.retain(|o| o.share > 0.);
        match p.mutation_order {
            1 => list.sort_by(|x, y| x.rank.total_cmp(&y.rank)),
            2 => list.sort_by_cached_key(|o| name(o.id)),
            _ => {}
        }
        let mut block = col().gap_2().flex_none().child(bold(
            format!(
                "{} と {} が突然変異したとき　{} 種",
                name(a),
                name(b),
                list.len() + usize::from(special > 0.)
            ),
            13.,
            t.fg,
        ));
        if list.is_empty() && special <= 0. {
            return block.child(note(
                "この組み合わせでは突然変異で生まれるパルがありません。",
                t.dim,
            ));
        }
        if list.len() > 1 {
            block = block.child(self.mutation_orders(
                "breed-mutation-order",
                ["確率順", "強い順", "名前順"],
                p.mutation_order,
                |p, k| p.mutation_order = k,
                cx,
            ));
        }
        let mut grid = row().gap_2().flex_wrap().items_start();
        for (n, o) in list.iter().enumerate() {
            let share = 100. * o.share;
            let egg = share * chance / 100.;
            let wanted = p.child.as_deref() == Some(o.id);
            let label = format!(
                "{}　変異したとき {}%　タマゴ 1 個あたり {}%",
                born(o.id),
                fmt_share(share),
                fmt_share(egg)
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
        if special > 0. {
            let share = 100. * special;
            let egg = share * chance / 100.;
            let label = format!(
                "特別な突然変異（ランダムなパルのボス個体）　変異したとき {}%　タマゴ 1 個あたり {}%",
                fmt_share(share),
                fmt_share(egg)
            );
            grid = grid.child(
                row()
                    .id(("breed-mutation-outcome", list.len()))
                    .gap_2()
                    .p_1()
                    .pr_3()
                    .w(px(232.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.surface))
                    .role(Role::ListItem)
                    .aria_label(tr(label.clone()))
                    .hint(t, label)
                    .child(
                        div()
                            .size(px(36.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(symbol(SPARKLE, 20., t.fg)),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(txt("特別な突然変異", 12., t.fg).truncate())
                            .child(txt("ランダムなパルのボス個体", 11., t.dim).truncate()),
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
                "大きい数字は、突然変異が起きたときにそのパルになる割合です。ゲームと同じく、両親の配合ランクから決まる値の範囲で抽選し、配合ランクが最も近いパルのボス個体が生まれます。",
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
        if !dex.mutation.can_give(child) {
            return block.child(note(
                format!(
                    "{} は突然変異では生まれません。ボス個体と、配合ランクの対象外のパル（伝説・塔ボス・襲撃など）は対象外です。",
                    name(child)
                ),
                t.dim,
            ));
        }
        let all = dex.mutation.couples(child);
        if all.is_empty() {
            return block.child(note(
                format!(
                    "突然変異では親より強いパルだけが生まれるため、{} はどの親からも突然変異では生まれません。",
                    name(child)
                ),
                t.dim,
            ));
        }
        let owned = self.owned_species();
        let have = |id: &str| owned.contains_key(id);
        let fixed = p.breed.iter().flatten().next().cloned();
        // A special mutation takes its part in the 古代文明の配合器.
        let keep = if p.ancient && dex.mutation.replaceable(child) {
            1. - dex.mutation.rules.special_rate
        } else {
            1.
        };
        let mut pairs: Vec<(String, String, f64)> = all
            .iter()
            .filter_map(|c| {
                let (a, b) = match &fixed {
                    Some(f) if c.a == f => (c.a, c.b),
                    Some(f) if c.b == f => (c.b, c.a),
                    Some(_) => return None,
                    None => (c.a, c.b),
                };
                ((fixed.is_some() || fit(a)) && fit(b))
                    .then(|| (a.to_owned(), b.to_owned(), c.share * keep))
            })
            .collect();
        match p.mutation_pair_order {
            1 => pairs.sort_by(|x, y| {
                let rank = |(a, b, _): &(String, String, f64)| {
                    (!(have(a) && have(b)), !(have(a) || have(b)))
                };
                rank(x).cmp(&rank(y)).then(y.2.total_cmp(&x.2))
            }),
            2 => pairs.sort_by_cached_key(|(a, b, _)| (name(a), name(b))),
            _ => {}
        }
        let title = match &fixed {
            Some(f) => format!(
                "{} と組み合わせて、突然変異で {}（ボス個体）が生まれる相手　{} 種",
                name(f),
                name(child),
                pairs.len()
            ),
            None => format!(
                "突然変異で {}（ボス個体）が生まれる親の組み合わせ　{} 組",
                name(child),
                pairs.len()
            ),
        };
        let mut block = block.child(bold(title, 13., t.fg));
        if pairs.len() > 1 {
            block = block.child(self.mutation_orders(
                "breed-mutation-pair-order",
                ["確率順", "所持を優先", "名前順"],
                p.mutation_pair_order,
                |p, k| p.mutation_pair_order = k,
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
        for (n, (a, b, share)) in pairs.iter().take(MAX_MUTATION_PAIRS).enumerate() {
            let share = 100. * share;
            let egg = share * chance / 100.;
            let eggs = (100. / egg).ceil();
            grid = grid.child(self.breed_pick_card(
                &dex,
                (a, b),
                false,
                (have(a), have(b)),
                ("breed-mutation-pick", n),
                Some((
                    format!("{}%", fmt_share(share)),
                    format!(
                        "変異したとき {}%　タマゴ 1 個あたり {}%　約 {} 個に 1 体",
                        fmt_share(share),
                        fmt_share(egg),
                        fmt_num(eggs)
                    ),
                )),
                cx,
            ));
        }
        if pairs.len() > MAX_MUTATION_PAIRS {
            block = block.child(note(
                format!(
                    "先頭の {MAX_MUTATION_PAIRS} 組を表示しています（全 {} 組）。親の条件で絞り込めます。",
                    pairs.len()
                ),
                t.dim,
            ));
        }
        block.child(grid).child(note(
            "数字は、突然変異が起きたときにこの子になる割合です。タマゴ 1 個あたりの確率と必要なタマゴの目安は、組み合わせにカーソルを合わせると表示します。",
            t.dim,
        ))
    }
}

/// A percentage with two significant digits below 10, else one decimal.
fn fmt_share(v: f64) -> String {
    if v >= 99.95 {
        "100".to_owned()
    } else if v >= 10. {
        format!("{v:.1}")
    } else if v >= 1. {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}
