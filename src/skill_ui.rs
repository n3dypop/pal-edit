//! Skill names are drawn with the installed game's rank or element.
//! Never use colour alone for a decision. The gate owns the enabled state.
use super::*;
use image::RgbaImage;
use pal_edit::assets::{Keys, NoneFlameArt, PrismArt, SkillArt, WorldTreeArt, icon_art};
use pal_edit::gate::Tone;

use std::cell::RefCell;
use std::collections::HashMap;

/// A game picture the editor draws: a skill rank or element, or a mark.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Pic {
    Skill(String),
    Mark(PalIcon),
    /// The lit rank star as a pale silhouette (#E5FBFF), the light the
    /// game runs through the stars (M_UI_ScrollInMask_Reflect).
    Shine,
    /// Between frame `.1` of a loop and the next, `.2` of `STEPS` along.
    Step(Looped, u8, u8),
}

/// A looping effect made of frames.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Looped {
    /// The awakening aura, `icon_art::aura`.
    Aura,
}

impl Looped {
    fn frames(self) -> u8 {
        match self {
            Self::Aura => icon_art::AURA_FRAMES,
        }
    }
    fn loop_ms(self) -> u64 {
        match self {
            Self::Aura => icon_art::AURA_LOOP_MS,
        }
    }
    fn frame(self, n: u8) -> Pic {
        Pic::Mark(match self {
            Self::Aura => PalIcon::Aura(n),
        })
    }
}

/// Steps drawn between two frames of a loop. The aura's frames are 82 ms
/// apart; blending adjacent ones lets them move at every redraw instead of
/// jumping at that rate.
const STEPS: u8 = 3;

/// Element glyph sizes, by where they stand. Beside a 12 to 14 px label
/// (a chip, a skill name, an element name):
pub(super) const ELEMENT_INLINE: f32 = 16.;
/// Alone on a square button of about 30 px (the element filters):
pub(super) const ELEMENT_BUTTON: f32 = 18.;
/// Leading a two-line list row, as in the guide's lists:
pub(super) const ELEMENT_ROW: f32 = 20.;

/// The game's pictures as high-resolution masters, and each one resampled
/// for every size and background it is drawn at. The renderer samples a
/// picture without mipmaps, so it must be drawn at its own pixel size.
#[derive(Default)]
pub(crate) struct SkillImages {
    masters: HashMap<Pic, (RgbaImage, bool)>,
    /// The element glyphs' labels: on a light ground every one has the
    /// dark rim, whatever its colour, so they all match in edge and size.
    elements: std::collections::HashSet<String>,
    /// The label of no element, whose symbol is the editor's own: drawn
    /// in the colour of the moving plate its moves carry.
    none: Option<String>,
    sized: RefCell<HashMap<Drawn, Arc<RenderImage>>>,
}
/// A picture as drawn: its side in device pixels, its edge (see `Edge`),
/// and the colour it is tinted with.
type Drawn = (Pic, u32, Edge, u32);

/// How a picture's edge is treated on its background.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Edge {
    Plain,
    /// A dark rim, for a light glyph on a light ground.
    Rim,
    /// A soft shadow under the glyph, for a pale mark on a pale portrait.
    Shadow,
}

/// The moving plate of a move of no element, on a light or dark ground.
fn liquid_color(light: bool) -> u32 {
    if light { 0xbfe9f7 } else { 0xe5fbff }
}

/// The ink of a name laid on the plate itself: dark on its pale tint in
/// both themes (over 9:1 on either shade).
pub(super) const PLATE_INK: u32 = 0x0d2a33;

/// What a move of no element lays under its row or card: the plate's
/// colour and, when the game's parts were read, its flame and lean.
#[derive(Clone)]
struct Plate {
    color: u32,
    flame: Option<Arc<NoneFlameArt>>,
}

/// The game's flame (`NoneFlameArt`) at the plate's edge, `side` px square
/// and centred `at` px down the box: its left half, its cut laid along the
/// edge, so its tongues lick out of the plate in the plate's colour.
#[derive(Clone)]
struct Flame {
    art: Arc<NoneFlameArt>,
    side: f32,
    at: f32,
    secs: f32,
    /// The ramp's direction across the square, from Rotate.
    dir: (f32, f32),
    /// The two layers' sway at `secs`.
    sway: (f32, f32),
}

impl Flame {
    fn new(art: &Arc<NoneFlameArt>, side: f32, at: f32, secs: f32) -> Self {
        use std::f32::consts::TAU;
        let turn = TAU * art.rotate;
        Self {
            art: art.clone(),
            side,
            at,
            secs,
            dir: (turn.sin(), turn.cos()),
            // The shader's own sways: one cycle in 20 s and in 100 s.
            sway: ((0.314_159 * secs).sin() + 0.2, (0.062_832 * secs).sin()),
        }
    }

    /// The noise map at `u`, `v`, wrapped and blended between pixels.
    fn noise(&self, u: f32, v: f32) -> f32 {
        let (w, h, noise) = (&self.art.noise.0, &self.art.noise.1, &self.art.noise.2);
        if *w == 0 || *h == 0 {
            return 0.;
        }
        let x = u.rem_euclid(1.) * *w as f32 - 0.5;
        let y = v.rem_euclid(1.) * *h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |a: f32, b: f32| {
            let a = (a as i64).rem_euclid(i64::from(*w)) as usize;
            let b = (b as i64).rem_euclid(i64::from(*h)) as usize;
            f32::from(noise.get(b * *w as usize + a).copied().unwrap_or(0)) / 255.
        };
        let top = at(x0, y0) * (1. - fx) + at(x0 + 1., y0) * fx;
        let bottom = at(x0, y0 + 1.) * (1. - fx) + at(x0 + 1., y0 + 1.) * fx;
        top * (1. - fy) + bottom * fy
    }

    /// How far into the flame `u`, `v` (0..1 across and down its square)
    /// lies: above 0 inside. M_UI_Fire's compiled pixel shader: two layers
    /// of the noise map at half its width across, scrolling sideways at
    /// their speeds and swaying, multiplied; plus 0.4 of the ramp; times
    /// the falloff to the rim and 5; lit where that passes 1 - ramp.
    fn inside(&self, u: f32, v: f32) -> f32 {
        let t = self.secs;
        let [s1, s2] = self.art.speeds;
        let n1 = self.noise(0.5 * u + self.art.offset + t * s1, v + self.sway.0);
        let n2 = self.noise(0.5 * u + t * s2, v + self.sway.1);
        let ramp = (u - 0.5) * self.dir.0 + (v - 0.5) * self.dir.1 + 0.5;
        let rim = 1. - (2. * u - 1.).hypot(2. * v - 1.);
        (n1 * n2 + 0.4 * ramp) * rim * 5. - (1. - ramp)
    }

    /// How far the flame reaches left of its cut on the row `y` px down
    /// the box, in px: from the cut outward while lit, to where it goes
    /// dark between two samples.
    fn reach(&self, y: f32) -> f32 {
        let v = 0.5 + (y - self.at) / self.side;
        if !(0.0..1.).contains(&v) {
            return 0.;
        }
        let mut last = self.inside(0.5, v);
        if last <= 0. {
            return 0.;
        }
        let steps = (self.side / 2.).ceil() as usize;
        for i in 1..=steps {
            let next = self.inside((0.5 - i as f32 / self.side).max(0.), v);
            if next <= 0. {
                return (i - 1) as f32 + last / (last - next);
            }
            last = next;
        }
        steps as f32
    }
}

/// A picture made for an art (by address) and three numbers.
type Made<T> = RefCell<Vec<((usize, u32, u32, u32), T)>>;

thread_local! {
    /// World-tree hazes, by their art, colour, strength and size.
    static HAZES: Made<Haze> = const { RefCell::new(Vec::new()) };
    /// Rare passives' patterns, by their art and colour.
    static PATTERNS: Made<Arc<RenderImage>> = const { RefCell::new(Vec::new()) };
}

