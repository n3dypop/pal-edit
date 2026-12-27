//! Parent recipes do not move individuals or alter breeding facilities.
use super::*;
use pal_edit::gate::{Birth, InheritanceIndex, MatchingParents, Origin, ParentPair};
use std::collections::HashMap;

struct Pair {
    rule: ParentPair,
    steps: Vec<Birth>,
    matches: Option<MatchingParents>,
    current: usize,
    selected: Option<Birth>,
    query: String,
}
impl Pair {
    fn route(&self) -> &[Birth] {
        self.selected
            .as_ref()
            .map(std::slice::from_ref)
            .unwrap_or(&self.steps)
    }

    fn owned(&self) -> Option<(usize, usize)> {
        self.route().last().and_then(Birth::owned_pair)
    }

    fn cycle(&mut self, delta: isize) {
        if let Some(options) = &self.matches {
            let n = options.count();
            self.current = (self.current + n).saturating_add_signed(delta) % n;
            self.selected = options.birth(self.current);
        }
    }
}

struct Species {
    name: String,
    icon: Option<Arc<RenderImage>>,
}
pub(crate) struct Parents {
    previous: Option<Box<Create>>,
    prior_search: String,
    ivs: Vec<[Option<u8>; 3]>,
    goal: u8,
    only_owned: bool,
    only_plans: bool,
    expanded: Option<usize>,
    show_cost: bool,
    minutes: usize,
    extra: usize,
    species: HashMap<String, Species>,
    title: String,
    pairs: Vec<Pair>,
    index: InheritanceIndex,
    picks: Vec<usize>,
    picker: Option<bool>,
    parent_search: String,
}

impl Parents {
    fn matching(&self, query: &str) -> Vec<(usize, &Pair)> {
        let q = roster_ui::fold(query);
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                ((self.picks.is_empty() && self.goal == 0) || p.selected.is_some())
                    && (!self.only_owned || p.owned().is_some())
                    && (!self.only_plans || p.steps.len() > 1)
                    && q.split_whitespace().all(|term| p.query.contains(term))
            })
            .collect::<Vec<_>>()
    }

    fn toggle(&mut self, k: usize) {
        let Some(skill) = self.index.skills.get(k) else {
            return;
        };
        if let Some(pos) = self.picks.iter().position(|&i| i == k) {
            self.picks.remove(pos);
        } else if skill.unavailable.is_none() {
            if !skill.passive {
                self.picks.retain(|&i| self.index.skills[i].passive);
            } else if self.passive_count() >= 4 {
                return;
            }
            self.picks.push(k);
        }
        self.refresh();
    }
    fn passive_count(&self) -> usize {
        self.picks
            .iter()
            .filter(|&&i| self.index.skills[i].passive)
            .count()
    }
    fn refresh(&mut self) {
        self.expanded = None;
        self.only_plans = false;
        for pair in &mut self.pairs {
            pair.matches = self
                .index
                .matching_iv(&pair.rule, &self.picks, &self.ivs, self.goal);
            pair.selected = pair.matches.as_ref().and_then(|options| options.birth(0));
            pair.current = 0;
        }
    }
}

