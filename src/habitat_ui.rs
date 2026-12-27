//! The Paldex habitat map: the ground or world tree sheet, cut to where the
//! species lives, with the game's soft circles, orange by day and blue by
//! night. The game shows one time of day at a time; here day and night sit
//! side by side, or as one map when they are the same. Each map's circles
//! are one flat layer, as the game draws them through a retainer box, so
//! circles that overlap do not darken.
use super::*;
use pal_edit::save::atlas::Bounds as MapBounds;
use std::collections::HashMap;

/// Side of a drawn map: one map, or each of two.
const SIDE: f32 = 300.;
const HALF: f32 = 236.;
/// Side of the circle layer's pixels.
const ART: u32 = 384;
/// A circle's radius in world units.
const REACH: f64 = 6000.;
/// The game's circle colours (MI_PaldexDistributionCircle and _Night),
/// linear colour turned to sRGB, each laid at half opacity.
pub(super) const DAY: u32 = 0xff9d00;
pub(super) const NIGHT: u32 = 0x76d2ff;

/// One species' map, ready to draw.
pub(crate) struct Habitat {
    pub(super) tree: bool,
    /// Top left and side of the cut, in the sheet's 0..1 coordinates.
    pub(super) crop: [f64; 3],
    /// Each map's circles with its colour and name: 昼 and 夜, or one
    /// 昼と夜 when they are the same points.
    pub(super) layers: Vec<(u32, &'static str, Arc<RenderImage>)>,
}

#[derive(Hash, PartialEq, Eq)]
pub(crate) struct HabitatKey {
    day: Vec<[u32; 2]>,
    night: Vec<[u32; 2]>,
    sheet: usize,
}
impl HabitatKey {
    fn new(day: &[[f32; 2]], night: &[[f32; 2]], sheet: usize) -> Self {
        let bits = |pts: &[[f32; 2]]| pts.iter().map(|p| p.map(f32::to_bits)).collect();
        Self {
            day: bits(day),
            night: bits(night),
            sheet,
        }
    }
}
pub(crate) type HabitatArt = std::cell::RefCell<HashMap<HabitatKey, Option<Arc<Habitat>>>>;

impl Editor {
    pub(super) fn habitats(
        &self,
        day: &[[f32; 2]],
        night: &[[f32; 2]],
    ) -> Vec<(Arc<Habitat>, Arc<RenderImage>)> {
        self.sheets_wanted.set(true);
        let Some(sheets) = self.sheets.as_ref() else {
            return Vec::new();
        };
        let mut cache = self.habitat_art.borrow_mut();
        sheets
            .iter()
            .enumerate()
            .filter_map(|(i, (bounds, photo))| {
                let key = HabitatKey::new(day, night, i);
                let h = cache
                    .entry(key)
                    .or_insert_with(|| build(*bounds, day, night).map(Arc::new))
                    .as_ref()?;
                Some((h.clone(), photo.clone()))
            })
            .collect()
    }
}

fn build(b: MapBounds, day: &[[f32; 2]], night: &[[f32; 2]]) -> Option<Habitat> {
    let uv = |b: &MapBounds, p: &[f32; 2]| b.project([f64::from(p[0]), f64::from(p[1]), 0.]);
    let on =
        |list: &[[f32; 2]]| -> Vec<[f64; 2]> { list.iter().filter_map(|p| uv(&b, p)).collect() };
    let (d, n) = (on(day), on(night));
    if d.is_empty() && n.is_empty() {
        return None;
    }
    let all = d.iter().chain(&n);
    let (mut lo, mut hi) = ([1f64; 2], [0f64; 2]);
    for p in all {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // A square around the points with a margin, never closer than about a
    // quarter of the sheet, so the place still reads on the map.
    let side = ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.25).clamp(0.26, 1.);
    let corner = |k: usize| ((lo[k] + hi[k]) / 2. - side / 2.).clamp(0., 1. - side);
    let crop = [corner(0), corner(1), side];
    let span = (b.max[0] - b.min[0]).abs().max((b.max[1] - b.min[1]).abs());
    let radius = (REACH / span / side * f64::from(ART)).max(4.);
    let layer = |points: &[[f64; 2]]| {
        let mut mask = vec![0f32; (ART * ART) as usize];
        for p in points {
            let (x, y) = (
                (p[0] - crop[0]) / side * f64::from(ART),
                (p[1] - crop[1]) / side * f64::from(ART),
            );
            let (x0, x1) = (
                (x - radius).floor().max(0.) as u32,
                ((x + radius).ceil() as u32).min(ART - 1),
            );
            let (y0, y1) = (
                (y - radius).floor().max(0.) as u32,
                ((y + radius).ceil() as u32).min(ART - 1),
            );
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let dist = (f64::from(px) + 0.5 - x).hypot(f64::from(py) + 0.5 - y);
                    // SphereHardness .95: solid to 95% of the radius.
                    let a = ((radius - dist) / (0.05 * radius).max(1.)).clamp(0., 1.) as f32;
                    let m = &mut mask[(py * ART + px) as usize];
                    *m = m.max(a);
                }
            }
        }
        mask
    };
    let paint = |points: &[[f64; 2]], color: u32| {
        let mask = layer(points);
        let c = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        let mut out = image::RgbaImage::new(ART, ART);
        for (px, m) in out.pixels_mut().zip(mask) {
            if m > 0. {
                *px = image::Rgba([c[0], c[1], c[2], (m * 0.5 * 255.).round() as u8]);
            }
        }
        image_source(out)
    };
    let mut layers = vec![];
    if d == n {
        layers.push((DAY, "昼と夜", paint(&d, DAY)));
    } else {
        if !d.is_empty() {
            layers.push((DAY, "昼", paint(&d, DAY)));
        }
        if !n.is_empty() {
            layers.push((NIGHT, "夜", paint(&n, NIGHT)));
        }
    }
    Some(Habitat {
        tree: b.tree,
        crop,
        layers,
    })
}