/// A picture made once from `make` and kept by `key`, the last `keep`.
fn made<T: Clone>(
    store: &'static std::thread::LocalKey<Made<T>>,
    key: (usize, u32, u32, u32),
    keep: usize,
    make: impl FnOnce() -> T,
) -> T {
    store.with(|made| {
        let mut made = made.borrow_mut();
        if let Some((_, v)) = made.iter().find(|(k, _)| *k == key) {
            return v.clone();
        }
        let v = make();
        if made.len() >= keep {
            made.remove(0);
        }
        made.push((key, v.clone()));
        v
    })
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// An animation channel's value at `t` seconds, eased between its keys.
fn keyed(keys: &Keys, t: f32) -> f32 {
    let Some(first) = keys.first() else {
        return 0.;
    };
    if t <= first.0 {
        return first.1;
    }
    for w in keys.windows(2) {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        if t <= t1 {
            return v0 + (v1 - v0) * smooth(t0, t1, t);
        }
    }
    keys[keys.len() - 1].1
}

/// A picture's pixels in the renderer's byte order, with straight alpha.
fn bgra(w: u32, h: u32, f: impl Fn(u32, u32) -> (u32, f32)) -> image::Frame {
    image::Frame::new(RgbaImage::from_fn(w, h, |x, y| {
        let (color, a) = f(x, y);
        let [_, r, g, b] = color.to_be_bytes();
        image::Rgba([b, g, r, (a.clamp(0., 1.) * 255.).round() as u8])
    }))
}

/// The world-tree haze's frames over a box, looping.
#[derive(Clone)]
struct Haze {
    frames: Arc<RenderImage>,
    count: usize,
    loop_secs: f32,
}

/// The noise's depth repeats every `HAZE_DEPTH` cells, so the haze loops.
const HAZE_DEPTH: i32 = 4;
const HAZE_FPS: f32 = 8.;

/// 3D gradient noise with the quintic fade M_UI_Dissolve_0's compiled
/// shader uses, repeating every `HAZE_DEPTH` cells in depth.
fn gradient_noise(x: f32, y: f32, z: f32) -> f32 {
    const DIRS: [[f32; 3]; 12] = [
        [1., 1., 0.],
        [-1., 1., 0.],
        [1., -1., 0.],
        [-1., -1., 0.],
        [1., 0., 1.],
        [-1., 0., 1.],
        [1., 0., -1.],
        [-1., 0., -1.],
        [0., 1., 1.],
        [0., -1., 1.],
        [0., 1., -1.],
        [0., -1., -1.],
    ];
    let hash = |i: i32, j: i32, k: i32| {
        let k = k.rem_euclid(HAZE_DEPTH);
        let mut h = (i as u32).wrapping_mul(0x8da6_b343)
            ^ (j as u32).wrapping_mul(0xd816_3841)
            ^ (k as u32).wrapping_mul(0xcb1a_b31f);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        DIRS[(h % 12) as usize]
    };
    let (i, j, k) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - i, y - j, z - k);
    let fade = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let (i, j, k) = (i as i32, j as i32, k as i32);
    let dot = |a: i32, b: i32, c: i32| {
        let g = hash(i + a, j + b, k + c);
        g[0] * (fx - a as f32) + g[1] * (fy - b as f32) + g[2] * (fz - c as f32)
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x0 = lerp(
        lerp(dot(0, 0, 0), dot(1, 0, 0), u),
        lerp(dot(0, 1, 0), dot(1, 1, 0), u),
        v,
    );
    let x1 = lerp(
        lerp(dot(0, 0, 1), dot(1, 0, 1), u),
        lerp(dot(0, 1, 1), dot(1, 1, 1), u),
        v,
    );
    lerp(x0, x1, w)
}

/// The world-tree haze (`WorldTreeArt::haze`) over a box `w` by `h` px,
/// at most `strength` opaque, eaten away by moving noise as
/// M_UI_Dissolve_0 does: drawn at a third of the box's size and
/// stretched, a frame every eighth of a second.
fn sample_mask(bytes: &[u8], w: u32, h: u32, x: u32, y: u32) -> f32 {
    let at = u64::from(y.min(h.saturating_sub(1))) * u64::from(w)
        + u64::from(x.min(w.saturating_sub(1)));
    f32::from(
        usize::try_from(at)
            .ok()
            .and_then(|i| bytes.get(i))
            .copied()
            .unwrap_or(0),
    )
}
fn haze(art: &Arc<WorldTreeArt>, strength: f32, w: f32, h: f32) -> Haze {
    let iw = ((w / 3.).round() as u32).clamp(8, 128);
    let ih = ((h / 3.).round() as u32).clamp(4, 64);
    let color = art.haze_color.0;
    let key = (
        Arc::as_ptr(art) as usize,
        color,
        strength.to_bits(),
        iw << 16 | ih,
    );
    let art = art.clone();
    made(&HAZES, key, 8, move || {
        // Half a cell a second, so one loop of the depth.
        let loop_secs = HAZE_DEPTH as f32 / 0.5;
        let count = (loop_secs * HAZE_FPS).round() as usize;
        let cell = 2. * art.haze_param;
        let (mw, mh, mask) = (&art.haze.0, &art.haze.1, &art.haze.2);
        let ramp = |m: f32| {
            let x = (m.min(1.) * 31.).max(0.);
            let i = (x as usize).min(30);
            art.haze_ramp[i] + (art.haze_ramp[i + 1] - art.haze_ramp[i]) * (x - i as f32)
        };
        let frames: Vec<image::Frame> = (0..count)
            .map(|f| {
                let z = -(f as f32 / HAZE_FPS) * 0.5;
                bgra(iw, ih, |x, y| {
                    let (px_, py_) = (
                        (x as f32 + 0.5) * w / iw as f32,
                        (y as f32 + 0.5) * h / ih as f32,
                    );
                    let mx = ((x as f32 + 0.5) / iw as f32 * *mw as f32) as u32;
                    let my = ((y as f32 + 0.5) / ih as f32 * *mh as f32) as u32;
                    let m = sample_mask(mask, *mw, *mh, mx, my) / 255.;
                    let n = gradient_noise(px_ / cell, py_ / cell, z).abs();
                    (color, m * ramp(n) * strength)
                })
            })
            .collect();
        Haze {
            frames: Arc::new(RenderImage::new(frames)),
            count,
            loop_secs,
        }
    })
}

impl Haze {
    fn frame(&self, secs: f32) -> usize {
        ((secs / self.loop_secs).rem_euclid(1.) * self.count as f32) as usize % self.count
    }
}

impl SkillImages {
    pub(crate) fn load(g: Option<&Game>) -> Self {
        icons::install(g);
        let mut masters = HashMap::new();
        let mut none = None;
        let mut elements = std::collections::HashSet::new();
        let add = |masters: &mut HashMap<Pic, (RgbaImage, bool)>, pic: Pic, image: &RgbaImage| {
            // A light glyph gets a dark rim on a light background.
            let light = icon_art::lightness(image) > 0.55;
            masters.entry(pic).or_insert_with(|| (image.clone(), light));
        };
        if let Some(g) = g {
            for (passive, ids) in [(false, &g.learn.actions), (true, &g.learn.passives)] {
                for id in ids {
                    if let Some(a) = g.skill_art(id, passive)
                        && let Some(icon) = &a.icon
                    {
                        add(&mut masters, Pic::Skill(a.label.clone()), icon);
                    }
                }
            }
            for e in 0..10 {
                if let Some(a) = g.element_art(e) {
                    elements.insert(a.label.clone());
                    if let Some(icon) = &a.icon {
                        add(&mut masters, Pic::Skill(a.label.clone()), icon);
                    }
                }
            }
            // The game gives no element no symbol; the editor draws one,
            // a disc with a four-pointed spark cut out. Its rim is as wide
            // as the ring of 無属性's badge (0.45 of the radius), and it is
            // made a master as the game's element badges are, so it has
            // their margin, size and edge.
            if let Some(a) = g.element_art(0).filter(|a| a.icon.is_none())
                && let Some(glyph) =
                    super::splash::raster(include_str!("glyphs/no-element.svg"), 512)
            {
                masters.insert(Pic::Skill(a.label.clone()), (icon_art::mark(glyph), true));
                none = Some(a.label.clone());
            }
            for (&key, pixels) in g.assets.pal_icons() {
                // The sex and trust marks are coloured strokes that read on
                // light grounds as they are; a rim would only thicken them.
                if matches!(key, PalIcon::Male | PalIcon::Female | PalIcon::Friendship) {
                    masters.insert(Pic::Mark(key), (pixels.clone(), false));
                } else {
                    add(&mut masters, Pic::Mark(key), pixels);
                }
            }
            if let Some(star) = g.assets.pal_icons().get(&PalIcon::RankStar(true)) {
                let mut shine = star.clone();
                for p in shine.pixels_mut() {
                    p.0 = [0xe5, 0xfb, 0xff, p.0[3]];
                }
                masters.insert(Pic::Shine, (shine, true));
            }
        }
        Self {
            masters,
            none,
            elements,
            sized: Default::default(),
        }
    }

    pub(super) fn has(&self, key: PalIcon) -> bool {
        self.masters.contains_key(&Pic::Mark(key))
    }

    /// `pic` drawn `size` logical pixels wide at `scale`. `light` says the
    /// background is light; `tint` multiplies the colours (0xffffff keeps them).
    fn get(
        &self,
        pic: Pic,
        size: f32,
        scale: f32,
        light: bool,
        tint: u32,
    ) -> Option<Arc<RenderImage>> {
        let (_, glyph_light) = self.masters.get(&pic)?;
        // Every element glyph has the dark rim on a light ground, the dark
        // ones (竜, 闇) as well as the pale ones, and none on a dark ground:
        // the rim is drawn inside the size, so they match in size too. No
        // element's symbol takes the plate's colour for the ground.
        if tint == 0xffffff
            && let Pic::Skill(label) = &pic
            && self.elements.contains(label)
        {
            let edge = if light { Edge::Rim } else { Edge::Plain };
            let tint = if self.none.as_ref() == Some(label) {
                liquid_color(light)
            } else {
                0xffffff
            };
            return self.drawn(pic, size, scale, edge, tint);
        }
        let edge = if light && *glyph_light && tint == 0xffffff {
            Edge::Rim
        } else {
            Edge::Plain
        };
        self.drawn(pic, size, scale, edge, tint)
    }

    fn drawn(
        &self,
        pic: Pic,
        size: f32,
        scale: f32,
        edge: Edge,
        tint: u32,
    ) -> Option<Arc<RenderImage>> {
        let (master, _) = self.masters.get(&pic)?;
        let side = ((size * scale).round() as u32).clamp(1, 1024);
        let key = (pic, side, edge, tint);
        if let Some(image) = self.sized.borrow().get(&key) {
            return Some(image.clone());
        }
        let mut pixels = match edge {
            Edge::Rim => {
                let width = (side as f32 * 0.06).clamp(1., 2.5);
                icon_art::rimmed(master, side, width, [0x1f, 0x22, 0x27])
            }
            Edge::Shadow => icon_art::shadowed(master, side, [0x1f, 0x22, 0x27], 0.6),
            Edge::Plain => icon_art::fit(master, side),
        };
        if tint != 0xffffff {
            pixels = icon_art::tinted(&pixels, tint);
        }
        let image = image_source(pixels);
        self.sized.borrow_mut().insert(key, image.clone());
        Some(image)
    }

    /// The `step` of `STEPS` from `frame` of `looped` towards the next
    /// frame: the two frames as drawn, mixed by coverage so the glow keeps
    /// its strength between them.
    fn loop_step(
        &self,
        looped: Looped,
        frame: u8,
        step: u8,
        size: f32,
        scale: f32,
        tint: u32,
    ) -> Option<Arc<RenderImage>> {
        let here = self.drawn(looped.frame(frame), size, scale, Edge::Plain, tint)?;
        if step == 0 {
            return Some(here);
        }
        let side = ((size * scale).round() as u32).clamp(1, 1024);
        let key = (Pic::Step(looped, frame, step), side, Edge::Plain, tint);
        if let Some(image) = self.sized.borrow().get(&key) {
            return Some(image.clone());
        }
        let next = (frame + 1) % looped.frames();
        let next = self.drawn(looped.frame(next), size, scale, Edge::Plain, tint)?;
        let (a, b) = (here.as_bytes(0)?, next.as_bytes(0)?);
        if a.len() != b.len() || a.len() != (side * side * 4) as usize {
            return Some(here);
        }
        let t = f32::from(step) / f32::from(STEPS);
        let mut out = vec![0u8; a.len()];
        for ((o, p), q) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(a.as_chunks::<4>().0)
            .zip(b.as_chunks::<4>().0)
        {
            let (wa, wb) = ((1. - t) * f32::from(p[3]), t * f32::from(q[3]));
            let alpha = wa + wb;
            if alpha < 0.5 {
                continue;
            }
            for c in 0..3 {
                o[c] = ((wa * f32::from(p[c]) + wb * f32::from(q[c])) / alpha).round() as u8;
            }
            o[3] = alpha.round() as u8;
        }
        // The frames are already in the renderer's byte order.
        let pixels = RgbaImage::from_raw(side, side, out)?;
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
        self.sized.borrow_mut().insert(key, image.clone());
        Some(image)
    }
}

/// What a skill is and does, shown while the pointer rests on it. Lists
/// keep only the glyph and the name; the rank or element, power, effect and
/// source live here. Screen readers get the same text as the element's name.
#[derive(Clone)]
pub(super) struct SkillTip {
    theme: Palette,
    glyph: Option<Arc<RenderImage>>,
    name: String,
    kind: Option<String>,
    stats: Option<String>,
    /// One line per effect, each figure marked good or bad.
    effect: Vec<Vec<(String, Tone)>>,
    source: Option<String>,
    note: Option<String>,
    /// The rank or element colour, lighting the glass.
    accent: Option<u32>,
    /// A world-tree passive's rising light, filling the card as it fills
    /// the skill's row.
    glow: Option<RankGlow>,
    /// A move of no element: its torn plate, laid under the whole card,
    /// its text cut along the edge. See `TornText`.
    liquid: Option<Plate>,
    born: std::time::Instant,
}

/// The width a torn plate covers at the right of a box `w` wide: about a
/// third of it, never less than what sits on it in a row (the power and
/// two buttons) nor so much on a wide row that it reads as a block, so
/// the plate keeps one look from a chip to the guide's wide list.
fn plate_width(w: f32) -> f32 {
    (w * 0.34).clamp(96., 210.).min(w * 0.7)
}

/// The moving left edge of a move of no element's plate over a box `w` by
/// `h` px at `secs`: waves of their own lengths running up and down the
/// edge at their own speeds, each swelling and easing, and a standing
/// swell, so the edge undulates and licks like a flame. Nothing breaks
/// off. The edge's reach grows with the
/// box's width and the waves' lengths with its size (the mean of width
/// and height), so a short row still shows a wave or two and a tall card
/// longer, calmer ones.
struct TornEdge {
    rest: f32,
    depth: f32,
    span: f32,
    secs: f32,
    /// How far the edge leans, px across for each px up from `mid`: the
    /// slant of the game's element plates, eased on a tall card.
    lean: f32,
    mid: f32,
    /// The game's flame laid along the edge at `mid`.
    flame: Option<Flame>,
}

impl TornEdge {
    /// The edge of a plate over a box `w` wide, `plate_width` from its
    /// right end.
    fn new(w: f32, h: f32, secs: f32) -> Self {
        Self {
            rest: w - plate_width(w),
            depth: plate_width(w) * 0.12,
            span: (w * h).sqrt() * 0.3,
            secs,
            lean: 0.,
            mid: h / 2.,
            flame: None,
        }
    }

    /// The same edge leaning as the plate's (`NoneFlameArt::slant`): fully
    /// on a row, less on a box taller than 48 px so it keeps within the
    /// box; with the game's flame laid along it. The flame is 60 px beside
    /// a row about 40 px tall, so half again the row's height.
    fn leaning(mut self, plate: &Plate) -> Self {
        if let Some(art) = &plate.flame {
            self.lean = art.slant * (24. / self.mid.max(1.)).min(1.);
            let side = (self.mid * 3.).clamp(24., 68.);
            self.flame = Some(Flame::new(art, side, self.mid, self.secs));
        }
        self
    }

    /// Where the plate starts at `y` px down the box.
    fn x(&self, y: f32) -> f32 {
        use std::f32::consts::TAU;
        let t = self.secs;
        // A wave `length` spans long, `speed` cycles a second (up when
        // positive), its height breathing between `low` and 1 at `beat`.
        let wave = |length: f32, speed: f32, phase: f32, low: f32, beat: f32| {
            let breath = low + (1. - low) * (0.5 + 0.5 * (TAU * (t * beat + phase)).sin());
            breath * (TAU * (y / (self.span * length) + t * speed + phase)).sin()
        };
        // They run at different speeds and two ways, so the edge's shape
        // itself keeps changing rather than sliding along; a standing
        // swell on top makes it lick in and out.
        let offset = 0.5 * wave(1.0, 0.2, 0., 0.6, 0.21)
            + 0.3 * wave(0.55, -0.5, 0.31, 0.3, 0.37)
            + 0.2 * wave(0.3, 1.0, 0.67, 0.2, 0.61)
            + 0.25 * (TAU * y / (self.span * 0.4)).sin() * (TAU * t * 0.7).sin();
        let reach = self.flame.as_ref().map_or(0., |f| f.reach(y));
        self.rest + offset * self.depth + self.lean * (self.mid - y) - reach
    }
}

/// A move of no element's plate over `bounds` at `secs`, after the game's
/// move list: a pale fill from right of the middle to the right end whose
/// left end leans as the game's element plates do and sways like a wave
/// (`TornEdge`), its right corners of `radius`, with the game's flame
/// licking out of the middle of that edge in the same colour.
/// Decorative.
/// How an effect laid over a box (the plate, a rank's glow) meets the box's one-pixel border, which every chip keeps so its
/// size never changes. GPUI paints a border after the box's children, so a
/// border with a colour is always above every effect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rim {
    /// A border there only for the size: the box leaves it clear, its
    /// ground filling under it, and the effect covers it out to the edge, so
    /// no frame shows round it. A colour the border takes for a state, such
    /// as a drop target's, still shows above the effect.
    Ground,
    /// A border that means something, such as a rule between rows, the
    /// frame of a choice or of a card, or the chosen one: it stays above the
    /// effect, which fills inside it with the inner corner radius.
    Line,
    /// No border: the effect fills the box.
    Bare,
}

