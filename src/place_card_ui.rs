//! Where a camp stands, as a small hover card: the world map around it at
//! four times, with a pin on the spot. The card only shows; the camp's own
//! button or title still names it for screen readers.
use super::*;
use pal_edit::save::atlas::Bounds as MapBounds;

/// The map sheets and their art, ground and world tree.
pub(crate) type Sheets = Arc<Vec<(MapBounds, Arc<RenderImage>)>>;

const SIDE: f32 = 152.;
const ZOOM: f32 = 4.;

struct PlaceCard {
    theme: Palette,
    title: String,
    sheets: Option<Sheets>,
    at: [f64; 3],
    born: std::time::Instant,
}

impl Render for PlaceCard {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let dim = glass::dim(t);
        let mut body = col().font(sans()).gap_1().py(px(8.)).px_2().child(bold(
            tr(self.title.clone()),
            12.,
            t.fg,
        ));
        let found = self.sheets.as_ref().and_then(|s| {
            s.iter()
                .find_map(|(b, pic)| Some((b.project(self.at)?, pic.clone(), b.tree)))
        });
        body = match found {
            Some((uv, photo, tree)) => {
                let full = SIDE * ZOOM;
                let left = (uv[0] as f32 * full - SIDE / 2.).clamp(0., full - SIDE);
                let top = (uv[1] as f32 * full - SIDE / 2.).clamp(0., full - SIDE);
                let (x, y) = (uv[0] as f32 * full - left, uv[1] as f32 * full - top);
                body.child(
                    div()
                        .relative()
                        .size(px(SIDE))
                        .flex_none()
                        .overflow_hidden()
                        .rounded(px(8.))
                        .bg(rgb(0x173249))
                        .child(
                            img(photo)
                                .absolute()
                                .size(px(full))
                                .left(px(-left))
                                .top(px(-top)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(x - 6.))
                                .top(px(y - 6.))
                                .size(px(12.))
                                .rounded_full()
                                .bg(rgb(0x50d6cc))
                                .border_2()
                                .border_color(rgb(0xffffff))
                                .shadow_md(),
                        ),
                )
                .child(txt(if tree { "世界樹" } else { "地上" }, 12., dim))
            }
            None if self.sheets.is_none() => body.child(txt("地図を読み込んでいます…", 12., dim)),
            None => body.child(txt("地図の範囲外です", 12., dim)),
        };
        glass::card(t, None, self.born, window, body)
    }
}

impl Editor {
    /// Reads the map sheets once a world is open, for the camp cards.
    pub(super) fn ensure_sheets(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.game.clone() else { return };
        if self.sheets.is_some()
            || self.sheets_loading
            || (self.data.is_none() && !self.sheets_wanted.get())
        {
            return;
        }
        self.sheets_loading = true;
        let generation = self.dex_generation;
        let task = cx.background_spawn(async move {
            pal_edit::save::atlas::sheets(&g)
                .0
                .into_iter()
                .map(|(b, p)| (b, image_source(p)))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let maps = task.await;
            settle(&this, cx, move |e, cx| {
                if e.dex_generation != generation {
                    return;
                }
                e.sheets_loading = false;
                e.habitat_art.borrow_mut().clear();
                e.sheets = Some(Arc::new(maps));
                cx.notify();
            })
            .await;
        })
        .detach();
    }

    /// `el` with a hover card of camp `n` on the map, when its place is known.
    pub(super) fn camp_card(&self, el: Stateful<Div>, s: &Session, n: usize) -> Stateful<Div> {
        let Some(at) = s.world.camp_place(n) else {
            return el;
        };
        let theme = self.colors;
        let sheets = self.sheets.clone();
        el.tooltip(move |_, cx| {
            cx.new(|_| PlaceCard {
                theme,
                title: format!("拠点 {n}"),
                sheets: sheets.clone(),
                at,
                born: std::time::Instant::now(),
            })
            .into()
        })
        .tooltip_show_delay(std::time::Duration::from_millis(250))
    }
}
