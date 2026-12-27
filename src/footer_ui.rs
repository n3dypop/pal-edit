//! Local lighting for the status bar. Changes share the editor's effect clock.
use super::*;
use lighting::{Signal, flare, glow, icon_halo};
use skill_ui::with_alpha;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct FooterLights {
    status: Signal<&'static str>,
    theme: Signal<Theme>,
    counts: [Signal<usize>; 3],
}

impl FooterLights {
    pub(super) fn observe(
        &mut self,
        label: &'static str,
        theme: Theme,
        counts: [usize; 3],
        animate: bool,
    ) {
        let now = animate.then(Instant::now);
        self.status.observe(label, now);
        self.theme.observe(theme, now);
        for (signal, count) in self.counts.iter_mut().zip(counts) {
            signal.observe(count, now);
        }
    }
}

const FOOTER_ICON: f32 = 16.;

fn lit_icon(icon: Icon, ink: u32, tint: u32, intensity: f32) -> Div {
    let view = icon.view(FOOTER_ICON, ink);
    if intensity <= 0. {
        return view;
    }
    view.rounded_full().shadow(icon_halo(tint, intensity))
}

impl Editor {
    pub(super) fn status_light(&self, ink: u32, tint: u32) -> (Div, Option<f32>) {
        let phase = self.status_phase(self.footer_lights.status.started, 0.96);
        let strength = phase.map_or(0., flare);
        let dot = div()
            .relative()
            .flex_none()
            .size(px(6.))
            .rounded_full()
            .bg(rgb(ink))
            .when_some(phase, |d, p| {
                let radius = 1. + 7. * (1. - (1. - p).powi(2));
                d.shadow(vec![glow(tint, strength * 0.9, 7., 2.)])
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .bg(with_alpha(tint, strength)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-radius))
                            .left(px(-radius))
                            .size(px(6. + 2. * radius))
                            .rounded_full()
                            .border_1()
                            .border_color(with_alpha(tint, 0.52 * strength)),
                    )
            });
        (dot, phase)
    }

    pub(super) fn count_light(&self, index: usize, label: &str, value: usize) -> Div {
        let t = self.colors;
        let phase = self.status_phase(self.footer_lights.counts[index].started, 0.65);
        row()
            .flex_none()
            .gap_1()
            .child(txt(label.to_owned(), 11., t.dim))
            .child(mono(grouped(value), 11., t.fg).when_some(phase, |d, p| {
                d.rounded_full()
                    .shadow(vec![glow(t.fg, 0.21 * flare(p), 6., 1.)])
            }))
    }

    pub(super) fn theme_light(&self, theme: Theme, icon: Icon) -> Div {
        let t = self.colors;
        if theme != self.theme {
            return icon.view(FOOTER_ICON, t.dim);
        }
        let (ink, tint) = match (theme, self.light_ground()) {
            (Theme::Light, true) => (0x874500, 0xffad21),
            (Theme::Light, false) => (0xffe6a9, 0xffb53d),
            (Theme::Dark, true) => (0x264489, 0x5689ff),
            (Theme::Dark, false) => (0xe1edff, 0x78acff),
            (Theme::System, _) => (t.fg, t.dim),
        };
        let power = self
            .status_phase(self.footer_lights.theme.started, 0.85)
            .map_or(0., flare);
        lit_icon(icon, ink, tint, 0.56 + 0.42 * power)
    }

    pub(super) fn mode_status(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let extended = self.mode == Mode::Cheat;
        let (icon, ink, tint) = if extended {
            (
                Icon::LightningBolt,
                t.gold,
                if self.light_ground() {
                    0xf49b14
                } else {
                    0xffb454
                },
            )
        } else if self.light_ground() {
            (Icon::Shield, 0x1c5fbb, 0x64a5ff)
        } else {
            (Icon::Shield, 0xb6ddff, 0x59b6ff)
        };
        let power = self.status_phase(self.mode_pulse, 0.75).map_or(0., flare);
        // The solid shield masks more of the halo's bright centre than
        // the bolt. Compensate without changing its falloff or timing.
        let intensity = (0.55 + 0.43 * power) * if extended { 1. } else { 1.4 };
        row()
            .id("editor-mode")
            .flex_none()
            .gap_1p5()
            .on_hover(cx.listener(|e, over: &bool, _, cx| {
                if *over && e.animate {
                    e.mode_pulse = Some(Instant::now());
                    cx.notify();
                }
            }))
            .child(lit_icon(icon, ink, tint, intensity))
            .child(txt(mode_name(extended), 12., t.fg))
    }
}

/// Reflect a status change along the one-pixel top rule, behind the theme controls.
pub(super) fn reflection(tint: u32, p: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let width = f32::from(b.size.width);
            let span = (0.16 * width).min(190.);
            let center = width * (1. - (1. - p).powi(2));
            let peak = linear_color_stop(with_alpha(tint, 0.66 * flare(p)), 0.);
            let clear = linear_color_stop(with_alpha(tint, 0.), 1.);
            window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                for (x, angle) in [(center - span, 270.), (center, 90.)] {
                    let origin = b.origin + point(px(x), px(0.));
                    let bounds = Bounds::new(origin, size(px(span), px(1.)));
                    window.paint_quad(fill(bounds, linear_gradient(angle, peak, clear)));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::{FooterLights, Theme};

    #[test]
    fn only_changed_fields_light_up_and_redraws_do_not_restart_them() {
        let mut lights = FooterLights::default();
        lights.observe("ready", Theme::Dark, [50, 0, 0], true);
        assert!(lights.status.started.is_none());
        assert!(lights.theme.started.is_none());
        lights.observe("busy", Theme::Dark, [50, 1, 0], true);
        let at = lights.status.started.unwrap();
        assert_eq!(lights.counts[1].started, Some(at));
        assert!(lights.counts[0].started.is_none());
        assert!(lights.counts[2].started.is_none());
        lights.observe("busy", Theme::Light, [50, 1, 0], true);
        assert_eq!(lights.status.started, Some(at));
        assert!(lights.theme.started.is_some());
    }

    #[test]
    fn disabled_motion_clears_active_lights_without_replaying_them() {
        let mut lights = FooterLights::default();
        lights.observe("busy", Theme::Light, [50, 1, 0], true);
        lights.observe("ready", Theme::Dark, [50, 0, 1], true);
        for enabled in [false, true] {
            lights.observe("ready", Theme::Dark, [50, 0, 1], enabled);
            assert!(lights.status.started.is_none());
            assert!(lights.theme.started.is_none());
            assert!(lights.counts.iter().all(|s| s.started.is_none()));
        }
    }
}