impl Rim {
    /// The effect's corner radius in a box of outer corner `radius`.
    fn radius(self, radius: f32) -> f32 {
        match self {
            Rim::Line => (radius - 1.).max(0.),
            Rim::Ground | Rim::Bare => radius,
        }
    }
}

trait Placed: Styled + Sized {
    /// Laid over a `relative` box as `rim` says: out to its edge over a
    /// border of its ground, inside any other border.
    fn placed(self, rim: Rim) -> Self {
        let out = px(if rim == Rim::Ground { -1. } else { 0. });
        self.absolute().top(out).left(out).right(out).bottom(out)
    }
}

impl<T: Styled> Placed for T {}

fn paint_liquid(
    bounds: Bounds<Pixels>,
    radius: f32,
    secs: f32,
    plate: &Plate,
    window: &mut Window,
) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if w < 40. || h < 4. {
        return;
    }
    let edge = TornEdge::new(w, h, secs).leaning(plate);
    paint_torn_plate(bounds, radius, &edge, plate, window);
}

fn paint_torn_plate(
    bounds: Bounds<Pixels>,
    radius: f32,
    edge: &TornEdge,
    plate: &Plate,
    window: &mut Window,
) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let at = |x: f32, y: f32| point(px(x0 + x), px(y0 + y));
    let r = radius.min(h / 2.);
    let mut fill = PathBuilder::fill();
    fill.move_to(at(edge.x(0.), 0.));
    fill.line_to(at(w - r, 0.));
    fill.curve_to(at(w, r), at(w, 0.));
    fill.line_to(at(w, h - r));
    fill.curve_to(at(w - r, h), at(w, h));
    // A point a pixel down the edge.
    let rows = h.ceil() as usize;
    for i in (0..=rows).rev() {
        let y = (i as f32).min(h);
        fill.line_to(at(edge.x(y), y));
    }
    fill.close();
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        if let Ok(path) = fill.build() {
            window.paint_path(path, rgb(plate.color));
        }
    });
}

