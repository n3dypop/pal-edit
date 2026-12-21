//! A sharper map when zoomed in. The game's map sheets are 2048 pixels, so
//! past about four times the whole map is only stretched. The part in view
//! is then cut from the sheet and enlarged once with a Lanczos filter and a
//! light sharpening, off the UI thread, and laid over the stretched sheet.
use super::*;
use image::{RgbaImage, imageops};

/// Larger pieces are made at a lower resolution instead.
const MAX_SIDE: f64 = 4096.;

pub(super) struct MapDetail {
    sheet: usize,
    /// The piece in map units: left, top, right, bottom.
    rect: [f64; 4],
    /// Pixels of the piece per map unit.
    scale: f64,
    /// Made smaller than wanted because of `MAX_SIDE`; kept until the view
    /// leaves it.
    capped: bool,
    image: Arc<RenderImage>,
}

/// The visible part of the map in map units, clamped to the sheet.
fn visible(cam: &Camera) -> [f64; 4] {
    let [l, t] = cam.uv([0.; 2]).map(|v| v.clamp(0., 1.));
    let [r, b] = cam.uv(cam.aspect).map(|v| v.clamp(0., 1.));
    [l, t, r, b]
}

fn covers(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// The piece of `source` within `rect`, enlarged to `scale` pixels per map
/// unit, and the rect it exactly covers.
fn enlarge(source: &RgbaImage, rect: [f64; 4], scale: f64) -> ([f64; 4], RgbaImage) {
    let (w, h) = (source.width(), source.height());
    let x0 = (rect[0] * w as f64).floor().max(0.) as u32;
    let y0 = (rect[1] * h as f64).floor().max(0.) as u32;
    let x1 = ((rect[2] * w as f64).ceil() as u32).clamp(x0 + 1, w);
    let y1 = ((rect[3] * h as f64).ceil() as u32).clamp(y0 + 1, h);
    let exact = [
        x0 as f64 / w as f64,
        y0 as f64 / h as f64,
        x1 as f64 / w as f64,
        y1 as f64 / h as f64,
    ];
    let piece = imageops::crop_imm(source, x0, y0, x1 - x0, y1 - y0).to_image();
    let out_w = ((exact[2] - exact[0]) * scale).round().clamp(1., MAX_SIDE) as u32;
    let out_h = ((exact[3] - exact[1]) * scale).round().clamp(1., MAX_SIDE) as u32;
    let big = imageops::resize(&piece, out_w, out_h, imageops::FilterType::Lanczos3);
    (exact, imageops::unsharpen(&big, 0.9, 2))
}

impl Editor {
    /// The sharper piece for the current view, drawn over the stretched
    /// sheet; asks for a new one when the view has moved past it.
    pub(super) fn map_detail(
        &self,
        c: &Console,
        cam: Camera,
        mut map: Stateful<Div>,
        side: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(source) = c.view.art.sources.get(cam.sheet).cloned() else {
            return map;
        };
        let wanted = side as f64 * cam.zoom * f64::from(window.scale_factor());
        if wanted <= source.width() as f64 * 1.25 {
            return map;
        }
        let view = visible(&cam);
        let mut fresh = false;
        if let Some(d) = c.view.detail.as_ref().filter(|d| d.sheet == cam.sheet) {
            fresh = covers(d.rect, view)
                && d.scale <= wanted * 1.34
                && (d.capped || d.scale >= wanted * 0.75);
            let [l, t] = cam.place([d.rect[0], d.rect[1]]).map(|v| v as f32 * side);
            let [r, b] = cam.place([d.rect[2], d.rect[3]]).map(|v| v as f32 * side);
            map = map.child(
                img(d.image.clone())
                    .absolute()
                    .left(px(l))
                    .top(px(t))
                    .w(px(r - l))
                    .h(px(b - t)),
            );
        }
        if !fresh && !c.view.detail_pending.replace(true) {
            // A quarter view of margin on each side, so a short pan needs
            // no new piece.
            let (dw, dh) = (view[2] - view[0], view[3] - view[1]);
            let rect = [
                (view[0] - dw / 4.).max(0.),
                (view[1] - dh / 4.).max(0.),
                (view[2] + dw / 4.).min(1.),
                (view[3] + dh / 4.).min(1.),
            ];
            let longest = (rect[2] - rect[0]).max(rect[3] - rect[1]);
            let scale = wanted.min(MAX_SIDE / longest);
            let capped = scale < wanted;
            let sheet = cam.sheet;
            let task = cx.background_spawn(async move {
                let (rect, pixels) = enlarge(&source, rect, scale);
                (rect, image_source(pixels))
            });
            cx.spawn(async move |this, cx| {
                let (rect, image) = task.await;
                settle(&this, cx, move |e, cx| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.view.detail_pending.set(false);
                        c.view.detail = Some(MapDetail {
                            sheet,
                            rect,
                            scale,
                            capped,
                            image,
                        });
                        cx.notify();
                    }
                })
                .await;
            })
            .detach();
        }
        map
    }
}
