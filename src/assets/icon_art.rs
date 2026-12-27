//! Prepare the game's small UI textures for display at any size.
//!
//! A master is made once per texture. Marks and symbols (`mark`, `symbol`)
//! are cut to their visible part and redrawn into one square canvas with
//! the same clear margin, upscaled in premultiplied alpha with their edges
//! rebuilt sharp; pictures (`master_at`) keep their canvas and are upscaled
//! and sharpened. Each displayed size is then resampled from the master,
//! because the renderer has no mipmaps and a large texture drawn small would
//! alias.
use image::imageops::{self, FilterType};
use image::{Rgba, Rgba32FImage, RgbaImage};

/// The side of every mark's and symbol's square master.
pub const MARK: u32 = 256;

/// The clear border on each side of a mark's master, as a share of its
/// side. The game's marks come with anything from no border to half the
/// canvas; redrawn into the same box they all show at one size.
const MARGIN: f32 = 0.04;

/// Give fully transparent texels the colour of their visible neighbours.
/// Filtering then never pulls in the black stored under DXT transparency,
/// which would show as a dark fringe.
pub fn bleed(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    // 0: unvisited, 1: current ring, 2: colours fixed in a previous ring.
    // Finish each ring together so adjacent new pixels never bias one another.
    let mut state: Vec<u8> = img
        .pixels()
        .map(|p| if p[3] == 0 { 0 } else { 2 })
        .collect();
    let neighbours = |x: u32, y: u32| {
        (y.saturating_sub(1)..=(y + 1).min(h - 1)).flat_map(move |ny| {
            (x.saturating_sub(1)..=(x + 1).min(w - 1))
                .map(move |nx| (nx, ny, (ny * w + nx) as usize))
        })
    };
    let mut ring = Vec::new();
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] == 0 && neighbours(x, y).any(|(_, _, i)| state[i] == 2) {
            ring.push((x, y));
            state[(y * w + x) as usize] = 1;
        }
    }
    let mut next = Vec::new();
    while !ring.is_empty() {
        for &(x, y) in &ring {
            let mut sum = [0u32; 3];
            let mut n = 0;
            for (nx, ny, i) in neighbours(x, y) {
                match state[i] {
                    0 => {
                        state[i] = 1;
                        next.push((nx, ny));
                    }
                    2 => {
                        let p = img.get_pixel(nx, ny);
                        for c in 0..3 {
                            sum[c] += u32::from(p[c]);
                        }
                        n += 1;
                    }
                    _ => {}
                }
            }
            let p = img.get_pixel_mut(x, y);
            for c in 0..3 {
                p[c] = (sum[c] / n) as u8;
            }
        }
        for (x, y) in ring.drain(..) {
            state[(y * w + x) as usize] = 2;
        }
        std::mem::swap(&mut next, &mut ring);
    }
}

#[cfg(test)]
#[test]
fn colour_spreads_synchronously_without_changing_transparency() {
    for (w, h) in [(3, 1), (9, 7), (127, 32)] {
        let mut img = RgbaImage::new(w, h);
        bleed(&mut img);
        assert!(img.as_raw().iter().all(|v| *v == 0));
        img.get_pixel_mut(0, 0).0 = [255, 100, 10, 1];
        img.get_pixel_mut(w - 1, 0).0 = [0, 10, 60, 255];
        bleed(&mut img);
        assert_eq!(img.get_pixel(w / 2, 0).0, [127, 55, 35, 0]);
        assert_eq!(img.get_pixel(w / 2, h - 1)[3], 0);
        assert_eq!(img.get_pixel(0, 0).0, [255, 100, 10, 1]);
    }
}

fn premultiply(img: &RgbaImage) -> Rgba32FImage {
    Rgba32FImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        let a = f32::from(p[3]) / 255.;
        let c = |i: usize| f32::from(p[i]) / 255. * a;
        Rgba([c(0), c(1), c(2), a])
    })
}

