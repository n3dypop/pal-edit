//! Shared timing and light falloff for the editor.
use super::*;
use skill_ui::with_alpha;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Signal<T> {
    pub(super) current: Option<T>,
    pub(super) started: Option<Instant>,
}

impl<T: Copy + PartialEq> Signal<T> {
    pub(super) fn observe(&mut self, value: T, now: Option<Instant>) {
        let old = self.current.replace(value);
        if now.is_none() || old.is_some_and(|old| old != value) {
            self.started = now;
        }
    }
}

pub(super) fn glow(color: u32, strength: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), with_alpha(color, strength).into())
        .blur_radius(px(blur))
        .spread_radius(px(spread))
}

// A quick rise and a longer fall, with no abrupt brightness step at either end.
pub(super) fn flare(p: f32) -> f32 {
    let x = (p / 0.2).min((1. - p) / 0.8).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

pub(super) fn inside_light(t: Palette) -> Vec<BoxShadow> {
    vec![glow(t.fg, if t.surface > 0x808080 { 0.16 } else { 0.24 }, 8., 1.).inset()]
}

pub(super) fn icon_halo(tint: u32, intensity: f32) -> Vec<BoxShadow> {
    vec![
        glow(tint, intensity * 0.52, 10., 1.),
        glow(tint, intensity * 0.64, 5., -2.),
    ]
}

/// Use a white core with a neutral edge on paper, soft white on dark panels.
pub(super) fn mono_halo(light: bool, strength: f32) -> Vec<BoxShadow> {
    if light {
        vec![
            glow(0x000000, strength * 0.70, 9., 1.),
            glow(0xffffff, strength * 3.0, 5., -1.),
        ]
    } else {
        icon_halo(0xffffff, strength)
    }
}

/// Put light behind the art, leaving the card's focus ring and marks clear.
pub(super) fn artwork(art: Div, light: bool, selected: bool, pulse: f32) -> Div {
    let power = if selected { 0.21 + 0.10 * pulse } else { 0. };
    art.when(selected, |d| d.shadow(mono_halo(light, power)))
        .group_hover("art-card", move |d| {
            d.shadow(mono_halo(light, if selected { power + 0.04 } else { 0.14 }))
        })
}

impl Palette {
    /// Anchor the glow to the existing underline, not the whole tab.
    pub(super) fn tab_light(self, active: bool) -> Div {
        let power = if self.surface > 0x808080 { 0.16 } else { 0.30 };
        let line = move |a| vec![glow(self.fg, a, 6., 0.5)];
        div()
            .absolute()
            .bottom(px(-2.))
            .left_0()
            .right_0()
            .h(px(2.))
            .rounded_full()
            .when(active, |d| d.shadow(line(power)))
            .group_hover("section-tab", move |d| {
                d.shadow(line(if active { power * 1.2 } else { power * 0.6 }))
            })
    }

    pub(super) fn category_count(self, count: usize, active: bool) -> Div {
        let light = self.surface > 0x808080;
        mono(
            count.to_string(),
            11.,
            if active { self.fg } else { self.dim },
        )
        .flex_none()
        .rounded_full()
        .when(active, |d| d.shadow(mono_halo(light, 0.13)))
        .group_hover("category", move |d| {
            d.shadow(mono_halo(light, if active { 0.17 } else { 0.10 }))
        })
    }
}

impl Editor {
    pub(super) fn status_phase(&self, start: Option<Instant>, seconds: f32) -> Option<f32> {
        let phase = start
            .filter(|_| self.animate)
            .map(|at| at.elapsed().as_secs_f32() / seconds)
            .filter(|p| *p < 1.);
        if phase.is_some() {
            self.effects.moving.set(true);
        }
        phase
    }
}

/// Short feedback shares the frame clock with the visible animated artwork.
/// A new edit supersedes old highlights. Repainting never restarts a cue.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cue {
    Pal(usize),
    Level,
    Talent(usize),
    Soul(usize),
    Work(usize),
    Rank,
    Wake,
    Skill(Field, usize),
    Proof,
    Setting(usize),
    Saved,
}

pub(crate) struct Effects {
    epoch: Instant,
    pub(super) moving: std::cell::Cell<bool>,
    tick_pending: bool,
    effect_drawn: Instant,
    tick_asked: Instant,
    flash: Option<(Instant, Option<usize>, Vec<Cue>)>,
}
impl Default for Effects {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            epoch: now,
            moving: Default::default(),
            tick_pending: false,
            effect_drawn: now,
            tick_asked: now,
            flash: None,
        }
    }
}
impl Effects {
    pub(crate) fn reset(&mut self) {
        self.flash = None;
    }
    pub(crate) fn show(&mut self, cue: Cue, animate: bool) {
        self.flash = animate.then(|| (Instant::now(), None, vec![cue]));
    }