/// A colour of the hover card's text, taken from the card's palette off
/// the plate and from the light theme's on it.
#[derive(Clone, Copy)]
enum Ink {
    Fg,
    Dim,
    Up,
    Down,
}

impl Ink {
    fn of(self, t: Palette) -> u32 {
        match self {
            Self::Fg => t.fg,
            Self::Dim => glass::dim(t),
            Self::Up => t.up,
            Self::Down => t.down,
        }
    }
}

/// A shaped line of the hover card of a move of no element, twice: in the
/// card's colours for off the plate and in the light theme's for on it.
struct TornLine {
    x: f32,
    y: f32,
    line_height: f32,
    height: f32,
    off: WrappedLine,
    on: WrappedLine,
}

/// The hover card's text laid out by hand, so each line can be painted
/// twice and cut along the plate's edge: what lies on the plate turns to
/// dark ink, what lies off it keeps the card's, letter by letter as the
/// edge moves.
struct TornText {
    lines: Vec<TornLine>,
    /// Rules across the card, by their top.
    rules: Vec<f32>,
    /// The rules' colours off and on the plate.
    rule: (u32, u32),
    height: f32,
}

impl TornText {
    const WIDTH: f32 = 320.;
    const PAD_X: f32 = 12.;
    const PAD_Y: f32 = 10.;
    const GAP: f32 = 4.;

    fn new(tip: &SkillTip, window: &Window) -> Self {
        let off_palette = tip.theme;
        let on_palette = Palette::light();
        let system = window.text_system().clone();
        let inner = Self::WIDTH - 2. * Self::PAD_X;
        let mut out = Self {
            lines: vec![],
            rules: vec![],
            rule: (off_palette.line, on_palette.line),
            height: 0.,
        };
        // Shape `spans` (text, ink, bold) at `size` in both palettes and
        // set them from (`x`, `y`); returns the height and first width.
        let place = |out: &mut Self,
                     spans: &[(&str, Ink, bool)],
                     size: f32,
                     line_height: f32,
                     mono: bool,
                     x: f32,
                     y: f32,
                     wrap: Option<f32>|
         -> (f32, f32) {
            let text: String = spans.iter().map(|(s, _, _)| *s).collect();
            let shape = |palette: Palette| {
                let runs: Vec<TextRun> = spans
                    .iter()
                    .filter(|(s, _, _)| !s.is_empty())
                    .flat_map(|(s, ink, heavy)| {
                        let mut font = sans();
                        if mono {
                            font.family = "Geist Mono".into();
                        }
                        if *heavy {
                            font.weight = FontWeight::SEMIBOLD;
                        }
                        crate::typography::runs(
                            s,
                            TextRun {
                                len: s.len(),
                                font,
                                color: rgb(ink.of(palette)).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            },
                        )
                    })
                    .collect();
                system
                    .shape_text(
                        text.clone().into(),
                        font_px(size),
                        &runs,
                        wrap.map(px),
                        None,
                    )
                    .unwrap_or_default()
            };
            let (off, on) = (shape(off_palette), shape(on_palette));
            let (mut at, mut width) = (y, None);
            for (off, on) in off.into_iter().zip(on) {
                let height = f32::from(off.size(px(line_height)).height);
                width.get_or_insert(f32::from(off.width()));
                out.lines.push(TornLine {
                    x,
                    y: at,
                    line_height,
                    height,
                    off,
                    on,
                });
                at += height;
            }
            (at - y, width.unwrap_or(0.))
        };
        let x = Self::PAD_X;
        let mut y = Self::PAD_Y;
        // Use the shaped advances for both labels. Keep the kind beside a
        // single-line name when it fits, otherwise put it below the name.
        let (name_h, name_w) = place(
            &mut out,
            &[(&tip.name, Ink::Fg, true)],
            13.,
            20.,
            false,
            x,
            y,
            Some(inner),
        );
        y += name_h;
        if let Some(kind) = &tip.kind {
            let at = out.lines.len();
            let (h, w) = place(
                &mut out,
                &[(kind, Ink::Dim, false)],
                11.,
                20.,
                false,
                x,
                y,
                Some(inner),
            );
            if name_h == 20. && h == 20. && name_w + 8. + w <= inner {
                if let Some(line) = out.lines.get_mut(at) {
                    line.x += name_w + 8.;
                    line.y -= name_h;
                }
            } else {
                y += h;
            }
        }
        y += Self::GAP;
        if let Some(stats) = &tip.stats {
            let (h, _) = place(
                &mut out,
                &[(stats, Ink::Fg, false)],
                11.5,
                18.5,
                true,
                x,
                y,
                Some(inner),
            );
            y += h + Self::GAP;
        }
        if !tip.effect.is_empty() {
            for (n, line) in tip.effect.iter().enumerate() {
                let spans: Vec<(&str, Ink, bool)> = line
                    .iter()
                    .map(|(s, tone)| match tone {
                        Tone::Plain => (s.as_str(), Ink::Fg, false),
                        Tone::Good => (s.as_str(), Ink::Up, true),
                        Tone::Bad => (s.as_str(), Ink::Down, true),
                    })
                    .collect();
                let (h, _) = place(&mut out, &spans, 12., 18., false, x, y, Some(inner));
                y += h + if n + 1 < tip.effect.len() { 2. } else { 0. };
            }
            y += Self::GAP;
        }
        if let Some(source) = &tip.source {
            out.rules.push(y);
            y += 1. + 4.;
            let (_, label_w) = place(
                &mut out,
                &[("入手", Ink::Dim, false)],
                11.,
                18.,
                false,
                x,
                y,
                None,
            );
            let left = x + label_w + 8.;
            let (h, _) = place(
                &mut out,
                &[(source, Ink::Fg, false)],
                11.5,
                21.,
                false,
                left,
                y,
                Some(inner - (left - x)),
            );
            y += h.max(18.) + Self::GAP;
        }
        if let Some(n) = &tip.note {
            let (h, _) = place(
                &mut out,
                &[(n, Ink::Dim, false)],
                11.,
                21.,
                false,
                x,
                y,
                Some(inner),
            );
            y += h + Self::GAP;
        }
        out.height = y - Self::GAP + Self::PAD_Y;
        out
    }

