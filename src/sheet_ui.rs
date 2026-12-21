//! The pal in the order of the game's status screen: rank, level, name and
//! elements; partner skill; active and passive skills; trust, HP, fullness
//! and sanity; attack, defense and work speed; work suitability; food.
//! Effects and the make-up of each value are shown on hover, and read by
//! screen readers as the element's name.
use super::*;
use create_ui::ELEMENT_NAMES;
use pal_edit::gate::{StatSheet, Tone};
use skill_ui::{effect_lines, effect_speech, wash, with_alpha};
use slider_ui::SliderSet;
use std::rc::Rc;

/// A hover card with a title, an optional figure, lines of label and value
/// (each good, bad or plain) and effect lines.
#[derive(Clone)]
pub(super) struct InfoTip {
    theme: Palette,
    title: String,
    figure: Option<String>,
    lines: Vec<(String, String, Tone)>,
    effect: Vec<Vec<(String, Tone)>>,
    /// Whether the effect lines are prose whose figures are marked.
    figures: bool,
    /// Short facts under the effect, each with a glyph or picture and its
    /// key words in bold, such as 「ゼノドランのサドル」が必要.
    facts: Vec<Fact>,
    note: Option<String>,
    born: std::time::Instant,
}

impl InfoTip {
    pub(super) fn new(theme: Palette, title: impl Into<String>) -> Self {
        Self {
            theme,
            title: title.into(),
            figure: None,
            lines: vec![],
            effect: vec![],
            figures: false,
            facts: vec![],
            note: None,
            born: std::time::Instant::now(),
        }
    }
    fn figure(mut self, f: impl Into<String>) -> Self {
        self.figure = Some(f.into());
        self
    }
    fn line(mut self, label: impl Into<String>, value: impl Into<String>, tone: Tone) -> Self {
        self.lines.push((label.into(), value.into(), tone));
        self
    }
    fn effect(mut self, effect: Vec<Vec<(String, Tone)>>) -> Self {
        self.effect = effect;
        self
    }
    fn fact(mut self, f: Fact) -> Self {
        self.facts.push(f);
        self
    }
    fn figures(mut self) -> Self {
        self.figures = true;
        self
    }
    fn note(mut self, n: impl Into<String>) -> Self {
        let n = n.into();
        self.note = (!n.is_empty()).then_some(n);
        self
    }
    fn speech(&self) -> String {
        let mut out = vec![self.title.clone()];
        out.extend(self.figure.clone());
        out.extend(self.lines.iter().map(|(l, v, _)| format!("{l} {v}")));
        out.extend(
            self.facts
                .iter()
                .map(|f| format!("{}{}{}", f.lead, f.strong, f.tail)),
        );
        let effect = effect_speech(&self.effect);
        if !effect.is_empty() {
            out.push(effect);
        }
        out.extend(self.note.clone());
        out.join("　")
    }
}

impl Render for InfoTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let dim = glass::dim(t);
        let mut head = row()
            .gap_2()
            .child(bold(self.title.clone(), 13., t.fg).flex_1().min_w_0());
        if let Some(f) = &self.figure {
            head = head.child(mono(f.clone(), 12.5, t.fg).flex_none());
        }
        let mut body = col()
            .font(sans())
            .w(px(300.))
            .gap_1()
            .py(px(10.))
            .px_3()
            .child(head);
        if !self.lines.is_empty() {
            let mut list = col()
                .gap(px(2.))
                .pt_1()
                .border_t_1()
                .border_color(rgb(t.line));
            for (label, value, tone) in &self.lines {
                let ink = match tone {
                    Tone::Plain => t.fg,
                    Tone::Good => t.up,
                    Tone::Bad => t.down,
                };
                list = list.child(
                    row()
                        .gap_2()
                        .child(txt(label.clone(), 12., t.fg).flex_1().min_w_0())
                        .child(
                            mono(value.clone(), 12., ink)
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_none(),
                        ),
                );
            }
            body = body.child(list);
        }
        if self.figures {
            let mut lines = col().gap(px(2.)).min_w_0();
            for line in &self.effect {
                let text: String = line.iter().map(|(s, _)| s.as_str()).collect();
                lines = lines.child(marked_figures(t, &text, 12.));
            }
            body = body.child(lines);
        } else if !self.effect.is_empty() {
            body = body.child(effect_lines(t, &self.effect, 12.));
        }
        if !self.facts.is_empty() {
            let mut list = col()
                .gap(px(4.))
                .pt(px(6.))
                .border_t_1()
                .border_color(rgb(t.line));
            for f in &self.facts {
                let mark = match &f.mark {
                    Some(FactMark::Icon(i)) => Some(i.view(13., t.fg).into_any_element()),
                    Some(FactMark::Pic(p)) => Some(
                        img(p.clone())
                            .size(px(20.))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                    ),
                    None => None,
                };
                list = list.child(
                    row()
                        .gap(px(6.))
                        .items_center()
                        .child(
                            div()
                                .w(px(20.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .children(mark),
                        )
                        .child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .gap_x_1()
                                .when(!f.lead.is_empty(), |d| {
                                    d.child(txt(f.lead.clone(), 12., dim))
                                })
                                .child(bold(f.strong.clone(), 12., t.fg))
                                .when(!f.tail.is_empty(), |d| {
                                    d.child(txt(f.tail.clone(), 12., dim))
                                }),
                        ),
                );
            }
            body = body.child(list);
        }
        if let Some(n) = &self.note {
            body = body.child(note(n.clone(), dim).text_size(px(11.)));
        }
        glass::card(t, None, self.born, window, body)
    }
}

pub(super) trait InfoHint {
    fn info_hint(self, tip: InfoTip) -> Self;
}
impl InfoHint for Stateful<Div> {
    fn info_hint(self, tip: InfoTip) -> Self {
        self.aria_label(tr(tip.speech()))
            .tooltip(move |_, cx| {
                let mut tip = tip.clone();
                tip.born = std::time::Instant::now();
                cx.new(|_| tip).into()
            })
            .tooltip_show_delay(std::time::Duration::from_millis(310))
    }
}

/// What a fact in a hover card is marked with.
#[derive(Clone)]
enum FactMark {
    Icon(Icon),
    Pic(Arc<RenderImage>),
}

/// A short fact in a hover card: `lead`, then `strong` in bold, then
/// `tail`, after its mark.
#[derive(Clone)]
struct Fact {
    mark: Option<FactMark>,
    lead: String,
    strong: String,
    tail: String,
}

/// One pal's share of 手持ちの効果: its face and name, its partner skill
/// and the passives that reach the player or the party.
#[derive(Clone)]
struct PartyGroup {
    face: Option<Arc<RenderImage>>,
    name: String,
    partner: Option<PartyPartner>,
    passives: Vec<PartyPassive>,
}