fn straight(img: &Rgba32FImage) -> RgbaImage {
    let mut out = RgbaImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        let a = p[3].clamp(0., 1.);
        let c = |i: usize| {
            if a <= 0. {
                0
            } else {
                ((p[i] / a).clamp(0., 1.) * 255.).round() as u8
            }
        };
        let alpha = (a * 255.).round() as u8;
        if alpha == 0 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([c(0), c(1), c(2), alpha])
        }
    });
    bleed(&mut out);
    out
}

/// The high-resolution master of a picture (a face or an item), its canvas
/// kept: upscaled by up to four times, to at most `cap` pixels on the longer
/// side, and its widened edges sharpened. Faces and item icons are drawn at
/// most about 94 logical pixels wide, so 192 pixels covers a display at
/// twice the scale.
pub fn master_at(mut src: RgbaImage, cap: u32) -> RgbaImage {
    let (w, h) = src.dimensions();
    let long = w.max(h).max(1);
    bleed(&mut src);
    let target = (long * 4).min(cap);
    if target <= long {
        return src;
    }
    let f = target as f32 / long as f32;
    let (tw, th) = ((w * target).div_ceil(long), (h * target).div_ceil(long));
    let up = imageops::resize(&premultiply(&src), tw, th, FilterType::CatmullRom);
    // Unsharp mask in premultiplied alpha: an anti-aliased source edge is
    // about one texel wide, so it spans `f` pixels after the upscale.
    let soft = imageops::blur(&up, 0.5 * f);
    let amount = 1.2;
    let sharp = Rgba32FImage::from_fn(tw, th, |x, y| {
        let (u, b) = (up.get_pixel(x, y), soft.get_pixel(x, y));
        let a = (u[3] + amount * (u[3] - b[3])).clamp(0., 1.);
        let c = |i: usize| (u[i] + amount * (u[i] - b[i])).clamp(0., a);
        Rgba([c(0), c(1), c(2), a])
    });
    straight(&sharp)
}

/// Resample a master so its longer side is `side` pixels.
pub fn fit(master: &RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = master.dimensions();
    let long = w.max(h).max(1);
    let side = side.max(1);
    if side == long {
        return master.clone();
    }
    let (tw, th) = (
        (w * side).div_ceil(long).max(1),
        (h * side).div_ceil(long).max(1),
    );
    straight(&imageops::resize(
        &premultiply(master),
        tw,
        th,
        FilterType::Lanczos3,
    ))
}

/// The master of a coloured mark (a status mark, an element, a work or a
/// rank): its visible part redrawn `MARK` pixels square with the common
/// margin. Edges are rebuilt sharp; a mark the game draws with a glow
/// (the boss and rare marks, the rank star) keeps it around a sharp body.
pub fn mark(src: RgbaImage) -> RgbaImage {
    let glow = glows(&src);
    redraw(src, glow, false)
}

/// As `mark`, but the whole canvas is fitted rather than the visible part.
/// For a set whose members the game places in one frame, like the rank
/// arrows: one to three chevrons, all as wide and on the same line.
pub fn mark_in_canvas(src: RgbaImage) -> RgbaImage {
    let glow = glows(&src);
    redraw(src, glow, true)
}

/// The master of a one-colour symbol given as white with its coverage as
/// alpha: as `mark`, with every edge sharp, so a symbol the game stores
/// soft (the 24 px status marks) draws as crisply as the rest.
pub fn symbol(coverage: RgbaImage) -> RgbaImage {
    redraw(coverage, false, false)
}

/// Whether the mark has a halo: faint texels well away from its body.
/// An anti-aliased edge has its faint texels next to opaque ones.
fn glows(src: &RgbaImage) -> bool {
    let (w, h) = src.dimensions();
    let a = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
            0
        } else {
            src.get_pixel(x as u32, y as u32)[3]
        }
    };
    let (mut far, mut seen) = (0u32, 0u32);
    for y in 0..i64::from(h) {
        for x in 0..i64::from(w) {
            let v = a(x, y);
            if v > 8 {
                seen += 1;
            }
            if !(8..128).contains(&v) {
                continue;
            }
            let near = (-2..=2).any(|dy| (-2..=2).any(|dx| a(x + dx, y + dy) >= 230));
            if !near {
                far += 1;
            }
        }
    }
    far >= 4 && far * 100 >= seen * 3
}