impl Editor {
    pub(super) fn open_parents(&mut self, id: String, cx: &mut Context<Self>) {
        let g = self.game.clone().unwrap();
        let s = self.data.as_ref().unwrap();
        let (w, player, edits) = (s.world.clone(), s.player, s.edits.clone());
        let ivs = (0..w.pals.len()).map(|i| s.stats(i).iv).collect();
        self.run(cx,"配合表と、所持する個体の種族・性別・所属を照合しています…",move||{
            let mut pairs=vec![];
            let mut species=HashMap::new();
            for (rule,steps) in g.breeding_plans(&id,&w,player,&edits) {
                for key in [&rule.a,&rule.b] {
                    species.entry(key.clone()).or_insert_with(||Species{
                        name:g.assets.character(key,None).unwrap_or_else(||key.clone()),
                        icon:g.assets.portrait(key,None).ok().map(|p|image_source(pal_edit::assets::icon_art::fit(&p,128)))
                    });
                }
                let query=roster_ui::fold(&format!("{} {} {} {}",species[&rule.a].name,rule.a,species[&rule.b].name,rule.b));
                pairs.push(Pair{rule,matches:None,current:0,selected:None,query,steps});
            }
            ensure!(!pairs.is_empty(),"配合が確認された組み合わせがありません");
            pairs.sort_by(|a,b| (a.steps.is_empty(),a.steps.len(),!a.rule.special,&a.query).cmp(&(b.steps.is_empty(),b.steps.len(),!b.rule.special,&b.query)));
            let mut index=g.inheritance_index(&id,&w,player,&edits);
            index.skills.sort_by_cached_key(|v|(v.unavailable.is_some(),v.passive,g.skill_order(&v.id,v.passive),g.name(&v.id,v.passive)));
            let title=g.assets.character(&id,None).unwrap_or(id);
            Ok(Parents{ivs,goal:0,title,species,pairs,index,picks:vec![],picker:None,parent_search:String::new(),only_owned:false,only_plans:false,expanded:None,show_cost:false,minutes:0,extra:0,previous:None,prior_search:String::new()})
        },|e,mut page|{
            if let Panel::Create(p)=std::mem::replace(&mut e.panel,Panel::Roster){
                page.previous=Some(p);
                page.prior_search=e.filter.text.clone();
            }
            e.filter.clear();
            e.panel=Panel::Parents(Box::new(page));
            e.notice="所持する親を押すと一覧で個体を確認できます。次元・グローバルの個体は使用前にワールドへ移してください".into();
        });
    }

    fn choose_inheritance(&mut self, picker: Option<bool>) {
        if let Panel::Parents(p) = &mut self.panel {
            if p.picker.is_none() {
                p.parent_search = self.filter.text.clone();
            }
            self.filter.clear();
            p.picker = picker;
            if picker.is_none() {
                self.filter.text = std::mem::take(&mut p.parent_search);
            }
        }
    }

    pub(super) fn close_parents(&mut self) {
        if matches!(&self.panel, Panel::Parents(p) if p.picker.is_some()) {
            self.choose_inheritance(None);
            return;
        }
        if let Panel::Parents(view) = std::mem::replace(&mut self.panel, Panel::Roster) {
            self.filter.clear();
            self.filter.text = view.prior_search;
            if let Some(p) = view.previous {
                self.panel = Panel::Create(p);
                self.notice = "生成先と体数を選んでください。新しい個体IDを発行します".into();
                return;
            }
        }
        self.notice = "配合候補を閉じました".into();
    }

    fn inheritance_controls(&self, v: &Parents, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut controls = row().gap_1().flex_none();
        let passives = v.passive_count();
        for (passive, key, n, label, icon) in [
            (
                false,
                "pick-gene-move",
                v.picks.len() - passives,
                "継承技",
                Icon::Skill,
            ),
            (
                true,
                "pick-gene-passive",
                passives,
                "パッシブ",
                Icon::Passive,
            ),
        ] {
            let active = v.picker == Some(passive);
            let fg = if active { t.surface } else { t.fg };
            let limit = if passive { 4 } else { 1 };
            controls = controls.child(
                act(key, cx, move |e, _| {
                    e.choose_inheritance((!active).then_some(passive))
                })
                .aria_label(tr(format!("引き継ぐ{label}を選ぶ　{n}/{limit}")))
                .aria_selected(active)
                .px_2()
                .h(px(30.))
                .gap_1()
                .border_1()
                .border_color(rgb(if active || n > 0 { t.fg } else { t.border }))
                .bg(rgb(if active { t.fg } else { t.surface }))
                .hover(move |d| d.border_color(rgb(t.fg)))
                .child(icon.view(14., fg))
                .child(txt(format!("{label} {n}/{limit}"), 12., fg)),
            );
        }
        controls
    }

