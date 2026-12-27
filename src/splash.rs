//! The opening screen. The app's icon plays a short scene, drawn from
//! `icon/pal-edit.svg` itself: the wrench stands up beside the egg, wobbles,
//! tips over and knocks on the shell, which cracks where it lands. Meanwhile
//! the game and the start-up save load, and on the first start with a game
//! build the faces are prepared from the game's files. When all that is
//! done the drawing settles into the app icon in the header.
use super::*;
use skill_ui::with_alpha;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const ICON: &str = include_str!("../icon/pal-edit.svg");

/// The icon's size on the opening screen, in points.
const SIDE: f32 = 200.;
/// The icon fades in and rises into place.
const ARRIVE: f32 = 0.35;
/// The wrench stands upright, then wobbles.
const WOBBLE: f32 = 0.5;
/// It starts to tip over...
const TIP: f32 = 0.78;
/// ...and knocks on the egg.
const KNOCK: f32 = 1.1;
/// Everything has come to rest.
const REST: f32 = 1.85;
/// The shortest the screen shows, so the knock is always seen.
const LEAST: f32 = 2.05;
/// The last part of the flight is a short dissolve into the native icon.
const FLIGHT: f32 = 0.84;
const LAND: f32 = 0.80;
const HEADER_SIDE: f32 = 32.;

/// Where the wrench's handle meets the ground, and the turn that stands
/// it upright, in the icon's inner drawing (`translate(-136 -136)` space).
const FOOT: (f32, f32) = (231., 234.);
const UPRIGHT: f32 = 18.;
/// Where the egg rests on the ground.
const EGG_FOOT: (f32, f32) = (75., 232.);
/// Where the wrench's head meets the shell, which the knock marks fly from.
const KNOCK_AT: (f32, f32) = (160., 40.);

pub(crate) struct Splash {
    start: Instant,
    done: Option<Instant>,
    still: bool,
    target: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The icon's drawing without its tile, with the moving parts left to
    /// fill in.
    scene: Option<String>,
    drawn_scene: Option<(u32, u32, u32, Arc<RenderImage>)>,
}

impl Splash {
    /// `still` shows the finished icon without movement, for when the
    /// preference keeps the interface still.
    pub(crate) fn new(still: bool) -> Self {
        Self {
            start: Instant::now(),
            done: None,
            still,
            target: Rc::default(),
            scene: scene(ICON),
            drawn_scene: None,
        }
    }

    /// For checking: as if shown `shown` ago, and finished `finished` ago.
    #[allow(dead_code)]
    pub(crate) fn rewind(&mut self, shown: Duration, finished: Option<Duration>) {
        let now = Instant::now();
        self.start = now - shown;
        self.done = finished.map(|f| now - f);
    }

    pub(crate) fn departing(&self) -> bool {
        self.done.is_some()
    }

    fn phase(&self) -> f32 {
        match self.done {
            None => 0.,
            Some(_) if self.still => 1.,
            Some(at) => (at.elapsed().as_secs_f32() / FLIGHT).min(1.),
        }
    }

    pub(super) fn header_opacity(&self) -> f32 {
        // Wait until the moving picture has cleared the app name.
        smooth((self.phase() - LAND) / 0.14)
    }

    fn images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.drawn_scene.map(|(_, _, _, i)| i).into_iter()
    }
}