/// One channel of a premultiplied image, sampled with Catmull-Rom at a
/// point in texel coordinates. Outside the image is clear.
fn cubic(data: &[[f32; 4]], w: u32, h: u32, u: f32, v: f32) -> [f32; 4] {
    let weight = |t: f32| {
        let t = t.abs();
        if t < 1. {
            1.5 * t * t * t - 2.5 * t * t + 1.
        } else if t < 2. {
            -0.5 * t * t * t + 2.5 * t * t - 4. * t + 2.
        } else {
            0.
        }
    };
    let (x0, y0) = (u.floor() as i64, v.floor() as i64);
    let mut out = [0f32; 4];
    for dy in -1..=2 {
        let y = y0 + dy;
        if y < 0 || y >= i64::from(h) {
            continue;
        }
        let wy = weight(v - y as f32);
        for dx in -1..=2 {
            let x = x0 + dx;
            if x < 0 || x >= i64::from(w) {
                continue;
            }
            let k = weight(u - x as f32) * wy;
            let p = data[(y as u32 * w + x as u32) as usize];
            for c in 0..4 {
                out[c] += p[c] * k;
            }
        }
    }
    out
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The body of `src` (alpha above 48, so a faint shadow or glow does not
/// shrink it), or its whole canvas when `canvas`, scaled to fill a `MARK`
/// square inside the margin. A glow reaching past the margin fades out
/// before the canvas edge instead of being cut. Alpha is smoothed a little and
/// put through a steep curve at one half, which rebuilds the source's
/// one-texel edge as a sharp outline at the new size; `glow` keeps the
/// soft alpha wherever it is higher, so a halo survives.
fn redraw(mut src: RgbaImage, glow: bool, canvas: bool) -> RgbaImage {
    let (w, h) = src.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in src.enumerate_pixels() {
        if p[3] > 48 || canvas {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x0 > x1 || y0 > y1 {
        return RgbaImage::new(MARK, MARK);
    }
    bleed(&mut src);
    let data: Vec<[f32; 4]> = src
        .pixels()
        .map(|p| {
            let a = f32::from(p[3]) / 255.;
            [
                f32::from(p[0]) / 255. * a,
                f32::from(p[1]) / 255. * a,
                f32::from(p[2]) / 255. * a,
                a,
            ]
        })
        .collect();
    let long = (x1 - x0 + 1).max(y1 - y0 + 1) as f32;
    let f = MARK as f32 * (1. - 2. * MARGIN) / long;
    let (cx, cy) = ((x0 + x1 + 1) as f32 / 2., (y0 + y1 + 1) as f32 / 2.);
    let half = MARK as f32 / 2.;
    let up = Rgba32FImage::from_fn(MARK, MARK, |x, y| {
        let u = cx + (x as f32 + 0.5 - half) / f - 0.5;
        let v = cy + (y as f32 + 0.5 - half) / f - 0.5;
        let p = cubic(&data, w, h, u, v);
        let a = p[3].clamp(0., 1.);
        Rgba([p[0].clamp(0., a), p[1].clamp(0., a), p[2].clamp(0., a), a])
    });
    // Smoothing by about a third of a source texel rounds off the texel
    // steps the cubic leaves on slopes; the curve's width then sets the
    // new edge to about two pixels of the master.
    let alpha = image::ImageBuffer::<image::Luma<f32>, Vec<f32>>::from_fn(MARK, MARK, |x, y| {
        image::Luma([up.get_pixel(x, y)[3]])
    });
    let soft = imageops::blur(&alpha, (0.33 * f).max(0.5));
    let k = (1. / f).clamp(0.02, 0.25);
    // Colour comes from the upscale, spread under its clear pixels, so a
    // rebuilt edge that reaches past the soft one has its neighbours' hue.
    let mut out = straight(&up);
    let fade = MARK as f32 * 0.03;
    for (x, y, p) in out.enumerate_pixels_mut() {
        let a = up.get_pixel(x, y)[3];
        let crisp = smoothstep(0.46 - k, 0.46 + k, soft.get_pixel(x, y)[0]);
        let a = if glow { crisp.max(a) } else { crisp };
        let edge = (x.min(y).min(MARK - 1 - x).min(MARK - 1 - y) as f32 + 0.5) / fade;
        p[3] = (a * edge.min(1.) * 255.).round() as u8;
    }
    out
}

/// `master` drawn `side` pixels wide over a soft shadow of itself, for a
/// pale glyph on a pale ground. Unlike a rim, the edge stays the game's.
/// The shadow spills `shadow_pad(side)` pixels past each side.
pub fn shadow_pad(side: u32) -> u32 {
    ((side as f32) * 0.09).round().max(1.) as u32 + 1
}

pub fn shadowed(master: &RgbaImage, side: u32, color: [u8; 3], strength: f32) -> RgbaImage {
    let pad = shadow_pad(side);
    let radius = i64::from(pad) - 1;
    let inner = fit(master, side.max(1));
    let (w, h) = (inner.width() + 2 * pad, inner.height() + 2 * pad);
    let drop = (radius / 3).max(1);
    // Alpha of the glyph, placed and dropped a little, then box-blurred twice.
    let mut a = vec![0f32; (w * h) as usize];
    for (x, y, px) in inner.enumerate_pixels() {
        let (tx, ty) = (x + pad, (y + pad) as i64 + drop);
        if ty < i64::from(h) {
            a[(ty as u32 * w + tx) as usize] = f32::from(px[3]) / 255.;
        }
    }
    for _ in 0..2 {
        let mut b = vec![0f32; a.len()];
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let (mut sum, mut n) = (0., 0.);
                for d in -radius..=radius {
                    let xx = x + d;
                    if (0..i64::from(w)).contains(&xx) {
                        sum += a[(y * i64::from(w) + xx) as usize];
                    }
                    n += 1.;
                }
                b[(y * i64::from(w) + x) as usize] = sum / n;
            }
        }
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let (mut sum, mut n) = (0., 0.);
                for d in -radius..=radius {
                    let yy = y + d;
                    if (0..i64::from(h)).contains(&yy) {
                        sum += b[(yy * i64::from(w) + x) as usize];
                    }
                    n += 1.;
                }
                a[(y * i64::from(w) + x) as usize] = sum / n;
            }
        }
    }
    RgbaImage::from_fn(w, h, |x, y| {
        let sa = (a[(y * w + x) as usize] * strength * 1.6).min(strength);
        let top = if x >= pad && y >= pad && x - pad < inner.width() && y - pad < inner.height() {
            *inner.get_pixel(x - pad, y - pad)
        } else {
            Rgba([0, 0, 0, 0])
        };
        let ta = f32::from(top[3]) / 255.;
        let out = ta + sa * (1. - ta);
        if out <= 0. {
            return Rgba([0, 0, 0, 0]);
        }
        let mix = |c: u8, s: u8| {
            ((f32::from(c) * ta + f32::from(s) * sa * (1. - ta)) / out)
                .round()
                .clamp(0., 255.) as u8
        };
        Rgba([
            mix(top[0], color[0]),
            mix(top[1], color[1]),
            mix(top[2], color[2]),
            (out * 255.).round() as u8,
        ])
    })
}