    fn inheritance_selection(&self, v: &Parents, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut out = row().flex_none().flex_wrap().gap_1();
        for &key in &v.picks {
            let sk = &v.index.skills[key];
            out = out.child(
                act(("inherit-remove", key), cx, move |e, _| {
                    if let Panel::Parents(p) = &mut e.panel {
                        p.toggle(key);
                    }
                })
                .h(px(27.))
                .px_2()
                .gap_1()
                .bg(rgb(t.soft))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(self.skill_name(&sk.id, sk.passive, true, t.soft, 12.))
                .child(Icon::Close.view(14., t.dim))
                .hint(t, "条件を解除"),
            );
        }
        out.child(t.mini(
            "inherit-reset",
            Icon::Reset,
            "継承条件をすべて解除",
            t.dim,
            cx,
            |e, _| {
                if let Panel::Parents(p) = &mut e.panel {
                    p.picks.clear();
                    p.refresh();
                }
            },
        ))
    }

    fn inheritance_picker(
        &self,
        v: &Parents,
        passive: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let game = self.game.as_ref().unwrap();
        let q = roster_ui::fold(&self.filter.text);
        let mut options = row().w_full().flex_wrap().gap_2();
        let mut count = 0;
        for (k, skill) in v
            .index
            .skills
            .iter()
            .enumerate()
            .filter(|(_, sk)| sk.passive == passive)
        {
            let name = game.name(&skill.id, passive);
            let hay = roster_ui::fold(&format!("{} {}", name, skill.id));
            if !q.split_whitespace().all(|term| hay.contains(term)) {
                continue;
            }
            let chosen = v.picks.contains(&k);
            let disabled = skill.unavailable.or_else(|| {
                (passive && !chosen && v.passive_count() >= 4).then_some("4 枠を選択済み")
            });
            let bg = if chosen {
                t.soft
            } else if disabled.is_some() {
                t.base
            } else {
                self.skill_bg(self.art(&skill.id, passive), t.surface)
            };
            let descr = if let Some(reason) = disabled {
                format!("所持 {} 体　{reason}", skill.holders)
            } else {
                format!("所持 {} 体", skill.holders)
            };
            let card = row()
                .flex_none()
                .w(px(251.))
                .border_1()
                .border_color(rgb(if chosen { t.fg } else { t.line }))
                .bg(rgb(bg))
                .px_3()
                .py_2()
                .rounded(px(7.))
                .gap_2()
                .relative()
                .when_some(
                    (!chosen && disabled.is_none())
                        .then(|| self.skill_glow(&skill.id, passive, 7., Rim::Line))
                        .flatten(),
                    |d, glow| d.child(glow),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(self.skill_name(&skill.id, passive, disabled.is_none(), bg, 13.))
                        .child(txt(descr, 11., t.dim).truncate()),
                )
                .when(chosen, |c| c.child(Icon::Check.view(16., t.fg)));
            let key = ("inherit-skill", k);
            let tip = self
                .skill_tip(&skill.id, passive)
                .note(match (disabled.is_some(), chosen) {
                    (true, _) => "選べません",
                    (false, true) => "押すと条件から外す",
                    (false, false) => "押すと継承の条件に追加",
                });
            options = if disabled.is_some() {
                options.child(card.id(key).skill_hint(tip))
            } else {
                options.child(
                    act(key, cx, move |e, _| {
                        if let Panel::Parents(p) = &mut e.panel {
                            p.toggle(k);
                        }
                    })
                    .child(card.hover(move |d| d.border_color(rgb(t.fg))))
                    .skill_hint(tip),
                )
            };
            count += 1;
        }
        if count == 0 {
            options = options.child(note("条件に合う直接の親のスキルがありません", t.dim));
        }
        let n = v.matching(&v.parent_search).len();
        let action = if v.picks.is_empty() {
            "親候補に戻る".to_owned()
        } else {
            format!("該当 {n} 組を表示")
        };
        col().flex_1().min_h_0().p_5().gap_3()
            .child(row().flex_none().gap_3()
                .child(bold(format!("{} の継承条件",v.title),19.,t.fg))
                .child(gap()).child(self.inheritance_controls(v,cx))
                .child(t.button("inherit-results",action,t.fg,cx,|e,_|e.choose_inheritance(None))))
            .when(!v.picks.is_empty(),|d|d.child(self.inheritance_selection(v,cx)))
            .child(self.filter_row(window,cx))
            .child(note("直接の親 2 体で全条件を満たす組を探します。未装備の習得技も含みます。通常ケーキでの継承は抽選です。",t.dim))
            .child(col().flex_1().min_h_0().id(("inherit-scroll",count*2+usize::from(passive))).scroll_y(("inherit-scroll",count*2+usize::from(passive))).child(options))
    }

