//! A glass card for tooltips. The renderer cannot sample what lies behind
//! an element, so the glass is built from what it can draw: a nearly opaque
//! fill in the theme's own surface colour, light from the accent falling
//! through the top left, and a rim drawn per device pixel from the card's
//! rounded shape: a sharp highlight on the lit edges, a faint one on the far
//! edges and a darker band where the edge would bend the light.
//!
//! With Windows transparency effects off or high contrast on, the card is an
//! opaque surface with a solid border. With motion off, it appears at once.
use super::*;
use std::cell::{Cell, RefCell};
use std::time::Instant;

pub(super) const RADIUS: f32 = 12.;
const APPEAR_MS: f32 = 200.;

#[derive(Clone, Copy)]
struct Mode {
    clear: bool,
    moving: bool,
}

thread_local! {
    static MODE: Cell<Mode> = const { Cell::new(Mode { clear: true, moving: true }) };
    /// The last rims drawn, by size, scale, accent and ground.
    static RIMS: RefCell<Vec<(RimKey, Arc<RenderImage>)>> = const { RefCell::new(Vec::new()) };
}

/// Set once per frame from the preferences and Windows settings.
pub(super) fn set_mode(clear: bool, moving: bool) {
    MODE.with(|m| m.set(Mode { clear, moving }));
}

/// Whether effects may move (the preference and Windows' setting).
pub(super) fn moving() -> bool {
    MODE.with(Cell::get).moving
}

/// Keep variable-length content inside the window, with space for the
/// border, the entrance animation and the keyboard focus card's margin.
/// The trigger must let the pointer enter the card for wheel scrolling.
pub(super) fn scrollable(body: Div, window: &Window) -> Div {
    let height = f32::from(window.viewport_size().height);
    div().child(
        div()
            .id("card-scroll")
            .max_h(px((height - 28.).max(1.)))
            .overflow_y_scroll()
            .child(body.flex_none()),
    )
}

/// `body` on a glass card. `accent` tints the light inside it; `born` is
/// when the card was first shown, for its entrance.
pub(super) fn card(
    t: Palette,
    accent: Option<u32>,
    born: Instant,
    window: &mut Window,
    body: Div,
) -> Div {
    let mode = MODE.with(Cell::get);
    let progress = if mode.moving {
        (born.elapsed().as_secs_f32() * 1000. / APPEAR_MS).min(1.)
    } else {
        1.
    };
    if progress < 1. {
        window.request_animation_frame();
    }
    framed(t, accent, progress, body)
}

/// `body` on a glass card already in place, such as a list a button opens.
pub(super) fn still(t: Palette, accent: Option<u32>, body: Div) -> Div {
    framed(t, accent, 1., body)
}

fn framed(t: Palette, accent: Option<u32>, progress: f32, body: Div) -> Div {
    let mode = MODE.with(Cell::get);
    let light = t.surface > 0x808080;
    // Ease out: fast at first, settling into place.
    let eased = 1. - (1. - progress).powi(4);
    let frame = div()
        .relative()
        .top(px(5. * (1. - eased)))
        .opacity(if mode.clear { 0.15 + 0.85 * eased } else { 1. })
        .rounded(px(RADIUS));
    if !mode.clear {
        return frame
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.fg))
            .shadow_md()
            .child(body);
    }
    let shade = |a: f32| hsla(0., 0., 0., a);
    let accent = accent.unwrap_or(if light { 0x8a96a8 } else { 0x9aa8bc });
    frame
        .bg(rgba((t.surface << 8) | 0xf5))
        .border_1()
        .border_color(if light {
            hsla(0., 0., 0., 0.09)
        } else {
            hsla(0., 0., 1., 0.10)
        })
        .shadow(vec![
            BoxShadow::new(px(0.), px(14.), shade(if light { 0.16 } else { 0.55 }))
                .blur_radius(px(32.))
                .spread_radius(px(-6.)),
            BoxShadow::new(px(0.), px(2.), shade(if light { 0.10 } else { 0.35 }))
                .blur_radius(px(5.)),
        ])
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_rim(bounds, accent, light, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(body)
}