/// The maps with their circles and a key under each.
pub(super) fn habitat_maps(t: Palette, h: &Habitat, photo: Arc<RenderImage>) -> Div {
    let side = if h.layers.len() > 1 { HALF } else { SIDE };
    let full = side / h.crop[2] as f32;
    let mut maps = row().gap_2().flex_wrap();
    for (color, label, circles) in &h.layers {
        let map = div()
            .relative()
            .size(px(side))
            .flex_none()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(t.border))
            .bg(rgb(0x173249))
            .child(
                img(photo.clone())
                    .absolute()
                    .size(px(full))
                    .left(px(-(h.crop[0] as f32) * full))
                    .top(px(-(h.crop[1] as f32) * full)),
            )
            .child(
                img(circles.clone())
                    .absolute()
                    .left_0()
                    .top_0()
                    .size(px(side)),
            );
        // The colour of the circles, then the game's time of day marks.
        let key = row()
            .gap_1()
            .child(
                div()
                    .size(px(10.))
                    .rounded_full()
                    .bg(rgb(*color))
                    .border_1()
                    .border_color(rgb(t.border)),
            )
            .when(label.contains('昼'), |d| {
                d.child(Icon::TimeDay.view(14., t.fg))
            })
            .when(label.contains('夜'), |d| {
                d.child(Icon::TimeNight.view(14., t.fg))
            })
            .child(txt(*label, 12., t.fg));
        maps = maps.child(col().gap_1().child(map).child(key));
    }
    maps
}

#[cfg(test)]
mod tests {
    use super::HabitatKey;
    #[test]
    fn map_cache_retains_full_day_night_and_sheet_identity() {
        let points = [[1., 2.], [3., 4.]];
        let key = HabitatKey::new(&points, &[], 0);
        assert!(key != HabitatKey::new(&[[1., 2.], [3., 5.]], &[], 0));
        assert!(key != HabitatKey::new(&points, &[], 1));
        assert!(key != HabitatKey::new(&[], &points, 0));
    }
}
