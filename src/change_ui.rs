//! Changed values drawn as pictures: the old value struck through, a drawn
//! arrow, the new value and how far a number moved; added and removed
//! entries with a plus or minus mark. Each change also reads as one sentence.
use super::*;
use pal_edit::assets::PalIcon;
use pal_edit::dex::Cat;
use pal_edit::gate::RouteStep;

/// How a change reads aloud.
fn speech(c: &Change) -> String {
    let subject = |what: &str| {
        if what.is_empty() {
            String::new()
        } else {
            format!("{what} を ")
        }
    };
    match c {
        Change::Set { what, old, new } if pal_edit::i18n::active() => {
            let fields = [what, old, new].map(|v| pal_edit::i18n::text(v));
            format!("{}  {} → {}", fields[0], fields[1], fields[2])
                .trim()
                .to_owned()
        }
        Change::Set { what, old, new } => format!("{}{old} から {new} に変更", subject(what)),
        Change::Add { what, name, .. } if what.is_empty() => format!("{name} を追加"),
        Change::Add { what, name, .. } => format!("{what} に {name} を追加"),
        Change::Remove { what, name, .. } if what.is_empty() => format!("{name} を削除"),
        Change::Remove { what, name, .. } => format!("{what} から {name} を削除"),
        Change::Note(text) => text.clone(),
    }
}

/// A whole number written with optional separators.
fn number(s: &str) -> Option<i64> {
    s.replace(',', "").trim().parse().ok()
}