#[derive(Clone)]
struct PartyPartner {
    badge: Option<Arc<RenderImage>>,
    name: String,
    rank: u8,
    sealed: bool,
    /// The skill's text at its level, a sentence a line.
    lines: Vec<String>,
    /// How many others in the party raise it, for a skill that counts them.
    helpers: Option<usize>,
}

#[derive(Clone)]
struct PartyPassive {
    glyph: Option<Arc<RenderImage>>,
    rule: pal_edit::dex::PartyRule,
}

/// The hover card of 手持ちの効果: a block a pal, its face and name over
/// its partner skill (badge, name, level, its text with the figures
/// marked) and its passives (rank glyph, name, then each effect as whom
/// it reaches, what and by how much, coloured for better or worse, and
/// when it works).
#[derive(Clone)]
struct PartyTip {
    theme: Palette,
    groups: Vec<PartyGroup>,
    born: std::time::Instant,
}

impl PartyTip {
    fn speech(&self) -> String {
        let mut out = vec!["手持ちの効果".to_owned()];
        for g in &self.groups {
            out.push(g.name.clone());
            if let Some(p) = &g.partner {
                if p.sealed {
                    out.push(format!("パートナースキル {} オフ", p.name));
                } else {
                    out.push(format!("パートナースキル {} Lv.{}", p.name, p.rank));
                    out.extend(p.lines.iter().cloned());
                }
                if let Some(n) = p.helpers {
                    out.push(format!("条件に合う手持ち {n} 体"));
                }
            }
            for x in &g.passives {
                out.push(format!(
                    "{}　{}（{}）",
                    x.rule.name,
                    x.rule.effect(),
                    x.rule.when.join("・")
                ));
            }
        }
        out.join("　")
    }
}