/// The icon's egg and wrench without the tile, enlarged to fill the
/// square, with `@WRENCH@`, `@EGG@`, `@CRACK@`, `@KNOCK@` and `@HALO@` left
/// to fill in. The halo is a rim behind the egg and the wrench, so their
/// black outlines still part them from a dark screen.
/// None when the drawing has changed so that these no longer fit.
fn scene(icon: &str) -> Option<String> {
    const TILE: &str = "  <use href=\"#tile\" fill=\"#000\" opacity=\"0.3\" transform=\"translate(0 3)\" filter=\"url(#drop)\"/>\n  <use href=\"#tile\" fill=\"url(#face)\"/>\n";
    const INSIDE: &str = "<g clip-path=\"url(#inside)\">";
    const PLACE: &str = "translate(128 132) scale(0.74) translate(-136 -136)";
    const EGG: &str = "<g transform=\"translate(104 132) rotate(16)\">";
    const CRACK: &str = "<g fill=\"none\" stroke-linejoin=\"round\" stroke-linecap=\"round\">";
    const WRENCH: &str = "<g transform=\"translate(176 66) rotate(72)\">";
    const END: &str = "    </g>\n  </g>\n</svg>";
    let once = |s: &str| icon.matches(s).count() == 1;
    let place = format!("<g transform=\"{PLACE}\">");
    if ![TILE, INSIDE, &place, EGG, CRACK, WRENCH, END]
        .into_iter()
        .all(once)
    {
        return None;
    }
    let (ex, ey) = EGG_FOOT;
    let (fx, fy) = FOOT;
    Some(
        icon.replace(TILE, "")
            .replace(INSIDE, "<g>")
            .replace(
                &place,
                &format!(
                    "<g transform=\"translate(128 134) scale(0.9) translate(-136 -136)\">\n      <g fill=\"@HALO@\" stroke=\"@HALO@\" stroke-width=\"18\" stroke-linejoin=\"round\"><g transform=\"rotate(@EGG@ {ex} {ey}) translate(104 132) rotate(16)\"><use href=\"#egg\"/></g><g transform=\"rotate(@WRENCH@ {fx} {fy}) translate(176 66) rotate(72)\" mask=\"url(#jaw)\"><circle r=\"31\"/><rect x=\"20\" y=\"-14\" width=\"156\" height=\"28\" rx=\"14\"/></g></g>"
                ),
            )
            .replace(
                "  <defs>",
                "  <defs>\n    <mask id=\"spread\" maskUnits=\"userSpaceOnUse\" x=\"-150\" y=\"-150\" width=\"300\" height=\"300\"><circle cx=\"62\" cy=\"-76\" r=\"@CRACK@\" fill=\"#fff\"/></mask>",
            )
            .replace(
                EGG,
                &format!("<g transform=\"rotate(@EGG@ {ex} {ey}) translate(104 132) rotate(16)\">"),
            )
            .replace(CRACK, &CRACK.replace('>', " mask=\"url(#spread)\">"))
            .replace(
                WRENCH,
                &format!(
                    "<g transform=\"rotate(@WRENCH@ {fx} {fy}) translate(176 66) rotate(72)\">"
                ),
            )
            .replace(END, &format!("@KNOCK@{END}")),
    )
}

/// Where the scene is `t` seconds in: the wrench's and the egg's turns in
/// degrees, how far the crack has spread, and the knock mark, 0 to 1 while
/// it shows.
fn pose(t: f32) -> (f32, f32, f32, Option<f32>) {
    let wrench = if t < WOBBLE {
        UPRIGHT
    } else if t < TIP {
        // A small rock on its foot before it goes.
        let s = (t - WOBBLE) / (TIP - WOBBLE);
        UPRIGHT + 2.2 * (std::f32::consts::TAU * s).sin() * (1. - s)
    } else if t < KNOCK {
        // Falling: slow at first, quickest as it lands.
        let s = (t - TIP) / (KNOCK - TIP);
        UPRIGHT * (1. - s * s)
    } else {
        // Two small bounces off the shell.
        let u = t - KNOCK;
        3.2 * (-5. * u).exp() * (std::f32::consts::TAU * 2.8 * u).sin().abs()
    };
    let after = (t - KNOCK).max(0.);
    let egg = if t < KNOCK {
        0.
    } else {
        -2.4 * (-4.5 * after).exp() * (std::f32::consts::TAU * 2.6 * after).sin()
    };
    let crack = if t < KNOCK {
        0.
    } else {
        let s = (after / 0.24).min(1.);
        170. * (1. - (1. - s).powi(3))
    };
    let knock = (t >= KNOCK && after < 0.32).then_some(after / 0.32);
    (wrench, egg, crack, knock)
}

/// Short strokes flying off where the wrench's head meets the shell, in
/// the icon's inner drawing, which the scene puts them in, drawn in `ink`.
fn knock_mark(p: f32, ink: &str) -> String {
    let (cx, cy) = KNOCK_AT;
    let ease = 1. - (1. - p).powi(2);
    let fade = if p < 0.55 { 1. } else { 1. - (p - 0.55) / 0.45 };
    let mut out = format!(
        "<g stroke=\"{ink}\" stroke-width=\"7\" stroke-linecap=\"round\" opacity=\"{fade:.3}\">"
    );
    for degrees in [228f32, 268., 308.] {
        let (s, c) = degrees.to_radians().sin_cos();
        let (near, far) = (14. + 12. * ease, 24. + 20. * ease);
        out += &format!(
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\"/>",
            cx + c * near,
            cy + s * near,
            cx + c * far,
            cy + s * far
        );
    }
    out + "</g>\n"
}

