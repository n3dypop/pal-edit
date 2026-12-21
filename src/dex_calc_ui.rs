//! The damage calculators in the guide: a Pal's moves ranked by how hard
//! and how often they hit, and the player's weapons with status points and
//! a dish. Both give an index from the game's own numbers for comparing
//! choices; the exact damage is worked out natively by the game.
use super::*;
use pal_edit::dex::calc::{Build, Data, Species};
use pal_edit::dex::fmt_num;
use slider_ui::SliderSet;
use std::rc::Rc;

/// The calculator's inputs, kept while the guide is open.
pub(super) struct CalcState {
    pub(super) player: bool,
    /// Indexes into the species and the weapons.
    pub(super) pal: usize,
    pub(super) weapon: usize,
    pub(super) build: Build,
    pub(super) all_moves: bool,
    pub(super) points: u32,
    pub(super) food: Option<usize>,
    pub(super) weak_point: bool,
    pub(super) weapon_matchup: f64,
    /// The move table's order (an index into `MOVE_ORDERS`) and element.
    pub(super) move_order: usize,
    pub(super) move_element: Option<u8>,
    /// The weapon comparison: every kind or the chosen one, and its order
    /// (an index into `WEAPON_ORDERS`).
    pub(super) compare_all: bool,
    pub(super) compare_order: usize,
}

impl Default for CalcState {
    fn default() -> Self {
        Self {
            player: false,
            pal: 0,
            weapon: 0,
            build: Build::default(),
            all_moves: false,
            points: 0,
            food: None,
            weak_point: false,
            weapon_matchup: 1.,
            move_order: 0,
            move_element: None,
            compare_all: false,
            compare_order: 0,
        }
    }
}

/// Names for the game's weakness scales, smallest first.
const MATCHUPS: [&str; 5] = ["二重耐性", "耐性", "等倍", "弱点", "二重弱点"];

/// How the move table and the weapon comparison can be ordered.
const MOVE_ORDERS: [&str; 4] = ["1 秒あたり", "1 回あたり", "威力", "覚えるレベル"];
const WEAPON_ORDERS: [&str; 3] = ["1 発", "1 秒あたり（目安）", "攻撃力"];

/// Passive picks at most.
const MAX_PASSIVES: usize = 4;