    /// Paint the plate, `plate_width` of the card at its right,
    /// then every line cut along its edge.
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        secs: f32,
        plate: &Plate,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let edge = TornEdge::new(w, h, secs).leaning(plate);
        paint_torn_plate(
            bounds,
            Rim::Line.radius(glass::RADIUS),
            &edge,
            plate,
            window,
        );
        let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(
                point(px(x0 + x), px(y0 + y)),
                size(px(w.max(0.)), px(h.max(0.))),
            )
        };
        for &y in &self.rules {
            let e = edge.x(y).clamp(Self::PAD_X, w - Self::PAD_X);
            window.paint_quad(fill(
                rect(Self::PAD_X, y, e - Self::PAD_X, 1.),
                rgb(self.rule.0),
            ));
            window.paint_quad(fill(rect(e, y, w - Self::PAD_X - e, 1.), rgb(self.rule.1)));
        }
        for line in &self.lines {
            let origin = point(px(x0 + line.x), px(y0 + line.y));
            let lh = px(line.line_height);
            let mut draw = |mask: Bounds<Pixels>, on: bool, window: &mut Window| {
                window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                    let shaped = if on { &line.on } else { &line.off };
                    shaped
                        .paint(origin, lh, TextAlign::Left, None, window, cx)
                        .ok();
                });
            };
            // Wholly off or on the plate beyond the edge's reach on these
            // rows; cut pixel row by pixel row within it.
            let rows = line.height.ceil() as usize;
            let xs: Vec<f32> = (0..rows).map(|r| edge.x(line.y + r as f32 + 0.5)).collect();
            let lo = xs.iter().copied().fold(f32::MAX, f32::min);
            let hi = xs.iter().copied().fold(f32::MIN, f32::max);
            draw(rect(0., line.y, lo, line.height), false, window);
            draw(rect(hi, line.y, w - hi, line.height), true, window);
            for (r, e) in xs.iter().enumerate() {
                let y = line.y + r as f32;
                draw(rect(lo, y, e - lo, 1.), false, window);
                draw(rect(*e, y, hi - e, 1.), true, window);
            }
        }
    }
}

impl SkillTip {
    /// The acquisition route or source, if the list does not show it.
    pub(super) fn source(mut self, source: impl Into<String>) -> Self {
        let s = source.into();
        self.source = (!s.is_empty()).then_some(s);
        self
    }
    /// A line on what the element does when pressed or dragged.
    pub(super) fn note(mut self, note: impl Into<String>) -> Self {
        let s = note.into();
        self.note = (!s.is_empty()).then_some(s);
        self
    }
    /// Shown when the game has no effect text for the skill.
    pub(super) fn or_effect(mut self, effect: impl Into<String>) -> Self {
        let s = effect.into();
        if self.effect.is_empty() && !s.is_empty() {
            self.effect = s
                .lines()
                .map(|l| vec![(l.to_owned(), Tone::Plain)])
                .collect();
        }
        self
    }
    /// The whole tip as one line for screen readers.
    pub(super) fn name(&self) -> &str {
        &self.name
    }
    pub(super) fn speech(&self) -> String {
        let effect = effect_speech(&self.effect);
        [
            Some(&self.name),
            self.kind.as_ref().filter(|kind| {
                self.stats
                    .as_ref()
                    .is_none_or(|s| !s.starts_with(kind.as_str()))
            }),
            self.stats.as_ref(),
            Some(&effect).filter(|s| !s.is_empty()),
            self.source.as_ref().filter(|s| !s.is_empty()),
            self.note.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|s| s.replace('\n', "　"))
        .collect::<Vec<_>>()
        .join("　")
    }
}

impl SkillTip {
    /// The card as a view under a row whose button holds keyboard focus,
    /// shown since `born`.
    pub(super) fn shown(&self, born: std::time::Instant, cx: &mut App) -> AnyView {
        let mut tip = self.clone();
        tip.born = born;
        cx.new(|_| tip).into()
    }
}

impl Render for SkillTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        if let Some(plate) = self.liquid.clone() {
            // A move of no element: the plate under the whole card, its
            // text turning dark where it lies on the plate.
            let secs = if glass::moving() {
                window.request_animation_frame();
                self.born.elapsed().as_secs_f32()
            } else {
                0.
            };
            let text = TornText::new(self, window);
            let height = text.height;
            let body = div().w(px(TornText::WIDTH)).h(px(height)).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| text.paint(bounds, secs, &plate, window, cx),
                )
                .size_full(),
            );
            return glass::card(t, self.accent, self.born, window, body);
        }
        let dim = glass::dim(t);
        let mut head = row().gap_2().min_w_0();
        if let Some(glyph) = &self.glyph {
            head = head.child(img(glyph.clone()).size(px(20.)).flex_none());
        }
        head = head.child(
            bold(self.name.clone(), 13., t.fg)
                .min_w_0()
                .whitespace_normal(),
        );
        if let Some(kind) = &self.kind {
            head = head.child(txt(kind.clone(), 11., dim).flex_none());
        }
        let mut body = col()
            .font(sans())
            .w(px(320.))
            .gap_1()
            .py(px(10.))
            .px_3()
            .child(head);
        if let Some(stats) = &self.stats {
            body = body.child(mono(stats.clone(), 11.5, t.fg).whitespace_normal());
        }
        if !self.effect.is_empty() {
            body = body.child(effect_lines(t, &self.effect, 12.));
        }
        if let Some(source) = &self.source {
            body = body.child(
                row()
                    .gap_2()
                    .items_start()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(t.line))
                    .child(txt("入手", 11., dim).flex_none())
                    .child(note(source.clone(), t.fg).text_size(font_px(11.5)).flex_1()),
            );
        }
        if let Some(n) = &self.note {
            body = body.child(note(n.clone(), dim).text_size(font_px(11.)));
        }
        if let Some(art) = self.glow.clone() {
            // Its loop runs from when the card appeared; still frames when
            // motion is off.
            let moving = glass::moving();
            let secs = if moving {
                window.request_animation_frame();
                self.born.elapsed().as_secs_f32()
            } else {
                0.
            };
            let light = t.surface > 0x808080;
            body = div()
                .relative()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let radius = Rim::Line.radius(glass::RADIUS);
                            art.paint(bounds, radius, secs, light, false, window)
                        },
                    )
                    // Inside the card's frame, which stays above it.
                    .placed(Rim::Line),
                )
                .child(body);
        }
        glass::card(t, self.accent, self.born, window, body)
    }
}

/// `accent` laid thinly over `bg`, as the skill rows are tinted: 7 % on a
/// light ground, 10 % on a dark one, so text keeps its contrast.
pub(super) fn wash(bg: u32, accent: u32) -> u32 {
    let weight = if bg > 0x808080 { 7 } else { 10 };
    let channel = |n: u32| {
        let base = (bg >> n) & 255;
        let tint = (accent >> n) & 255;
        ((base * (100 - weight) + tint * weight + 50) / 100) << n
    };
    channel(16) | channel(8) | channel(0)
}

