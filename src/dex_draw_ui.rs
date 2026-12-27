//! Graphic forms of guide lines: icon tiles, breeding pairs, steps from
//! materials to a product, bars and work levels. Every graphic carries the
//! line's full text as its accessible name, and colour is never the only cue.
use super::*;
use pal_edit::dex::{Cue, Ink, Line, Point, Tile, Visual};
use skill_ui::SkillHint;

/// Where a click on a linked graphic leads.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Nav {
    /// Inside the guide, with back history.
    Guide,
    /// From an editor screen, opening the guide.
    Card,
}

/// Sizes for the full guide and for the compact card beside editor fields.
#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub icon: f32,
    pub tile: f32,
    pub text: f32,
    pub label: f32,
}
pub(super) const FULL: Scale = Scale {
    icon: 52.,
    tile: 84.,
    text: 11.5,
    label: 190.,
};
pub(super) const SMALL: Scale = Scale {
    icon: 34.,
    tile: 58.,
    text: 10.5,
    label: 96.,
};

fn ink(t: Palette, on: bool) -> u32 {
    if on { t.fg } else { t.dim }
}

impl Editor {
    /// The decoded icon for a guide key, requested when it is missing.
    pub(crate) fn dex_pic(&self, key: &str) -> Option<Arc<RenderImage>> {
        if key.is_empty() {
            return None;
        }
        if let Some(p) = self.dex_pics.get(key) {
            return Some(p.clone());
        }
        if !self.dex_pending.contains(key) && !self.dex_missing.contains(key) {
            self.dex_wanted.borrow_mut().insert(key.to_owned());
        }
        None
    }