/// Mean perceived lightness (0 to 1) of the visible pixels. A light glyph
/// needs a dark rim to stand out on a light background.
pub fn lightness(img: &RgbaImage) -> f32 {
    let (mut sum, mut weight) = (0., 0.);
    for p in img.pixels() {
        let a = f32::from(p[3]) / 255.;
        let l =
            (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.;
        sum += l * a;
        weight += a;
    }
    if weight > 0. { sum / weight } else { 0. }
}

/// `img` resampled to `side` pixels with a rim of `color` around its shape,
/// `width` pixels wide, fully inside the square.
pub fn rimmed(master: &RgbaImage, side: u32, width: f32, color: [u8; 3]) -> RgbaImage {
    let pad = width.ceil() as u32;
    let inner = fit(master, side.saturating_sub(2 * pad).max(1));
    let (w, h) = (inner.width() + 2 * pad, inner.height() + 2 * pad);
    let alpha = |x: i64, y: i64| -> f32 {
        let (x, y) = (x - i64::from(pad), y - i64::from(pad));
        if x < 0 || y < 0 || x >= i64::from(inner.width()) || y >= i64::from(inner.height()) {
            0.
        } else {
            f32::from(inner.get_pixel(x as u32, y as u32)[3]) / 255.
        }
    };
    let reach = pad as i64;
    let mut out = RgbaImage::from_fn(w, h, |x, y| {
        // Grey-scale dilation with a disc, anti-aliased at its border.
        let mut rim: f32 = 0.;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                let cover = (width + 0.5 - d).clamp(0., 1.);
                if cover > 0. {
                    rim = rim.max(alpha(x as i64 + dx, y as i64 + dy) * cover);
                }
            }
        }
        // Firm up the rim where the glyph's own edge or glow is faint.
        let rim = (rim / 0.6).min(1.) * 0.92;
        let (fx, fy) = (x as i64 - i64::from(pad), y as i64 - i64::from(pad));
        let top = if fx >= 0
            && fy >= 0
            && fx < i64::from(inner.width())
            && fy < i64::from(inner.height())
        {
            *inner.get_pixel(fx as u32, fy as u32)
        } else {
            Rgba([0, 0, 0, 0])
        };
        let ta = f32::from(top[3]) / 255.;
        let a = ta + rim * (1. - ta);
        if a <= 0. {
            return Rgba([0, 0, 0, 0]);
        }
        let mix = |i: usize| {
            ((f32::from(top[i]) * ta + f32::from(color[i]) * rim * (1. - ta)) / a).round() as u8
        };
        Rgba([mix(0), mix(1), mix(2), (a * 255.).round() as u8])
    });
    bleed(&mut out);
    out
}