/// Effect lines, one effect a line, with good figures in the theme's blue
/// and bad ones in red. The words "上昇"/"低下" are not added: the colour
/// repeats the sign the game prints, so it never carries the meaning alone.
pub(super) fn effect_lines(t: Palette, lines: &[Vec<(String, Tone)>], size: f32) -> Div {
    let mut out = col().gap(px(2.)).min_w_0();
    for line in lines {
        let text: String = line.iter().map(|(s, _)| s.as_str()).collect();
        let mut at = 0;
        let mut marks = vec![];
        for (s, tone) in line {
            let color = match tone {
                Tone::Plain => None,
                Tone::Good => Some(t.up),
                Tone::Bad => Some(t.down),
            };
            if let Some(c) = color {
                marks.push((
                    at..at + s.len(),
                    HighlightStyle {
                        color: Some(rgb(c).into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
            at += s.len();
        }
        out = out.child(
            div()
                .text_size(font_px(size))
                .line_height(px(size * 1.5))
                .text_color(rgb(t.fg))
                .child(crate::typography::Label::new(text).with_highlights(marks)),
        );
    }
    out
}

/// The effect lines read as one, separated for a pause.
pub(super) fn effect_speech(lines: &[Vec<(String, Tone)>]) -> String {
    lines
        .iter()
        .map(|l| l.iter().map(|(s, _)| s.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("　")
}

pub(super) trait SkillHint {
    /// Show `tip` on hover and name the element with all of its text.
    fn skill_hint(self, tip: SkillTip) -> Self;
}
impl SkillHint for Stateful<Div> {
    fn skill_hint(self, tip: SkillTip) -> Self {
        self.aria_label(tr(tip.speech()))
            .tooltip(move |_, cx| {
                let mut tip = tip.clone();
                tip.born = std::time::Instant::now();
                cx.new(|_| tip).into()
            })
            .tooltip_show_delay(std::time::Duration::from_millis(310))
    }
}

impl Editor {
    pub(super) fn light_ground(&self) -> bool {
        self.colors.surface > 0x808080
    }

    /// The game's mark `key`, `size` pixels wide, on the panel background.
    pub(super) fn mark_pic(&self, key: PalIcon, size: f32) -> Option<Img> {
        self.mark_pic_on(key, size, self.light_ground())
    }

    /// The picture of the game's mark `key`, for a view that draws it itself.
    pub(super) fn mark_image(&self, key: PalIcon, size: f32) -> Option<Arc<RenderImage>> {
        self.skill_images.get(
            Pic::Mark(key),
            size,
            self.scale,
            self.light_ground(),
            0xffffff,
        )
    }

    /// The game's mark `key` over a soft shadow of itself.
    pub(super) fn mark_pic_shadowed(&self, key: PalIcon, size: f32) -> Option<Img> {
        let pic =
            self.skill_images
                .drawn(Pic::Mark(key), size, self.scale, Edge::Shadow, 0xffffff)?;
        // The glyph keeps `size`; the shadow spills past it on every side.
        let side = ((size * self.scale).round() as u32).clamp(1, 1024);
        let spill = icon_art::shadow_pad(side) as f32 / self.scale;
        Some(img(pic).size(px(size + 2. * spill)).flex_none())
    }

    /// The light that runs once through the lit rank stars, `size` wide,
    /// when a pal's rank is first shown: one star after another, left to
    /// right, about 0.9 s in all. None when effects are still.
    pub(super) fn star_shine(
        &self,
        id: SharedString,
        index: usize,
        size: f32,
    ) -> Option<AnyElement> {
        if !self.animate {
            return None;
        }
        let pic = self
            .skill_images
            .drawn(Pic::Shine, size, self.scale, Edge::Plain, 0xffffff)?;
        Some(
            img(pic)
                .absolute()
                .top_0()
                .left_0()
                .size(px(size))
                .opacity(0.)
                .with_animation(
                    id,
                    Animation::new(std::time::Duration::from_millis(900)),
                    move |d, t| {
                        let local = (t * 1.6 - index as f32 * 0.2).clamp(0., 1.);
                        d.opacity((local * std::f32::consts::PI).sin() * 0.85)
                    },
                )
                .into_any_element(),
        )
    }

    /// The game's mark `key` on a background that is `light` or dark.
    pub(super) fn mark_pic_on(&self, key: PalIcon, size: f32, light: bool) -> Option<Img> {
        let pic = self
            .skill_images
            .get(Pic::Mark(key), size, self.scale, light, 0xffffff)?;
        Some(img(pic).size(px(size)).flex_none())
    }

    /// The awakening aura in `color`, `size` pixels wide. `moving` draws
    /// the frame of the loop for now; otherwise the first frame.
    pub(super) fn awakening_badge(&self, size: f32) -> Option<Arc<RenderImage>> {
        self.skill_images
            .loop_step(Looped::Aura, 0, 0, size, self.scale, 0xffffff)
    }

    pub(super) fn aura_pic(&self, size: f32, color: u32, moving: bool) -> Option<Img> {
        self.loop_pic(Looped::Aura, size, color, moving)
    }

    /// Whether move `id` is of no element (ゼロヴァース's own moves). The
    /// game's move list puts its power on a pale plate with a moving
    /// edge; here the plate fills the row's right part.
    pub(super) fn burns(&self, id: &str, passive: bool) -> bool {
        !passive
            && self
                .art(id, false)
                .is_some_and(|a| self.is_no_element(&a.label))
    }

    /// The plate under a whole chip, such as a preset's move: the chip
    /// keeps the passive chips' length, the plate's torn edge only
    /// licking at its left end, and the name is drawn in `PLATE_INK`.
    pub(super) fn liquid_chip(&self, radius: f32) -> AnyElement {
        let plate = Plate {
            flame: None,
            ..self.plate()
        };
        let secs = self.effect_ms().map_or(0., |ms| ms as f32 / 1000.);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut edge = TornEdge::new(w.max(40.), h, secs);
                // The wave crosses the chip past its middle, as the plate
                // reaches in from the right on the status screen.
                edge.rest = w * 0.58;
                edge.depth = 2.;
                paint_torn_plate(bounds, radius, &edge, &plate, window);
            },
        )
        .placed(Rim::Ground)
        .into_any_element()
    }

    /// The torn plate filling a `relative` row of corner `radius`,
    /// under its content: the power and the row's buttons sit on it, the
    /// name on the row's own ground.
    pub(super) fn liquid_row(&self, radius: f32) -> AnyElement {
        let plate = self.plate();
        let secs = self.effect_ms().map_or(0., |ms| ms as f32 / 1000.);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_liquid(bounds, radius, secs, &plate, window),
        )
        .placed(Rim::Ground)
        .into_any_element()
    }

    /// The plate: the game's pale tint (Image_Element_None, linear 0.78,
    /// 0.96, 1), a little deeper on a light ground so its edge still
    /// shows, and the flame the game draws in the same tint.
    fn plate(&self) -> Plate {
        Plate {
            color: liquid_color(self.light_ground()),
            flame: self
                .game
                .as_deref()
                .and_then(|g| g.none_flame_art())
                .cloned(),
        }
    }

    /// The plate's tint, for what is drawn on it.
    /// The ground of a chip the plate half covers: a deeper shade of the
    /// plate, so the wave shows and the plate's ink still reads on it
    /// (over 7:1 in both themes).
    pub(super) fn plate_ground(&self) -> u32 {
        if self.light_ground() {
            0x74c2de
        } else {
            0x9ed6e6
        }
    }

    /// Whether `label` is the element art of no element, which the game
    /// gives no symbol: the editor draws its own (see `SkillImages`), and
    /// its moves carry the moving plate.
    pub(super) fn is_no_element(&self, label: &str) -> bool {
        self.game
            .as_deref()
            .and_then(|g| g.element_art(0))
            .is_some_and(|a| a.label == label && a.icon.is_none())
    }

    fn loop_pic(&self, looped: Looped, size: f32, color: u32, moving: bool) -> Option<Img> {
        let steps = u64::from(STEPS);
        let at = moving.then(|| self.effect_ms()).flatten().map_or(0, |ms| {
            let loop_ms = looped.loop_ms();
            (ms % loop_ms) * u64::from(looped.frames()) * steps / loop_ms
        });
        let pic = self.skill_images.loop_step(
            looped,
            (at / steps) as u8,
            (at % steps) as u8,
            size,
            self.scale,
            color,
        )?;
        Some(img(pic).size(px(size)).flex_none())
    }

    /// What the game's passive widget draws behind a rare passive, by its
    /// rank: from レア up a pattern of triangles, from レインボー a
    /// gradient, triangles that glimmer in turn (レインボー, 変異; the
    /// game's corner twinkles of 変異 are left out), and for the world-tree passives (rank
    /// 5), such as ホメオスタシス, a haze and dashes of light rising. Fill a
    /// `relative` row of corner `radius` with it, before its content.
    /// Decorative: the rank glyph and its name carry the rank. `rim` says
    /// how it meets the box's border.
    pub(super) fn skill_glow(
        &self,
        id: &str,
        passive: bool,
        radius: f32,
        rim: Rim,
    ) -> Option<AnyElement> {
        if !passive {
            return None;
        }
        let glow = self.rank_glow(id)?;
        let secs = if glow.moves() {
            self.effect_ms().map_or(0., |ms| ms as f32 / 1000.)
        } else {
            0.
        };
        let light = self.light_ground();
        let radius = rim.radius(radius);
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| glow.paint(bounds, radius, secs, light, true, window),
            )
            .placed(rim)
            .into_any_element(),
        )
    }

    fn rank_glow(&self, id: &str) -> Option<RankGlow> {
        let game = self.game.as_deref()?;
        let rank = game.passive_rank(id)?;
        let prism = game.prism_art().filter(|p| p.shows(rank)).cloned();
        let tree = game.world_tree_art(id).cloned();
        (prism.is_some() || tree.is_some()).then_some(RankGlow { rank, prism, tree })
    }

    /// The game's glyph for a skill art label, such as an element.
    pub(super) fn skill_pic(&self, label: &str, size: f32) -> Option<Img> {
        self.skill_pic_on(label, size, self.light_ground())
    }

    /// A skill's glyph (its element or rank) as a picture `size` px
    /// square, for a view that keeps pictures rather than elements.
    pub(super) fn skill_glyph(
        &self,
        id: &str,
        passive: bool,
        size: f32,
    ) -> Option<Arc<RenderImage>> {
        let label = self.game.as_ref()?.skill_art(id, passive)?.label.clone();
        self.skill_images.get(
            Pic::Skill(label),
            size,
            self.scale,
            self.light_ground(),
            0xffffff,
        )
    }

    fn skill_pic_on(&self, label: &str, size: f32, light: bool) -> Option<Img> {
        let pic = self.skill_images.get(
            Pic::Skill(label.to_owned()),
            size,
            self.scale,
            light,
            0xffffff,
        )?;
        Some(img(pic).size(px(size)).flex_none())
    }

    pub(super) fn skill_bg(&self, art: Option<&SkillArt>, bg: u32) -> u32 {
        art.map_or(bg, |a| wash(bg, a.accent))
    }

    pub(super) fn skill_filters(
        &self,
        items: &[SkillChoice],
        passive: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let mut bar = row().gap_1().flex_none().flex_wrap();
        let Some(g) = &self.game else { return bar };
        let mut groups = BTreeMap::new();
        for item in items {
            let Some(art) = g.skill_art(&item.id, passive) else {
                continue;
            };
            let order = g.skill_group(&item.id, passive);
            let entry = groups.entry(order).or_insert((art, 0, 0));
            entry.1 += usize::from(item.valid);
            entry.2 += 1;
        }
        for (i, (art, available, total)) in groups.into_values().enumerate() {
            let label = art.label.clone();
            let active = self.skill_filter.as_ref() == Some(&label);
            let bg = if passive { t.soft } else { t.surface };
            let hint = format!(
                "{}　選択可 {available} / {total}　・　{}",
                art.label,
                if active { "解除" } else { "絞り込み" }
            );
            let mut button = act(("skill-group", i), cx, move |e, _| {
                e.skill_filter = (!active).then(|| label.clone());
            })
            .size(px(29.))
            .bg(rgb(bg))
            .border_1()
            // One pixel always; only its colour marks the chosen group.
            .border_color(rgb(if active { t.fg } else { t.line }))
            .hover(|s| s.border_color(rgb(t.fg)))
            .hint(t, hint);
            if let Some(icon) = self.skill_pic(&art.label, ELEMENT_BUTTON) {
                button = button.child(icon);
            } else {
                button = button.child(Icon::Minus.view(16., t.dim));
            }
            bar = bar.child(button);
        }
        if let Some(key) = &self.skill_filter {
            bar = bar
                .child(t.mini(
                    "clear-group",
                    Icon::Close,
                    "絞り込みを解除",
                    t.fg,
                    cx,
                    |e, _| e.skill_filter = None,
                ))
                .child(txt(key.clone(), 12., t.fg));
        }
        bar
    }

    /// The hover card for skill `id`: its glyph, name, rank or element,
    /// power and cooldown for a move, and the game's effect text.
    pub(super) fn skill_tip(&self, id: &str, passive: bool) -> SkillTip {
        let t = self.colors;
        let g = self.game.as_deref();
        let art = self.art(id, passive);
        // The tip's ground is the theme's text colour.
        let glyph = art.and_then(|a| {
            self.skill_images.get(
                Pic::Skill(a.label.clone()),
                20.,
                self.scale,
                self.light_ground(),
                0xffffff,
            )
        });
        SkillTip {
            theme: t,
            glyph,
            name: g.map_or_else(|| id.to_owned(), |g| g.name(id, passive)),
            kind: art.map(|a| a.label.clone()),
            stats: if passive {
                None
            } else {
                g.and_then(|g| g.skill_info(id))
            },
            effect: g
                .and_then(|g| g.skill_effects(id, passive))
                .unwrap_or_default(),
            source: None,
            note: None,
            accent: art.map(|a| a.accent),
            glow: passive.then(|| self.rank_glow(id)).flatten(),
            // Text crosses the card's flame: kept fainter than a row's.
            liquid: self.burns(id, passive).then(|| self.plate()),
            born: std::time::Instant::now(),
        }
    }

    pub(super) fn art(&self, id: &str, passive: bool) -> Option<&SkillArt> {
        self.game.as_deref()?.skill_art(id, passive)
    }

    pub(super) fn skill_name(
        &self,
        id: &str,
        passive: bool,
        enabled: bool,
        bg: u32,
        size: f32,
    ) -> Div {
        let ink = if enabled {
            self.colors.fg
        } else {
            self.colors.disabled
        };
        self.skill_name_in(id, passive, enabled, bg, size, ink)
    }

    /// `skill_name` in `ink`, such as `PLATE_INK` on a move's plate.
    pub(super) fn skill_name_in(
        &self,
        id: &str,
        passive: bool,
        enabled: bool,
        bg: u32,
        size: f32,
        ink: u32,
    ) -> Div {
        let name = self
            .game
            .as_ref()
            .map_or_else(|| id.to_owned(), |g| g.name(id, passive));
        let mut line = row().min_w_0().gap_1();
        if let Some(a) = self.art(id, passive) {
            // One glyph size beside any skill name; a larger one beside a
            // heading-sized name.
            let side = if size >= 15. {
                ELEMENT_BUTTON
            } else {
                ELEMENT_INLINE
            };
            let mut glyph = row()
                .flex_none()
                .justify_center()
                .size(px(side + 2.))
                .rounded(px(4.));
            if let Some(icon) = self.skill_pic_on(&a.label, side, bg > 0x808080) {
                glyph = glyph.child(icon);
            } else if !self.is_no_element(&a.label) {
                // A skill without art shows a dash; no element has the
                // editor's own symbol, so it only stays empty if that
                // could not be drawn, the names keeping their line.
                glyph = glyph.child(Icon::Minus.view(16., ink));
            }
            line = line.child(glyph.when(!enabled, |d| d.opacity(0.45)));
        }
        line.child(txt(name, size, ink).min_w_0().truncate())
    }

    /// The rarity of an item named like another of a different rarity (a
    /// weapon and its rarer forms), 1 to 4; none for a common one.
    pub(super) fn item_rarity(&self, id: &str) -> Option<u8> {
        self.dex
            .as_ref()?
            .rarity_marks
            .get(&id.to_ascii_lowercase())
            .copied()
            .filter(|&r| r > 0)
    }

    /// That rarity under the item's icon, as the game's item slot shows it
    /// (`CanvasPanelRarety` of `WBP_PalInGameMenuItemSlotButton`): a light
    /// of the rarity colour rising from the bottom over three quarters of
    /// the box, breathing slowly while effects move, and a bar along the
    /// bottom edge, kept clear of the corners of `radius`. Add it to the
    /// icon's `relative` box before the icon, so the icon stays on top and
    /// clear; it takes no room.
    pub(super) fn rarity_mark(&self, id: &str, radius: f32) -> Option<Div> {
        let r = self.item_rarity(id)?;
        let color = *self.game.as_ref()?.rarity_colors()?.get(usize::from(r))?;
        // One breath in 3.2 s, eased at both ends; still at mid light.
        let k = self.effect_ms().map_or(0.5, |ms| {
            0.5 - 0.5 * (ms as f32 / 3200. * std::f32::consts::TAU).cos()
        });
        let light = self.light_ground();
        // The game's light is 30 % over its dark slot; a light ground
        // takes a little more to show the same.
        let strength = if light { 0.26 } else { 0.2 } + 0.08 * k;
        let bar = if radius >= 5. { 2. } else { 1.5 };
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded(px(radius))
                .bg(linear_gradient(
                    0.,
                    linear_color_stop(with_alpha(color, strength), 0.),
                    linear_color_stop(with_alpha(color, 0.), 0.74),
                ))
                .child(
                    div()
                        .absolute()
                        .left(px(radius.max(3.)))
                        .right(px(radius.max(3.)))
                        .bottom(px(1.))
                        .h(px(bar))
                        .rounded_full()
                        .bg(rgb(color)),
                ),
        )
    }

    /// The words for that rarity, for a tooltip or a screen reader.
    pub(super) fn rarity_words(&self, id: &str) -> String {
        self.item_rarity(id)
            .map(|r| format!("　レア度 {r}"))
            .unwrap_or_default()
    }

    pub(super) fn skill_full_name(&self, id: &str, passive: bool) -> Div {
        let t = self.colors;
        let name = self
            .game
            .as_ref()
            .map_or_else(|| id.to_owned(), |g| g.name(id, passive));
        row()
            .gap_1()
            .min_w_0()
            .w_full()
            .when_some(
                self.art(id, passive)
                    .and_then(|a| self.skill_pic(&a.label, ELEMENT_INLINE)),
                |d, i| d.child(i),
            )
            .child(txt(name, 12., t.fg).whitespace_normal().min_w_0().flex_1())
    }

    pub(super) fn skill_list(&self, ids: &[String], passive: bool) -> Div {
        let t = self.colors;
        let mut wrap = col().gap_1().min_w_0();
        if ids.is_empty() {
            return wrap.child(txt("—", 12., t.dim));
        }
        for (n, id) in ids.iter().enumerate() {
            wrap = wrap.child(
                self.skill_full_name(id, passive)
                    .px_1()
                    .id((SharedString::from(format!("skill-tip-{id}")), n))
                    .skill_hint(self.skill_tip(id, passive)),
            );
        }
        wrap
    }
}

pub(super) fn with_alpha(color: u32, alpha: f32) -> Rgba {
    let mut c = rgb(color);
    c.a = alpha.clamp(0., 1.);
    c
}

/// What the passive widget draws behind a passive of `rank`: its rare
/// parts and, for a world-tree passive, the rising light.
#[derive(Clone)]
pub(super) struct RankGlow {
    rank: i8,
    prism: Option<Arc<PrismArt>>,
    tree: Option<Arc<WorldTreeArt>>,
}

impl RankGlow {
    /// Whether any of it moves.
    fn moves(&self) -> bool {
        self.tree.is_some()
            || self
                .prism
                .as_ref()
                .is_some_and(|p| p.tri_ranks.contains(&self.rank))
    }

    /// Paint it into `bounds` at `secs` into its loops; on a light ground
    /// half as strong. A `row` gets the whole of it; a card only the
    /// gradient and the rising light, which keep its text clear.
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        radius: f32,
        secs: f32,
        light: bool,
        row: bool,
        window: &mut Window,
    ) {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if w < 4. || h < 4. {
            return;
        }
        let strength = if light { 0.5 } else { 1. };
        let corners = Corners::all(px(radius));
        if let Some(p) = &self.prism {
            // Base_Grd: its colour over T_prt_menu_bggrd, faint at the left
            // and full from where the ramp first reaches its top.
            if let Some(&(ground, opacity)) = p.ground.get(&self.rank) {
                let full = p.ramp.iter().position(|a| *a > 0.97).unwrap_or(15) as f32 / 15.;
                window.paint_quad(
                    fill(
                        bounds,
                        linear_gradient(
                            90.,
                            linear_color_stop(
                                with_alpha(ground, opacity * p.ramp[0] * strength),
                                0.,
                            ),
                            linear_color_stop(with_alpha(ground, opacity * strength), full),
                        ),
                    )
                    .corner_radii(corners),
                );
            }
            if row {
                paint_prism(p, self.rank, bounds, corners, secs, strength, window);
            }
        }
        if let Some(art) = &self.tree {
            paint_glow(art, bounds, corners, secs, strength, window);
        }
    }
}