/// `text` with its figures (30%, +2, 1〜5) marked in bold on a soft wash.
fn marked_figures(t: Palette, text: &str, size: f32) -> Div {
    let mut marks = vec![];
    let mut start: Option<usize> = None;
    let figure = |c: char| c.is_ascii_digit() || matches!(c, '%' | '.' | '〜' | '+' | '×');
    let mut iter = text.char_indices().peekable();
    while let Some((at, c)) = iter.next() {
        let next = iter.peek().map(|&(_, n)| n);
        let digit_ahead = next.is_some_and(|n| n.is_ascii_digit());
        let starts = c.is_ascii_digit() || (matches!(c, '+' | '×') && digit_ahead);
        match start {
            None if starts => start = Some(at),
            Some(s) if !figure(c) => {
                marks.push(s..at);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        marks.push(s..text.len());
    }
    let style = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        background_color: Some(with_alpha(t.blue, 0.14).into()),
        ..Default::default()
    };
    div()
        .text_size(px(size))
        .line_height(px(size * 1.5))
        .text_color(rgb(t.fg))
        .child(
            StyledText::new(text.to_owned()).with_highlights(marks.into_iter().map(|r| (r, style))),
        )
}

/// A small framed label, such as whom an effect reaches.
fn tip_chip(t: Palette, text: &str, ink: u32) -> Div {
    row()
        .flex_none()
        .h(px(18.))
        .px(px(6.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(t.line))
        .bg(rgb(t.surface))
        .child(txt(text.to_owned(), 11., ink))
}

impl Render for PartyTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let dim = glass::dim(t);
        let count: usize = self
            .groups
            .iter()
            .map(|g| g.passives.len() + usize::from(g.partner.is_some()))
            .sum();
        // Up to three columns, each pal laid in the shortest so far, so a
        // full party stays within the window.
        let columns = self.groups.len().clamp(1, 3);
        const COLUMN: f32 = 300.;
        let mut body = col()
            .font(sans())
            .w(px(COLUMN * columns as f32
                + 16. * (columns as f32 - 1.)
                + 24.))
            .py(px(10.))
            .px_3()
            .child(
                row()
                    .gap_2()
                    .pb(px(6.))
                    .child(bold("手持ちの効果".to_owned(), 13., t.fg).flex_1())
                    .child(mono(format!("{count} 件"), 12., dim)),
            );
        let mut stacks: Vec<(f32, Div)> = (0..columns).map(|_| (0., col().w(px(COLUMN)))).collect();
        for g in &self.groups {
            // About how tall the block is, to pick its column.
            let tall = 40.
                + g.partner.as_ref().map_or(0., |p| {
                    24. + p
                        .lines
                        .iter()
                        .map(|l| 18. * (l.chars().count() as f32 / 22.).ceil())
                        .sum::<f32>()
                        + if p.helpers.is_some() { 20. } else { 0. }
                })
                + g.passives
                    .iter()
                    .map(|x| 24. + 22. * x.rule.effects.len() as f32)
                    .sum::<f32>();
            let mut block = col()
                .w(px(COLUMN))
                .gap(px(6.))
                .py(px(8.))
                .border_t_1()
                .border_color(rgb(t.line));
            // The pal: its face and name.
            block = block.child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .size(px(26.))
                            .flex_none()
                            .rounded_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(rgb(t.ring))
                            .bg(rgb(t.avatar))
                            .when_some(g.face.clone(), |d, f| {
                                d.child(img(f).size_full().object_fit(ObjectFit::Cover))
                            }),
                    )
                    .child(bold(g.name.clone(), 13., t.fg).truncate()),
            );
            let mut items = col().gap(px(6.)).pl(px(34.));
            if let Some(p) = &g.partner {
                let ink = if p.sealed { dim } else { t.fg };
                let mut part = col().gap(px(2.)).child(
                    row()
                        .gap(px(6.))
                        .when_some(p.badge.clone(), |d, b| {
                            d.child(img(b).size(px(18.)).flex_none())
                        })
                        .child(
                            bold(p.name.clone(), 12.5, ink)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(tip_chip(
                            t,
                            &if p.sealed {
                                "オフ".to_owned()
                            } else {
                                format!("Lv.{}", p.rank)
                            },
                            ink,
                        )),
                );
                if !p.sealed {
                    for l in &p.lines {
                        part = part.child(marked_figures(t, l, 12.));
                    }
                }
                if let Some(n) = p.helpers {
                    part = part.child(
                        row()
                            .gap_1()
                            .pt(px(2.))
                            .child(Icon::Account.view(12., dim))
                            .child(txt("条件に合う手持ち".to_owned(), 11.5, dim))
                            .child(
                                mono(format!("{n} 体"), 11.5, if n > 0 { t.up } else { dim })
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    );
                }
                items = items.child(part);
            }
            for x in &g.passives {
                let mut part = col().gap(px(3.)).child(
                    row()
                        .gap(px(6.))
                        .when_some(x.glyph.clone(), |d, b| {
                            d.child(img(b).size(px(16.)).flex_none())
                        })
                        .child(
                            bold(x.rule.name.clone(), 12.5, t.fg)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(Icon::Recent.view(11., dim))
                        .child(txt(x.rule.when.join("・"), 11., dim).flex_none()),
                );
                for e in &x.rule.effects {
                    let amount = e.amount();
                    let ink = if e.helps() { t.up } else { t.down };
                    part = part.child(
                        row()
                            .gap(px(6.))
                            .child(tip_chip(t, &e.who, dim))
                            .child(txt(e.what.clone(), 12., t.fg).flex_1().min_w_0())
                            .when(!amount.is_empty(), |d| {
                                d.child(
                                    mono(amount, 12., ink)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .flex_none(),
                                )
                            }),
                    );
                }
                items = items.child(part);
            }
            let at = (0..stacks.len())
                .min_by(|&a, &b| stacks[a].0.total_cmp(&stacks[b].0))
                .unwrap_or(0);
            let (h, stack) = std::mem::replace(&mut stacks[at], (0., col()));
            stacks[at] = (h + tall, stack.child(block.child(items)));
        }
        body = body.child(
            row()
                .items_start()
                .gap_4()
                .children(stacks.into_iter().map(|(_, s)| s)),
        );
        body = body.child(
            note(
                "プレイヤーや手持ちに効くパッシブと、各パルのパートナースキルです".to_owned(),
                dim,
            )
            .pt_1()
            .text_size(px(11.)),
        );
        glass::card(t, None, self.born, window, body)
    }
}

fn signed(n: i64) -> String {
    if n >= 0 {
        format!("+{n}")
    } else {
        format!("−{}", -n)
    }
}
fn tone(n: f64) -> Tone {
    if n > 0. {
        Tone::Good
    } else if n < 0. {
        Tone::Bad
    } else {
        Tone::Plain
    }
}

/// The section title the game draws over each block.
fn heading(t: Palette, title: &str) -> Div {
    row()
        .flex_none()
        .pt_2()
        .gap_2()
        .child(bold(title.to_owned(), 13., t.fg).flex_none())
        .child(div().flex_1().h(px(1.)).bg(rgb(t.line)))
}

/// A bar in the game's colour: `k` from 0 to 1.
fn bar(t: Palette, k: f32, color: u32) -> Div {
    div()
        .flex_1()
        .h(px(8.))
        .rounded(px(4.))
        .bg(rgb(t.line))
        .child(
            div()
                .h_full()
                .rounded(px(4.))
                .bg(rgb(color))
                .w(relative(k.clamp(0., 1.))),
        )
}

impl Editor {
    /// Rank stars, Pal Souls, level, name, sex, the experience to the next
    /// level and the elements, beside the portrait.
    pub(super) fn sheet_header(&self, s: &Session, editable: bool, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let p = s.pal();
        let st = s.current();
        let a = &st.training;
        let g = self.game.as_ref();
        // Stars and Pal Souls, as the game's top line.
        let rank = a.rank.saturating_sub(1);
        let mut stars = row().flex_none();
        if rank <= 4
            && self.skill_images.has(PalIcon::RankStar(false))
            && self.skill_images.has(PalIcon::RankStar(true))
        {
            // At the row's icon size, like the soul and sex marks beside
            // them, a little apart as the game spaces them.
            stars = stars.gap(px(2.));
            for index in 0..4 {
                if let Some(star) = self.mark_pic(PalIcon::RankStar(index < rank), 16.) {
                    let shine = (index < rank)
                        .then(|| {
                            let id = format!("star-shine-{}-{rank}-{index}", p.selection_id());
                            self.star_shine(id.into(), usize::from(index), 16.)
                        })
                        .flatten();
                    stars = stars.child(
                        div()
                            .relative()
                            .flex_none()
                            .size(px(16.))
                            .child(star)
                            .when_some(shine, |d, s| d.child(s)),
                    );
                }
            }
        } else {
            stars = stars.child(txt(format!("★{rank}"), 12., t.dim));
        }
        let souls = a.souls.map(|n| u16::from(n) * 3);
        let soul_text = if souls.iter().all(|v| *v == souls[0]) {
            format!("+{}", souls[0])
        } else {
            format!(
                "+{}〜{}",
                souls.iter().min().unwrap_or(&0),
                souls.iter().max().unwrap_or(&0)
            )
        };
        let soul_speech = format!(
            "パルソウル強化　最大HP +{}%　攻撃 +{}%　防御 +{}%　作業速度 +{}%",
            souls[0], souls[1], souls[2], souls[3]
        );
        let top = row()
            .gap_2()
            .flex_none()
            .child(stars.id("sheet-rank").hint(t, format!("濃縮　★{rank}")))
            .child(
                row()
                    .id("sheet-souls")
                    .gap_1()
                    .when_some(self.pal_glyph(PalIcon::Soul, 16.), |d, g| d.child(g))
                    .child(bold(soul_text, 13., t.fg))
                    .hint(t, soul_speech),
            );
        // LEVEL box, name and sex.
        let level = st.level.unwrap_or(1);
        let level_box = col()
            .flex_none()
            .w(px(50.))
            .items_center()
            .child(txt("LEVEL", 9., t.dim))
            .child(bold(level.to_string(), 24., t.fg).line_height(px(26.)));
        let gender = match a.gender.as_str() {
            MALE => Some(PalIcon::Male),
            FEMALE => Some(PalIcon::Female),
            _ => None,
        };
        let gender_label = gender_name(&a.gender);
        let sex = gender
            .and_then(|key| self.pal_glyph(key, 16.))
            .unwrap_or_else(|| txt(gender_label, 12., t.dim));
        // Beside the portrait, in about its height: rank and souls with the
        // sex; the level with the name and species; elements with NEXT.
        // Expedition and gene copy are the portrait's corner marks.
        let top = top
            .child(gap())
            .child(sex.id("sheet-gender").hint(t, gender_label));
        // The conditions, as the game's tags: a line of their own under
        // the portrait, wrapping, so long names never run past the pane.
        let tags = self.state_tags(&s.current().training);
        let mut species = row()
            .gap_1()
            .min_w_0()
            .child(mono(p.id.clone(), 10.5, t.dim).min_w_0().truncate());
        // What the species is, as links: the guide, the pairs that breed
        // it, and a merchant's stock. Read about it, not change this pal.
        if let Some(game) = g {
            let id = p.id.clone();
            species = species.child(
                t.mini(
                    "pal-dex",
                    Icon::Paldex,
                    "種族を図鑑で見る（作業適性・配合・ドロップ）",
                    t.dim,
                    cx,
                    move |e, cx| e.open_dex_at(Some((pal_edit::dex::Cat::Pal, id.clone())), cx),
                )
                .size(px(20.)),
            );
            if game.has_parents(p) {
                let id = p.id.clone();
                species = species.child(
                    t.mini(
                        "parents-selected",
                        Icon::Egg,
                        "配合の親候補",
                        t.dim,
                        cx,
                        move |e, cx| e.open_parents(id.clone(), cx),
                    )
                    .size(px(20.)),
                );
            }
            if let Some(stock) = game.assets.shop(&p.id, p.npc.as_deref()).ok().flatten() {
                let i = s.selected;
                species = species.child(
                    t.mini(
                        "pal-shop",
                        Icon::Card,
                        format!("販売候補　{} 件", stock.products.len()),
                        t.dim,
                        cx,
                        move |e, cx| e.open_shops(Some(i), cx),
                    )
                    .size(px(20.)),
                );
            }
        }
        // A nickname follows the species name on its line, as the game's
        // status screen puts them together.
        let mut title = row().gap_2().min_w_0().items_baseline().child(
            bold(s.labels[s.selected].clone(), 19., t.fg)
                .line_height(px(23.))
                .min_w_0()
                .truncate(),
        );
        if !a.nickname.is_empty() {
            title = title.child(txt(a.nickname.clone(), 13., t.fg).min_w_0().truncate());
        }
        let mut names = col().flex_1().min_w_0().child(title);
        names = names.child(species);
        let name_row = row().gap_2().flex_none().child(level_box).child(names);
        // Experience to the next level, as the game's NEXT.
        let exp = st.exp.unwrap_or(0);
        let next = g
            .and_then(|g| g.learn.exp.get(&(level + 1)).copied())
            .filter(|_| level < 80);
        let next_text =
            next.map_or_else(|| "最大レベル".to_owned(), |n| (n - exp).max(0).to_string());
        let next_row = row()
            .id("sheet-next")
            .gap_1()
            .flex_none()
            .child(txt("NEXT", 10.5, t.dim))
            .child(mono(next_text.clone(), 12., t.fg))
            .hint(t, format!("次のレベルまで {next_text}　累積経験値 {exp}"));
        // Elements, in the game's order and colours, then NEXT.
        let mut elements = row().gap_1().flex_wrap().min_w_0();
        if let Some(gr) = g.and_then(|g| g.growth(p)) {
            for &e in gr.elements.iter().filter(|&&e| e != 0) {
                let accent = g
                    .and_then(|g| g.element_art(e))
                    .map_or(t.soft, |a| a.accent);
                elements = elements.child(
                    row()
                        .gap_1()
                        .pl_1()
                        .pr_2()
                        .h(px(22.))
                        .rounded(px(5.))
                        .bg(rgb(wash(t.surface, accent)))
                        .when_some(self.element_pic(e, ELEMENT_INLINE), |d, g| d.child(g))
                        .child(bold(ELEMENT_NAMES[usize::from(e)], 12., t.fg)),
                );
            }
        }
        let info = col()
            .gap_1()
            .flex_1()
            .min_w_0()
            .child(top)
            .child(name_row)
            // Element names and the figure differ in length by language:
            // when both do not fit, NEXT moves to its own line, still at
            // the right, instead of running past the pane.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x_2()
                    .gap_y_1()
                    .min_w_0()
                    .child(elements)
                    .child(next_row.ml_auto()),
            );
        let mut head = col().gap_2().flex_none().child(
            row()
                .gap_3()
                .flex_none()
                .items_start()
                .child(self.icon(s, s.selected, 94.))
                .child(info),
        );
        if !tags.is_empty() {
            head = head.child(row().flex_wrap().gap_1().children(tags));
        }
        if editable && g.is_some() {
            let set: SliderSet = Rc::new(|e: &mut Editor, v: i32| e.set_level(v as u8));
            head = head.child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(txt("レベル", 12., t.dim).min_w(px(48.)).flex_none())
                    .child(
                        self.slider(
                            "level-slider",
                            format!("レベル　現在 {level}"),
                            i32::from(level),
                            1..=80,
                            t.fg,
                            true,
                            cx,
                            set,
                        )
                        .flex_1(),
                    )
                    .child(self.step_pair(
                        "level",
                        level.into(),
                        1..=80,
                        "レベル",
                        cx,
                        |e, v| e.set_level(v as u8),
                    )),
            );
        }
        // A partner above its trainer's level + 3 fights at that level
        // (CalcCorrectedLevel 0x142F032D0); the game warns in red.
        let sync = pal_edit::assets::baseline_int("OtomoLevelSyncAddMaxLevel") as u8;
        if let Some(pl) = s
            .pal()
            .player
            .and_then(|i| s.world.player_levels.get(i).copied())
            && pl > 0
            && level > pl.saturating_add(sync)
        {
            let cap = pl.saturating_add(sync);
            head = head.child(
                row()
                    .id("level-sync")
                    .gap_1()
                    .flex_none()
                    .child(Icon::Warning.view(13., t.down))
                    .child(
                        txt(
                            format!("連れ歩くと Lv.{cap} として戦います（プレイヤー Lv.{pl} + {sync}）"),
                            12.,
                            t.down,
                        )
                        .min_w_0(),
                    )
                    .aria_label(tr(format!(
                        "連れ歩くと Lv.{cap} として戦います。攻撃と防御が下がります。プレイヤーは Lv.{pl}"
                    ))),
            );
        }
        head
    }

    /// − and + buttons for a value also set by a slider.
    pub(super) fn step_pair(
        &self,
        key: &'static str,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        name: &str,
        cx: &mut Context<Self>,
        set: fn(&mut Editor, i32),
    ) -> Div {
        let t = self.colors;
        let mut out = row().gap(px(2.)).flex_none();
        for (j, (delta, label, word)) in [(-1, "−", "1 下げる"), (1, "+", "1 上げる")]
            .into_iter()
            .enumerate()
        {
            let next = (value + delta).clamp(*range.start(), *range.end());
            out = out.child(
                act((key, j), cx, move |e, _| {
                    if next != value {
                        set(e, next)
                    }
                })
                .aria_label(tr(format!("{name}を{word}　現在 {value}")))
                .size(px(24.))
                .border_1()
                .border_color(rgb(t.line))
                .hover(move |d| d.bg(rgb(t.soft)))
                .when(next == value, |d| d.opacity(0.4))
                .child(txt(label, 14., t.fg)),
            );
        }
        out.child(mono(value.to_string(), 12.5, t.fg).w(px(26.)).text_right())
    }

    /// Set the level, its experience, and the moves learnt on the way up.
    pub(super) fn set_level(&mut self, next: u8) {
        let Some(s) = self.data.as_ref() else {
            return;
        };
        let Some(g) = self.game.as_ref() else {
            return;
        };
        let mut st = s.current().clone();
        let from = st.level.unwrap_or(1);
        let next = next.clamp(1, 80);
        if st.level == Some(next) {
            return;
        }
        st.level = Some(next);
        st.exp = g.learn.exp.get(&next).copied();
        g.learn_up(s.pal(), &mut st, from, next);
        self.change(st);
    }

    fn set_talent(&mut self, i: usize, v: i32) {
        let Some(s) = self.data.as_ref() else {
            return;
        };
        let mut st = s.current().clone();
        let v = v.clamp(0, 100) as u8;
        if st.iv[i] == Some(v) {
            return;
        }
        st.iv[i] = Some(v);
        self.change(st);
    }

    /// The partner skill's name and level; its effect on hover.
    pub(super) fn partner_skill(&self, s: &Session) -> Option<Div> {
        let t = self.colors;
        let p = s.pal();
        let Some(dex) = self.dex.as_ref() else {
            // The guide is still being prepared: keep the section's room,
            // so the rows below do not move under a click once it is.
            self.game.as_ref()?;
            return Some(
                col()
                    .gap_1()
                    .flex_none()
                    .child(heading(t, "パートナースキル"))
                    .child(
                        row()
                            .h(px(30.))
                            .px_2()
                            .rounded(px(5.))
                            .bg(rgb(wash(t.surface, t.fg)))
                            .child(txt("読み込み中…", 12., t.dim)),
                    ),
            );
        };
        let (cat, i) = dex.resolve(pal_edit::dex::Cat::Pal, &p.id)?;
        let entry = dex.entries.get(&cat)?.get(i)?;
        let section = entry
            .sections
            .iter()
            .find(|x| x.title == "パートナースキル")?;
        let value = |label: &str| {
            section
                .lines
                .iter()
                .find(|l| l.label == label)
                .map(|l| l.value.clone())
        };
        let name = value("名称")?;
        let level = s.current().training.rank.clamp(1, 5);
        let mut tip = InfoTip::new(t, name.clone()).figure(format!("Lv.{level}"));
        let at_level = entry
            .partner_ranks
            .get(usize::from(level) - 1)
            .filter(|s| !s.is_empty())
            .cloned();
        let lines: Vec<Vec<(String, Tone)>> = at_level
            .or_else(|| value("効果"))
            .map(|e| {
                e.lines()
                    .map(|l| vec![(l.to_owned(), Tone::Plain)])
                    .collect()
            })
            .unwrap_or_default();
        if !lines.is_empty() {
            tip = tip.effect(lines).figures();
        }
        // The marks, what it needs and whom it waits for, each a line with
        // its glyph or picture and the key words in bold.
        for l in &section.lines {
            match &l.vis {
                Some(pal_edit::dex::Visual::Traits(marks)) => {
                    for m in marks {
                        tip = tip.fact(Fact {
                            mark: Some(FactMark::Icon(super::dex_ui::trait_icon(*m))),
                            lead: String::new(),
                            strong: m.words().to_owned(),
                            tail: String::new(),
                        });
                    }
                }
                Some(pal_edit::dex::Visual::Set(items)) if l.label == "必要なもの" => {
                    for i in items {
                        tip = tip.fact(Fact {
                            mark: self
                                .dex_pic(&Self::dex_key(dex, pal_edit::dex::Cat::Item, &i.id))
                                .map(FactMark::Pic),
                            lead: "必要なもの".to_owned(),
                            strong: i.name.clone(),
                            tail: String::new(),
                        });
                    }
                }
                Some(pal_edit::dex::Visual::Waits { pals, elements }) => {
                    let names: Vec<String> = pals
                        .iter()
                        .map(|p| p.name.clone())
                        .chain(elements.iter().map(|(_, e)| format!("{e}のパル")))
                        .collect();
                    tip = tip.fact(Fact {
                        mark: Some(FactMark::Icon(Icon::Account)),
                        lead: "手持ちにいると効果が上がる".to_owned(),
                        strong: names.join("・"),
                        tail: String::new(),
                    });
                }
                _ => {}
            }
        }
        let sealed = s.current().training.sealed;
        tip = tip.note(if sealed {
            "オフにしてあり、効果は出ません。状態の「パートナースキル」で戻せます"
        } else {
            "レベルは濃縮ランクに連動します"
        });
        Some(
            col()
                .gap_1()
                .flex_none()
                .child(heading(t, "パートナースキル"))
                .child(
                    row()
                        .id("partner-skill")
                        .gap_2()
                        .h(px(30.))
                        .px_2()
                        .rounded(px(5.))
                        .bg(rgb(wash(t.surface, t.fg)))
                        .when_some(self.partner_badge(&p.id), |d, badge| {
                            d.child(img(badge).size(px(24.)).flex_none())
                        })
                        .child(
                            bold(name, 13., if sealed { t.dim } else { t.fg })
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .when(sealed, |d| {
                            d.child(
                                div()
                                    .px_1()
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(rgb(t.border))
                                    .child(txt("オフ", 11.5, t.dim)),
                            )
                        })
                        .child(txt(format!("Lv.{level}"), 12.5, t.fg))
                        .info_hint(tip),
                ),
        )
    }

    /// One line for the party pane: how many effects the party gives the
    /// player and itself, each listed on hover with the Pal it comes from
    /// and when it applies, then the partner skills and what raises them.
    pub(super) fn party_effects(&self, s: &Session, party: &[usize]) -> Option<Stateful<Div>> {
        let t = self.colors;
        let dex = self.dex.as_ref()?;
        let kind = |id: &str| dex.kinds.get(&id.to_ascii_lowercase());
        let mut groups = vec![];
        for &i in party {
            let p = &s.world.pals[i];
            let st = s.stats(i);
            let passives: Vec<PartyPassive> = st
                .passives
                .iter()
                .filter_map(|id| {
                    let r = dex.party_rules.get(&id.to_ascii_lowercase())?;
                    Some(PartyPassive {
                        glyph: self.skill_glyph(id, true, 16.),
                        rule: r.clone(),
                    })
                })
                .collect();
            let entry = dex
                .resolve(pal_edit::dex::Cat::Pal, &p.id)
                .and_then(|(cat, at)| dex.entries.get(&cat)?.get(at));
            let partner = entry.and_then(|entry| {
                let name = entry
                    .sections
                    .iter()
                    .find(|x| x.title == "パートナースキル")?
                    .lines
                    .iter()
                    .find(|l| l.label == "名称")?
                    .value
                    .clone();
                let rank = st.training.rank.clamp(1, 5);
                let lines = entry
                    .partner_ranks
                    .get(usize::from(rank) - 1)
                    .map(|e| e.lines().map(str::to_owned).collect())
                    .unwrap_or_default();
                let waits = dex
                    .partner_waits
                    .get(&p.id.to_ascii_lowercase())
                    .or_else(|| {
                        dex.partner_waits
                            .get(&format!("boss_{}", p.id.to_ascii_lowercase()))
                    });
                let helpers = waits.map(|(tribes, elements)| {
                    party
                        .iter()
                        .filter(|&&j| j != i)
                        .filter(|&&j| {
                            kind(&s.world.pals[j].id).is_some_and(|(tribe, els)| {
                                tribes.contains(tribe) || els.iter().any(|e| elements.contains(e))
                            })
                        })
                        .count()
                });
                Some(PartyPartner {
                    badge: self.partner_badge(&p.id),
                    name,
                    rank,
                    sealed: st.training.sealed,
                    lines,
                    helpers,
                })
            });
            if partner.is_none() && passives.is_empty() {
                continue;
            }
            let face = self
                .dex_pic(&Self::dex_key(dex, pal_edit::dex::Cat::Pal, &p.id))
                .map(|pic| self.fitted(&pic, 26.));
            groups.push(PartyGroup {
                face,
                name: s.labels[i].clone(),
                partner,
                passives,
            });
        }
        if groups.is_empty() {
            return None;
        }
        let count: usize = groups
            .iter()
            .map(|g| g.passives.len() + usize::from(g.partner.is_some()))
            .sum();
        let tip = PartyTip {
            theme: t,
            groups,
            born: std::time::Instant::now(),
        };
        Some(
            row()
                .id("party-effects")
                .gap_2()
                .h(px(30.))
                .px_2()
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(t.border))
                .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                .child(Icon::InfoCircle.view(14., t.dim))
                .child(
                    txt("手持ちの効果", 12.5, t.fg)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(mono(format!("{count} 件"), 12., t.dim))
                .aria_label(tr(tip.speech()))
                .tooltip(move |_, cx| {
                    let mut tip = tip.clone();
                    tip.born = std::time::Instant::now();
                    cx.new(|_| tip).into()
                })
                .tooltip_show_delay(std::time::Duration::from_millis(310)),
        )
    }

    /// Trust, HP, fullness and sanity, as the game's bars.
    pub(super) fn vitals(&self, s: &Session, sheet: Option<&[StatSheet; 4]>) -> Div {
        let t = self.colors;
        let p = s.pal();
        let st = s.current();
        let light = t.surface > 0x808080;
        let pick = |l: u32, d: u32| if light { l } else { d };
        let mut rows: Vec<Stateful<Div>> = vec![];
        let Some(g) = self.game.as_ref() else {
            return col();
        };
        let (rank, k) = g.trust_progress(st.training.friendship);
        let line = |id: &'static str,
                    icon: Option<AnyElement>,
                    label: &str,
                    k: f32,
                    color: u32,
                    value: String,
                    speech: String| {
            row()
                .id(id)
                .gap_2()
                .h(px(20.))
                .child(
                    row()
                        .w(px(84.))
                        .gap_1()
                        .flex_none()
                        .overflow_hidden()
                        .when_some(icon, |d, g| d.child(g))
                        .child(txt(label.to_owned(), 12., t.fg).min_w_0().truncate()),
                )
                .child(bar(t, k, color))
                .child(mono(value, 12., t.fg).w(px(92.)).text_right())
                .role(Role::Meter)
                .aria_label(tr(speech))
        };
        rows.push(line(
            "vital-trust",
            self.pal_glyph(PalIcon::Friendship, 16.)
                .map(IntoElement::into_any_element),
            "信頼度",
            if rank >= 10 { 1. } else { k },
            pick(0xd24f6e, 0xf07d97),
            format!("Lv.{rank}"),
            format!("信頼度 Lv.{rank}　{} pt", st.training.friendship),
        ));
        let max = sheet.map(|x| x[0].total);
        if let (Some(hp), Some(max)) = (p.vitals.hp, max) {
            // HP keeps a fraction; the game shows the current value cut and
            // the maximum rounded. An edit that lowers the maximum also lowers
            // the saved value when it is written.
            let now = if *st != p.stats {
                (hp / 1000).min(max)
            } else {
                hp / 1000
            };
            rows.push(line(
                "vital-hp",
                Some(
                    Icon::StatHp
                        .view(16., pick(0x2e9e57, 0x4fd27e))
                        .into_any_element(),
                ),
                "HP",
                now as f32 / max.max(1) as f32,
                pick(0x2e9e57, 0x4fd27e),
                format!("{now} / {max}"),
                format!("HP {now} / {max}（保存時点）"),
            ));
        }
        let (food_max, _) = g.food(p);
        if let (Some(now), Some(max)) = (p.vitals.stomach, food_max) {
            rows.push(line(
                "vital-food",
                Some(
                    Icon::StatFood
                        .view(16., pick(0xc8641a, 0xf29a4a))
                        .into_any_element(),
                ),
                "満腹度",
                now as f32 / max.max(1) as f32,
                pick(0xc8641a, 0xf29a4a),
                format!("{now} / {max}"),
                format!("満腹度 {now} / {max}（保存時点）"),
            ));
        }
        if let Some(san) = p.vitals.sanity {
            rows.push(line(
                "vital-san",
                Some(
                    Icon::StatSanity
                        .view(16., pick(0x5a6b85, 0x9fb2cf))
                        .into_any_element(),
                ),
                "SAN",
                san as f32 / 100.,
                pick(0x5a6b85, 0x9fb2cf),
                format!("{san} / 100"),
                format!("SAN値 {san} / 100（保存時点）"),
            ));
        }
        col().gap(px(6.)).flex_none().children(rows)
    }

    /// Attack, defense and work speed (and HP), each with its make-up on
    /// hover, and the talent sliders when the pal can be edited.
    pub(super) fn stat_rows(
        &self,
        s: &Session,
        sheet: Option<&[StatSheet; 4]>,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let st = s.current();
        let mut out = col().gap_1().flex_none().child(heading(t, "ステータス"));
        let Some(sheet) = sheet else {
            return out.child(note("本体のデータからステータスを計算できません", t.dim));
        };
        // Attack and defense, then HP and work speed.
        for i in [1usize, 2, 0, 3] {
            let x = &sheet[i];
            let up = x.total > x.base;
            let mut tip = InfoTip::new(t, x.name).figure(if x.base == x.total {
                x.total.to_string()
            } else {
                format!("基礎 {}　補正後 {}", x.base, x.total)
            });
            for part in &x.parts {
                let value = match part.percent {
                    Some(pct) => format!(
                        "{}{}%　{}",
                        if pct >= 0. { "+" } else { "−" },
                        pal_edit::dex::fmt_num(f64::from(pct.abs())),
                        signed(part.change)
                    ),
                    None => signed(part.change),
                };
                let first = std::ptr::eq(part, &x.parts[0]);
                tip = tip.line(
                    part.label.clone(),
                    if first {
                        part.change.to_string()
                    } else {
                        value
                    },
                    if first {
                        Tone::Plain
                    } else {
                        tone(part.change as f64)
                    },
                );
            }
            tip = tip.note("食事の効果は一時的でセーブにないため含みません。");
            let r = row()
                .id(("stat", i))
                .gap_2()
                .h(px(26.))
                .px_2()
                .rounded(px(5.))
                .bg(rgb(wash(t.surface, t.fg)))
                .child(
                    [
                        Icon::StatHp,
                        Icon::StatAttack,
                        Icon::StatDefense,
                        Icon::StatWork,
                    ][i]
                        .view(16., t.dim),
                )
                .child(txt(x.name, 13., t.fg).flex_1())
                .child(bold(x.total.to_string(), 15., t.fg))
                .child(
                    div()
                        .w(px(12.))
                        .when(up, |d| d.child(Icon::ArrowUp.view(12., t.up)))
                        .when(x.total < x.base, |d| {
                            d.child(Icon::ArrowDown.view(12., t.down))
                        }),
                )
                .info_hint(tip);
            let mut block = col().gap(px(2.)).flex_none().child(r);
            if i < 3 {
                let iv = st.iv[i];
                let talent = ["HP", "攻撃", "防御"][i];
                if editable {
                    let set: SliderSet = match i {
                        0 => Rc::new(|e: &mut Editor, v| e.set_talent(0, v)),
                        1 => Rc::new(|e: &mut Editor, v| e.set_talent(1, v)),
                        _ => Rc::new(|e: &mut Editor, v| e.set_talent(2, v)),
                    };
                    let step: fn(&mut Editor, i32) = match i {
                        0 => |e, v| e.set_talent(0, v),
                        1 => |e, v| e.set_talent(1, v),
                        _ => |e, v| e.set_talent(2, v),
                    };
                    block = block.child(
                        row()
                            .gap_2()
                            .pl_2()
                            .child(txt("個体値", 11.5, t.dim).w(px(40.)))
                            .child(
                                self.slider(
                                    ("talent-slider", i),
                                    format!(
                                        "{talent}の個体値　現在 {}　評価 {}",
                                        value(iv),
                                        talent_grade(iv.unwrap_or(0))
                                    ),
                                    i32::from(iv.unwrap_or(0)),
                                    0..=100,
                                    t.dim,
                                    true,
                                    cx,
                                    set,
                                )
                                .flex_1(),
                            )
                            .child(self.step_pair(
                                ["talent-hp", "talent-attack", "talent-defense"][i],
                                i32::from(iv.unwrap_or(0)),
                                0..=100,
                                &format!("{talent}の個体値"),
                                cx,
                                step,
                            ))
                            .child(grade_cell(t, iv)),
                    );
                } else {
                    block = block.child(
                        row()
                            .pl_2()
                            .gap_2()
                            .child(txt("個体値", 11.5, t.dim).w(px(40.)))
                            .child(bar(t, f32::from(iv.unwrap_or(0)) / 100., t.dim))
                            .child(mono(value(iv), 11.5, t.dim).w(px(26.)).text_right())
                            .child(grade_cell(t, iv)),
                    );
                }
            }
            out = out.child(block);
        }
        out
    }

    /// All kinds of work in two columns, as the game lists them: the
    /// pal's own in full, the others faint.
    pub(super) fn work_grid(&self, s: &Session, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.colors;
        let g = self.game.as_ref()?;
        let p = s.pal();
        let a = &s.current().training;
        let spec = g.growth(p)?;
        let floor = spec.minimum(a.rank);
        let added = g.passive_work(p, &s.current().passives);
        let top = pal_edit::assets::baseline_int("WorkSuitabilityMaxRank") as i32;
        let rate = g.work_rate(s.current());
        let ranks = &g.settings.work;
        let mut grid = div().flex().flex_wrap().gap_y(px(2.)).w_full();
        for (i, label) in WORK_LABELS.iter().enumerate() {
            let own = (i32::from(floor[i]) + a.work[i]).clamp(0, top);
            let level = (own + added[i]).clamp(0, top);
            let up = level - own;
            let on = level > 0;
            // The game marks a rank its passives raise with a blue arrow
            // and a short yellow line under the level (WBP_MainMenu_Pal_WorkIcon).
            let lv = col()
                .items_center()
                .gap(px(1.))
                .pr_2()
                .child(
                    row()
                        .gap(px(2.))
                        .when(up > 0, |d| d.child(Icon::RankUp.view(11., RANK_UP_ARROW)))
                        .child(bold(format!("Lv.{level}"), 12., t.fg)),
                )
                .when(up > 0, |d| {
                    d.child(div().w(px(24.)).h(px(2.)).bg(rgb(RANK_UP_LINE)))
                });
            grid = grid.child(
                row()
                    .id(("work-cell", i))
                    .w(relative(0.5))
                    .h(px(24.))
                    .gap_1()
                    .px_1()
                    .when(!on, |d| d.opacity(0.4))
                    .when_some(self.pal_glyph(PalIcon::Work(i), 16.), |d, g| d.child(g))
                    .child(txt(*label, 12., t.fg).flex_1().min_w_0().truncate())
                    .when(on, |d| d.child(lv))
                    .info_hint(work_tip(t, label, i, level, up, rate, ranks)),
            );
        }
        Some(
            col()
                .gap_1()
                .flex_none()
                .child(heading(t, "作業適性").when(!g.learn.is_human(&p.id), |d| {
                    d.child(
                        t.labeled(
                            "work-levels",
                            Icon::Tools,
                            ("編集", "作業適性を編集"),
                            t.fg,
                            cx,
                            |e, _| {
                                e.filter.clear();
                                e.panel = Panel::Training(Page::Work);
                            },
                        )
                        .h(px(26.)),
                    )
                }))
                .child(grid),
        )
    }

    /// The food icons the status screen fills, out of ten.
    pub(super) fn food_row(&self, s: &Session) -> Option<Div> {
        let t = self.colors;
        let (_, amount) = self.game.as_ref()?.food(s.pal());
        let amount = amount?.min(10);
        let light = t.surface > 0x808080;
        let on = self.game_ui("Main_Menu/T_Icon_foodamount_on");
        let off = self.game_ui("Main_Menu/T_Icon_foodamount_off");
        let mut pips = row().gap(px(1.)).flex_none();
        for n in 0..10 {
            let art = if n < amount { on.clone() } else { off.clone() };
            pips = pips.child(match art {
                // The game's own food icons, lit up to the amount.
                Some(pic) => div().size(px(15.)).flex_none().child(
                    img(fitted(&pic, 15.))
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .when(n >= amount, |i| i.opacity(0.45)),
                ),
                None => div()
                    .w(px(9.))
                    .h(px(13.))
                    .mx(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(if n < amount {
                        if light { 0xc8641a } else { 0xf29a4a }
                    } else {
                        t.line
                    })),
            });
        }
        Some(
            div().flex_none().child(
                row()
                    .id("food-amount")
                    .gap_2()
                    .h(px(24.))
                    .flex_none()
                    .child(txt("食事量", 12., t.fg).flex_1())
                    .child(pips)
                    .role(Role::Meter)
                    .aria_label(tr(format!("食事量 {amount} / 10"))),
            ),
        )
    }
}