    pub(crate) fn changed(&mut self, id: usize, a: &Stats, b: &Stats, animate: bool) {
        self.reset();
        if !animate || a == b {
            return;
        }
        let mut cues = vec![];
        if a.level != b.level {
            cues.push(Cue::Level);
        }
        let (old, new) = (&a.training, &b.training);
        if old.awakened != new.awakened {
            cues.push(Cue::Wake);
        }
        if old.rank != new.rank || old.progress != new.progress {
            cues.push(Cue::Rank);
        }
        for (i, (x, y)) in a.iv.iter().zip(b.iv).enumerate() {
            if *x != y {
                cues.push(Cue::Talent(i));
            }
        }
        for (i, (x, y)) in old.souls.iter().zip(new.souls).enumerate() {
            if *x != y {
                cues.push(Cue::Soul(i));
            }
        }
        for (i, (x, y)) in old.work.iter().zip(new.work).enumerate() {
            if *x != y {
                cues.push(Cue::Work(i));
            }
        }
        for field in [Field::Passive, Field::Equipped, Field::Learned] {
            let previous = field.values(a);
            for (i, value) in field.values(b).iter().enumerate() {
                if previous.get(i) != Some(value) {
                    cues.push(Cue::Skill(field, i));
                }
            }
        }
        if cues.is_empty() {
            cues.push(Cue::Pal(id));
        }
        self.flash = Some((Instant::now(), Some(id), cues));
    }
    pub(crate) fn history_change(&mut self, id: usize, a: &Stats, b: &Stats, animate: bool) {
        self.changed(id, a, b, animate);
        // History returns to the roster. Training fields may no longer be on screen.
        if let Some((_, _, cues)) = &mut self.flash
            && !cues.contains(&Cue::Pal(id))
        {
            cues.push(Cue::Pal(id));
        }
    }
    pub(super) fn begin_frame(&mut self, animate: bool, selected: Option<usize>) {
        if !animate
            || self.flash.as_ref().is_some_and(|(start, owner, cues)| {
                owner.is_some() && *owner != selected
                    || start.elapsed().as_secs_f32() >= duration(cues)
            })
        {
            self.reset();
        }
    }
}

fn duration(cues: &[Cue]) -> f32 {
    if cues.contains(&Cue::Saved) {
        0.78
    } else {
        0.36
    }
}

impl Editor {
    pub(super) fn cue_phase(&self, cue: Cue) -> Option<f32> {
        let (start, _, cues) = self.effects.flash.as_ref()?;
        if !cues.contains(&cue) {
            return None;
        }
        self.status_phase(Some(*start), duration(cues))
    }
    pub(super) fn pulse(&self, cue: Cue) -> f32 {
        self.cue_phase(cue).map_or(0., flare)
    }
    pub(super) fn lit_value(&self, d: Div, cue: Cue) -> Div {
        let strength = self.pulse(cue);
        d.when(strength > 0., |d| {
            d.rounded_md()
                .shadow(mono_halo(self.light_ground(), strength * 0.24))
        })
    }
    /// Milliseconds into the game's looping effects, or None when they are
    /// still. A moving effect asks for the next frame; see `next_effect_frame`.
    pub(super) fn effect_ms(&self) -> Option<u64> {
        if !self.animate {
            return None;
        }
        self.effects.moving.set(true);
        Some(self.effects.epoch.elapsed().as_millis() as u64)
    }

    /// Redraw for the next effect frame while a moving effect is on screen,
    /// in step with the display and at most about 60 times a second (the
    /// whole window is rebuilt each time, in about 4 ms).
    pub(super) fn next_effect_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.effects.moving.take() || self.effects.tick_pending {
            return;
        }
        self.effects.tick_pending = true;
        self.effects.tick_asked = std::time::Instant::now();
        Self::await_effect_frame(window, cx);
    }

    /// Ask again for an effect frame that is overdue. A frame that comes
    /// while the app is busy (a native dialog is open) runs none of its
    /// callbacks and drops them, which would leave the effects still, or
    /// moving only when something else redraws the window.
    pub(crate) fn effect_watch(&mut self, cx: &mut Context<Self>) {
        if self.effects.tick_pending
            && self.effects.tick_asked.elapsed() > std::time::Duration::from_millis(250)
        {
            self.effects.tick_pending = false;
            cx.notify();
        }
    }

    fn await_effect_frame(window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |e, window, cx| {
            // A faster display skips refreshes rather than doubling the work.
            if e.effects.effect_drawn.elapsed() < std::time::Duration::from_millis(12) {
                Self::await_effect_frame(window, cx);
                return;
            }
            e.effects.effect_drawn = std::time::Instant::now();
            e.effects.tick_pending = false;
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Cue, Effects};
    use std::time::Duration;

    #[test]
    fn short_feedback_expires_and_never_replays_on_reenable() {
        let mut fx = Effects::default();
        fx.show(Cue::Saved, true);
        fx.begin_frame(false, None);
        fx.begin_frame(true, None);
        assert!(fx.flash.is_none());
        fx.show(Cue::Proof, false);
        assert!(fx.flash.is_none());
        fx.show(Cue::Level, true);
        fx.flash.as_mut().unwrap().1 = Some(1);
        fx.begin_frame(true, Some(2));
        assert!(fx.flash.is_none());
        fx.show(Cue::Proof, true);
        fx.flash.as_mut().unwrap().0 -= Duration::from_secs(1);
        fx.begin_frame(true, None);
        assert!(fx.flash.is_none());
    }
}