/// SkillBase_Pattern and HorizontalBox_1 over a row: the grey triangles
/// stretched over it in the rank's colour, then the strip of plain
/// triangles, each glimmering on its own keys, at the row's height.
fn paint_prism(
    p: &Arc<PrismArt>,
    rank: i8,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    secs: f32,
    strength: f32,
    window: &mut Window,
) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if let Some(&(color, alpha)) = p.pattern_tint.get(&rank) {
        let key = (
            Arc::as_ptr(p) as usize,
            color,
            (alpha * strength).to_bits(),
            0,
        );
        let image = made(&PATTERNS, key, 8, || {
            let a = alpha * strength;
            let pic = &p.pattern;
            let frame = bgra(pic.width(), pic.height(), |x, y| {
                let px_ = pic.get_pixel(x, y);
                let grey = f32::from(px_[0].max(px_[1]).max(px_[2])) / 255.;
                (color, grey * f32::from(px_[3]) / 255. * a)
            });
            Arc::new(RenderImage::new(vec![frame]))
        });
        let _ = window.paint_image(bounds, bounds, corners, image, 0, false);
    }
    if !p.tri_ranks.contains(&rank) || p.tri_keys.is_empty() {
        return;
    }
    let (color, brush) = p.tri_tint;
    // The game's strip: triangles 44.1 by 31 px, 21.1 px apart, from 2 px
    // in, at a 31 px row's height and centred.
    let th = h.min(36.);
    let k = th / 31.;
    let (tw, step) = (44.1 * k, 21.1 * k);
    let top = (h - th) / 2.;
    let t = secs.rem_euclid(p.tri_loop);
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (i, keys) in p.tri_keys.iter().enumerate() {
            let a = keyed(keys, t) * brush * strength;
            let left = 2. * k + i as f32 * step;
            if a < 0.004 || left > w {
                continue;
            }
            // Upside down first, then every other one upright.
            let (apex, base) = if i % 2 == 0 {
                (top + th, top)
            } else {
                (top, top + th)
            };
            let mut path = PathBuilder::fill();
            path.move_to(point(px(x0 + left), px(y0 + base)));
            path.line_to(point(px(x0 + left + tw), px(y0 + base)));
            path.line_to(point(px(x0 + left + tw / 2.), px(y0 + apex)));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, with_alpha(color, a));
            }
        }
    });
}