/// The game's colours for a work rank its passives raise: the arrow
/// (0.147, 0.799, 1) and the line (1, 0.815, 0.07), on every theme.
const RANK_UP_ARROW: u32 = 0x26cbff;
const RANK_UP_LINE: u32 = 0xffd012;

/// The game's grade for an individual value (0-19 E up to 80-100 A).
pub(crate) fn talent_grade(iv: u8) -> char {
    match iv {
        0..=19 => 'E',
        20..=39 => 'D',
        40..=59 => 'C',
        60..=79 => 'B',
        _ => 'A',
    }
}

/// The grade letter in a fixed cell beside an individual value; the
/// slider's name carries it for screen readers.
fn grade_cell(t: Palette, iv: Option<u8>) -> Div {
    let c = iv.map_or(' ', talent_grade);
    bold(c.to_string(), 12., if c == 'A' { t.gold } else { t.dim })
        .w(px(14.))
        .flex_none()
        .text_center()
}

/// What a kind of work does at the pal's rank, as the game's tables give
/// it: work per second (Pal Souls and passives multiply it), and the
/// extra a gathering kind gets.
fn work_tip(
    t: Palette,
    label: &str,
    i: usize,
    level: i32,
    up: i32,
    rate: f32,
    ranks: &pal_edit::assets::WorkRanks,
) -> InfoTip {
    let id = pal_edit::save::WORK_IDS[i];
    let at = |v: &[f64]| v.get(level.max(0) as usize).or(v.last()).copied();
    let mut tip = InfoTip::new(t, label);
    if level <= 0 {
        return tip.figure("なし");
    }
    tip = tip.figure(format!("Lv.{level}"));
    if up > 0 {
        tip = tip.line("パッシブによる加算", format!("+{up}"), Tone::Good);
    }
    if let Some(base) = ranks.speeds.get(id).and_then(|v| at(v)) {
        tip = tip.line("作業量（毎秒）", format!("{base}"), Tone::Plain);
        let with = (base as f32 * rate).round();
        if (rate - 1.).abs() > 1e-4 {
            tip = tip.line(
                "ソウル・パッシブ込み",
                format!("{with}"),
                tone(f64::from(rate) - 1.),
            );
        }
    }
    let tier = |m: &str| match m {
        "Wood" | "Stone" => Some(1),
        "Copper" => Some(2),
        "Iron" => Some(3),
        "Platinum" => Some(4),
        _ => None,
    };
    match id {
        "Collection" => {
            if let Some(r) = at(&ranks.collection) {
                tip = tip.line("採集の数", format!("×{r}"), Tone::Plain);
            }
        }
        "Deforest" | "Mining" => {
            let rows = if id == "Mining" {
                &ranks.mining
            } else {
                &ranks.deforest
            };
            if let Some((d, m)) = rows.get(level as usize).or(rows.last()) {
                tip = tip.line(
                    "与えるダメージ",
                    format!("×{}", (d * 100.).round() / 100.),
                    Tone::Plain,
                );
                if let Some(n) = tier(m) {
                    tip = tip.line("扱える素材の段階", format!("{n}"), Tone::Plain);
                }
            }
        }
        "Transport" => {
            if let Some(r) = at(&ranks.transport_range).filter(|r| *r > 0.) {
                tip = tip.line("拾う範囲", format!("{} m", r / 100.), Tone::Plain);
            }
        }
        _ => {}
    }
    tip.note("拠点での作業量の目安です。食事・空腹・病気・拠点の効果は含みません。")
}