fn index(v: f64) -> String {
    if v >= 100. {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Sort keys the calculator adds to the Pal list: the best move's index
/// with the current inputs.
const BEST_PER_SECOND: &str = "最大火力（1 秒あたり）";
const BEST_PER_USE: &str = "最大火力（1 回あたり）";
/// Weapon list filters and sort keys.
const KIND: &str = "種類";
const ELEMENT: &str = "属性";
const ATTACK: &str = "攻撃力";
const MAGAZINE: &str = "弾数";
const RANK: &str = "レア度";
const RATE: &str = "1 秒あたり（目安）";

/// A weapon kind as a player names it.
pub(super) fn kind_label(kind: &str) -> &str {
    match kind {
        "WeaponAssaultRifle" => "ライフル・マシンガン",
        "WeaponBow" => "弓",
        "WeaponCrossbow" => "クロスボウ",
        "WeaponFishingRod" => "釣り竿",
        "WeaponFlameThrower" => "火炎放射器",
        "WeaponGatlingGun" => "ガトリングガン",
        "WeaponHandgun" => "ハンドガン",
        "WeaponMelee" => "近接武器",
        "WeaponRocketLauncher" => "ランチャー",
        "WeaponShotgun" => "ショットガン",
        "WeaponThrowObject" => "投てき",
        other => other.strip_prefix("Weapon").unwrap_or(other),
    }
}

/// The filters and sort keys of the calculator's two lists.
pub(super) fn list_facets(dex: &Dex, pal: &dex::Facets) -> [Arc<dex::Facets>; 2] {
    let mut pals = pal.clone();
    pals.numbers
        .splice(0..0, [BEST_PER_SECOND.to_owned(), BEST_PER_USE.to_owned()]);
    let c = &dex.calc;
    let mut kinds: Vec<(String, usize)> = vec![];
    let mut elements: Vec<(String, usize)> = vec![];
    let mut marks = HashMap::new();
    let count =
        |list: &mut Vec<(String, usize)>, v: String| match list.iter_mut().find(|x| x.0 == v) {
            Some(x) => x.1 += 1,
            None => list.push((v, 1)),
        };
    for w in &c.weapons {
        count(&mut kinds, kind_label(&w.kind).to_owned());
        if let Some(e) = w.element
            && let Some(name) = c.elements.get(&e)
        {
            count(&mut elements, name.clone());
            marks.insert(
                (ELEMENT.to_owned(), name.clone()),
                dex::Visual::Elements(vec![(e, name.clone())]),
            );
        }
    }
    let weapons = dex::Facets {
        filters: vec![(KIND.to_owned(), kinds), (ELEMENT.to_owned(), elements)],
        numbers: [ATTACK, RATE, MAGAZINE, RANK].map(str::to_owned).to_vec(),
        marks,
    };
    [Arc::new(pals), Arc::new(weapons)]
}

/// Each calculator species' place in the guide's Pal list.
pub(super) fn entry_index(dex: &Dex) -> Vec<Option<usize>> {
    let pals = &dex.entries[&Cat::Pal];
    let at: HashMap<String, usize> = pals
        .iter()
        .enumerate()
        .map(|(i, e)| (low(&e.id), i))
        .collect();
    dex.calc
        .pals
        .iter()
        .map(|s| at.get(&s.id).copied())
        .collect()
}

impl DexPage {
    fn weapon_facet(&self, i: usize, label: &str) -> Option<String> {
        let c = &self.dex.calc;
        let w = &c.weapons[i];
        match label {
            KIND => Some(kind_label(&w.kind).to_owned()),
            ELEMENT => w.element.and_then(|e| c.elements.get(&e).cloned()),
            _ => None,
        }
    }

    fn weapon_number(&self, i: usize, key: &str) -> Option<f64> {
        let w = &self.dex.calc.weapons[i];
        match key {
            ATTACK => Some(w.attack),
            MAGAZINE => (w.magazine > 0).then_some(f64::from(w.magazine)),
            RANK => Some(w.rank as f64),
            RATE => w.rate.map(|r| r * w.attack),
            _ => None,
        }
    }

    fn pal_number(&self, i: usize, key: &str) -> Option<f64> {
        let c = &self.dex.calc;
        let s = &c.pals[i];
        match key {
            BEST_PER_SECOND | BEST_PER_USE => {
                let moves = c.pal_moves(s, &self.calc.build, self.calc.all_moves);
                let best = moves
                    .iter()
                    .map(|m| {
                        if key == BEST_PER_USE {
                            m.hit
                        } else {
                            m.per_second
                        }
                    })
                    .fold(0., f64::max);
                (best > 0.).then_some(best)
            }
            _ => self.calc_entry[i].and_then(|e| self.dex.entries[&Cat::Pal][e].number(key)),
        }
    }

    /// Rows of the calculator's list: species, or weapons, narrowed and
    /// sorted by the list tools.
    pub(super) fn calc_rows(&self, q: &str) -> Vec<usize> {
        let c = &self.dex.calc;
        let hit = |name: &str, id: &str| q.is_empty() || low(name).contains(q) || id.contains(q);
        let mut out: Vec<usize> = if self.calc.player {
            (0..c.weapons.len())
                .filter(|&i| hit(&c.weapons[i].name, &low(&c.weapons[i].id)))
                .filter(|&i| {
                    self.narrow
                        .iter()
                        .all(|(label, value)| self.weapon_facet(i, label).as_ref() == Some(value))
                })
                .collect()
        } else {
            let pals = &self.dex.entries[&Cat::Pal];
            (0..c.pals.len())
                .filter(|&i| hit(&c.pals[i].name, &c.pals[i].id))
                .filter(|&i| {
                    self.narrow.iter().all(|(label, value)| {
                        self.calc_entry[i]
                            .is_some_and(|e| pals[e].facet(label).iter().any(|v| v == value))
                    })
                })
                .collect()
        };
        if let Some(key) = &self.order {
            if self.calc.player {
                self.arrange(&mut out, |i| self.weapon_number(i, key));
            } else {
                self.arrange(&mut out, |i| self.pal_number(i, key));
            }
        }
        out
    }

    /// A list row's title and second line.
    /// A row of the list: name, the line under it and the art beside it,
    /// as the breeding simulator's list shows a pal (No., elements, owned).
    pub(super) fn calc_row(&self, i: usize) -> (String, String, Option<(Cat, String)>) {
        let c = &self.dex.calc;
        if self.calc.player {
            let w = &c.weapons[i];
            (
                w.name.clone(),
                format!("攻撃力 {}", w.attack),
                Some((Cat::Item, w.id.clone())),
            )
        } else {
            let s = &c.pals[i];
            match self.calc_entry[i] {
                Some(e) => {
                    let en = &self.dex.entries[&Cat::Pal][e];
                    (
                        en.name.clone(),
                        en.subtitle.clone(),
                        Some((Cat::Pal, en.id.clone())),
                    )
                }
                None => {
                    let elements: Vec<&str> = s
                        .elements
                        .iter()
                        .filter_map(|e| c.elements.get(e).map(String::as_str))
                        .collect();
                    (s.name.clone(), elements.join("・"), None)
                }
            }
        }
    }

    pub(super) fn calc_chosen(&self, i: usize) -> bool {
        i == if self.calc.player {
            self.calc.weapon
        } else {
            self.calc.pal
        }
    }
}

impl Editor {
    pub(super) fn dex_calc_pick(&mut self, i: usize) {
        if let Panel::Dex(p) = &mut self.panel {
            if p.calc.player {
                p.calc.weapon = i;
            } else {
                p.calc.pal = i;
            }
            p.detail = ScrollHandle::new();
        }
    }

    /// A toggle chip that runs `f` on the calculator's state.
    fn calc_chip(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
        f: impl Fn(&mut CalcState) + 'static,
    ) -> Stateful<Div> {
        let t = self.colors;
        let label = label.into();
        act(id, cx, move |e, _| {
            if let Panel::Dex(p) = &mut e.panel {
                f(&mut p.calc);
            }
        })
        .checked(Role::CheckBox, on)
        .aria_label(tr(label.clone()))
        .h(px(28.))
        .px_2()
        .gap_1()
        .border_1()
        .border_color(rgb(if on { t.fg } else { t.line }))
        .bg(rgb(if on { t.soft } else { t.surface }))
        .hover(move |d| d.bg(rgb(t.hover)))
        .child(txt(label, 12., if on { t.fg } else { t.dim }))
    }

    /// A labelled slider over a whole number of the calculator's state.
    #[allow(clippy::too_many_arguments)]
    fn calc_slider(
        &self,
        id: &'static str,
        label: &str,
        shown: String,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        cx: &mut Context<Self>,
        set: impl Fn(&mut CalcState, i32) + 'static,
    ) -> Div {
        let t = self.colors;
        let set: SliderSet = Rc::new(move |e: &mut Editor, v: i32| {
            if let Panel::Dex(p) = &mut e.panel {
                set(&mut p.calc, v);
            }
        });
        row()
            .gap_3()
            .h(px(30.))
            .child(txt(label.to_owned(), 12., t.dim).w(px(96.)).flex_none())
            .child(
                self.slider(
                    id,
                    format!("{label}　{shown}"),
                    value,
                    range,
                    t.fg,
                    true,
                    cx,
                    set,
                )
                .flex_1(),
            )
            .child(mono(shown, 13., t.fg).w(px(64.)).flex_none().text_right())
    }

    /// The matchup chips from the game's weakness scales.
    fn calc_matchups(
        &self,
        data: &Data,
        current: f64,
        cx: &mut Context<Self>,
        set: fn(&mut CalcState, f64),
    ) -> Div {
        let t = self.colors;
        let mut chips = row()
            .gap_1()
            .flex_wrap()
            .child(txt("相手との相性", 12., t.dim).w(px(96.)).flex_none());
        if data.settings.weak.is_empty() {
            return chips.child(note("相性の倍率を読めないため、等倍で計算します。", t.dim));
        }
        for (k, (&scale, name)) in data.settings.weak.iter().zip(MATCHUPS).enumerate() {
            let on = (current - scale).abs() < 1e-6;
            chips = chips.child(self.calc_chip(
                ("calc-matchup", k),
                format!("{name} ×{}", fmt_num(scale)),
                on,
                cx,
                move |c| set(c, scale),
            ));
        }
        chips
    }

    /// The target's elements: with them, each move or weapon takes its
    /// own matchup from the element chart.
    fn calc_target(&self, data: &Data, target: &[u8], cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut chips = row()
            .id("calc-target")
            .gap_1()
            .flex_wrap()
            .role(Role::Group)
            .aria_label(tr("相手の属性"))
            .child(txt("相手の属性", 12., t.dim).w(px(96.)).flex_none())
            .child(self.calc_chip(
                "calc-target-none",
                "指定なし",
                target.is_empty(),
                cx,
                |c| c.build.target.clear(),
            ));
        for (&e, name) in &data.elements {
            let on = target.contains(&e);
            let mut chip = self.calc_chip(
                ("calc-target", e as usize),
                name.clone(),
                on,
                cx,
                move |c| {
                    let list = &mut c.build.target;
                    if let Some(i) = list.iter().position(|x| *x == e) {
                        list.remove(i);
                    } else {
                        // A Pal has two elements at most: the oldest pick goes.
                        if list.len() >= 2 {
                            list.remove(0);
                        }
                        list.push(e);
                    }
                },
            );
            if let Some(pic) = self.element_pic(e, ELEMENT_INLINE) {
                chip = chip.child(pic);
            }
            chips = chips.child(chip);
        }
        let mut out = col().gap_1().child(chips);
        if !target.is_empty() {
            out = out.child(note(
                "技や武器の属性と相手の属性から、相性の倍率を自動で求めます。弱点と耐性が重なると等倍です。",
                t.dim,
            ));
        }
        out
    }

    /// A row of radio chips that set one choice of the calculator.
    fn calc_radio(
        &self,
        id: &'static str,
        label: &str,
        options: &[String],
        current: usize,
        cx: &mut Context<Self>,
        set: fn(&mut CalcState, usize),
    ) -> Stateful<Div> {
        let t = self.colors;
        let mut chips = row()
            .id(id)
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr(label.to_owned()))
            .child(txt(label.to_owned(), 12., t.dim).w(px(96.)).flex_none());
        for (k, o) in options.iter().enumerate() {
            let on = k == current;
            chips = chips.child(
                self.calc_chip((id, k), o.clone(), on, cx, move |c| set(c, k))
                    .checked(Role::RadioButton, on),
            );
        }
        chips
    }

    pub(super) fn dex_calc(&self, p: &DexPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut modes = row().gap_1().flex_none();
        for (k, label) in ["パルの技", "プレイヤーの武器"].into_iter().enumerate() {
            let on = p.calc.player == (k == 1);
            modes = modes.child(
                act(("calc-mode", k), cx, move |e, _| {
                    if let Panel::Dex(p) = &mut e.panel {
                        if p.calc.player != (k == 1) {
                            p.narrow.clear();
                            p.order = None;
                        }
                        p.calc.player = k == 1;
                        p.detail = ScrollHandle::new();
                        p.list.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    e.filter.clear();
                })
                .role(Role::Tab)
                .aria_label(tr(label))
                .aria_selected(on)
                .px_3()
                .h(px(30.))
                .bg(rgb(if on { t.soft } else { t.surface }))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(label, 13., if on { t.fg } else { t.dim })),
            );
        }
        let data = &p.dex.calc;
        let body = if p.calc.player {
            self.calc_player(p, data, cx)
        } else {
            match data.pals.get(p.calc.pal) {
                Some(s) => self.calc_pal(p, data, s, cx),
                None => col().child(note("パルのデータを読めませんでした。", t.dim)),
            }
        };
        let mut warn = None;
        if data.settings.values.is_empty() {
            warn = Some(note(
                "ゲームの戦闘設定を読めなかったため、属性一致などの倍率を 1 として計算しています。",
                t.dim,
            ));
        }
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_4()
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(bold("火力計算機", 20., t.fg))
                    .child(gap())
                    .child(modes),
            )
            .child(note(
                "ゲーム本体の数値から求めた火力指数です。選択肢どうしを比べるための値で、実際のダメージは相手の防御やレベルでも変わります。",
                t.dim,
            ))
            .when_some(warn, |d, w| d.child(w))
            .child(
                col()
                    .id("dex-calc")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .follow(&p.detail)
                    .gap_4()
                    .pb_6()
                    .pr_4()
                    .child(body),
            )
    }

    fn calc_pal(&self, p: &DexPage, data: &Data, s: &Species, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let b = &p.calc.build;
        let dex = p.dex.clone();
        let attack = data.pal_attack(s, b);
        let mut marks = row().gap_1();
        for &e in &s.elements {
            if let Some(pic) = self.element_pic(e, ELEMENT_ROW) {
                marks = marks.child(pic);
            }
        }
        let head = row()
            .gap_3()
            .flex_none()
            .child(self.dex_art(&dex, Cat::Pal, &s.id, 56.))
            .child(
                col()
                    .gap_1()
                    .min_w_0()
                    .child(bold(s.name.clone(), 16., t.fg))
                    .child(marks),
            )
            .child(gap())
            .child(
                col()
                    .id("calc-attack")
                    .items_end()
                    .role(Role::Group)
                    .aria_label(tr(format!("攻撃　{attack}")))
                    .child(txt("攻撃", 11., t.dim))
                    .child(mono(format!("{attack}"), 22., t.fg)),
            );
        let sliders = col()
            .gap_1()
            .flex_none()
            .child(self.calc_slider(
                "calc-level",
                "レベル",
                format!("Lv.{}", b.level),
                i32::from(b.level),
                1..=80,
                cx,
                |c, v| c.build.level = v.clamp(1, 80) as u8,
            ))
            .child(self.calc_slider(
                "calc-stars",
                "濃縮",
                format!("★{}", b.stars),
                i32::from(b.stars),
                0..=4,
                cx,
                |c, v| c.build.stars = v.clamp(0, 4) as u8,
            ))
            .child(self.calc_slider(
                "calc-iv",
                "個体値（攻撃）",
                format!("{}", b.iv),
                i32::from(b.iv),
                0..=100,
                cx,
                |c, v| c.build.iv = v.clamp(0, 100) as u8,
            ))
            .child(self.calc_slider(
                "calc-souls",
                "パルソウル強化",
                format!("{}", b.souls),
                i32::from(b.souls),
                0..=20,
                cx,
                |c, v| c.build.souls = v.clamp(0, 20) as u8,
            ))
            .child(self.calc_slider(
                "calc-trust",
                "信頼度",
                format!("Lv.{}", b.trust),
                i32::from(b.trust),
                0..=10,
                cx,
                |c, v| c.build.trust = v.clamp(0, 10) as u8,
            ));
        let mut toggles = row()
            .gap_1()
            .flex_wrap()
            .child(txt("状態", 12., t.dim).w(px(96.)).flex_none())
            .child(self.calc_chip("calc-awake", "覚醒", b.awakened, cx, |c| {
                c.build.awakened = !c.build.awakened
            }))
            .child(
                self.calc_chip("calc-ride", "騎乗して使う", b.riding, cx, |c| {
                    c.build.riding = !c.build.riding
                }),
            )
            .child(self.calc_chip(
                "calc-all",
                "技の実の技も含める",
                p.calc.all_moves,
                cx,
                |c| c.all_moves = !c.all_moves,
            ));
        if !b.riding {
            toggles = toggles
                .child(div().w_full())
                .child(div().w_full().child(self.calc_slider(
                    "calc-lag",
                    "技の間の待ち",
                    format!("{:.1} 秒", b.lag),
                    (b.lag * 10.).round() as i32,
                    0..=50,
                    cx,
                    |c, v| c.build.lag = f64::from(v.clamp(0, 50)) / 10.,
                )));
        }
        // Passives: those chosen first, then the rest.
        let mut chips = row().gap_1().flex_wrap();
        for (k, ps) in data.passives.iter().enumerate() {
            let on = b.passives.contains(&ps.id);
            let mut effect = vec![];
            if ps.attack != 0. {
                effect.push(format!("攻撃 {:+}%", ps.attack));
            }
            for (e, v) in &ps.boosts {
                let name = data.elements.get(e).cloned().unwrap_or_default();
                effect.push(format!("{name} {v:+}%"));
            }
            let id = ps.id.clone();
            let full = b.passives.len() >= MAX_PASSIVES;
            let speech = format!("{}　{}", ps.name, effect.join("　"));
            chips = chips.child(
                self.calc_chip(("calc-passive", k), ps.name.clone(), on, cx, move |c| {
                    if let Some(i) = c.build.passives.iter().position(|x| *x == id) {
                        c.build.passives.remove(i);
                    } else if c.build.passives.len() < MAX_PASSIVES {
                        c.build.passives.push(id.clone());
                    }
                })
                .when(full && !on, |d| d.opacity(0.55))
                .hint(t, effect.join("　"))
                .aria_label(tr(speech)),
            );
        }
        let passives = col()
            .gap_1()
            .flex_none()
            .child(row().gap_2().child(bold("パッシブ", 13., t.fg)).child(txt(
                format!(
                    "{} / {MAX_PASSIVES}　攻撃と属性ダメージを上げるもの",
                    b.passives.len()
                ),
                11.,
                t.dim,
            )))
            .child(chips);
        let mut matchup = col().gap_2().child(self.calc_target(data, &b.target, cx));
        if b.target.is_empty() {
            matchup =
                matchup.child(self.calc_matchups(data, b.matchup, cx, |c, v| c.build.matchup = v));
        }

        // Results, in the chosen order and element.
        let mut scores = data.pal_moves(s, b, p.calc.all_moves);
        let present: BTreeSet<u8> = scores
            .iter()
            .filter_map(|m| data.moves.get(&m.key).map(|mv| mv.element))
            .collect();
        if let Some(e) = p.calc.move_element {
            scores.retain(|m| data.moves.get(&m.key).is_some_and(|mv| mv.element == e));
        }
        match p.calc.move_order {
            1 => scores.sort_by(|a, b| b.hit.total_cmp(&a.hit)),
            2 => scores.sort_by(|a, b| {
                let power = |k: &str| data.moves.get(k).map_or(0., |m| m.power);
                power(&b.key).total_cmp(&power(&a.key))
            }),
            3 => scores.sort_by_key(|m| m.level.unwrap_or(u32::MAX)),
            _ => {}
        }
        let orders: Vec<String> = MOVE_ORDERS.iter().map(|s| s.to_string()).collect();
        let mut kinds = row()
            .id("calc-move-element")
            .gap_1()
            .flex_wrap()
            .role(Role::RadioGroup)
            .aria_label(tr("技の属性"))
            .child(txt("技の属性", 12., t.dim).w(px(96.)).flex_none())
            .child(
                self.calc_chip(
                    "calc-move-element-all",
                    "すべて",
                    p.calc.move_element.is_none(),
                    cx,
                    |c| c.move_element = None,
                )
                .checked(Role::RadioButton, p.calc.move_element.is_none()),
            );
        for e in present {
            let on = p.calc.move_element == Some(e);
            let name = data.elements.get(&e).cloned().unwrap_or_default();
            let mut chip = self
                .calc_chip(("calc-move-element", e as usize), name, on, cx, move |c| {
                    c.move_element = if c.move_element == Some(e) {
                        None
                    } else {
                        Some(e)
                    }
                })
                .checked(Role::RadioButton, on);
            if let Some(pic) = self.element_pic(e, ELEMENT_INLINE) {
                chip = chip.child(pic);
            }
            kinds = kinds.child(chip);
        }
        let move_tools = col()
            .gap_1()
            .child(self.calc_radio(
                "calc-move-order",
                "並び順",
                &orders,
                p.calc.move_order,
                cx,
                |c, k| c.move_order = k,
            ))
            .child(kinds);
        let best = scores
            .iter()
            .map(|m| m.per_second)
            .fold(0., f64::max)
            .max(1e-9);
        let mut table = col().gap_1().flex_none().child(
            row()
                .gap_2()
                .px_2()
                .child(txt("技", 11., t.dim).flex_1())
                .child(txt("威力", 11., t.dim).w(px(44.)).text_right())
                .child(txt("1 回あたり", 11., t.dim).w(px(80.)).text_right())
                .child(txt("1 秒あたり", 11., t.dim).w(px(180.)).text_right()),
        );
        if scores.is_empty() {
            table = table.child(note(
                "このパルが覚える攻撃技がありません。「技の実の技も含める」で他の技も比べられます。",
                t.dim,
            ));
        }
        for (n, m) in scores.iter().take(60).enumerate() {
            let Some(mv) = data.moves.get(&m.key) else {
                continue;
            };
            let mut tags = row().gap_1();
            if m.same {
                tags = tags.child(t.badge(format!("一致 ×{}", fmt_num(data.same_element())), t.fg));
            }
            if m.boost != 0. {
                tags = tags.child(t.badge(format!("強化 {:+}%", m.boost), t.fg));
            }
            if !b.target.is_empty() && (m.matchup - 1.).abs() > 1e-6 {
                tags = tags.child(t.badge(
                    format!("相性 ×{}", fmt_num(m.matchup)),
                    if m.matchup > 1. { t.up } else { t.down },
                ));
            }
            if let Some(lv) = m.level {
                tags = tags.child(t.badge(format!("Lv.{lv}"), t.dim));
            }
            let speech = format!(
                "{}　威力 {}　クールタイム {} 秒　1 回あたり {}（乱数で {}〜{}）　1 秒あたり {}",
                mv.name,
                fmt_num(mv.power),
                fmt_num(mv.cool),
                index(m.hit),
                index(m.low),
                index(m.high),
                index(m.per_second)
            );
            let share = (m.per_second / best).clamp(0., 1.) as f32;
            table = table.child(
                row()
                    .id(("calc-move", n))
                    .role(Role::Row)
                    .aria_label(tr(speech))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .when(n == 0, |d| d.bg(rgb(t.soft)))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(match self.element_pic(mv.element, ELEMENT_ROW) {
                                Some(pic) => pic.into_any_element(),
                                None => div().size(px(ELEMENT_ROW)).into_any_element(),
                            })
                            .child(
                                col()
                                    .min_w_0()
                                    .child(bold(mv.name.clone(), 13., t.fg).truncate())
                                    .child(
                                        row()
                                            .gap_1()
                                            .child(txt(
                                                format!("CT {} 秒", fmt_num(mv.cool)),
                                                11.,
                                                t.dim,
                                            ))
                                            .child(tags),
                                    ),
                            ),
                    )
                    .child(mono(fmt_num(mv.power), 12., t.dim).w(px(44.)).text_right())
                    .child(
                        mono(index(m.hit), 13., t.fg)
                            .w(px(80.))
                            .text_right()
                            .id(("move-hit", n))
                            .hint(t, format!("乱数で {}〜{}", index(m.low), index(m.high))),
                    )
                    .child(
                        row()
                            .w(px(180.))
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(6.))
                                    .rounded(px(3.))
                                    .bg(rgb(t.line))
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded(px(3.))
                                            .bg(rgb(t.fg))
                                            .w(relative(share)),
                                    ),
                            )
                            .child(mono(index(m.per_second), 13., t.fg).w(px(56.)).text_right()),
                    ),
            );
        }
        let formula = format!(
            "1 回あたり ＝ 威力 × 攻撃 ÷ 100 × 属性一致 ×{} × (1 ＋ 属性強化) × 相性 × (Lv ＋ 1) の {} 乗 × 技の最終倍率 {}。掛けるたびに小数を切り捨て、さらに乱数で ×{}〜{} になります。相手の防御は含みません。1 秒あたり ＝ 1 回あたり ÷ (クールタイム ＋ 技の間の待ち)。騎乗中は待ちなしで計算します。",
            fmt_num(data.same_element()),
            fmt_num(
                data.settings
                    .get("WazaAttackerLevelDamage_Power")
                    .unwrap_or(0.5)
            ),
            fmt_num(data.settings.get("FinalDamageRate_Waza").unwrap_or(0.8)),
            fmt_num(data.settings.get("DamageRandomRate_Min").unwrap_or(0.9)),
            fmt_num(data.settings.get("DamageRandomRate_Max").unwrap_or(1.1)),
        );
        col()
            .gap_4()
            .child(head)
            .child(sliders)
            .child(toggles)
            .child(matchup)
            .child(passives)
            .child(bold("技ごとの火力", 14., t.fg))
            .child(move_tools)
            .child(table)
            .child(note(formula, t.dim))
    }

    fn calc_player(&self, p: &DexPage, data: &Data, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let c = &p.calc;
        let Some(w) = data.weapons.get(c.weapon) else {
            return col().child(note("武器のデータを読めませんでした。", t.dim));
        };
        let dex = p.dex.clone();
        let food = c.food.and_then(|i| data.foods.get(i));
        let attack = data.player_attack(c.points, food);
        let target = &c.build.target;
        let scale = |weapon_element: Option<u8>| {
            let mut s = if c.weak_point { data.weak_point() } else { 1. };
            if let Some(e) = weapon_element {
                s *= if target.is_empty() {
                    c.weapon_matchup
                } else {
                    data.matchup(e, target)
                };
            }
            s
        };
        let shot = |a: f64, e: Option<u8>| a * attack / 100. * scale(e);
        let one = shot(w.attack, w.element);
        let head = row()
            .gap_3()
            .flex_none()
            .child(self.dex_art(&dex, Cat::Item, &w.id, 56.))
            .child(
                col()
                    .gap_1()
                    .min_w_0()
                    .child(bold(w.name.clone(), 16., t.fg))
                    .child(txt(format!("武器の攻撃力 {}", w.attack), 12., t.dim)),
            )
            .child(gap())
            .child(
                col()
                    .id("calc-player-attack")
                    .items_end()
                    .role(Role::Group)
                    .aria_label(tr(format!("プレイヤーの攻撃　{}", attack.round())))
                    .child(txt("プレイヤーの攻撃", 11., t.dim))
                    .child(mono(format!("{}", attack.round()), 22., t.fg)),
            );
        let points = self.calc_slider(
            "calc-points",
            "攻撃のポイント",
            format!("{}", c.points),
            c.points as i32,
            0..=100,
            cx,
            |c, v| c.points = v.clamp(0, 100) as u32,
        );
        let mut foods = row()
            .gap_1()
            .flex_wrap()
            .child(txt("料理", 12., t.dim).w(px(96.)).flex_none())
            .child(
                self.calc_chip("calc-food-none", "なし", c.food.is_none(), cx, |c| {
                    c.food = None
                }),
            );
        for (k, f) in data.foods.iter().enumerate() {
            let on = c.food == Some(k);
            foods = foods.child(
                // The effect shows on hover, as elsewhere.
                self.calc_chip(("calc-food", k), f.name.clone(), on, cx, move |c| {
                    c.food = Some(k)
                })
                .hint(
                    t,
                    format!("攻撃 +{}%　{} 秒", fmt_num(f.attack), fmt_num(f.seconds)),
                )
                .aria_label(tr(format!(
                    "{}　攻撃 +{}%　{} 秒",
                    f.name,
                    fmt_num(f.attack),
                    fmt_num(f.seconds)
                ))),
            );
        }
        let toggles = row()
            .gap_1()
            .flex_wrap()
            .child(txt("当て方", 12., t.dim).w(px(96.)).flex_none())
            .child(self.calc_chip(
                "calc-weak",
                format!("弱点部位に当てる ×{}", fmt_num(data.weak_point())),
                c.weak_point,
                cx,
                |c| c.weak_point = !c.weak_point,
            ));
        let matchup = if w.element.is_some() {
            let mut m = col().gap_2().child(self.calc_target(data, target, cx));
            if target.is_empty() {
                m = m.child(
                    self.calc_matchups(data, c.weapon_matchup, cx, |c, v| c.weapon_matchup = v),
                );
            }
            m
        } else {
            col().child(note(
                "この武器には属性がないため、相手との相性は計算に入れません。",
                t.dim,
            ))
        };
        let hits = f64::from(w.hits.max(1));
        let mut stats = vec![("1 発の火力指数".to_owned(), index(one * hits))];
        if w.hits > 1 {
            stats.push((
                if w.kind == "WeaponBow" {
                    format!("矢 1 本あたり（{} 本）", w.hits)
                } else {
                    format!("1 粒あたり（{} 粒）", w.hits)
                },
                index(one),
            ));
        }
        if let Some(r) = w.rate {
            stats.push(("1 秒あたり（目安）".to_owned(), index(one * r)));
        }
        if w.magazine > 1 {
            stats.push((
                format!("1 マガジン（{} 発）", w.magazine),
                index(one * hits * f64::from(w.magazine)),
            ));
        }
        let mut summary = row().gap_3().flex_wrap().flex_none();
        for (n, (label, v)) in stats.into_iter().enumerate() {
            summary = summary.child(
                col()
                    .id(("calc-stat", n))
                    .p_3()
                    .w(px(150.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .role(Role::Group)
                    .aria_label(tr(format!("{label}　{v}")))
                    .child(txt(label, 11., t.dim))
                    .child(mono(v, 20., t.fg)),
            );
        }
        // Where the game's data cannot give the pace, say the figure
        // is a reference value; without one, say there is none.
        let pace_note = if w.rate.is_none() {
            Some("この武器は連射の目安がないため、1 秒あたりは表示しません。")
        } else if pal_edit::dex::reference::rate_from_site(&w.id) {
            Some(
                "この武器の 1 秒あたりは、ゲームのデータから連射の間隔を求められないため、参考値を使っています。",
            )
        } else {
            None
        };
        // Weapons side by side: the same kind or all, in the chosen order.
        let value = |x: &pal_edit::dex::calc::Weapon| match c.compare_order {
            1 => x.rate.map(|r| shot(x.attack, x.element) * r),
            2 => Some(x.attack),
            _ => Some(shot(x.attack, x.element) * f64::from(x.hits.max(1))),
        };
        let mut same: Vec<_> = data
            .weapons
            .iter()
            .enumerate()
            .filter(|(_, x)| c.compare_all || x.kind == w.kind)
            .filter_map(|(i, x)| Some((i, x, value(x)?)))
            .collect();
        same.sort_by(|a, b| b.2.total_cmp(&a.2));
        let orders: Vec<String> = WEAPON_ORDERS.iter().map(|s| s.to_string()).collect();
        let scopes = vec![kind_label(&w.kind).to_owned(), "すべての武器".to_owned()];
        let compare_tools = col()
            .gap_1()
            .child(self.calc_radio(
                "calc-compare-scope",
                "比べる武器",
                &scopes,
                usize::from(c.compare_all),
                cx,
                |c, k| c.compare_all = k == 1,
            ))
            .child(self.calc_radio(
                "calc-compare-order",
                "並び順",
                &orders,
                c.compare_order,
                cx,
                |c, k| c.compare_order = k,
            ));
        let top = same.first().map_or(1., |s| s.2).max(1e-9);
        let mut list = col().gap_1().flex_none();
        for (n, (i, x, v)) in same.iter().take(40).enumerate() {
            let i = *i;
            let on = i == c.weapon;
            let share = (*v / top).clamp(0., 1.) as f32;
            list = list.child(
                act(("calc-weapon", n), cx, move |e, _| e.dex_calc_pick(i))
                    .role(Role::Button)
                    .aria_label(tr(format!("{}　{}", x.name, index(*v))))
                    .aria_selected(on)
                    .gap_2()
                    .px_2()
                    .h(px(36.))
                    .justify_start()
                    .rounded(px(6.))
                    .bg(rgb(if on { t.soft } else { t.surface }))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(self.dex_art(&dex, Cat::Item, &x.id, 28.))
                    .child(txt(x.name.clone(), 12., t.fg).flex_1().min_w_0().truncate())
                    .child(
                        div()
                            .w(px(140.))
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(t.line))
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(3.))
                                    .bg(rgb(t.fg))
                                    .w(relative(share)),
                            ),
                    )
                    .child(mono(index(*v), 12., t.fg).w(px(56.)).text_right()),
            );
        }
        let formula = format!(
            "火力指数 ＝ 武器の攻撃力 × プレイヤーの攻撃 ÷ 100 × 弱点部位 × 相性。プレイヤーの攻撃 ＝ (100 ＋ ポイント × {}) × (1 ＋ 料理)。1 発は散弾や矢がすべて当たった場合です。1 秒あたり（目安）は、ゲームの武器データとプレイヤーの動作（射撃の間隔・弾数・リロードや溜めの時間）から求めた倍率をかけた値で、近距離ですべて当たる場合です。",
            fmt_num(data.power_per_point())
        );
        col()
            .gap_4()
            .child(head)
            .child(col().gap_1().child(points))
            .child(foods)
            .child(toggles)
            .child(matchup)
            .child(summary)
            .children(pace_note.map(|s| note(s, t.dim)))
            .child(bold("武器の比較", 14., t.fg))
            .child(compare_tools)
            .child(list)
            .child(note(formula, t.dim))
    }
}