/// Multiply every pixel by `color` (0xRRGGBB).
pub fn tinted(img: &RgbaImage, color: u32) -> RgbaImage {
    let [_, r, g, b] = color.to_be_bytes();
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for (c, m) in p.0.iter_mut().zip([r, g, b]) {
            *c = ((u16::from(*c) * u16::from(m) + 127) / 255) as u8;
        }
    }
    out
}

/// The awakening aura of the character slot, one frame of its loop.
///
/// The game draws `ring` (T_UI_BlurCircle_AuraMask_2) and a material that
/// scrolls `noise` (T_eff_attention_material_01) through the same mask. The
/// widget tints the ring image yellow-orange and the material pale gold
/// (`Overlay_Awakening`: Image_10 and Image_71). Here the ring is scaled onto the portrait
/// edge and the noise shapes wisps outside it. `phase` runs from 0 to 1
/// over one loop: the noise streams outward and drifts round, so the wisps
/// sway and the last frame joins the first. The portrait circle spans
/// `1 / (1 + 2 * AURA_REACH)` of the returned square.
pub fn aura(ring: &RgbaImage, noise: &RgbaImage, phase: f32) -> Option<RgbaImage> {
    let (rw, rh) = ring.dimensions();
    let (nw, nh) = noise.dimensions();
    if rw < 16 || rh != rw || nw < 16 || nh < 16 {
        return None;
    }
    // The radius at which the ring's alpha peaks, averaged over four rays.
    let c = rw as f32 / 2.;
    let mut radius = 0.;
    for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
        let mut best = (0u8, 0.);
        for step in 0..rw / 2 {
            let x = (c as i64 + dx * i64::from(step)).clamp(0, i64::from(rw) - 1) as u32;
            let y = (c as i64 + dy * i64::from(step)).clamp(0, i64::from(rh) - 1) as u32;
            let a = ring.get_pixel(x, y)[3];
            if a > best.0 {
                best = (a, step as f32 + 0.5);
            }
        }
        if best.0 == 0 {
            return None;
        }
        radius += best.1 / 4.;
    }
    let side = MARK;
    let r = side as f32 / 2. / (1. + 2. * AURA_REACH);
    let sample_noise = |u: f32, v: f32| -> f32 {
        let x = (u.rem_euclid(1.) * nw as f32) as u32 % nw;
        let y = (v.rem_euclid(1.) * nh as f32) as u32 % nh;
        f32::from(noise.get_pixel(x, y)[0]) / 255.
    };
    let ring_alpha = |d: f32, theta: f32| -> f32 {
        // Sample the ring texture where its own radius maps to `r`.
        let rr = d * radius;
        let x = c + rr * theta.cos();
        let y = c + rr * theta.sin();
        if x < 0. || y < 0. || x >= rw as f32 || y >= rh as f32 {
            return 0.;
        }
        f32::from(ring.get_pixel(x as u32, y as u32)[3]) / 255.
    };
    let mut out = RgbaImage::from_fn(side, side, |x, y| {
        let (dx, dy) = (
            x as f32 + 0.5 - side as f32 / 2.,
            y as f32 + 0.5 - side as f32 / 2.,
        );
        let d = (dx * dx + dy * dy).sqrt() / r;
        let theta = dy.atan2(dx);
        if d < 0.93 {
            return Rgba([255, 255, 255, 0]);
        }
        let u = theta / std::f32::consts::TAU + 0.5;
        // Two octaves of the game's noise around the circle make the wisps.
        // Whole-number steps per loop keep the tiled noise seamless.
        let n = 0.65 * sample_noise(u * 3. + phase, 0.35 + 0.6 * (d - 1.) - phase)
            + 0.35 * sample_noise(u * 7. + 0.4 - 2. * phase, 0.7 - 0.9 * (d - 1.) - 2. * phase);
        let n = ((n - 0.25) / 0.55).clamp(0., 1.);
        let n = n * n * (3. - 2. * n);
        // Wisps reach up to the edge of the square, fading to nothing there.
        let reach = 2. * AURA_REACH * (0.35 + 0.65 * n);
        let glow = if d >= 1. {
            (1. - (d - 1.) / reach).clamp(0., 1.).powf(1.6) * (0.6 + 0.4 * n)
        } else {
            // A soft brightening just inside the portrait's edge.
            ((d - 0.93) / 0.07).clamp(0., 1.).powi(2) * 0.5
        };
        let ring = ring_alpha(d, theta);
        let a = (ring + glow).clamp(0., 1.);
        // The ring in its yellow-orange, the wisps in their pale gold.
        let k = if ring + glow > 0. {
            glow / (ring + glow)
        } else {
            1.
        };
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k).round() as u8;
        Rgba([
            mix(AURA_RING[0], AURA_WISP[0]),
            mix(AURA_RING[1], AURA_WISP[1]),
            mix(AURA_RING[2], AURA_WISP[2]),
            (a * 255.).round() as u8,
        ])
    });
    bleed(&mut out);
    Some(out)
}

/// Frames in one loop of the aura, and the loop's length. The game's
/// material scrolls its noise at 0.3 a second.
pub const AURA_FRAMES: u8 = 40;
/// The widget's tints, linear (1, 0.7, 0) and (1, 0.85, 0.5), in sRGB.
const AURA_RING: [u8; 3] = [0xff, 0xda, 0x00];
const AURA_WISP: [u8; 3] = [0xff, 0xec, 0xbc];
pub const AURA_LOOP_MS: u64 = 3_300;

/// How far the aura reaches beyond the portrait, as a fraction of its
/// diameter. The character slot pads its aura overlay outward by 6 px.
pub const AURA_REACH: f32 = 0.12;