impl Editor {
    /// One value: stars as star marks, sexes with the game's mark, other
    /// values as a small label.
    fn change_value(&self, v: &str, old: bool) -> Div {
        let t = self.colors;
        let ink = if old { t.dim } else { t.fg };
        let mut pill = row()
            .gap_1()
            .flex_none()
            .px_2()
            .min_h(px(22.))
            .py(px(2.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if old { t.line } else { t.border_hover }))
            .bg(rgb(if old { t.base } else { t.soft }));
        let stars = v
            .strip_prefix('★')
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n <= 5);
        let sex = match v {
            "オス" => Some(PalIcon::Male),
            "メス" => Some(PalIcon::Female),
            _ => None,
        };
        if let Some(n) = stars {
            for _ in 0..n {
                pill = pill.child(Icon::Star.view(12., ink));
            }
            if n == 0 {
                pill = pill.child(txt("なし", 12., ink));
            }
        } else {
            if let Some(mark) = sex.and_then(|k| self.pal_glyph(k, 12.)) {
                pill = pill.child(mark);
            }
            let label = txt(v.to_owned(), 12., ink).min_w_0().whitespace_normal();
            pill = pill.max_w(px(260.)).child(if old {
                label.line_through()
            } else {
                label.font_weight(FontWeight::SEMIBOLD)
            });
        }
        pill
    }

    /// The picture of one change. `compact` drops the fixed label column.
    pub(super) fn change_view(&self, c: &Change, n: usize, compact: bool) -> Stateful<Div> {
        let t = self.colors;
        let what = |w: &str| {
            let label = note(w.to_owned(), t.dim);
            if compact {
                label.flex_none()
            } else {
                label.w(px(132.)).flex_none()
            }
        };
        let mut line = row()
            .id(("change", n))
            .role(Role::ListItem)
            .aria_label(tr(speech(c)))
            .gap_2()
            .min_w_0()
            .flex_wrap();
        let sign = |icon: Icon| {
            row()
                .size(px(18.))
                .flex_none()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(rgb(t.border_hover))
                .child(icon.view(12., t.fg))
        };
        match c {
            Change::Set { what: w, old, new } => {
                if !w.is_empty() {
                    line = line.child(what(w));
                }
                line = line
                    .child(self.change_value(old, true))
                    .child(symbol(FLOW, 16., t.dim))
                    .child(self.change_value(new, false));
                if let (Some(a), Some(b)) = (number(old), number(new))
                    && a != b
                {
                    let up = b > a;
                    line = line.child(
                        row()
                            .gap(px(2.))
                            .flex_none()
                            .child(
                                if up { Icon::ArrowUp } else { Icon::ArrowDown }.view(12., t.dim),
                            )
                            .child(mono(
                                format!("{}{}", if up { "+" } else { "−" }, a.abs_diff(b)),
                                11.,
                                t.dim,
                            )),
                    );
                }
            }
            Change::Add {
                what: w,
                name,
                skill,
            }
            | Change::Remove {
                what: w,
                name,
                skill,
            } => {
                let added = matches!(c, Change::Add { .. });
                line = line.child(sign(if added { Icon::Plus } else { Icon::Minus }));
                if !w.is_empty() {
                    line = line.child(what(w));
                }
                line = line.child(match skill {
                    Some((id, passive)) if added => {
                        self.skill_name(id, *passive, true, t.surface, 12.5)
                    }
                    _ => {
                        let label = txt(name.clone(), 12.5, if added { t.fg } else { t.dim });
                        row().child(if added { label } else { label.line_through() })
                    }
                });
            }
            Change::Note(text) => {
                line = line
                    .child(Icon::InfoCircle.view(14., t.dim))
                    .child(note(text.clone(), t.fg).min_w_0());
            }
        }
        line
    }

    /// An applied item: its kind and subject over the changes it made.
    pub(super) fn detail_view(&self, d: &Detail, n: usize) -> Stateful<Div> {
        let t = self.colors;
        let mark = match d.tag.as_str() {
            "指定" => Some(Icon::PenSquare),
            "連動" => Some(Icon::ListTree),
            _ => None,
        };
        let mut head = row().gap_2().min_w_0();
        if !d.tag.is_empty() {
            head = head.child(
                row()
                    .gap_1()
                    .flex_none()
                    .px_2()
                    .h(px(22.))
                    .rounded(px(5.))
                    .bg(rgb(t.soft))
                    .when_some(mark, |r, m| r.child(m.view(12., t.fg)))
                    .child(txt(d.tag.clone(), 12., t.fg).font_weight(FontWeight::MEDIUM)),
            );
        }
        if !d.head.is_empty() {
            head = head.child(bold(d.head.clone(), 13., t.fg).min_w_0());
        }
        let mut card = col()
            .id(("detail-card", n))
            .role(Role::Group)
            .aria_label(tr(match (d.tag.is_empty(), d.head.is_empty()) {
                (true, _) => d.head.clone(),
                (false, true) => d.tag.clone(),
                (false, false) => format!("{}　{}", d.tag, d.head),
            }))
            .flex_none()
            .gap_2()
            .p_3()
            .bg(rgb(t.surface))
            .rounded_md()
            .border_1()
            .border_color(rgb(t.line))
            .child(head);
        for (k, c) in d.changes.iter().enumerate() {
            card = card.child(self.change_view(c, n * 64 + k, false));
        }
        card
    }

    /// A species portrait in a round frame.
    pub(super) fn pal_face(&self, id: &str, size: f32) -> Div {
        match self.dex.as_ref() {
            Some(dex) => self.dex_art(dex, Cat::Pal, id, size),
            None => row()
                .size(px(size))
                .flex_none()
                .justify_center()
                .rounded_full()
                .bg(rgb(self.colors.avatar))
                .child(
                    self.unknown_pic(size * 0.7)
                        .map(IntoElement::into_any_element)
                        .unwrap_or_else(|| {
                            Icon::Account.view(14., self.colors.dim).into_any_element()
                        }),
                ),
        }
    }

    /// A breeding route as small faces: the parent with the skill and its
    /// partner, a drawn arrow, the child; one group per step. `text` is the
    /// same route in words, read aloud.
    pub(super) fn breed_chain(&self, steps: &[RouteStep], text: String, n: usize) -> Stateful<Div> {
        let t = self.colors;
        let size = 22.;
        let sex = |male: Option<bool>| match male {
            Some(true) => self.pal_glyph(PalIcon::Male, 12.),
            Some(false) => self.pal_glyph(PalIcon::Female, 12.),
            None => None,
        };
        let face = |id: &str, male: Option<bool>| {
            row()
                .gap(px(1.))
                .flex_none()
                .child(self.pal_face(id, size))
                .when_some(sex(male), |r, m| r.child(m))
        };
        let mut chain = row()
            .id(("breed-chain", n))
            .role(Role::Group)
            .aria_label(tr(text))
            .gap_1()
            .flex_wrap()
            .items_center()
            .child(Icon::Egg.view(12., t.dim));
        for s in steps {
            chain = chain.child(
                row()
                    .gap_1()
                    .flex_none()
                    .px_1()
                    .py(px(2.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .child(face(&s.carrier, s.carrier_male))
                    .child(Icon::Plus.view(12., t.dim))
                    .child(face(&s.partner, s.carrier_male.map(|m| !m)))
                    .when(s.special, |r| r.child(symbol(SPARKLE, 12., t.dim)))
                    .child(symbol(FLOW, 12., t.dim))
                    .child(self.pal_face(&s.child, size)),
            );
        }
        chain
    }
}