    pub(super) fn parents_body(&self, v: &Parents, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let s = self.data.as_ref().unwrap();
        if let Some(passive) = v.picker {
            return self.inheritance_picker(v, passive, window, cx);
        }
        let matching = v.matching(&self.filter.text);
        let count = v.pairs.iter().filter(|p| p.owned().is_some()).count();
        let mut rows = col()
            .flex_1()
            .min_h_0()
            .id((
                "breeding-pairs",
                matching.len() * 4 + usize::from(v.only_owned) + 2 * usize::from(v.only_plans),
            ))
            .scroll_y((matching.len(), v.only_owned, v.only_plans))
            .gap_2();
        for (n, pair) in &matching {
            let owned = pair.owned();
            let mut names = format!(
                "{} ＋ {} → {}",
                v.species[&pair.rule.a].name, v.species[&pair.rule.b].name, v.title
            );
            if let Some((a, b)) = owned {
                for i in [a, b] {
                    let p = &s.world.pals[i];
                    names.push_str(&format!("　{} {} 番", place(p.location), p.slot));
                }
            }
            let mut line = row()
                .id(("parent-pair", *n))
                .role(Role::Group)
                .aria_label(tr(names.clone()))
                .flex_none()
                .gap_4()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.line))
                .rounded_lg()
                .p_3();
            for (side, key, i) in [
                (0, &pair.rule.a, owned.map(|ab| ab.0)),
                (1, &pair.rule.b, owned.map(|ab| ab.1)),
            ] {
                if side == 1 {
                    line = line.child(Icon::Plus.view(17., t.dim));
                }
                let entry = &v.species[key];
                let gender = match (pair.rule.gender, side) {
                    (1, 0) | (2, 1) => "オス",
                    (2, 0) | (1, 1) => "メス",
                    _ => "性別不問",
                };
                let subtitle = if let Some(i) = i {
                    let p = &s.world.pals[i];
                    format!(
                        "{}　{} {} 番　Lv.{}",
                        gender_name(&s.stats(i).training.gender),
                        place(p.location),
                        p.slot,
                        s.stats(i).level.unwrap_or(1)
                    )
                } else if pair.rule.gender == 0 {
                    "性別の指定なし".to_owned()
                } else {
                    gender.to_owned()
                };
                let art = row()
                    .flex_none()
                    .rounded_full()
                    .size(px(46.))
                    .justify_center()
                    .bg(rgb(t.avatar))
                    .border_1()
                    .border_color(rgb(t.ring))
                    .when(entry.icon.is_none(), |d| {
                        d.when_some(self.unknown_pic(30.), |d, pic| d.child(pic))
                    })
                    .when_some(entry.icon.as_ref(), |d, im| {
                        d.child(img(self.fitted(im, 44.)).size(px(44.)).rounded_full())
                    });
                let mut title = col()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(bold(entry.name.clone(), 14., t.fg).truncate())
                    .child(txt(subtitle.clone(), 12., t.dim).truncate());
                if let Some(i) = i
                    && !v.picks.is_empty()
                {
                    let mut traits = vec![];
                    for &k in &v.picks {
                        let sk = &v.index.skills[k];
                        if sk.carried_by(i) {
                            let mut name = self.game.as_ref().unwrap().name(&sk.id, sk.passive);
                            if !sk.passive && !s.stats(i).equipped.contains(&sk.id) {
                                name.push_str("（要装備）");
                            }
                            traits.push(name);
                        }
                    }
                    if !traits.is_empty() {
                        let hint = traits.join(" ・ ");
                        title = title.child(
                            txt(hint.clone(), 12., t.fg)
                                .truncate()
                                .id(("inherit-carrier", n * 2 + side))
                                .hint(t, hint),
                        );
                    }
                }
                let item = row().flex_1().min_w_0().gap_3().child(art).child(title);
                line = if let Some(j) = i {
                    line.child(
                        act(("open-parent", n * 2 + side), cx, move |e, _| {
                            e.reveal(j);
                            e.notice = "配合候補の個体を選択しました".into()
                        })
                        .aria_label(tr(format!("{}　{subtitle}　個体を開く", entry.name)))
                        .min_w_0()
                        .flex_1()
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(item)
                        .child(symbol(NEXT, 14., t.dim)),
                    )
                } else {
                    let target = key.clone();
                    line.child(
                        act(("missing-parent", 2 * n + side), cx, move |e, cx| {
                            e.open_dex_at(Some((pal_edit::dex::Cat::Pal, target.clone())), cx)
                        })
                        .min_w_0()
                        .flex_1()
                        .aria_label(tr(entry.name.clone()))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(item)
                        .child(Icon::Paldex.view(14., t.dim)),
                    )
                };
            }
            let index = *n;
            let expanded = v.expanded == Some(index);
            let multi = pair.steps.len() > 1;
            let chance = owned
                .filter(|_| !v.picks.is_empty())
                .and_then(|(a, b)| self.inherit_chance(v, a, b));
            rows = rows.child(
                line.child(
                    row()
                        .w(px(198.))
                        .gap_2()
                        .justify_end()
                        .when(pair.rule.special && v.picks.is_empty(), |d| {
                            d.child(t.badge("特殊配合", t.blue))
                        })
                        .when_some(chance, |d, (short, long)| {
                            d.child(
                                txt(short, 12., t.fg)
                                    .id(("inherit-odds", index))
                                    .aria_label(tr(long.clone()))
                                    .hint(t, long),
                            )
                        })
                        .when_some(pair.matches.as_ref().filter(|m| m.count() > 1), |d, m| {
                            let mut pager = row().gap_1();
                            for back in [true, false] {
                                if !back {
                                    pager = pager.child(txt(
                                        format!("{}/{}", pair.current + 1, m.count()),
                                        12.,
                                        t.dim,
                                    ));
                                }
                                pager = pager.child(t.mini(
                                    ("next-parent-pair", index * 2 + usize::from(back)),
                                    if back {
                                        Icon::ChevronLeft
                                    } else {
                                        Icon::ChevronRight
                                    },
                                    if back {
                                        "前の個体ペア"
                                    } else {
                                        "次の個体ペア"
                                    },
                                    t.fg,
                                    cx,
                                    move |e, _| {
                                        if let Panel::Parents(p) = &mut e.panel {
                                            p.pairs[index].cycle(if back { -1 } else { 1 });
                                        }
                                    },
                                ));
                            }
                            d.child(pager)
                        })
                        .child(t.badge(
                            if pair.matches.is_some() {
                                if pair.rule.special {
                                    "特殊"
                                } else {
                                    "一致"
                                }
                            } else if owned.is_some() {
                                "所持"
                            } else if multi {
                                "要孵化"
                            } else {
                                "未確認"
                            },
                            if owned.is_some() {
                                t.success
                            } else if multi {
                                t.blue
                            } else {
                                t.dim
                            },
                        ))
                        .when(!pair.steps.is_empty(), |r| {
                            r.child(t.tool(
                                ("parent-plan", index),
                                if expanded {
                                    Icon::ChevronUp
                                } else {
                                    Icon::ListTree
                                },
                                format!(
                                    "{}　{names}　{} 手順",
                                    if expanded {
                                        "手順を閉じる"
                                    } else {
                                        "配合手順を表示"
                                    },
                                    pair.steps.len()
                                ),
                                t.fg,
                                cx,
                                move |e, _| {
                                    if let Panel::Parents(p) = &mut e.panel {
                                        p.expanded = (!expanded).then_some(index);
                                    }
                                },
                            ))
                        }),
                ),
            );
            if expanded && !pair.steps.is_empty() {
                rows = rows.child(self.steps_panel(pair.route(), v, cx));
            }
        }
        if matching.is_empty() {
            rows = rows.child(note("該当する組み合わせがありません", t.dim));
        }
        let toggle = t
            .button(
                "parents-owned",
                format!("所持するペアのみ　{count} 組"),
                if v.only_owned { t.surface } else { t.fg },
                cx,
                |e, _| {
                    if let Panel::Parents(p) = &mut e.panel {
                        p.only_owned = !p.only_owned;
                        p.only_plans = false;
                        p.expanded = None;
                    }
                },
            )
            .when(v.only_owned, |d| d.bg(rgb(t.fg)))
            .aria_selected(v.only_owned);
        let plans = v.pairs.iter().filter(|p| p.steps.len() > 1).count();
        let route = t.toggle_tool(
            "only-parent-plans",
            Icon::ListTree,
            format!("多世代の配合手順のみ　{plans} 組"),
            v.only_plans,
            cx,
            |e, _| {
                if let Panel::Parents(p) = &mut e.panel {
                    p.only_plans = !p.only_plans;
                    p.only_owned = false;
                    p.expanded = if p.only_plans {
                        let q = roster_ui::fold(&e.filter.text);
                        p.pairs.iter().position(|r| {
                            r.steps.len() > 1
                                && q.split_whitespace().all(|term| r.query.contains(term))
                        })
                    } else {
                        None
                    };
                }
            },
        );
        col().flex_1().min_h_0().p_5().gap_3()
            .child(row().flex_none().gap_3().child(bold(format!("{} の親候補",v.title),19.,t.fg)).child(t.badge(format!("{} 組",matching.len()),t.dim)).child(gap())
                .child(self.inheritance_controls(v,cx))
                .when(v.picks.is_empty()&&v.goal==0,|d|d.child(toggle).child(route)))
            .when(!v.picks.is_empty(),|d|d.child(self.inheritance_selection(v,cx)))
            .child(row().flex_none().gap_2().child(div().flex_1().min_w_0().child(self.filter_row(window,cx)))
            .child(t.button("iv-goal",if v.goal==0{String::from("IV —")}else{format!("IV ≥ {}",v.goal)},t.fg,cx,|e,_|{
             if let Panel::Parents(v)=&mut e.panel{v.goal=match v.goal{0=>90,90=>100,_=>0};v.refresh()}
            }).hint(t,"両親の個体値")))
            .child(t.help("parent-hint","所持判定について","「所持」は現在のオスとメスの組です。希望の技・パッシブを選ぶと、要確認項目のない直接の親 2 体で全条件を満たす組に絞ります。未装備の技は配合前に装備してください。継承は抽選です。右の手順から時計で試算できます。施設・遠征の状態は判定しません。",cx))
            .child(rows)
    }

    fn steps_panel(&self, steps: &[Birth], v: &Parents, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let s = self.data.as_ref().unwrap();
        let g = self.game.as_ref().unwrap();
        let names = steps
            .iter()
            .map(|step| {
                g.assets
                    .character(&step.child, None)
                    .unwrap_or_else(|| step.child.clone())
            })
            .collect::<Vec<_>>();
        let mut panel = col()
            .flex_none()
            .bg(rgb(t.soft))
            .rounded_lg()
            .gap_2()
            .p_3()
            .child(
                row()
                    .gap_2()
                    .child(Icon::ListTree.view(16., t.fg))
                    .child(bold(format!("配合順　{} 手順", steps.len()), 14., t.fg))
                    .when(steps.len() > 1, |d| {
                        d.child(txt("中間の子は指定の性別が必要です", 12., t.gold))
                    })
                    .child(gap())
                    .child(txt(
                        format!("通常ケーキ　最低 {} 個", steps.len()),
                        12.,
                        t.fg,
                    ))
                    .child(t.mini(
                        "show-breeding-budget",
                        if v.show_cost {
                            Icon::ChevronUp
                        } else {
                            Icon::Calculate
                        },
                        if v.show_cost {
                            "試算を閉じる"
                        } else {
                            "ケーキと時間を試算"
                        },
                        t.fg,
                        cx,
                        |e, _| {
                            if let Panel::Parents(p) = &mut e.panel {
                                p.show_cost = !p.show_cost;
                            }
                        },
                    )),
            );
        if v.show_cost
            && let Some(estimate) = g.breeding_estimate(steps, v.minutes, v.extra)
        {
            let mut controls = row().flex_none().flex_wrap().gap_3();
            for (i, label, value, limit, step) in [
                (
                    0usize,
                    "タマゴ 1 個あたり",
                    if v.minutes == 0 {
                        "未設定".to_string()
                    } else {
                        format!("{} 分", v.minutes)
                    },
                    10_080usize,
                    60isize,
                ),
                (1, "追加のタマゴ", format!("{} 個", v.extra), 999, 10),
            ] {
                let mut group = row().gap_1().child(txt(label, 12., t.dim));
                for (k, delta) in [-step, -1, 1, step].into_iter().enumerate() {
                    if k == 2 {
                        group = group.child(mono(value.clone(), 12., t.fg).px_2());
                    }
                    group = group.child(
                        t.button(
                            ("budget-step", 4 * i + k),
                            format!("{delta:+}"),
                            t.fg,
                            cx,
                            move |e, _| {
                                if let Panel::Parents(p) = &mut e.panel {
                                    let n = if i == 0 { &mut p.minutes } else { &mut p.extra };
                                    *n = n.saturating_add_signed(delta).min(limit);
                                }
                            },
                        )
                        .h(px(24.)),
                    );
                }
                controls = controls.child(group);
            }
            let duration = estimate.minutes.map_or_else(
                || "時間未設定".into(),
                |m| {
                    if m < 60 {
                        format!("{m} 分")
                    } else {
                        format!("{} 時間 {} 分", m / 60, m % 60)
                    }
                },
            );
            let mut result = row().flex_none().gap_3().flex_wrap().child(bold(
                format!("試算　ケーキ {} 個　{duration}", estimate.planned),
                13.,
                t.fg,
            ));
            if estimate.minimum > 1
                && let Some(mean) = estimate.average_eggs
            {
                result = result.child(txt(
                    format!("性別の再抽選のみなら平均 {mean:.2} 個"),
                    12.,
                    t.dim,
                ));
            }
            let reset = t.mini(
                "budget-reset",
                Icon::Reset,
                "試算をリセット",
                t.dim,
                cx,
                |e, _| {
                    if let Panel::Parents(p) = &mut e.panel {
                        p.minutes = 0;
                        p.extra = 0;
                    }
                },
            );
            let assumption = "この手順で通常ケーキ 1 個につきタマゴ 1 個。配合から孵化までの実測分数と、全手順で余分に試すタマゴの数を指定してください。合計は順に 1 個ずつ孵化する場合です。性別の平均は本体の雌雄比から独立抽選を仮定した別の目安で、追加のタマゴには自動加算しません。特別なケーキや継承は含みません。";
            panel = panel
                .child(controls.child(reset))
                .child(result)
                .child(t.help("budget-hint", "試算の条件", assumption, cx));
        }
        let route = self.breeding_key(s, steps);
        for (n, step) in steps.iter().enumerate() {
            let key = format!("{route}-{n}");
            let marked = self.breeding_checked(&key);
            let mut line = row()
                .gap_3()
                .flex_none()
                .child(t.mini(
                    ("birth-done", n),
                    if marked { Icon::Check } else { Icon::Square },
                    "進捗",
                    t.fg,
                    cx,
                    move |e, _| e.mark_birth(&key),
                ))
                .child(t.badge(format!("{}", n + 1), t.dim));
            for (side, origin) in [step.father, step.mother].into_iter().enumerate() {
                let sex = if side == 0 { "オス" } else { "メス" };
                if side == 1 {
                    line = line.child(Icon::Plus.view(14., t.dim));
                }
                line = match origin {
                    Origin::Owned(i) => {
                        let p = &s.world.pals[i];
                        line.child(
                            act(("step-parent", 2 * n + side), cx, move |e, _| e.reveal(i))
                                .aria_label(tr(format!(
                                    "手順 {}　{}　{sex}　個体を開く",
                                    n + 1,
                                    s.labels[i]
                                )))
                                .flex_1()
                                .min_w_0()
                                .hover(move |d| d.bg(rgb(t.hover)))
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            txt(format!("{}　{sex}", s.labels[i]), 13., t.fg)
                                                .truncate(),
                                        )
                                        .child(
                                            txt(
                                                format!("{} {} 番", place(p.location), p.slot),
                                                12.,
                                                t.dim,
                                            )
                                            .truncate(),
                                        ),
                                )
                                .child(symbol(NEXT, 14., t.dim)),
                        )
                    }
                    Origin::Hatched(k) => line.child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(txt(format!("{}　{sex}", names[k]), 13., t.fg).truncate())
                            .child(txt(format!("手順 {} の子", k + 1), 12., t.blue)),
                    ),
                };
            }
            let child = match step.need_male {
                Some(true) => "オスが必要",
                Some(false) => "メスが必要",
                None => "目的の種族",
            };
            panel = panel.child(
                line.child(symbol(NEXT, 14., t.fg))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(txt(names[n].clone(), 13., t.fg).truncate())
                            .child(txt(
                                child,
                                12.,
                                if step.need_male.is_some() {
                                    t.gold
                                } else {
                                    t.success
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(70.))
                            .when(step.special, |d| d.child(t.badge("特殊配合", t.blue))),
                    ),
            );
        }
        panel.child(t.help("breeding-caveats","配合の前提","通常の配合表を使った一例です。同じ親を再利用する場合があります。次元・グローバルの親はワールドに取り出してください。最低数は各手順で 1 個目に必要な性別が生まれた場合です。全経路の最短や技・パッシブの継承は保証しません。",cx))
    }
}

