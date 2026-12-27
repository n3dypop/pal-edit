//! Shape Japanese and Latin in the same line without changing its text or
//! indices. System fallbacks on Windows cannot select app-private fonts.
use gpui::{prelude::*, *};
use std::ops::Range;

const JAPANESE: &str = "M PLUS 1";

thread_local! {
    // Built once per editor frame. Hover cards and canvas text are drawn
    // separately but must use the same advances as the main view.
    static PERCENT: std::cell::Cell<u8> = const { std::cell::Cell::new(100) };
}

pub(crate) fn begin_frame(window: &Window, setting: crate::TextSize) {
    let viewport = window.viewport_size();
    PERCENT.set(setting.percent(viewport.width.into(), viewport.height.into()));
}

/// Keep caption floors and align type to half pixels. Spacing, icons and
/// input targets stay in logical pixels at the native display scale.
pub(crate) fn font_px(base: f32) -> Pixels {
    let percent = PERCENT.get();
    if percent == 100 {
        return px(base);
    }
    let scaled = (base * f32::from(percent) / 50.).round() / 2.;
    px(scaled.max(base.min(10.5)))
}

pub(crate) fn install(cx: &App) {
    use std::borrow::Cow;
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/Geist-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/Geist-SemiBold.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/GeistMono-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/MPLUS1[wght].ttf")),
        ])
        .expect("load bundled Pal Edit fonts");
}

fn japanese(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30ff | 0x31f0..=0x31ff | 0x3400..=0x9fff | 0xf900..=0xfaff |
        0xff01..=0xff0f | 0xff1a..=0xff20 | 0xff3b..=0xff40 | 0xff5b..=0xff9f)
}

// Use byte lengths for GPUI, including when an IME or a highlighted word
// straddles a change of script. Other locales keep their own Han glyphs.
fn append(out: &mut Vec<TextRun>, text: &str, base: TextRun, ja: bool) {
    if !ja || text.is_ascii() {
        if !text.is_empty() {
            out.push(base);
        }
        return;
    }
    let mut start = 0;
    let mut jp = false;
    let mut push = |len, jp| {
        let mut part = base.clone();
        part.len = len;
        if jp {
            part.font.family = JAPANESE.into();
            part.font.weight = if part.font.weight >= FontWeight::MEDIUM {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            };
        }
        out.push(part);
    };
    for (i, c) in text.char_indices() {
        let next = japanese(c);
        if next != jp {
            if i > start {
                push(i - start, jp);
            }
            start = i;
            jp = next;
        }
    }
    if start < text.len() {
        push(text.len() - start, jp);
    }
}

pub(crate) fn runs(text: &str, base: TextRun) -> Vec<TextRun> {
    let mut out = Vec::with_capacity(1);
    append(&mut out, text, base, !pal_edit::i18n::active());
    out
}

/// GPUI estimates the truncation point using the container's font. Match
/// its Japanese advances even when the shaped text also contains Geist.
pub(crate) fn block(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let ja = !text.is_ascii() && !pal_edit::i18n::active() && text.chars().any(japanese);
    div()
        .when(ja, |d| d.font_family(JAPANESE))
        .child(Label::new(text))
}

#[derive(IntoElement)]
pub(crate) struct Label {
    text: SharedString,
    marks: Vec<(Range<usize>, HighlightStyle)>,
}

impl Label {
    pub(crate) fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            marks: Vec::new(),
        }
    }

    pub(crate) fn with_highlights(
        mut self,
        marks: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
    ) -> Self {
        self.marks.extend(marks);
        self
    }
}

impl RenderOnce for Label {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let ja = !pal_edit::i18n::active();
        let text = self.text;
        if !ja || text.is_ascii() {
            return StyledText::new(text).with_highlights(self.marks);
        }
        let mut style = window.text_style();
        if style.font_family == JAPANESE {
            style.font_family = "Geist".into();
        }
        let mut out = Vec::with_capacity(self.marks.len() + 1);
        let mut pos = 0;
        for (range, mark) in self.marks {
            if pos < range.start {
                append(
                    &mut out,
                    &text[pos..range.start],
                    style.to_run(range.start - pos),
                    ja,
                );
            }
            let emphasis = style.clone().highlight(mark);
            pos = range.end;
            append(
                &mut out,
                &text[range.clone()],
                emphasis.to_run(range.len()),
                ja,
            );
        }
        if pos < text.len() {
            append(&mut out, &text[pos..], style.to_run(text.len() - pos), ja);
        }
        StyledText::new(text).with_runs(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{JAPANESE, append};
    use gpui::{FontWeight, TextStyle, font};

    #[test]
    fn mixed_text_preserves_byte_offsets_digits_and_weight() {
        let sample = "技 #007　孵化Lv.80";
        let mut base = TextStyle::default().to_run(sample.len());
        base.font = font("Geist Mono");
        base.font.weight = FontWeight::SEMIBOLD;
        let mut out = Vec::new();
        append(&mut out, sample, base.clone(), true);
        let mut start = 0;
        let mut parts = Vec::new();
        for run in out {
            let stop = start + run.len;
            parts.push((&sample[start..stop], run.font.family, run.font.weight));
            start = stop;
        }
        assert_eq!(
            parts,
            [
                ("技", JAPANESE.into(), FontWeight::MEDIUM),
                (" #007", "Geist Mono".into(), FontWeight::SEMIBOLD),
                ("　孵化", JAPANESE.into(), FontWeight::MEDIUM),
                ("Lv.80", "Geist Mono".into(), FontWeight::SEMIBOLD)
            ]
        );
        let mut other = Vec::new();
        append(&mut other, sample, base, false);
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].font.family, "Geist Mono");
    }
}