    /// Decode the icons drawn without art in the last frame.
    pub(crate) fn load_dex_pics(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<String> = std::mem::take(&mut *self.dex_wanted.borrow_mut())
            .into_iter()
            .filter(|k| !self.dex_pending.contains(k) && !self.dex_pics.contains_key(k))
            .collect();
        let Some(g) = self.game.clone() else { return };
        if wanted.is_empty() {
            return;
        }
        self.dex_pending.extend(wanted.iter().cloned());
        let generation = self.dex_generation;
        cx.spawn(async move |this, cx| {
            // Small batches, so the first icons appear while the rest decode.
            for chunk in wanted.chunks(12) {
                let (g, chunk) = (g.clone(), chunk.to_vec());
                let asked = chunk.clone();
                let done = cx
                    .background_executor()
                    .spawn(async move { decode_pics(&g, &asked) })
                    .await;
                let alive = settle(&this, cx, |e, cx| {
                    if e.dex_generation != generation {
                        return false;
                    }
                    let found: std::collections::HashSet<&String> =
                        done.iter().map(|(k, _)| k).collect();
                    for k in &chunk {
                        e.dex_pending.remove(k);
                        if !found.contains(k) {
                            e.dex_missing.insert(k.clone());
                        }
                    }
                    for (k, pixels) in done {
                        e.dex_pics.insert(k, image_source(pixels));
                    }
                    cx.notify();
                    true
                })
                .await;
                if alive != Some(true) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The icon key of a guide entry: its own art, or none.
    pub(crate) fn dex_key(dex: &Dex, cat: Cat, id: &str) -> String {
        let icon = dex
            .resolve(cat, id)
            .map(|(c, i)| dex.entries[&c][i].icon.clone());
        match icon {
            Some(DexIcon::Pal(id)) => format!("pal:{id}"),
            Some(DexIcon::Item(id)) => format!("item:{id}"),
            None if cat == Cat::Item => format!("item:{id}"),
            None if cat == Cat::Build => format!("build:{id}"),
            Some(DexIcon::Build(id)) => format!("build:{id}"),
            Some(DexIcon::Art(id)) => format!("art:{id}"),
            _ => String::new(),
        }
    }

    /// The art of an entry in a square or round frame, with a symbol for
    /// entries that have none.
    pub(crate) fn dex_art(&self, dex: &Dex, cat: Cat, id: &str, size: f32) -> Div {
        let t = self.colors;
        let round = matches!(cat, Cat::Pal | Cat::Other);
        let mut frame = row()
            .size(px(size))
            .flex_none()
            .justify_center()
            .border_1()
            .border_color(rgb(if round { t.ring } else { t.line }))
            .bg(rgb(if round { t.avatar } else { t.base }));
        frame = if round {
            frame.rounded_full()
        } else {
            frame.rounded(px(size * 0.18))
        };
        // Skills and research fields have the game's glyphs, drawn as the
        // editor draws them elsewhere.
        let entry = dex.resolve(cat, id).map(|(c, i)| &dex.entries[&c][i]);
        let glyph = match entry.map(|e| (e, &e.icon)) {
            Some((_, DexIcon::Work(w))) => self.mark_pic(PalIcon::Work(*w), size * 0.62),
            Some((e, DexIcon::Skill(passive))) => self
                .game
                .as_ref()
                .and_then(|g| {
                    g.skill_art(id, *passive).or_else(|| {
                        // Skills the pals' tables do not list (a person's
                        // or gear's) still show their element or rank.
                        let lines = e.sections.iter().flat_map(|s| &s.lines);
                        if *passive {
                            let rank = lines
                                .clone()
                                .find(|l| l.role == pal_edit::dex::LineRole::Rank)?
                                .value
                                .trim()
                                .parse::<i8>()
                                .ok()?;
                            g.rank_art(rank)
                        } else {
                            lines.clone().find_map(|l| match &l.vis {
                                Some(Visual::Elements(list)) => g.element_art(list.first()?.0),
                                _ => None,
                            })
                        }
                    })
                })
                .and_then(|a| self.skill_pic(&a.label, size * 0.62)),
            _ => None,
        };
        if let Some(glyph) = glyph {
            return frame.child(glyph);
        }
        // The guide's page on element match-ups: four of the game's element
        // glyphs (fire, water, grass, electric) in a square.
        if cat == Cat::Topic
            && id == "elements"
            && let Some(g) = self.game.as_ref()
        {
            let side = (size * 0.34).round();
            let pics: Vec<_> = [2u8, 3, 4, 5]
                .into_iter()
                .filter_map(|e| self.skill_pic(&g.element_art(e)?.label, side))
                .collect();
            if pics.len() == 4 {
                let mut pics = pics.into_iter();
                let mut pair = || {
                    row()
                        .gap(px(1.))
                        .children(pics.next())
                        .children(pics.next())
                };
                let top = pair();
                let bottom = pair();
                return frame.child(col().gap(px(1.)).child(top).child(bottom));
            }
        }
        match self.dex_pic(&Self::dex_key(dex, cat, id)) {
            // A face is clipped to its round frame, as in the roster: the
            // game's square portraits reach past the circle at the corners.
            Some(pic) if round => frame.child(
                img(self.fitted(&pic, size - 2.))
                    .object_fit(ObjectFit::Cover)
                    .size(px(size - 2.))
                    .flex_none()
                    .rounded_full(),
            ),
            Some(pic) => frame
                .relative()
                .when_some(
                    self.rarity_mark(id, size * 0.18 - 1.)
                        .filter(|_| cat == Cat::Item),
                    |d, mark| d.child(mark),
                )
                .child(
                    img(self.fitted(&pic, size - 4.))
                        .object_fit(ObjectFit::Contain)
                        .size(px(size - 4.)),
                ),
            None if matches!(
                cat,
                Cat::Pal | Cat::Other | Cat::Item | Cat::Build | Cat::Tech | Cat::Topic
            ) && {
                let key = Self::dex_key(dex, cat, id);
                key.is_empty() || self.dex_missing.contains(&key)
            } =>
            {
                // The game has no art for it: its own "?" picture.
                if t.fg == Palette::light().fg {
                    return frame.child(bold("?", size * 0.55, t.fg));
                }
                match self.unknown_pic(size * 0.72) {
                    Some(pic) => frame.child(pic),
                    None => frame.child(Icon::Account.view((size * 0.42).clamp(14., 20.), t.dim)),
                }
            }
            None => {
                let glyph = match cat {
                    Cat::Pal | Cat::Other => Icon::Pal,
                    Cat::Item => Icon::Bag,
                    Cat::Tech => Icon::Technology,
                    Cat::Research => Icon::Research,
                    Cat::Build => Icon::Build,
                    Cat::Topic => Icon::InfoCircle,
                    Cat::Active => Icon::Skill,
                    Cat::Passive => Icon::Passive,
                };
                frame.child(glyph.view((size * 0.42).clamp(14., 20.), t.dim))
            }
        }
    }

    fn dex_open(
        nav: Nav,
        cat: Cat,
        id: String,
    ) -> impl Fn(&mut Editor, &mut Context<Editor>) + 'static {
        move |e, cx| match nav {
            Nav::Guide => e.dex_follow(cat, &id, cx),
            Nav::Card => e.open_dex_at(Some((cat, id.clone())), cx),
        }
    }

    /// One linked entry: art, a badge such as an amount, the name and an
    /// optional chance bar.
    pub(super) fn dex_tile(
        &self,
        dex: &Dex,
        tile: &Tile,
        pos: (usize, usize),
        nav: Nav,
        s: Scale,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let speech = format!("{}　{}", tile.context, tile.caption());
        let mut body = col()
            .items_center()
            .gap(px(3.))
            .w(px(s.tile))
            .child(self.dex_art(dex, tile.cat, &tile.id, s.icon))
            .when_some(tile.badge.clone(), |d, label| {
                d.child(note(label, t.dim).max_w(px(s.tile)).text_center())
            })
            .child(
                txt(tile.name.clone(), s.text, t.fg)
                    .w_full()
                    .whitespace_normal()
                    .text_center(),
            );
        if let Some(r) = tile.rate {
            body = body.child(
                row()
                    .gap_1()
                    .w(px(s.tile - 8.))
                    .child(meter(t, r / 100., 4.).flex_1())
                    .child(txt(pal_edit::dex::percent(r), s.text - 1., t.dim)),
            );
        }
        let (cat, id) = (tile.cat, tile.id.clone());
        let name = SharedString::from(format!("dex-tile-{}-{}", pos.0, pos.1));
        if dex.resolve(cat, &id).is_none() {
            return div()
                .id(name)
                .role(Role::Image)
                .aria_label(tr(speech.clone()))
                .hint(t, speech)
                .p_1()
                .child(body);
        }
        act(name, cx, Self::dex_open(nav, cat, id))
            .p_1()
            .rounded(px(8.))
            .hover(move |d| d.bg(rgb(t.hover)))
            .role(Role::Link)
            .aria_label(tr(speech.clone()))
            .hint(t, speech)
            .child(body)
    }

    /// A Pal with its portrait, the sex a recipe needs and a marker.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dex_pal(
        &self,
        dex: &Dex,
        id: &str,
        relation: Option<&'static str>,
        male: Option<bool>,
        mark: Option<(Icon, &'static str)>,
        strong: bool,
        n: usize,
        nav: Nav,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let name = dex
            .resolve(Cat::Pal, id)
            .map(|(c, i)| dex.entries[&c][i].name.clone())
            .unwrap_or_else(|| id.to_owned());
        let mut speech = name.clone();
        match male {
            Some(true) => speech.push_str("（オス）"),
            Some(false) => speech.push_str("（メス）"),
            None => {}
        }
        if let Some((_, m)) = mark {
            speech.push_str(&format!("、{m}"));
        }
        let mut art = div().relative().child(
            self.dex_art(dex, Cat::Pal, id, size)
                .when(strong, |d| d.border_2().border_color(rgb(t.fg))),
        );
        if let Some(m) = male {
            let key = if m { PalIcon::Male } else { PalIcon::Female };
            let badge = div()
                .absolute()
                .top(px(-2.))
                .right(px(-4.))
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center();
            art = art.child(match self.mark_pic(key, 16.) {
                Some(pic) => badge.child(pic),
                None => badge.child(txt(if m { "♂" } else { "♀" }, 12., t.fg)),
            });
        }
        if let Some((icon, _)) = mark {
            art = art.child(
                div()
                    .absolute()
                    .bottom(px(-2.))
                    .right(px(-4.))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.view(15., t.fg)),
            );
        }
        let id = id.to_owned();
        act(("dex-pal", n), cx, Self::dex_open(nav, Cat::Pal, id))
            .p_1()
            .rounded(px(8.))
            .hover(move |d| d.bg(rgb(t.hover)))
            .role(Role::Link)
            .hint(t, speech.clone())
            .when_some(relation, |d, role| {
                d.aria_label(format!("{}　{}", tr(role), tr(speech)))
            })
            .child(
                col()
                    .items_center()
                    .gap(px(3.))
                    .w(px(size + 26.))
                    .child(art)
                    .child(
                        txt(name, 11.5, ink(t, strong))
                            .when(strong, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .max_w(px(size + 26.))
                            .truncate(),
                    ),
            )
    }

    /// Two parents joined by a plus, an arrow and the child.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dex_pair(
        &self,
        dex: &Dex,
        a: &str,
        b: &str,
        a_male: Option<bool>,
        child: &str,
        special: bool,
        n: usize,
        nav: Nav,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let speech = pair_speech(dex, a, b, a_male, child, special);
        row()
            .id(("dex-pair", n))
            .role(Role::Group)
            .aria_label(tr(speech))
            .gap_1()
            .p_1()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .child(self.dex_pal(
                dex,
                a,
                Some("親 1"),
                a_male,
                None,
                false,
                n * 3,
                nav,
                size,
                cx,
            ))
            .child(Icon::Plus.view(16., t.dim))
            .child(self.dex_pal(
                dex,
                b,
                Some("親 2"),
                a_male.map(|m| !m),
                None,
                false,
                n * 3 + 1,
                nav,
                size,
                cx,
            ))
            .child(flow(t, special.then_some("特殊")))
            .child(self.dex_pal(
                dex,
                child,
                Some("子"),
                None,
                None,
                true,
                n * 3 + 2,
                nav,
                size,
                cx,
            ))
    }

    /// Inputs, an arrow with an optional note, and the output.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dex_make(
        &self,
        dex: &Dex,
        inputs: &[Tile],
        output: &Tile,
        note: Option<&str>,
        n: usize,
        nav: Nav,
        s: Scale,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let mut from = row().gap_1().flex_wrap().min_w_0();
        for (k, i) in inputs.iter().enumerate() {
            from = from.child(self.dex_tile(dex, i, (n, k), nav, s, cx));
        }
        row()
            .gap_2()
            .min_w_0()
            .child(from)
            .child(flow(t, note))
            .child(self.dex_tile(dex, output, (n, inputs.len()), nav, s, cx))
    }

    /// One line in its graphic form, or `None` for plain text.
    pub(super) fn dex_visual(
        &self,
        dex: &Dex,
        l: &Line,
        n: usize,
        nav: Nav,
        s: Scale,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let t = self.colors;
        let speech = if l.value.is_empty() {
            l.label.clone()
        } else {
            format!("{}　{}", l.label, l.value)
        };
        let labelled = |d: AnyElement| -> Div {
            row()
                .items_start()
                .gap_3()
                .py(px(3.))
                .border_b_1()
                .border_color(rgb(t.line))
                .child(note(l.label.clone(), t.dim).w(px(s.label)).flex_none())
                .child(div().flex_1().min_w_0().child(d))
        };
        Some(match l.vis.as_ref()? {
            // Coloured text is drawn by the plain line path.
            Visual::Ink(_) => return None,
            Visual::Tile(tile) => self
                .dex_tile(dex, tile, (n, 0), nav, s, cx)
                .into_any_element(),
            Visual::Set(tiles) => {
                let mut wrap = row().gap_1().flex_wrap();
                for (k, i) in tiles.iter().enumerate() {
                    wrap = wrap.child(self.dex_tile(dex, i, (n, k), nav, s, cx));
                }
                labelled(wrap.into_any_element()).into_any_element()
            }
            Visual::Make {
                inputs,
                output,
                note,
            } => row()
                .py_1()
                .border_b_1()
                .border_color(rgb(t.line))
                .child(self.dex_make(dex, inputs, output, note.as_deref(), n, nav, s, cx))
                .into_any_element(),
            Visual::Pair {
                a,
                b,
                a_male,
                child,
                special,
            } => self
                .dex_pair(
                    dex,
                    a,
                    b,
                    *a_male,
                    child,
                    *special,
                    n,
                    nav,
                    if s.icon > 40. { 44. } else { 30. },
                    cx,
                )
                .into_any_element(),
            Visual::Bar { value, max } => {
                let share = if *max > 0. { value / max } else { 0. };
                labelled(
                    row()
                        .id(("dex-bar", n))
                        .role(Role::Meter)
                        .aria_label(tr(l.label.clone()))
                        .aria_numeric_value(*value)
                        .aria_min_numeric_value(0.)
                        .aria_max_numeric_value(*max)
                        .gap_2()
                        .child(meter(t, share, 8.).max_w(px(260.)).flex_1())
                        .child(mono(l.value.clone(), 12., t.fg).w(px(64.)).flex_none())
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Work { index, level } => {
                let mut r = row()
                    .id(("dex-work", n))
                    .role(Role::Image)
                    .aria_label(tr(speech));
                r = r.gap_2().py(px(3.)).border_b_1().border_color(rgb(t.line));
                let glyph = match self.mark_pic(PalIcon::Work(*index), 18.) {
                    Some(pic) => div().child(pic).flex_none(),
                    None => div().child(Icon::Research.view(18., t.dim)).flex_none(),
                };
                // A field of research: its label, then the work's glyph and
                // name as the value.
                if *level == 0 && !l.value.is_empty() {
                    return Some(
                        r.child(note(l.label.clone(), t.dim).w(px(s.label)).flex_none())
                            .child(glyph)
                            .child(note(l.value.clone(), t.fg))
                            .into_any_element(),
                    );
                }
                r = r.child(match self.mark_pic(PalIcon::Work(*index), 18.) {
                    Some(pic) => div().child(pic).flex_none(),
                    None => div().child(Icon::Research.view(18., t.dim)).flex_none(),
                });
                r = r.child(note(l.label.clone(), t.fg).w(px(s.label - 30.)).flex_none());
                if *level > 0 {
                    let top = (*level).max(4);
                    let mut pips = row().gap(px(3.));
                    for k in 1..=top {
                        pips = pips.child(
                            div()
                                .size(px(10.))
                                .rounded(px(2.))
                                .border_1()
                                .border_color(rgb(t.border_hover))
                                .when(k <= *level, |d| d.bg(rgb(t.fg))),
                        );
                    }
                    r = r
                        .child(pips)
                        .child(mono(format!("Lv.{level}"), 11.5, t.dim));
                    if l.value.contains("以上") {
                        r = r.child(txt("以上", 11., t.dim));
                    }
                }
                r.into_any_element()
            }
            Visual::Sex(male) => {
                // Genderless: 0% each side over an empty track.
                let none = *male < 0.;
                let male = male.clamp(0., 100.);
                let female = if none { 0. } else { 100. - male };
                let sign = |m: bool| -> AnyElement {
                    let key = if m { PalIcon::Male } else { PalIcon::Female };
                    match self.mark_pic(key, 16.) {
                        Some(pic) => pic.into_any_element(),
                        None => txt(if m { "♂" } else { "♀" }, 12., t.fg).into_any_element(),
                    }
                };
                labelled(
                    row()
                        .id(("dex-sex", n))
                        .role(Role::Image)
                        .aria_label(tr(speech))
                        .gap_2()
                        .child(sign(true))
                        .child(mono(format!("{male}%"), 11.5, t.fg))
                        .child(
                            // Two rounded halves: GPUI does not clip a child
                            // to its parent's rounded corners.
                            row()
                                .h(px(8.))
                                .w(px(180.))
                                .when(male > 0., |d| {
                                    d.child(
                                        div()
                                            .h_full()
                                            .w(relative((male / 100.) as f32))
                                            .rounded_l(px(4.))
                                            .when(male >= 100., |d| d.rounded_r(px(4.)))
                                            .bg(rgb(t.fg)),
                                    )
                                })
                                .when(male < 100., |d| {
                                    d.child(
                                        div()
                                            .h_full()
                                            .flex_1()
                                            .rounded_r(px(4.))
                                            .when(male <= 0., |d| d.rounded_l(px(4.)))
                                            .map(|d| {
                                                if none {
                                                    d.border_1().border_color(rgb(t.ring))
                                                } else {
                                                    d.bg(rgb(t.ring))
                                                }
                                            }),
                                    )
                                }),
                        )
                        .child(mono(format!("{female}%"), 11.5, t.fg))
                        .child(sign(false))
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Elements(list) => {
                let mut chips = row()
                    .id(("dex-elements", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_1();
                for (e, name) in list {
                    let glyph = self
                        .game
                        .as_ref()
                        .and_then(|g| g.element_art(*e))
                        .and_then(|a| self.skill_pic(&a.label, ELEMENT_INLINE));
                    chips = chips.child(
                        row()
                            .gap_1()
                            .h(px(24.))
                            .pl_1()
                            .pr_2()
                            .rounded(px(12.))
                            .bg(rgb(t.soft))
                            .border_1()
                            .border_color(rgb(t.border))
                            .when_some(glyph, |d, pic| d.child(pic))
                            .child(txt(name.clone(), 12., t.fg)),
                    );
                }
                labelled(chips.into_any_element()).into_any_element()
            }
            Visual::Sizes(items) => {
                // At 30 px for the game's ×1, the largest egg about 60.
                let mut wrap = row().gap_3().flex_wrap().items_end();
                for (k, (tile, scale, caption)) in items.iter().enumerate() {
                    let side = (30. * scale).clamp(12., 72.);
                    let (cat, id) = (tile.cat, tile.id.clone());
                    let speech = format!("{}　{caption}", tile.name);
                    if dex.resolve(cat, &id).is_none() {
                        wrap = wrap.child(
                            col()
                                .id(SharedString::from(format!("dex-size-{n}-{k}")))
                                .role(Role::Image)
                                .aria_label(tr(speech))
                                .child(self.dex_art(dex, cat, &id, side))
                                .child(txt(caption.clone(), s.text - 0.5, t.dim)),
                        );
                        continue;
                    }
                    wrap = wrap.child(
                        act(
                            SharedString::from(format!("dex-size-{n}-{k}")),
                            cx,
                            Self::dex_open(nav, cat, id),
                        )
                        .p_1()
                        .rounded(px(8.))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .role(Role::Link)
                        .aria_label(tr(speech.clone()))
                        .hint(t, speech)
                        .child(
                            col()
                                .items_center()
                                .gap(px(3.))
                                .child(self.dex_art(dex, tile.cat, &tile.id, side))
                                .child(txt(caption.clone(), s.text - 0.5, t.dim)),
                        ),
                    );
                }
                labelled(wrap.into_any_element()).into_any_element()
            }
            Visual::Habitat { day, night } => {
                let maps = self.habitats(day, night);
                let mut body = col().gap_2().flex_none();
                let mut speech = speech;
                for (h, photo) in &maps {
                    let label = if h.tree { "世界樹" } else { "地上" };
                    speech.push_str(&format!("　{label}"));
                    body = body
                        .child(bold(label, 12., t.fg))
                        .child(super::habitat_ui::habitat_maps(t, h, photo.clone()));
                }
                body = body.child(note(
                    if self.sheets.is_none() {
                        "地図を読み込んでいます…".to_owned()
                    } else {
                        l.value.clone()
                    },
                    t.dim,
                ));
                labelled(
                    body.id(("dex-habitat", n))
                        .role(Role::Image)
                        .aria_label(tr(speech))
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Traits(marks) => {
                let mut chips = row()
                    .id(("dex-traits", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_1()
                    .flex_wrap();
                for m in marks {
                    chips = chips.child(trait_chip(t, *m));
                }
                labelled(chips.into_any_element()).into_any_element()
            }
            Visual::Waits { pals, elements } => {
                let mut wrap = row().gap_1().flex_wrap().items_center();
                for (k, i) in pals.iter().enumerate() {
                    wrap = wrap.child(self.dex_tile(dex, i, (n, k), nav, s, cx));
                }
                for (e, name) in elements {
                    let glyph = self
                        .game
                        .as_ref()
                        .and_then(|g| g.element_art(*e))
                        .and_then(|a| self.skill_pic(&a.label, ELEMENT_INLINE));
                    wrap = wrap.child(
                        row()
                            .gap_1()
                            .h(px(24.))
                            .pl_1()
                            .pr_2()
                            .rounded(px(12.))
                            .bg(rgb(t.soft))
                            .border_1()
                            .border_color(rgb(t.border))
                            .when_some(glyph, |d, pic| d.child(pic))
                            .child(txt(format!("{name}のパル"), 12., t.fg)),
                    );
                }
                labelled(
                    col()
                        .gap_1()
                        .child(wrap)
                        .child(note("手持ちにいると効果が上がります".to_owned(), t.dim))
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Split(parts) => labelled(
                split_bar(t, parts)
                    .id(("dex-split", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .into_any_element(),
            )
            .into_any_element(),
            Visual::Points(points) => {
                let mut list = col()
                    .gap(px(2.))
                    .id(("dex-points", n))
                    .role(Role::Group)
                    .aria_label(tr(speech));
                for p in points {
                    list = list.child(point_row(t, p));
                }
                let body = list.into_any_element();
                if l.label.is_empty() {
                    row()
                        .py(px(3.))
                        .border_b_1()
                        .border_color(rgb(t.line))
                        .child(body)
                        .into_any_element()
                } else {
                    labelled(body).into_any_element()
                }
            }
            Visual::Effects(points) => {
                let mut chips = row()
                    .id(("dex-effects", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_1()
                    .flex_wrap();
                for p in points {
                    chips = chips.child(effect_chip(t, p));
                }
                labelled(chips.into_any_element()).into_any_element()
            }
            Visual::Formula(terms) => {
                let mut sum = row()
                    .id(("dex-formula", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_1()
                    .flex_wrap();
                let last = terms.len().saturating_sub(1);
                for (k, (op, p)) in terms.iter().enumerate() {
                    if !op.is_empty() {
                        sum = sum.child(
                            mono(*op, 14., t.dim)
                                .font_weight(FontWeight::BOLD)
                                .flex_none(),
                        );
                    }
                    let chip = effect_chip(t, p);
                    // The result stands out: the line's answer.
                    sum = sum.child(if k == last && *op == "＝" {
                        chip.border_color(rgb(t.fg)).bg(rgb(t.surface))
                    } else {
                        chip
                    });
                }
                labelled(sum.into_any_element()).into_any_element()
            }
            Visual::Card { tiles, points } => {
                let mut wrap = row().gap_1().flex_wrap();
                for (k, i) in tiles.iter().enumerate() {
                    wrap = wrap.child(self.dex_tile(dex, i, (n, k), nav, s, cx));
                }
                let mut chips = row()
                    .id(("dex-card", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_1()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0();
                for p in points {
                    chips = chips.child(effect_chip(t, p));
                }
                labelled(
                    row()
                        .gap_2()
                        .child(wrap.flex_none())
                        .child(chips)
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Matchup { nodes, edges } => {
                // The game's chart at 480 by 264, its 800 by 440 scaled.
                let (w, h) = (480_f32, 264_f32);
                let at = |e: u8| {
                    nodes
                        .iter()
                        .find(|(k, ..)| *k == e)
                        .map(|(_, _, p)| [p[0] * w, p[1] * h])
                };
                // Half the width of each node's name (its plate is 4 px
                // wider each side), so arrows stop short of it as well as
                // of the glyph.
                let half = |e: u8| {
                    nodes
                        .iter()
                        .find(|(k, ..)| *k == e)
                        .map_or(36., |(_, name, _)| {
                            let w: f32 = tr(name.clone())
                                .chars()
                                .map(|ch| if ch.is_ascii() { 7.5 } else { 12.5 })
                                .sum();
                            (w / 2. + 4.).min(36.)
                        })
                };
                let arrows: Vec<([f32; 2], [f32; 2], f32, f32)> = edges
                    .iter()
                    .filter_map(|(a, d)| Some((at(*a)?, at(*d)?, half(*a), half(*d))))
                    .collect();
                // Said one relation at a time: the whole line would fall
                // to the relation's own template, names and all.
                let name_of = |e: u8| {
                    nodes
                        .iter()
                        .find(|(k, ..)| *k == e)
                        .map(|(_, name, _)| name.clone())
                        .unwrap_or_default()
                };
                let said = std::iter::once(tr(l.label.clone()).to_string())
                    .chain(edges.iter().map(|(a, d)| {
                        tr(format!("{}は{}によく効く", name_of(*a), name_of(*d))).to_string()
                    }))
                    .collect::<Vec<_>>()
                    .join(if pal_edit::i18n::active() {
                        "  "
                    } else {
                        "　"
                    });
                // The game's arrows are its blue.
                let ink = t.up;
                // A group: the arrows are drawn; each element is a button to
                // its own section below, which says the same in words.
                let mut chart = div()
                    .id(("dex-matchup", n))
                    .role(Role::Group)
                    .aria_label(said)
                    .relative()
                    .flex_none()
                    .w(px(w))
                    .h(px(h))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |b, _, window, _| {
                                let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
                                for (p, q, hp, hq) in &arrows {
                                    paint_arrow(
                                        window,
                                        [x0 + p[0], y0 + p[1]],
                                        [x0 + q[0], y0 + q[1]],
                                        [*hp, *hq],
                                        ink,
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                for (e, name, p) in nodes {
                    let glyph = self
                        .game
                        .as_ref()
                        .and_then(|g| g.element_art(*e))
                        .and_then(|a| self.skill_pic(&a.label, 32.));
                    // Its section follows the chart: the element's number.
                    let section = usize::from(*e);
                    chart = chart.child(
                        act(("dex-matchup-node", usize::from(*e)), cx, move |ed, _| {
                            if let Panel::Dex(p) = &mut ed.panel {
                                p.detail.scroll_to_top_of_item(section);
                            }
                        })
                        .hint(t, format!("{name}の技へ移動"))
                        .absolute()
                        .left(px(p[0] * w - 36.))
                        .top(px(p[1] * h - 18.))
                        .w(px(72.))
                        .flex_col()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            div()
                                .size(px(36.))
                                .rounded_full()
                                .bg(rgb(t.surface))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when_some(glyph, |d, pic| d.child(pic)),
                        )
                        // Arrows pass behind the name.
                        .child(
                            div().px_1().rounded(px(4.)).bg(rgb(t.base)).child(txt(
                                name.clone(),
                                12.,
                                t.fg,
                            )),
                        ),
                    );
                }
                col()
                    .gap_1()
                    .child(note(
                        "矢印の先に有効。属性を選ぶと詳細へ移動します。",
                        t.dim,
                    ))
                    .child(chart)
                    .into_any_element()
            }
            Visual::Gauges(list) => {
                let mut bars = row()
                    .id(("dex-gauges", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_3()
                    .flex_wrap();
                for (name, share, tick) in list {
                    bars = bars.child(gauge(t, name, *share, *tick));
                }
                labelled(bars.into_any_element()).into_any_element()
            }
            Visual::Food(amount) => labelled(
                self.food_pips(*amount)
                    .id(("dex-food", n))
                    .aria_numeric_value(f64::from(*amount))
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(10.)
                    .role(Role::Meter)
                    .aria_label(tr(speech))
                    .into_any_element(),
            )
            .into_any_element(),
            Visual::Partner(species) => {
                let badge = self.partner_badge(species)?;
                labelled(
                    row()
                        .id(("dex-partner", n))
                        .role(Role::Image)
                        .aria_label(tr(speech))
                        .gap_2()
                        .child(img(badge).size(px(28.)).flex_none())
                        .child(note(l.value.clone(), t.fg))
                        .into_any_element(),
                )
                .into_any_element()
            }
            Visual::Skill { id, passive, level } => {
                let key = if *passive {
                    id.clone()
                } else {
                    format!("{WAZA}{id}")
                };
                let cat = if *passive { Cat::Passive } else { Cat::Active };
                let mut r = act(("dex-skill", n), cx, Self::dex_open(nav, cat, id.clone()))
                    .justify_start()
                    .gap_2()
                    .px_1()
                    .py(px(3.))
                    .rounded(px(0.))
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .role(Role::Link)
                    // The effect or power is shown on hover; the row names
                    // the skill and its level only.
                    .skill_hint(
                        self.skill_tip(&key, *passive)
                            .or_effect(l.value.clone())
                            .note("押すとスキルの項目を開く"),
                    )
                    .aria_label(tr(speech))
                    .relative()
                    .when_some(self.skill_glow(&key, *passive, 0., Rim::Line), |d, glow| {
                        d.child(glow)
                    });
                if let Some(lv) = level {
                    r = r.child(mono(format!("Lv.{lv}"), 11., t.dim).w(px(46.)).flex_none());
                }
                r = r.child(
                    self.skill_name(&key, *passive, true, t.surface, 13.)
                        .w(px(s.label + 20.))
                        .flex_none(),
                );
                r.child(gap())
                    .child(symbol(NEXT, 12., t.dim))
                    .into_any_element()
            }
            Visual::Spawn {
                min,
                max,
                time,
                alpha,
            } => {
                // Wild levels run to about 60; a longer range still fits.
                let scale = max.max(60.);
                let width = ((max - min) / scale).clamp(0.03, 1.);
                let start = (min / scale).clamp(0., 1. - width);
                // The game's time of day marks (the Paldex map's): day,
                // night, or both for a spawner of any hour.
                let mut marks = row().gap_1().w(px(54.)).flex_none();
                marks = match time {
                    1 => marks.child(Icon::TimeDay.view(16., t.fg)),
                    2 => marks.child(Icon::TimeNight.view(16., t.fg)),
                    _ => marks
                        .child(Icon::TimeDay.view(13., t.dim))
                        .child(Icon::TimeNight.view(13., t.dim)),
                };
                if *alpha {
                    marks = marks.child(Icon::Crown.view(16., t.gold));
                }
                let range = row()
                    .h(px(8.))
                    .w(px(140.))
                    .flex_none()
                    .rounded(px(4.))
                    .bg(rgb(t.soft))
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .h_full()
                            .rounded(px(4.))
                            .bg(rgb(t.fg))
                            .left(relative(start as f32))
                            .w(relative(width as f32)),
                    );
                row()
                    .id(("dex-spawn", n))
                    .role(Role::Image)
                    .aria_label(tr(speech))
                    .gap_2()
                    .py(px(3.))
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .child(marks)
                    .child(range)
                    .child(note(l.value.clone(), t.fg).flex_1().min_w_0())
                    .into_any_element()
            }
        })
    }

    /// The lines of a section: tiles and breeding pairs flow as a grid,
    /// other lines as rows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dex_lines(
        &self,
        dex: &Dex,
        lines: &[&Line],
        n: &mut usize,
        raw: bool,
        nav: Nav,
        s: Scale,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let mut out = col().gap_1().flex_none();
        let mut grid: Option<Div> = None;
        for l in lines {
            *n += 1;
            let tiled = matches!(l.vis, Some(Visual::Tile(_) | Visual::Pair { .. }));
            if !tiled && let Some(g) = grid.take() {
                out = out.child(g);
            }
            if let Some(v) = self.dex_visual(dex, l, *n, nav, s, cx) {
                if tiled {
                    let g = grid
                        .take()
                        .unwrap_or_else(|| row().gap_1().flex_wrap().items_start());
                    grid = Some(g.child(v));
                } else {
                    out = out.child(v);
                }
                continue;
            }
            let mut r = row()
                .items_start()
                .gap_3()
                .py(px(3.))
                .border_b_1()
                .border_color(rgb(t.line));
            if !l.label.is_empty() {
                r = r.child(
                    note(l.label.clone(), t.dim)
                        .w(px(if raw { 230. } else { s.label }))
                        .flex_none(),
                );
            }
            let value = match &l.vis {
                Some(Visual::Ink(inks)) => inked_note(t, &l.value, inks),
                _ => note(l.value.clone(), t.fg),
            }
            .flex_1()
            .min_w_0();
            r = match &l.link {
                Some((cat, id)) if dex.resolve(*cat, id).is_some() => r.child(
                    act(("dex-link", *n), cx, Self::dex_open(nav, *cat, id.clone()))
                        .flex_1()
                        .min_w_0()
                        .justify_between()
                        .px_1()
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .role(Role::Link)
                        .aria_label(tr(format!("{}　{}", l.label, l.value)))
                        .child(value)
                        .child(symbol(NEXT, 12., t.dim)),
                ),
                _ => r.child(
                    div()
                        .id(("dex-words", *n))
                        .role(Role::Label)
                        .flex_1()
                        .min_w_0()
                        // AccessKit takes the accessible name of static text from its value.
                        .aria_value(tr(if l.label.is_empty() {
                            l.value.clone()
                        } else {
                            format!("{}　{}", l.label, l.value)
                        }))
                        .child(value),
                ),
            };
            out = out.child(r);
        }
        if let Some(g) = grid {
            out = out.child(g);
        }
        out
    }
}

/// The accessible sentence for a breeding pair.
pub(super) fn pair_speech(
    dex: &Dex,
    a: &str,
    b: &str,
    a_male: Option<bool>,
    child: &str,
    special: bool,
) -> String {
    let name = |id: &str| {
        dex.resolve(Cat::Pal, id)
            .map(|(c, i)| dex.entries[&c][i].name.clone())
            .unwrap_or_else(|| id.to_owned())
    };
    let (sa, sb) = match a_male {
        Some(true) => ("（オス）", "（メス）"),
        Some(false) => ("（メス）", "（オス）"),
        None => ("", ""),
    };
    format!(
        "{}{sa}と{}{sb}から{}{}",
        name(a),
        name(b),
        name(child),
        if special { "（特殊配合）" } else { "" }
    )
}

/// A thin bar filled to `share` (0–1).
pub(super) fn meter(t: Palette, share: f64, height: f32) -> Div {
    row()
        .h(px(height))
        .rounded(px(height / 2.))
        .overflow_hidden()
        .bg(rgb(t.soft))
        .child(
            div()
                .h_full()
                .rounded(px(height / 2.))
                .bg(rgb(t.fg))
                .w(relative(share.clamp(0., 1.) as f32)),
        )
}

/// The arrow between inputs and an output, with a short note below it.
pub(super) fn flow(t: Palette, note: Option<&str>) -> Div {
    col()
        .items_center()
        .flex_none()
        .px_1()
        .child(symbol(FLOW, 22., t.dim))
        .when_some(note, |d, s| {
            d.child(
                txt(s.to_owned(), 10.5, t.dim)
                    .px_1()
                    .rounded(px(4.))
                    .bg(rgb(t.soft)),
            )
        })
}

/// Pal portraits and item icons for the given keys, small enough to keep
/// many in memory.
fn decode_pics(g: &Game, keys: &[String]) -> Vec<(String, image::RgbaImage)> {
    let mut out = vec![];
    let items: Vec<&str> = keys
        .iter()
        .filter_map(|k| k.strip_prefix("item:"))
        .collect();
    if !items.is_empty()
        && let Ok(found) = Atlas::item_icons(g, items.iter().copied())
            .or_else(|_| Atlas::item_icons(g, items.iter().copied()))
    {
        for (id, pixels) in found {
            out.push((format!("item:{id}"), pixels));
        }
    }
    let builds: Vec<&str> = keys
        .iter()
        .filter_map(|k| k.strip_prefix("build:"))
        .collect();
    if !builds.is_empty()
        && let Ok(found) = Atlas::build_icons(g, builds.iter().copied())
            .or_else(|_| Atlas::build_icons(g, builds.iter().copied()))
    {
        for (id, pixels) in found {
            out.push((format!("build:{id}"), pixels));
        }
    }
    let arts: Vec<&str> = keys.iter().filter_map(|k| k.strip_prefix("art:")).collect();
    if !arts.is_empty()
        && let Ok(found) = Atlas::art_icons(g, arts.iter().copied())
            .or_else(|_| Atlas::art_icons(g, arts.iter().copied()))
    {
        for (id, pixels) in found {
            out.push((format!("art:{id}"), pixels));
        }
    }
    for k in keys {
        if let Some(id) = k.strip_prefix("pal:")
            && let Ok(p) = g
                .assets
                .portrait(id, None)
                .or_else(|_| g.assets.portrait(id, None))
        {
            out.push((k.clone(), pal_edit::assets::icon_art::fit(&p, 128)));
        }
    }
    out
}

/// A description with the game's colours: helping figures in the theme's
/// blue, hurting ones in red, keywords in semibold. Every coloured span is
/// also semibold, so the colour never carries the meaning alone; the words
/// stay the same for assistive technology.
fn inked_note(t: Palette, text: &str, inks: &[(std::ops::Range<usize>, Ink)]) -> Div {
    let shown = tr(text.to_owned());
    // A translated text no longer matches the spans: draw it plain.
    if shown.as_ref() != text {
        return note(shown, t.fg);
    }
    let marks = inks
        .iter()
        .filter(|(r, _)| text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
        .map(|(r, ink)| {
            let color = match ink {
                Ink::Up => Some(rgb(t.up).into()),
                Ink::Down => Some(rgb(t.down).into()),
                Ink::Key => None,
            };
            (
                r.clone(),
                HighlightStyle {
                    color,
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            )
        })
        .collect::<Vec<_>>();
    div()
        .text_size(font_px(13.))
        .line_height(px(21.))
        .text_color(rgb(t.fg))
        .child(crate::typography::Label::new(shown).with_highlights(marks))
        .flex_none()
}

/// The editor's glyph for a partner skill's mark: riding, a base effect,
/// fighting beside the player (the game draws these as words only).
pub(crate) fn trait_icon(m: pal_edit::dex::Trait) -> Icon {
    match m {
        pal_edit::dex::Trait::Ride => Icon::Move,
        pal_edit::dex::Trait::BaseCamp => Icon::Camp,
        pal_edit::dex::Trait::Funnel => Icon::Skill,
    }
}

/// The editor's glyph for a topic page's mark.
pub(super) fn cue_icon(c: Cue) -> Icon {
    match c {
        Cue::Iv => Icon::RankUp,
        Cue::Hp => Icon::StatHp,
        Cue::Passive => Icon::Passive,
        Cue::Skill => Icon::Skill,
        Cue::Egg => Icon::Egg,
        Cue::Mutation => Icon::ComponentVariant,
        Cue::Alpha => Icon::Crown,
        Cue::Parents => Icon::ArrowLeftArrowRight,
        Cue::Random => Icon::Random,
        Cue::Info => Icon::InfoCircle,
        Cue::Time => Icon::Recent,
        Cue::Level => Icon::ArrowUp,
        Cue::Camp => Icon::Camp,
        Cue::Work => Icon::StatWork,
        Cue::Sanity => Icon::StatSanity,
        Cue::Food => Icon::StatFood,
        Cue::Attack => Icon::StatAttack,
        Cue::Defense => Icon::StatDefense,
        Cue::Heal => Icon::Heal,
        Cue::Person => Icon::Account,
        Cue::Place => Icon::MapPin,
        Cue::Lock => Icon::LockClosed,
        Cue::Aim => Icon::Target,
        Cue::Warn => Icon::Warning,
        Cue::Check => Icon::CircleCheckFilled,
        Cue::Cross => Icon::CircleCross,
        Cue::Boost => Icon::Boost,
        Cue::Shown => Icon::Eye,
        Cue::Alarm => Icon::CampAlarm,
        Cue::Money => Icon::Card,
    }
}

/// A lead in the label's ink and the point in bold, each translated on
/// its own so other languages keep the emphasis.
fn point_words(t: Palette, p: &Point) -> Div {
    let mut words = row().gap_1().flex_wrap().min_w_0();
    if !p.lead.is_empty() {
        words = words.child(note(p.lead.clone(), t.dim).flex_none());
    }
    words.child(
        note(p.strong.clone(), point_ink(t, p))
            .font_weight(FontWeight::SEMIBOLD)
            .min_w_0(),
    )
}

/// A point's own ink: blue when it helps, red when it hurts.
fn point_ink(t: Palette, p: &Point) -> u32 {
    match p.ink {
        Some(Ink::Up) => t.up,
        Some(Ink::Down) => t.down,
        _ => t.fg,
    }
}

/// One rule a row: its mark, then its words.
fn point_row(t: Palette, p: &Point) -> Div {
    row()
        .items_start()
        .gap_2()
        .child(
            row()
                .h(px(21.))
                .flex_none()
                .child(cue_icon(p.cue).view(14., t.dim)),
        )
        .child(point_words(t, p).flex_1())
}

/// An effect as a chip: its mark, its lead and the figure in bold.
fn effect_chip(t: Palette, p: &Point) -> Div {
    row()
        .flex_none()
        .gap_1()
        .h(px(24.))
        .px_2()
        .rounded(px(12.))
        .bg(rgb(t.soft))
        .border_1()
        .border_color(rgb(t.border))
        .child(cue_icon(p.cue).view(13., t.fg))
        .when(!p.lead.is_empty(), |d| {
            d.child(txt(p.lead.clone(), 12., t.dim))
        })
        .child(txt(p.strong.clone(), 12., point_ink(t, p)).font_weight(FontWeight::SEMIBOLD))
}

/// A share as a short bar under its name and figure, with a second
/// figure ticked on the bar and named after it in the dim ink.
fn gauge(t: Palette, name: &str, share: f64, tick: Option<f64>) -> Div {
    let w = 120.;
    let at = |v: f64| (v.clamp(0., 1.) as f32) * w;
    col()
        .gap(px(2.))
        .w(px(w))
        .flex_none()
        .child(
            row()
                .gap_1()
                .child(
                    txt(name.to_owned(), 11., t.dim)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    mono(pal_edit::dex::percent(share * 100.), 12., t.fg)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .child(
            div()
                .relative()
                .w(px(w))
                .h(px(8.))
                .rounded(px(4.))
                .bg(rgb(t.hover))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(at(share)))
                        .rounded(px(4.))
                        .bg(rgb(t.fg)),
                )
                .when_some(tick, |d, v| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .left(px((at(v) - 1.).max(0.)))
                            .w(px(2.))
                            .h(px(12.))
                            .bg(rgb(t.blue)),
                    )
                }),
        )
        .when_some(tick, |d, v| {
            d.child(row().gap_1().child(Icon::Eye.view(11., t.blue)).child(mono(
                pal_edit::dex::percent(v * 100.),
                10.,
                t.dim,
            )))
        })
}

/// Shares of one draw as one bar cut in parts, each part as wide as its
/// share (never too narrow for its words): its name over its share.
fn split_bar(t: Palette, parts: &[(String, f64)]) -> Div {
    let mut bar = row().w_full().h(px(9.)).rounded(px(4.)).overflow_hidden();
    let mut legend = row().gap_2().flex_wrap();
    for (i, (name, share)) in parts.iter().enumerate() {
        let color = [t.fg, t.dim, t.border, t.hover, t.soft][i % 5];
        bar = bar.child(
            div()
                .h_full()
                .flex_none()
                .w(relative(share.clamp(0., 1.) as f32))
                .bg(rgb(color)),
        );
        legend = legend.child(
            row()
                .gap_1()
                .child(div().size(px(8.)).rounded(px(2.)).bg(rgb(color)))
                .child(txt(name.clone(), 11., t.dim))
                .child(mono(pal_edit::dex::percent(*share * 100.), 12., t.fg)),
        );
    }
    col().gap_1().max_w(px(420.)).child(bar).child(legend)
}

pub(super) fn trait_chip(t: Palette, m: pal_edit::dex::Trait) -> Div {
    row()
        .flex_none()
        .gap_1()
        .h(px(22.))
        .px_2()
        .rounded(px(11.))
        .bg(rgb(t.soft))
        .border_1()
        .border_color(rgb(t.border))
        .child(trait_icon(m).view(12., t.fg))
        .child(txt(m.words().to_owned(), 12., t.fg).font_weight(FontWeight::SEMIBOLD))
}

/// How far along `u` from a node's centre an arrow must stay clear: past
/// its glyph's circle (radius 18) and past the plate of its name below
/// it (`half` wide each side, from 20 to 38 px down), with room for the
/// arrow's head.
fn clearance(u: [f32; 2], half: f32) -> f32 {
    let mut out = 18_f32;
    // Where the ray from the centre crosses the name's plate.
    let (mut enter, mut leave) = (0_f32, f32::INFINITY);
    for (d, lo, hi) in [(u[0], -half, half), (u[1], 20., 38.)] {
        if d.abs() < 1e-6 {
            if !(lo..=hi).contains(&0.) {
                return out + 8.;
            }
            continue;
        }
        let (a, b) = ((lo / d).min(hi / d), (lo / d).max(hi / d));
        enter = enter.max(a);
        leave = leave.min(b);
    }
    if enter <= leave && leave.is_finite() {
        out = out.max(leave);
    }
    out + 8.
}

/// An arrow of the matchup chart from one node to another, stopping short
/// of both nodes' glyph and name (`half`: each name's half width).
fn paint_arrow(window: &mut Window, from: [f32; 2], to: [f32; 2], half: [f32; 2], ink: u32) {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 60. {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (a, b) = (clearance([ux, uy], half[0]), clearance([-ux, -uy], half[1]));
    if a + b + 16. > len {
        return;
    }
    let start = [from[0] + ux * a, from[1] + uy * a];
    let tip = [to[0] - ux * b, to[1] - uy * b];
    let base = [tip[0] - ux * 10., tip[1] - uy * 10.];
    let at = |p: [f32; 2]| point(px(p[0]), px(p[1]));
    let mut shaft = PathBuilder::stroke(px(3.));
    shaft.move_to(at(start));
    shaft.line_to(at(base));
    if let Ok(path) = shaft.build() {
        window.paint_path(path, rgb(ink));
    }
    let mut head = PathBuilder::fill();
    head.move_to(at(tip));
    head.line_to(at([base[0] - uy * 6., base[1] + ux * 6.]));
    head.line_to(at([base[0] + uy * 6., base[1] - ux * 6.]));
    head.close();
    if let Ok(path) = head.build() {
        window.paint_path(path, rgb(ink));
    }
}