impl Editor {
    /// The chance one egg of an owned pair, from an ordinary cake, gets
    /// the wanted skills: a short figure and the full sentence.
    fn inherit_chance(&self, v: &Parents, a: usize, b: usize) -> Option<(String, String)> {
        let s = self.data.as_ref()?;
        let game = self.game.as_ref()?;
        let (pa, sa): (Vec<String>, Vec<String>) = v
            .picks
            .iter()
            .map(|&k| &v.index.skills[k])
            .fold((vec![], vec![]), |(mut p, mut a), sk| {
                if sk.passive {
                    p.push(sk.id.clone());
                } else {
                    a.push(sk.id.clone());
                }
                (p, a)
            });
        let weights =
            |field: &str| -> Vec<f64> { game.settings.list(field).iter().map(|e| e.1).collect() };
        let (x, y) = (s.stats(a), s.stats(b));
        let o = pal_edit::gate::odds::odds(
            [&x.passives, &y.passives],
            [&x.equipped, &y.equipped],
            &pa,
            &sa,
            &game.learn.blocked,
            &weights("Combi_PassiveInheritNum"),
            &weights("Combi_PassiveRandomAddNum"),
        );
        if (!pa.is_empty() && (o.passives.is_none() || o.exact.is_none()))
            || (!sa.is_empty() && o.active.is_none())
        {
            return Some(("算出不能".into(), "配合の抽選設定を確認できません".into()));
        }
        let pct = |p: f64| format!("{}%", pal_edit::dex::fmt_num((p * 1000.).round() / 10.));
        let mut parts = vec![];
        let mut total = 1.;
        if let (Some(all), Some(exact)) = (o.passives, o.exact) {
            total *= all;
            parts.push(format!(
                "パッシブがすべて付く {}（ほかのパッシブが付かないのは {}）",
                pct(all),
                pct(exact)
            ));
        }
        if let Some(act) = o.active {
            total *= act;
            parts.push(if sa.len() > 1 {
                "通常のケーキで受け継ぐ技は 1 つだけです".to_owned()
            } else {
                format!(
                    "技を受け継ぐ確率 {}（装備中の受け継げる技から 1 つ）",
                    pct(act)
                )
            });
        }
        Some((
            if total > 0. {
                format!("{} · E ≈ {:.1}", pct(total), 1. / total)
            } else {
                format!("1 個あたり {}", pct(total))
            },
            format!(
                "通常のケーキのタマゴ 1 個で、選んだ条件がそろう確率 {}。{}",
                pct(total),
                parts.join("。")
            ),
        ))
    }
}