/// Secondary text on glass. The accent light under it is at most 16 % in
/// the light theme and 20 % in the dark one; these keep 4.5:1 above it
/// whatever lies behind the card.
pub(super) fn dim(t: Palette) -> u32 {
    if t.surface > 0x808080 {
        0x575757
    } else {
        0xb8b8b8
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RimKey {
    w: u32,
    h: u32,
    radius: u32,
    accent: u32,
    light: bool,
}

fn paint_rim(bounds: Bounds<Pixels>, accent: u32, light: bool, window: &mut Window) {
    let scale = window.scale_factor();
    let (w, h) = (
        (f32::from(bounds.size.width) * scale).round() as u32,
        (f32::from(bounds.size.height) * scale).round() as u32,
    );
    if w < 8 || h < 8 || w > 4096 || h > 4096 {
        return;
    }
    let key = RimKey {
        w,
        h,
        radius: (RADIUS * scale).round() as u32,
        accent,
        light,
    };
    let image = RIMS.with(|rims| {
        let mut rims = rims.borrow_mut();
        if let Some(n) = rims.iter().position(|(k, _)| *k == key) {
            let hit = rims.remove(n);
            rims.push(hit.clone());
            return hit.1;
        }
        let image = image_source(rim(key, scale));
        if rims.len() >= 8 {
            rims.remove(0);
        }
        rims.push((key, image.clone()));
        image
    });
    let _ = window.paint_image(bounds, bounds, Corners::all(px(RADIUS)), image, 0, false);
}

/// The light inside the glass and its rim, in straight-alpha RGBA.
fn rim(key: RimKey, scale: f32) -> image::RgbaImage {
    let (w, h) = (key.w as f32, key.h as f32);
    let r = key.radius as f32;
    let s = scale.max(1.);
    let rgb = |c: u32| {
        [
            ((c >> 16) & 255) as f32 / 255.,
            ((c >> 8) & 255) as f32 / 255.,
            (c & 255) as f32 / 255.,
        ]
    };
    let accent = rgb(key.accent);
    let white = [1., 1., 1.];
    let mix = |a: [f32; 3], b: [f32; 3], k: f32| {
        [
            a[0] + (b[0] - a[0]) * k,
            a[1] + (b[1] - a[1]) * k,
            a[2] + (b[2] - a[2]) * k,
        ]
    };
    // Light comes from the top left; this points toward it.
    let (lx, ly) = (-0.55f32, -0.835f32);
    let (glow, lit, far, dark) = if key.light {
        (0.16, 0.95, 0.55, 0.13)
    } else {
        (0.20, 0.42, 0.20, 0.30)
    };
    let rim_color = mix(white, accent, if key.light { 0.40 } else { 0.30 });
    let shade = if key.light {
        mix([0.; 3], accent, 0.35)
    } else {
        [0.; 3]
    };
    let (hw, hh) = (w / 2., h / 2.);
    // The accent light's source, above the top left corner.
    let (sx, sy, reach) = (w * 0.12, -h * 0.15, w.max(h) * 0.62);
    image::RgbaImage::from_fn(key.w, key.h, |x, y| {
        let (px_, py_) = (x as f32 + 0.5 - hw, y as f32 + 0.5 - hh);
        let (qx, qy) = (px_.abs() - (hw - r), py_.abs() - (hh - r));
        let outside = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt();
        let d = outside + qx.max(qy).min(0.) - r;
        let cover = (0.5 - d).clamp(0., 1.);
        if cover <= 0. {
            return image::Rgba([0, 0, 0, 0]);
        }
        // The outward normal of the nearest edge.
        let (nx, ny) = if qx > 0. && qy > 0. {
            (qx / outside, qy / outside)
        } else if qx > qy {
            (1., 0.)
        } else {
            (0., 1.)
        };
        let (nx, ny) = (nx * px_.signum(), ny * py_.signum());
        let facing = nx * lx + ny * ly;
        let depth = (-d).max(0.) / s;
        let line = (-(depth / 1.1).powi(2)).exp();
        let bevel = (-depth / 6.).exp();
        let band = (-((depth - 3.5) / 2.2).powi(2)).exp();
        let highlight = line * (0.22 + 0.78 * facing.max(0.).powf(1.4)) * lit
            + bevel * 0.30 * facing.max(0.).powi(2) * lit
            + line * far * (-facing).max(0.).powi(3);
        let darken = band * dark * (-facing).max(0.).powf(1.5);
        let (gx, gy) = (x as f32 - sx, y as f32 - sy);
        let light = glow * (-(gx * gx + gy * gy).sqrt() / reach).exp().powf(1.6);
        // Accent light, then the shaded band, then the highlight on top.
        let over = |(c, a): ([f32; 3], f32), (c2, a2): ([f32; 3], f32)| {
            let out = a2 + a * (1. - a2);
            if out <= 0. {
                return ([0.; 3], 0.);
            }
            let k = a2 / out;
            (mix(c, c2, k), out)
        };
        let mut paint = (accent, light.min(1.));
        paint = over(paint, (shade, darken.min(1.)));
        paint = over(paint, (rim_color, highlight.min(1.)));
        let (c, a) = paint;
        let a = a * cover;
        image::Rgba([
            (c[0] * 255.).round() as u8,
            (c[1] * 255.).round() as u8,
            (c[2] * 255.).round() as u8,
            (a * 255.).round() as u8,
        ])
    })
}

/// Whether Windows draws see-through effects and high contrast is off.
#[cfg(windows)]
pub(super) fn see_through() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    let mut contrast = HighContrast {
        size: size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: std::ptr::null_mut(),
    };
    // SAFETY: the call fills one HIGHCONTRASTW whose size is set in it.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.size,
            (&raw mut contrast).cast(),
            0,
        )
    };
    if ok != 0 && contrast.flags & 1 != 0 {
        return false;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut on: u32 = 1;
    let mut n = size_of::<u32>() as u32;
    // SAFETY: key and value are NUL-terminated; `on` holds the n bytes written.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("EnableTransparency").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut on).cast(),
            &mut n,
        )
    };
    rc != 0 || on != 0
}

#[cfg(not(windows))]
pub(super) fn see_through() -> bool {
    true
}