impl Editor {
    /// The pal's conditions as the editor's own chips: the condition's
    /// symbol and the game's name in a bordered pill, its description on
    /// hover. The gravest ones (dying, starving) take the warning colours;
    /// the word and symbol, not the colour alone, say which it is.
    fn state_tags(&self, v: &pal_edit::save::Training) -> Vec<Stateful<Div>> {
        let Some(g) = self.game.as_ref() else {
            return vec![];
        };
        let t = self.colors;
        let mut tags: Vec<(&str, Icon, bool)> = vec![];
        match v.health {
            1 => tags.push(("MinorInjury", Icon::StatHp, false)),
            2 => tags.push(("Severe", Icon::StatHp, false)),
            3 => tags.push(("Dying", Icon::StatHp, true)),
            _ => {}
        }
        match v.hunger {
            1 => tags.push(("Hunger", Icon::StatFood, false)),
            2 => tags.push(("Starvation", Icon::StatFood, true)),
            _ => {}
        }
        if let Some(k) = v
            .sick
            .and_then(|i| pal_edit::save::SICKNESSES.get(usize::from(i)))
        {
            tags.push((k, Icon::Heal, false));
        }
        tags.into_iter()
            .enumerate()
            .map(|(n, (key, icon, grave))| {
                let name = g
                    .ui_text(&format!("COMMON_CONDITION_NAME_{key}"))
                    .unwrap_or(key)
                    .to_owned();
                let desc = g
                    .ui_text(&format!("COMMON_CONDITION_DESC_{key}"))
                    .unwrap_or("")
                    .replace(['\r', '\n'], "");
                let (ink, mark, fill, edge) = if grave {
                    (t.gold, t.gold, t.warn_bg, t.warn_border)
                } else {
                    (t.fg, t.dim, t.surface, t.line)
                };
                row()
                    .id(("sheet-state", n))
                    .flex_none()
                    .gap_1()
                    .h(px(24.))
                    .px_2()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(edge))
                    .bg(rgb(fill))
                    .child(icon.view(12., mark))
                    .child(txt(name.clone(), 12., ink))
                    .hint(
                        t,
                        if desc.is_empty() {
                            name
                        } else {
                            format!("{name}　{desc}")
                        },
                    )
            })
            .collect()
    }
}