/// The SVG drawn `side` pixels square, as straight (not premultiplied) RGBA.
pub(super) fn raster(svg: &str, side: u32) -> Option<image::RgbaImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut out = image::RgbaImage::new(side, side);
    for (to, from) in out.pixels_mut().zip(pixmap.pixels()) {
        let c = from.demultiply();
        *to = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(out)
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn flight_side(phase: f32) -> f32 {
    let u = smooth(phase / LAND);
    // The bare drawing fills more of its square than the tiled header art.
    let end = HEADER_SIDE * (0.74 / 0.90);
    SIDE + (end - SIDE) * (u + 0.25 * u * (1. - u))
}

/// The logo lifts a little ahead of its horizontal travel. Interpolating
/// between the actual layout rectangles keeps the arc inside the window
/// even when the user resizes it or moves it to a different display.
fn flight_rect(from: Bounds<Pixels>, to: Bounds<Pixels>, phase: f32) -> Bounds<Pixels> {
    let u = smooth(phase / LAND);
    let arc = u * (1. - u);
    let delta = to.center() - from.center();
    let center = from.center() + point(delta.x * u, delta.y * (u + 0.42 * arc));
    let side = px(flight_side(phase));
    Bounds::new(center - point(side, side) * 0.5, size(side, side))
}

impl Editor {
    /// Capture the destination in prepaint, before the overlay paints in
    /// the same frame. Reserve the slot until the flying artwork arrives.
    pub(super) fn header_logo(&self) -> Div {
        let slot = div()
            .relative()
            .size(px(HEADER_SIDE))
            .flex_none()
            .children(self.app_icon(HEADER_SIDE));
        let Some(splash) = &self.splash else {
            return slot;
        };
        let target = splash.target.clone();
        slot.child(
            canvas(move |b, _, _| target.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
    }

    /// Keep the loading cover until both the scene and loading have finished.
    pub(crate) fn splash(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let splash = self.splash.as_mut()?;
        let t = splash.start.elapsed().as_secs_f32();
        let ready = !self.busy && self.pending_world.is_none();
        let least = if splash.still { 0. } else { LEAST };
        if splash.done.is_none() && ready && t >= least {
            splash.done = Some(Instant::now());
        }
        let phase = splash.phase();
        if phase >= 1. {
            let gone = self.splash.take()?;
            for image in gone.images() {
                cx.drop_image(image, Some(window));
            }
            return None;
        }
        window.request_animation_frame();
        let colors = self.colors;
        // Rasterize at the actual display size to preserve the thin outlines
        // as the logo approaches the small header slot.
        let side = ((flight_side(phase) * self.scale).round() as u32).clamp(16, 1024);
        let scene_t = if splash.still { REST } else { t.min(REST) };
        // 60 steps a second while it moves; one picture once it rests.
        let frame = (scene_t * 60.).round() as u32;
        let halo = halo(colors.base, colors.fg);
        // The knock marks stand on the screen itself, so they take its ink.
        let ink = if halo == u32::MAX {
            "#000".to_owned()
        } else {
            format!("#{:06x}", colors.fg)
        };
        if splash
            .drawn_scene
            .as_ref()
            .is_none_or(|(s, f, h, _)| (*s, *f, *h) != (side, frame, halo))
            && let Some(scene) = splash.scene.as_deref()
        {
            let (wrench, egg, crack, knock) = pose(frame as f32 / 60.);
            let svg = scene
                .replace("@WRENCH@", &format!("{wrench:.3}"))
                .replace("@EGG@", &format!("{egg:.3}"))
                .replace("@CRACK@", &format!("{crack:.2}"))
                .replace(
                    "@KNOCK@",
                    &knock.map(|p| knock_mark(p, &ink)).unwrap_or_default(),
                )
                .replace(
                    "@HALO@",
                    &if halo == u32::MAX {
                        "none".into()
                    } else {
                        format!("#{halo:06x}")
                    },
                );
            if let Some(picture) = raster(&svg, side)
                && let Some((_, _, _, old)) =
                    splash
                        .drawn_scene
                        .replace((side, frame, halo, image_source(picture)))
            {
                cx.drop_image(old, Some(window));
            }
        }
        let arrive = if splash.still {
            1.
        } else {
            motion::ease_out((t / ARRIVE).min(1.))
        };
        let mut icon = div().relative().size(px(SIDE)).flex_none();
        if let Some((_, _, _, scene)) = &splash.drawn_scene {
            let image = scene.clone();
            let target = splash.target.clone();
            let landed = smooth((phase - LAND) / (1. - LAND));
            // The moving image uses its original layout box as the source.
            icon = icon.opacity(1. - landed).child(
                canvas(
                    |_, _, _| {},
                    move |from, _, window, _| {
                        let rect = target.get().map_or(from, |to| flight_rect(from, to, phase));
                        if phase > 0. {
                            let arrival = lighting::flare((phase - 0.75) / 0.25);
                            let strength = 0.11 * smooth(phase / 0.25) + 0.16 * arrival;
                            let radius = rect.size.width * 0.5;
                            // Feather the list underneath the logo, then
                            // briefly brighten its silver rim on arrival.
                            let blur = 9. + f32::from(radius) * 0.32;
                            window.paint_drop_shadows(
                                rect,
                                Corners::all(radius),
                                &[
                                    lighting::glow(colors.base, 0.8 * (1. - arrival), blur, 14.),
                                    lighting::glow(colors.fg, strength, blur, 2.),
                                ],
                            );
                        }
                        let _ = window.paint_image(rect, rect, Corners::default(), image, 0, false);
                    },
                )
                .absolute()
                .inset_0(),
            );
        } else if let Some(fallback) = self.app_icon(SIDE) {
            icon = icon.opacity(1. - smooth(phase / LAND)).child(fallback);
        }
        let caption = 1. - smooth(phase / 0.24);
        let cover = 1. - smooth((phase - 0.44) / 0.48);
        let progress = &self.art_progress;
        let (made, total) = (progress.done.load(Relaxed), progress.total.load(Relaxed));
        let status = if total > 0 && made < total {
            let stage = pal_edit::prepare::Stage::ALL
                .get(progress.stage.load(Relaxed))
                .copied()
                .unwrap_or(pal_edit::prepare::Stage::Art);
            format!("初回の準備　{}　{made} / {total}", stage.label())
        } else if self.busy {
            self.notice.to_string()
        } else {
            String::new()
        };
        let bar = (total > 0 && made < total).then(|| {
            div()
                .w(px(260.))
                .h(px(4.))
                .rounded_full()
                .bg(rgb(colors.line))
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(rgb(colors.fg))
                        .w(px(260. * made as f32 / total as f32)),
                )
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(with_alpha(colors.base, cover))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_4()
                        .mt(px(12. * (1. - arrive)))
                        .opacity(arrive)
                        .child(icon)
                        .child(bold("Pal Edit", 30., colors.fg).opacity(caption)),
                )
                .child(
                    div()
                        .mt_6()
                        .h(px(40.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .opacity(arrive * caption)
                        .child(txt(status, 13., colors.dim))
                        .children(bar),
                ),
        )
    }
}

/// The rim's colour on a dark screen, a little lighter than the ground;
/// `u32::MAX` (none) on a light one, where the outlines show by themselves.
fn halo(base: u32, fg: u32) -> u32 {
    let channel = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
    let light = |c: u32| 0.299 * channel(c, 16) + 0.587 * channel(c, 8) + 0.114 * channel(c, 0);
    if light(base) > 128. {
        return u32::MAX;
    }
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let mixed = channel(base, shift) + 0.2 * (channel(fg, shift) - channel(base, shift));
        out | ((mixed.round() as u32) << shift)
    })
}

#[cfg(test)]
mod tests {
    use super::{Duration, HEADER_SIDE, LAND, SIDE, Splash, flight_rect};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn logo_shrinks_into_the_measured_header_slot() {
        let from = Bounds::new(point(px(540.), px(237.5)), size(px(SIDE), px(SIDE)));
        for (x, y) in [(20., 10.5), (37.5, 15.)] {
            let to = Bounds::new(point(px(x), px(y)), size(px(HEADER_SIDE), px(HEADER_SIDE)));
            let mut prev = flight_rect(from, to, 0.);
            assert_eq!(prev, from);
            for i in 1..=100 {
                let rect = flight_rect(from, to, i as f32 / 100.);
                assert!(rect.size.width <= prev.size.width);
                assert_eq!(rect.size.width, rect.size.height);
                assert!(rect.center().x <= prev.center().x && rect.center().y <= prev.center().y);
                assert!(rect.origin.x >= px(0.) && rect.origin.y >= px(0.));
                prev = rect;
            }
            assert_eq!(prev, flight_rect(from, to, LAND));
            assert_eq!(prev.center(), to.center());
            assert!(prev.size.width > px(0.) && prev.size.width <= to.size.width);
        }
    }

    #[test]
    fn still_logo_waits_only_for_loading() {
        let mut splash = Splash::new(true);
        assert_eq!(splash.phase(), 0.);
        splash.rewind(Duration::ZERO, Some(Duration::ZERO));
        assert_eq!(splash.phase(), 1.);
    }
}