/// The world-tree overlay (Overlay_WorldTreeEff) in `bounds` at `secs`
/// into its loop: the haze eaten away by moving noise, the light rising
/// from the bottom edge and the dashes. The game stretches these textures
/// over its fixed-size skill slot; here the dash texture is tiled in
/// squares, so rows of any width keep the dashes' shape.
fn paint_glow(
    art: &Arc<WorldTreeArt>,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    secs: f32,
    strength: f32,
    window: &mut Window,
) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // SkillBase_Eff_Curse: the haze at its brush's opacity, fainter over a
    // box taller than a row (a card) so its text keeps clear. In
    // twentieths, so few pictures are made.
    let tall = ((48. / h).clamp(0.35, 1.) * 20.).round() / 20.;
    let haze = haze(art, art.haze_color.1 * strength * tall, w, h);
    let _ = window.paint_image(
        bounds,
        bounds,
        corners,
        haze.frames.clone(),
        haze.frame(secs),
        false,
    );
    // SkillBase_Eff_Curse_3: M_UI_BaseGrd along its curve, full over the
    // bottom tenth and gone at the top, at its brush's opacity.
    window.paint_quad(
        fill(
            bounds,
            linear_gradient(
                0.,
                linear_color_stop(with_alpha(art.glow, 0.3 * strength), 0.1),
                linear_color_stop(with_alpha(art.glow, 0.), 1.),
            ),
        )
        .corner_radii(corners),
    );
    let (mw, mh, mask) = (&art.mask.0, &art.mask.1, &art.mask.2);
    let mask_at = |u: f32, v: f32| -> f32 {
        let x = ((u.clamp(0., 0.999) * *mw as f32) as u32).min(mw.saturating_sub(1));
        let y = ((v.clamp(0., 0.999) * *mh as f32) as u32).min(mh.saturating_sub(1));
        sample_mask(mask, *mw, *mh, x, y) / 255.
    };
    // Square tiles sized from a one-line row, so taller rows show more
    // dashes rather than larger ones over their text.
    let side = 2. * h.min(36.) / art.tiling;
    let rise = secs * art.scroll;
    // SkillBase_Eff_Curse_2 tints the dashes.
    let ink = art.dash;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let columns = (w / side).ceil() as i32;
        let rows = (h / side).ceil() as i32;
        for [cx, cy, dw, dh, alpha] in &art.dashes {
            let v = (cy - rise).rem_euclid(1.);
            for i in 0..columns {
                for j in -1..=rows {
                    let x = (i as f32 + cx) * side;
                    let y = (j as f32 + v) * side;
                    if x > w || y < -side || y > h {
                        continue;
                    }
                    let a = alpha * mask_at(x / w, y / h);
                    if a < 0.02 {
                        continue;
                    }
                    let (dw, dh) = ((dw * side).max(1.5), (dh * side).max(1.));
                    window.paint_quad(fill(
                        Bounds::new(
                            point(
                                bounds.origin.x + px(x - dw / 2.),
                                bounds.origin.y + px(y - dh / 2.),
                            ),
                            size(px(dw), px(dh)),
                        ),
                        with_alpha(ink, a * 0.8),
                    ));
                }
            }
        }
    });
}

#[cfg(test)]
mod art_tests {
    use super::{Made, made, sample_mask};
    use std::cell::RefCell;
    #[test]
    fn six_concurrent_haze_sizes_stay_cached() {
        thread_local! {static FRAMES:Made<usize>=const{RefCell::new(Vec::new())};}
        let mut count = 0;
        for _ in 0..3 {
            for size in 0..6 {
                made(&FRAMES, (0, 0, 0, size), 8, || {
                    count += 1;
                    count
                });
            }
        }
        assert_eq!(count, 6);
        assert_eq!(sample_mask(&[255; 3], 2, 2, 1, 1), 0.);
        assert_eq!(sample_mask(&[], 0, 0, 0, 0), 0.);
    }
}
