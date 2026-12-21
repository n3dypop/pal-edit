use super::*;
use pal_edit::assets::PalIcon;
#[path = "change_ui.rs"]
mod change_ui;
#[path = "history_ui.rs"]
mod history_ui;
#[path = "keys_ui.rs"]
mod keys_ui;
use keys_ui::{Checked, Follow, Press, Region};
#[path = "label_ui.rs"]
mod label_ui;
#[path = "pal_mark_ui.rs"]
mod pal_mark_ui;
#[path = "skill_drag_ui.rs"]
mod skill_drag_ui;
use skill_drag_ui::{SkillDrag, SkillList};
#[path = "card_menu_ui.rs"]
mod card_menu_ui;
#[path = "restore_ui.rs"]
mod restore_ui;
#[path = "review_ui.rs"]
pub(crate) mod review_ui;
pub(super) use card_menu_ui::CardMenu;
#[path = "sheet_ui.rs"]
mod sheet_ui;
#[path = "skill_ui.rs"]
mod skill_ui;
#[path = "slider_ui.rs"]
mod slider_ui;
pub(super) use skill_ui::SkillImages;
use skill_ui::{ELEMENT_BUTTON, ELEMENT_INLINE, ELEMENT_ROW, PLATE_INK, Rim, SkillHint};
#[path = "compare_ui.rs"]
mod compare_ui;
#[path = "glass.rs"]
mod glass;
#[path = "icons.rs"]
mod icons;
#[path = "motion.rs"]
mod motion;
pub(crate) use motion::Transition;
#[path = "pal_drag_ui.rs"]
mod pal_drag_ui;
#[path = "splash.rs"]
mod splash;
pub(super) use compare_ui::Comparison;
use icons::Hint;
pub(super) use icons::Icon;
use pal_drag_ui::Spot;
pub(crate) use splash::Splash;
#[path = "transform_ui.rs"]
mod transform_ui;
pub(super) use transform_ui::Transform;
#[path = "parents_ui.rs"]
mod parents_ui;
pub(super) use parents_ui::Parents;
#[path = "create_ui.rs"]
pub(crate) mod create_ui;
pub(super) use create_ui::Create;
#[path = "dex_ui.rs"]
mod dex_ui;
#[path = "preset_ui.rs"]
mod preset_ui;
#[path = "shop_ui.rs"]
mod shop_ui;
#[path = "skill_preset_ui.rs"]
pub(crate) mod skill_preset_ui;
pub(crate) use dex_ui::DexPage;
pub(crate) use shop_ui::ShopPage;
#[path = "preferences_ui.rs"]
mod preferences_ui;
pub(crate) use preferences_ui::PreferencesPage;
#[path = "arrange_ui.rs"]
mod arrange_ui;
#[path = "backup_ui.rs"]
mod backup_ui;
pub(super) use backup_ui::Backups;
#[path = "duplicate_ui.rs"]
mod duplicate_ui;
#[path = "settings_ui.rs"]
mod settings_ui;
pub(super) use arrange_ui::Arrange;
pub(crate) use place_card_ui::Sheets;
pub(super) use settings_ui::Console;
pub(crate) use settings_ui::{Artwork, SettingsCache};
#[path = "habitat_ui.rs"]
mod habitat_ui;
#[path = "place_card_ui.rs"]
mod place_card_ui;
pub(crate) use habitat_ui::HabitatArt;
#[path = "roster_ui.rs"]
mod roster_ui;
pub(super) use duplicate_ui::Draft;
#[path = "training_ui.rs"]
mod training_ui;
pub(super) use roster_ui::{Grid, search_entry};

const FOLDER: &str =
    "M3 19V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v2M3 19L6 10h16l-3 10H4a1 1 0 0 1-1-1Z";
const CHECK: &str = "M3 12l6 6L21 5";
const SHIELD: &str = "M12 2l8 3v6c0 5-3 8-8 11-5-3-8-6-8-11V5Z M8 12l3 3 5-6";
const LOCK: &str = "M5 10h14v11H5ZM8 10V7a4 4 0 0 1 8 0v3M12 14v3";
/// Outline warning triangle, the same height and line as `LOCK`.
const WARN: &str = "M12 4 21.5 20.5H2.5ZM12 10v4.5m0 3v.1";
const ALERT: &str = "M21 12a9 9 0 1 0-18 0a9 9 0 1 0 18 0M12 7v6m0 3v.1";
const NEXT: &str = "M9 5l7 7-7 7";
const LAYERS: &str = "M2 8l10-5 10 5-10 5ZM2 12l10 5 10-5M2 16l10 5 10-5";
const SPARKLE: &str = "M10 4q.5 8 8 9-7.5 1-8 9-.5-8-8-9 7.5-1 8-9ZM18 2v6m-3-3h6";
/// Drawn arrow from inputs to an output, or from an old value to a new one.
const FLOW: &str = "M3 12h17M14 6l6 6-6 6";

const PREV: &str = "M15 5l-7 7 7 7";

/// The frame each outline symbol is drawn in: its visible box centred, the
/// long side 92% of the square as the game's symbols and the glyphs in
/// `glyphs/` are (80% for the line operators: check, the arrows), with the
/// line 1.8 of 24 at the old frame scaled to keep its weight. Measured with
/// the stroke, so a symbol drawn at a size matches an `Icon` at that size.
fn symbol_frame(path: &str) -> (&'static str, &'static str) {
    match path {
        ALERT | LOCK => ("1.324 1.324 21.352 21.352", "1.601"),
        CHECK => ("-0.472 -0.965 24.944 24.944", "1.871"),
        FLOW => ("-0.236 0.252 23.496 23.496", "1.763"),
        FOLDER => ("1.24 0.745 22.509 22.509", "1.688"),
        LAYERS | SHIELD => ("0.162 0.162 23.673 23.673", "1.775"),
        NEXT => ("2.796 2.301 19.398 19.398", "1.454"),
        PREV => ("1.806 2.301 19.398 19.398", "1.454"),
        SPARKLE => ("-0.332 0.162 23.673 23.673", "1.775"),
        WARN => ("0.762 0.996 22.476 22.476", "1.685"),
        _ => ("0 0 24 24", "1.8"),
    }
}

pub(super) fn symbol(path: &'static str, size: f32, color: u32) -> Svg {
    let (frame, line) = symbol_frame(path);
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="{frame}"><path d="{path}" stroke="black" stroke-width="{line}" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    svg()
        .data(data.as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
fn dot(c: u32) -> Div {
    div().size(px(6.)).flex_none().bg(rgb(c)).rounded_full()
}
fn mono(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    txt(s, size, color).font_family("Geist Mono")
}
fn sans() -> Font {
    let mut f = font("Geist");
    f.fallbacks = Some(FontFallbacks::from_fonts(vec![
        "Yu Gothic UI".into(),
        "Meiryo".into(),
    ]));
    f
}
fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
/// Text in the editor's language: the Japanese source, or its translation.
pub(crate) fn tr(s: impl Into<SharedString>) -> SharedString {
    let s = s.into();
    match pal_edit::i18n::tr(&s) {
        Some(t) => t.into(),
        None => s,
    }
}
fn txt(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 7.))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(tr(s))
}
fn note(s: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(21.))
        .text_color(rgb(color))
        .child(tr(s))
        .flex_none()
}
fn bold(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    txt(s, size, color).font_weight(FontWeight::SEMIBOLD)
}

/// A section title with a rule after it, as the game's status screen.
fn heading_line(t: Palette, title: &str) -> Div {
    row()
        .flex_none()
        .pt_2()
        .gap_2()
        .child(bold(title.to_owned(), 13., t.fg).flex_none())
        .child(div().flex_1().h(px(1.)).bg(rgb(t.line)))
}

/// A resampled picture by its source's address and side, with the source
/// held so that address is not reused.
type Fitted = std::collections::HashMap<(usize, u32), [Arc<RenderImage>; 2]>;

thread_local! {
    /// Device pixels per logical pixel in the frame being built.
    static FIT_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
    /// Faces and item art resampled for the size they are drawn at, keyed
    /// by the source picture (held, so its address stays unique) and side.
    static FITTED: std::cell::RefCell<Fitted> = Default::default();
}

/// `source` resampled to be drawn `size` logical pixels wide. The renderer
/// samples a picture without mipmaps, so a large master drawn small would
/// shimmer; this keeps each draw at its own pixel size.
pub(super) fn fitted(source: &Arc<RenderImage>, size: f32) -> Arc<RenderImage> {
    let scale = FIT_SCALE.with(std::cell::Cell::get);
    let side = ((size * scale).round() as u32).clamp(1, 1024);
    let dims = source.size(0);
    let (w, h) = (dims.width.0.max(0) as u32, dims.height.0.max(0) as u32);
    if w.max(h) <= side {
        return source.clone();
    }
    let key = (Arc::as_ptr(source) as usize, side);
    if let Some(image) = FITTED.with(|m| m.borrow().get(&key).map(|[_, i]| i.clone())) {
        return image;
    }
    let Some(pixels) = source
        .as_bytes(0)
        .and_then(|b| image::RgbaImage::from_raw(w, h, b.to_vec()))
    else {
        return source.clone();
    };
    // The bytes are BGRA; resampling treats the colour channels alike.
    let made = Arc::new(RenderImage::new(vec![image::Frame::new(
        pal_edit::assets::icon_art::fit(&pixels, side),
    )]));
    FITTED.with(|m| {
        let mut map = m.borrow_mut();
        if map.len() > 4096 {
            map.clear();
        }
        map.insert(key, [source.clone(), made.clone()]);
    });
    made
}

fn gap() -> Div {
    div().flex_1()
}
fn place(loc: Location) -> String {
    match loc {
        Location::Party => "手持ちパル".into(),
        Location::Box => "パルボックス".into(),
        Location::Camp(i) => format!("拠点 {i}"),
        Location::Other => "その他".into(),
        Location::Dimension => "パル次元ストレージ".into(),
        Location::Global => "グローバルパルボックス".into(),
    }
}
impl Editor {
    fn reset_max_progress(&mut self, cx: &mut Context<Self>) {
        let (Some(game), Some(s)) = (&self.game, &self.data) else {
            return;
        };
        let player = s.player;
        let ids = s.world.residual_progress(player, &s.edits);
        if ids.is_empty()
            || !confirm(&format!(
                "選択プレイヤーの手持ち・ボックス・次元にある★4 の {} 体で、残っている濃縮進捗を 0 に戻しますか？\n一覧の絞り込みに関係なく対象全体に適用します。★0〜3 の進捗とランクは変更しません。\n保存までは「変更」で取り消せます。",
                ids.len()
            ))
        {
            return;
        }
        let game = game.clone();
        let world = s.world.clone();
        let edits = s.edits.clone();
        let mode = self.mode;
        let dir = s.dir.clone();
        let details = ids
            .iter()
            .map(|&i| {
                let pal = &world.pals[i];
                Detail::new(
                    "",
                    format!("{}　{} {} 番", s.labels[i], place(pal.location), pal.slot),
                    vec![Change::set(
                        "★4 の濃縮進捗",
                        s.stats(i).training.progress,
                        0,
                    )],
                )
            })
            .collect::<Vec<_>>();
        self.run(
            cx,
            "濃縮進捗と保管先を確認しています…",
            move || {
                let next = world.clear_max_progress(&game, mode, player, &edits)?;
                let entry = JournalEntry {
                    title: format!("★4 の残存進捗をリセット　{} 体", details.len()),
                    details: details.into(),
                };
                Ok((Session::from_world(Some(&game), &dir, next, false)?, entry))
            },
            |e, (next, entry)| e.finish_action(next, None, entry),
        );
    }

    fn export_audit(&mut self, cx: &mut Context<Self>) {
        let (Some(game), Some(s)) = (&self.game, &self.data) else {
            return;
        };
        let Some(path) = FileDialog::new()
            .add_filter(pal_edit::i18n::text("個体の判定・差分"), &["json"])
            .set_file_name("pal-audit.json")
            .save_file()
        else {
            return;
        };
        let (game, world, initial, edits) = (
            game.clone(),
            s.world.clone(),
            s.initial.clone(),
            s.edits.clone(),
        );
        self.run(
            cx,
            "読込時と現在の個体を照合しています…",
            move || game.export_audit(&path, &initial, &world.pals, &edits),
            |e, ()| e.notice = "全個体の判定と読込時からの差分を JSON に保存しました".into(),
        );
    }
}
fn value(n: Option<u8>) -> String {
    n.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
}
/// A control pressed by mouse, Enter or Space. It is a tab stop with a
/// focus ring and reads as a button unless the caller gives another role.
#[track_caller]
fn act(
    id: impl Into<ElementId>,
    cx: &mut Context<Editor>,
    f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let site = std::panic::Location::caller();
    keys_ui::focusable(row().id(id.clone()), site, &id, cx)
        .role(Role::Button)
        .flex_none()
        .cursor_pointer()
        .rounded(px(6.))
        .justify_center()
        .on_click(cx.listener(move |e, _, _, cx| {
            if !e.busy {
                f(e, cx);
                cx.notify()
            }
        }))
}

/// A skill row, with its card under it while one of the row's buttons
/// holds keyboard focus: what hovering shows, shown to the keys too.
fn focus_card(item: Stateful<Div>, card: Option<AnyView>) -> Div {
    div().w_full().child(item).when_some(card, |d, card| {
        d.child(
            deferred(
                anchored()
                    .snap_to_window_with_margin(px(8.))
                    .child(div().pt_1().child(card)),
            )
            .with_priority(2),
        )
    })
}

/// The buttons the main top bar shows; see `Editor::top_bar`.
#[derive(Default)]
struct TopBar {
    dex: bool,
    edit: bool,
    review: bool,
    save: bool,
}

/// `n` with thousands separated by commas, as in 2,098.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn pick_game(e: &mut Editor, _: &mut Context<Editor>) {
    e.open_preferences();
}
fn pick_save(e: &mut Editor, cx: &mut Context<Editor>) {
    if e.discard_ok()
        && let Some(path) = select_save(e.paths.save_dir().as_deref())
    {
        e.load_world(path, cx);
    }
}
impl Palette {
    fn badge(self, s: impl Into<SharedString>, color: u32) -> Div {
        txt(s, 12., color)
            .font_weight(FontWeight::MEDIUM)
            .px_2()
            .py(px(1.))
            .flex_none()
            .rounded(px(5.))
            .bg(rgb(if color == self.gold {
                self.warn_bg
            } else if color == self.success {
                self.success_bg
            } else {
                self.soft
            }))
    }

    fn line(self) -> Div {
        div().w_full().flex_none().h(px(1.)).bg(rgb(self.line))
    }

    #[track_caller]
    fn button(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let label = label.into();
        act(id, cx, f)
            .aria_label(tr(label.clone()))
            .px_2()
            .h(px(30.))
            .border_1()
            .border_color(rgb(if color == self.gold {
                self.warn_border
            } else {
                self.border
            }))
            .bg(rgb(if color == self.gold {
                self.warn_bg
            } else {
                self.surface
            }))
            .hover(move |d| {
                d.bg(rgb(if color == self.surface {
                    self.primary_hover
                } else {
                    self.hover
                }))
                .border_color(rgb(self.border_hover))
            })
            .child(txt(label, 13., color).font_weight(FontWeight::MEDIUM))
    }

    /// A filter choice with its count: the value, then how many rows
    /// have it in a quieter figure. Pressed reads inverted.
    #[track_caller]
    fn count_chip(
        self,
        id: impl Into<ElementId>,
        (label, count): (String, usize),
        on: bool,
        lead: Option<Img>,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let (ink, quiet) = if on {
            (self.surface, self.surface)
        } else {
            (self.fg, self.dim)
        };
        act(id, cx, f)
            .aria_label(tr(format!("{label}　{count} 件")))
            .checked(Role::RadioButton, on)
            .gap_1()
            .px(px(7.))
            .h(px(24.))
            .border_1()
            .border_color(rgb(if on { self.fg } else { self.border }))
            .bg(rgb(if on { self.fg } else { self.surface }))
            .hover(move |d| {
                if on {
                    d
                } else {
                    d.bg(rgb(self.hover)).border_color(rgb(self.border_hover))
                }
            })
            .when_some(lead, |d, pic| d.pl(px(4.)).child(pic))
            .child(txt(label, 12., ink).font_weight(FontWeight::MEDIUM))
            .child(mono(count.to_string(), 10.5, quiet).opacity(if on { 0.75 } else { 1. }))
    }

    #[track_caller]
    fn primary(
        self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        act(id, cx, f)
            .aria_label(tr(label))
            .px_3()
            .h(px(32.))
            .gap_2()
            .bg(rgb(self.fg))
            .hover(move |d| d.bg(rgb(self.primary_hover)))
            .child(bold(label, 13., self.surface))
    }

    fn back(self, cx: &mut Context<Editor>) -> Stateful<Div> {
        self.tool(
            "back",
            Icon::ArrowLeft,
            "一覧に戻る",
            self.fg,
            cx,
            |e, _| {
                e.panel = Panel::Roster;
                e.filter.clear()
            },
        )
    }
}

impl Editor {
    fn top(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let cheat = self.mode == Mode::Cheat;
        let mut top = row()
            .w_full()
            .h(px(54.))
            .flex_none()
            .px_5()
            .gap_1()
            .bg(rgb(t.surface))
            .border_b_1()
            .border_color(rgb(t.line))
            .children(self.app_icon(32.))
            .child(bold("Pal Edit", 20., t.fg).flex_none());
        if let Some(s) = &self.data {
            if f32::from(window.viewport_size().width) >= 870. {
                top = top.child(txt("/", 20., t.border_hover).mx_1()).child(
                    bold(
                        s.world.title.clone().unwrap_or_else(|| "ワールド".into()),
                        14.,
                        t.fg,
                    )
                    .max_w(px(224.))
                    .min_w_0()
                    .truncate(),
                );
            }
            if s.world.modded {
                top = top.child(t.badge("MOD", t.gold));
            }
        }
        top = top.child(gap());
        if matches!(self.panel, Panel::Compare(_)) {
            return top.child(t.back(cx));
        }
        if matches!(self.panel, Panel::Transform(_)) {
            return top.child(t.tool(
                "leave-transform",
                Icon::ArrowLeft,
                "一覧に戻る",
                t.fg,
                cx,
                |e, _| e.close_transform(),
            ));
        }
        if matches!(self.panel, Panel::Parents(_)) {
            return top.child(t.tool(
                "parents-close",
                Icon::ArrowLeft,
                "戻る",
                t.fg,
                cx,
                |e, _| e.close_parents(),
            ));
        }
        if matches!(self.panel, Panel::Create(_)) {
            return top
                .child(t.badge(
                    if cheat {
                        "Extended mode"
                    } else {
                        "Standard mode"
                    },
                    if cheat { t.gold } else { t.dim },
                ))
                .child(t.tool(
                    "close-create",
                    Icon::Close,
                    "キャンセル",
                    t.dim,
                    cx,
                    |e, _| {
                        e.filter.clear();
                        e.panel = Panel::Roster;
                        e.warning = false;
                        e.notice = "個体生成を閉じました".into();
                    },
                ));
        }
        if matches!(self.panel, Panel::Dex(_)) {
            return self.dex_top(top, cx);
        }
        if matches!(self.panel, Panel::Shops(_)) {
            return top.child(t.tool(
                "leave-shop",
                Icon::ArrowLeft,
                "パル一覧に戻る",
                t.fg,
                cx,
                |e, _| {
                    e.panel = Panel::Roster;
                    e.notice = "パル一覧に戻りました".into();
                },
            ));
        }
        if matches!(&self.panel, Panel::Preferences(_)) {
            return top
                .child(t.tool(
                    "preferences-cancel",
                    Icon::Close,
                    "キャンセル",
                    t.dim,
                    cx,
                    |e, _| e.close_preferences(),
                ))
                .child(t.primary("preferences-apply", "設定を保存", cx, |e, cx| {
                    e.apply_preferences(cx)
                }));
        }
        if matches!(&self.panel, Panel::Backups(_)) {
            return top.child(t.tool(
                "close-backups",
                Icon::ArrowLeft,
                if self.data.is_some() {
                    "パル一覧に戻る"
                } else {
                    "戻る"
                },
                t.fg,
                cx,
                |e, _| {
                    e.panel = Panel::Roster;
                    e.notice = "バックアップ画面を閉じました".into();
                    e.warning = false;
                },
            ));
        }
        if let Panel::Settings(c) = &self.panel {
            return top
                .child(t.badge(
                    if self.mode == Mode::Cheat {
                        "Extended mode"
                    } else {
                        "Standard mode"
                    },
                    if self.mode == Mode::Cheat {
                        t.gold
                    } else {
                        t.dim
                    },
                ))
                .child(t.tool(
                    "close-settings",
                    Icon::ArrowLeft,
                    "パル一覧に戻る",
                    t.fg,
                    cx,
                    |e, _| e.close_settings(),
                ))
                .child(
                    t.tool(
                        "apply-settings",
                        Icon::Check,
                        format!("検査して反映  {}", c.changes.len()),
                        t.surface,
                        cx,
                        |e, cx| e.apply_settings(cx),
                    )
                    .w_auto()
                    .gap_1()
                    .px_2()
                    .child(mono(c.changes.len().to_string(), 12., t.surface))
                    .bg(rgb(t.fg)),
                );
        }
        let bar = self.top_bar();
        // Groups in the order of the work: look up and change, the files
        // (open, backups), review and save, then the editor itself (its
        // mode and settings) at the far end, as settings usually sit. Each
        // group is named for a screen reader; the arrow keys run along the
        // whole bar.
        let group = |id: &'static str, label: &'static str| {
            row()
                .id(id)
                .flex_none()
                .gap_1()
                .role(Role::Group)
                .aria_label(tr(label))
        };
        let mut groups: Vec<Stateful<Div>> = Vec::new();
        let dex_tool = |cx: &mut Context<Self>| {
            t.tool(
                "dex",
                Icon::Paldex,
                "ゲーム図鑑　パル・アイテム・スキル・全データ表（Ctrl+G）",
                t.fg,
                cx,
                |e, cx| e.open_dex(cx),
            )
            .aria_keyshortcuts("Control+G")
        };
        if bar.edit {
            // The guide sits right after the world, the screens it explains.
            let mut edit = group("top-edit", "パルと世界")
                .child(
                    t.tool(
                        "create",
                        Icon::Plus,
                        "個体を生成（Ctrl+N）",
                        t.fg,
                        cx,
                        |e, cx| e.open_create(cx),
                    )
                    .aria_keyshortcuts("Control+N"),
                )
                .child(t.tool(
                    "restore-all",
                    Icon::Heal,
                    if cheat {
                        "全個体を回復（HP・満腹度・SAN）"
                    } else {
                        "全個体を回復（満腹度・SAN）"
                    },
                    t.fg,
                    cx,
                    |e, cx| e.restore(None, cx),
                ))
                .child(t.tool(
                    "settings",
                    Icon::Globe,
                    "プレイヤー・世界",
                    t.fg,
                    cx,
                    |e, cx| e.open_settings(cx),
                ));
            if bar.dex {
                edit = edit.child(dex_tool(cx));
            }
            groups.push(edit);
        } else if bar.dex {
            groups.push(group("top-look", "調べる").child(dex_tool(cx)));
        }
        let mut files = group("top-files", "ファイル");
        if self.data.is_some() {
            files = files.child(
                t.tool(
                    "load",
                    Icon::Folder,
                    "セーブを開く（Ctrl+O）",
                    t.fg,
                    cx,
                    pick_save,
                )
                .aria_keyshortcuts("Control+O"),
            );
        }
        groups.push(files.child(t.tool(
            "backups",
            Icon::Archive,
            "バックアップと復元",
            t.fg,
            cx,
            |e, cx| e.open_backups(cx),
        )));
        let mut save_group = group("top-save", "変更と保存");
        let mut saving = false;
        // Its first cell is a text badge, at its box edge, where the other
        // groups end on icons inside their buttons' 6 px padding.
        let mut editor = group("top-editor", "エディタ").pl(px(6.));
        if let Some(s) = &self.data {
            if bar.review {
                saving = true;
                let total = s.edits.len() + s.journal.len();
                editor = editor.child(t.badge(
                    if cheat {
                        "Extended mode"
                    } else {
                        "Standard mode"
                    },
                    if cheat { t.gold } else { t.dim },
                ));
                save_group = save_group.child(
                    t.tool(
                        "changes",
                        Icon::List,
                        format!("変更の確認・取り消し　{total} 件（Ctrl+E）"),
                        t.fg,
                        cx,
                        |e, _| e.panel = Panel::Summary,
                    )
                    .aria_keyshortcuts("Control+E")
                    .w_auto()
                    .px_2()
                    .gap_1()
                    .child(mono(total.to_string(), 12., t.fg)),
                );
                let enabled = bar.save;
                let ink = if enabled { t.surface } else { t.disabled };
                // Both saves in the same 32 px box with a 1 px edge; the
                // filled one is the primary action.
                let save = row()
                    .h(px(32.))
                    .w(px(32.))
                    .justify_center()
                    .rounded(px(6.))
                    .flex_none()
                    .border_1()
                    .border_color(rgb(if enabled { t.fg } else { t.soft }))
                    .bg(rgb(if enabled { t.fg } else { t.soft }))
                    .child(Icon::Download.view(18., ink));
                let save_as = row()
                    .h(px(32.))
                    .w(px(32.))
                    .justify_center()
                    .rounded(px(6.))
                    .flex_none()
                    .border_1()
                    .border_color(rgb(if enabled { t.line } else { t.soft }))
                    .child(Icon::SaveAs.view(18., if enabled { t.fg } else { t.disabled }));
                save_group = if enabled {
                    save_group
                        .child(
                            save.id("save")
                                .press("save", cx)
                                .hint(t, "上書き保存・保存前に自動バックアップ（Ctrl+S）")
                                .aria_keyshortcuts("Control+S")
                                .cursor_pointer()
                                .hover(move |d| {
                                    d.bg(rgb(t.primary_hover))
                                        .border_color(rgb(t.primary_hover))
                                })
                                .on_click(cx.listener(|e, _, _, cx| {
                                    if !e.busy {
                                        e.save(cx);
                                        cx.notify()
                                    }
                                })),
                        )
                        .child(
                            save_as
                                .id("save-as")
                                .press("save-as", cx)
                                .hint(t, "別名で保存・新しいフォルダに書き出し（Ctrl+Shift+S）")
                                .aria_keyshortcuts("Control+Shift+S")
                                .cursor_pointer()
                                .hover(move |d| d.bg(rgb(t.hover)))
                                .on_click(cx.listener(|e, _, _, cx| {
                                    if !e.busy {
                                        e.save_as(cx);
                                        cx.notify()
                                    }
                                })),
                        )
                } else {
                    save_group
                        .child(
                            save.id("save")
                                .cursor_not_allowed()
                                .hint(t, "上書き保存　変更なし"),
                        )
                        .child(
                            save_as
                                .id("save-as")
                                .cursor_not_allowed()
                                .hint(t, "別名で保存　変更なし"),
                        )
                };
            } else {
                editor = editor.child(t.badge("読み取り専用", t.gold));
            }
        } else {
            // Before a world is open the language sits at the top right.
            groups.push(group("top-language", "言語").child(self.language_menu(
                "language-first",
                &self.language,
                cx,
                |e, code, cx| e.switch_language(code, cx),
            )));
            editor = editor.child(if cheat {
                t.badge("Extended mode", t.gold)
            } else {
                mono("LOCAL EDITOR", 11., t.dim)
            });
        }
        if saving {
            groups.push(save_group);
        }
        groups.push(editor.child(self.preference_button(cx)));
        let mut tools = row()
            .id("toolbar")
            .flex_none()
            .gap_1()
            .role(Role::Toolbar)
            .aria_label(tr("ツールバー"));
        for (n, g) in groups.into_iter().enumerate() {
            if n > 0 {
                tools = tools.child(t.divider());
            }
            tools = tools.child(g);
        }
        top.child(tools)
    }

    /// The main top bar is up: not one of the screens with a bar of their own.
    pub(super) fn standard_top(&self) -> bool {
        !matches!(
            self.panel,
            Panel::Compare(_)
                | Panel::Transform(_)
                | Panel::Parents(_)
                | Panel::Create(_)
                | Panel::Dex(_)
                | Panel::Shops(_)
                | Panel::Preferences(_)
                | Panel::Backups(_)
                | Panel::Settings(_)
        )
    }

    /// What the main top bar offers now. Its shortcuts follow it.
    fn top_bar(&self) -> TopBar {
        let game = self.game.is_some();
        let Some(s) = &self.data else {
            return TopBar {
                dex: game,
                ..TopBar::default()
            };
        };
        let review = game
            && (s.world.pending()
                || s.world.pals.iter().any(|p| p.editable)
                || !s.world.players.is_empty());
        TopBar {
            dex: game,
            edit: game && !s.world.global_only() && !s.world.players.is_empty(),
            review,
            save: review && (!s.edits.is_empty() || s.world.pending()),
        }
    }

    /// The top bar's shortcuts, while it shows the button: Ctrl+G the game
    /// guide, Ctrl+N a new pal, Ctrl+O a save, Ctrl+, the editor settings,
    /// Ctrl+E the changes, Ctrl+S saving over the save and Ctrl+Shift+S
    /// saving as a new folder.
    pub(super) fn top_key(&mut self, k: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = k.keystroke.modifiers;
        let bar = self.top_bar();
        // Ctrl+Shift+S: save as a new folder.
        if m.control
            && m.shift
            && m.number_of_modifiers() == 2
            && k.keystroke.key.eq_ignore_ascii_case("s")
            && bar.save
            && !self.busy
            && self.standard_top()
            && self.menu.is_none()
        {
            self.save_as(cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !m.control
            || m.number_of_modifiers() != 1
            || self.busy
            || !self.standard_top()
            || self.roster_filter.composing()
            || self.menu.is_some()
        {
            return;
        }
        let bar = self.top_bar();
        match k.keystroke.key.as_str() {
            "g" if bar.dex => self.open_dex(cx),
            "n" if bar.edit => self.open_create(cx),
            "o" if self.data.is_some() => pick_save(self, cx),
            "," => self.open_preferences(),
            "e" if bar.review => self.panel = Panel::Summary,
            "s" if bar.save => self.save(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn start(&self, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ready = self.game.is_some();
        let mut group = col().w(px(530.)).gap_3();
        for i in 0..2 {
            let game = i == 0;
            let color = if game && ready { t.success } else { t.fg };
            let mut line = row()
                .gap_4()
                .p_5()
                .border_1()
                .border_color(rgb(t.line))
                .rounded(px(10.))
                .bg(rgb(t.surface))
                .child(
                    div()
                        .size(px(36.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(symbol(
                            if !game {
                                FOLDER
                            } else if ready {
                                CHECK
                            } else {
                                LAYERS
                            },
                            18.,
                            color,
                        )),
                )
                .child(
                    col()
                        .flex_1()
                        .gap_1()
                        .child(bold(
                            if game {
                                "ゲーム本体"
                            } else {
                                "ワールド・別保管"
                            },
                            15.,
                            t.fg,
                        ))
                        .child(txt(
                            if game {
                                if ready {
                                    "本体の名前・スキル・配合表を読み込みました"
                                } else {
                                    "インストール先の Palworld フォルダ"
                                }
                            } else {
                                "Level.sav・次元保管・グローバル保管"
                            },
                            13.,
                            t.dim,
                        )),
                );
            line = if game && !ready {
                line.child(t.primary("game-start", "設定を開く", cx, pick_game))
            } else if game {
                line.child(t.button("game-start", "設定", t.fg, cx, pick_game))
            } else if ready {
                line.child(t.primary("world-start", "セーブを開く", cx, pick_save))
            } else {
                line.child(t.button("world-start", "ID で閲覧", t.dim, cx, pick_save))
            };
            group = group.child(line);
        }
        if ready {
            group = group.child(
                row()
                    .gap_4()
                    .px_5()
                    .py_4()
                    .border_1()
                    .border_color(rgb(t.line))
                    .rounded(px(10.))
                    .bg(rgb(t.surface))
                    .child(
                        div()
                            .size(px(36.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(t.line))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::Paldex.view(18., t.fg)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(bold("ゲーム図鑑", 15., t.fg))
                            .child(txt("パル・アイテム・スキル・配合・火力計算", 13., t.dim)),
                    )
                    .child(t.button("dex-start", "図鑑を開く", t.fg, cx, |e, cx| {
                        e.open_dex(cx)
                    })),
            );
        }
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .child(
                col()
                    .w(px(530.))
                    .gap_2()
                    .mb_6()
                    .child(bold("ワールドを開く", 26., t.fg))
                    .child(note(
                        "ゲームを終了してから、ローカルのセーブを選択してください。",
                        t.dim,
                    )),
            )
            .child(group)
            .child(
                row()
                    .mt_5()
                    .gap_2()
                    .child(symbol(SHIELD, 15., t.dim))
                    .child(txt(
                        "保存の前に元のセーブを自動でバックアップします",
                        13.,
                        t.dim,
                    )),
            )
    }
    /// The bar along the window's foot, all in short English like the
    /// build facts: the state (the latest message in full on hover, and in
    /// a dialog on click), the pal and change counts, the versions. A rule
    /// stands only between two cells that are both shown.
    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let fact = |label: &str, value: String| {
            row()
                .flex_none()
                .gap_1()
                .child(txt(label.to_owned(), 11., t.dim))
                .child(mono(value, 11., t.fg))
        };
        let (word, ink) = if self.busy {
            ("Working…", t.dim)
        } else if self.warning {
            ("Warning", t.gold)
        } else {
            ("Ready", t.dim)
        };
        let state = row()
            .gap_1p5()
            .child(div().size(px(6.)).rounded_full().bg(rgb(ink)))
            .child(txt(word, 12., if self.warning { t.gold } else { t.fg }));
        let state = if self.notice.is_empty() {
            state.flex_none().into_any_element()
        } else {
            act("status", cx, |e, _| {
                MessageDialog::new()
                    .set_title("Pal Edit")
                    .set_description(pal_edit::i18n::text(&e.notice))
                    .show();
            })
            .h(px(23.))
            .px_1p5()
            // The hover fill spills past the text; the text keeps its place.
            .mx(px(-6.))
            .child(state)
            .hover(move |d| d.bg(rgb(t.soft)))
            .hint(t, self.notice.clone())
            .aria_label(tr(format!("{word}　{}", self.notice)))
            .into_any_element()
        };
        let mut left: Vec<AnyElement> = vec![state];
        if let Some(s) = &self.data {
            left.push(fact("Pals", grouped(s.world.pals.len())).into_any_element());
            let total = s.edits.len() + s.journal.len();
            if total > 0 {
                left.push(fact("Changes", grouped(total)).into_any_element());
            }
            if s.multi && !s.marked.is_empty() {
                left.push(fact("Selected", grouped(s.marked.len())).into_any_element());
            }
        }
        let right: Vec<AnyElement> = vec![
            fact("Pal Edit", format!("v{}", env!("CARGO_PKG_VERSION"))).into_any_element(),
            fact("Supports Palworld", format!("v{SUPPORTED_GAME}")).into_any_element(),
        ];
        let ruled = |cells: Vec<AnyElement>| {
            let mut out = row().flex_none().gap_2();
            for (n, cell) in cells.into_iter().enumerate() {
                if n > 0 {
                    out = out.child(t.divider());
                }
                out = out.child(cell);
            }
            out
        };
        row()
            .flex_none()
            .w_full()
            .h(px(34.))
            .pl(px(12.))
            .pr_4()
            .gap_2()
            .border_t_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .child(ruled(left).min_w_0())
            .child(gap())
            .child(ruled(right))
    }

    /// The theme choice, built into the window's bottom-right corner: it
    /// runs the status bar's full height to the window edge, its cells
    /// parted by the bar's own lines, the chosen one filled and marked by a
    /// line along the bar's top edge, with no frame of its own.
    fn theme_switcher(&self, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        // The bar's gap and 2 px put the last fact as far from the line as
        // the first icon sits inside its cell.
        let mut group = row()
            .flex_none()
            .h_full()
            .ml(px(2.))
            .border_l_1()
            .border_color(rgb(t.line));
        for (n, (id, theme, path)) in [
            ("system", Theme::System, Icon::ThemeSystem),
            ("light", Theme::Light, Icon::Sun),
            ("dark", Theme::Dark, Icon::ThemeDark),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = self.theme == theme;
            let option = row()
                .id(id)
                .h_full()
                .w(px(36.))
                .justify_center()
                .cursor_pointer()
                .when(n > 0, |d| d.border_l_1().border_color(rgb(t.line)))
                .when(selected, |d| {
                    d.bg(rgb(t.soft)).shadow(vec![
                        BoxShadow::new(px(0.), px(2.), rgb(t.fg).into()).inset(),
                    ])
                })
                .when(!selected, |d| d.hover(move |d| d.bg(rgb(t.soft))))
                .child(path.view(16., if selected { t.fg } else { t.dim }))
                .press(id, cx)
                .role(Role::RadioButton)
                .aria_label(tr(theme.label()))
                .aria_selected(selected)
                .hint(t, theme.label())
                .on_click(cx.listener(move |e, _, window, cx| {
                    e.theme = theme;
                    e.recolor(window);
                    if Preferences::load()
                        .and_then(|mut prefs| {
                            prefs.theme = theme;
                            prefs.save()
                        })
                        .is_err()
                    {
                        e.warn("テーマ設定を保存できません。今回の起動中のみ適用します".into());
                    }
                    cx.notify();
                }));
            group = group.child(option);
        }
        group
    }

    pub(super) fn fitted(&self, source: &Arc<RenderImage>, size: f32) -> Arc<RenderImage> {
        fitted(source, size)
    }

    fn icon(&self, s: &Session, i: usize, n: f32) -> Div {
        let t = self.colors;
        let portrait = row()
            .size(px(n))
            .flex_none()
            .justify_center()
            .bg(rgb(t.avatar))
            .rounded_full()
            .border_1()
            .border_color(rgb(t.ring));
        let portrait = if let Some(image) = &s.icons[i] {
            // GPUI clips image pixels using the image's own corner radii.
            portrait.child(
                img(self.fitted(image, n - 2.))
                    .size(px(n - 2.))
                    .flex_none()
                    .rounded_full(),
            )
        } else if let Some(unknown) = self.unknown_pic(n * 0.7) {
            portrait.child(unknown)
        } else {
            let initial = s.labels[i].chars().next().unwrap_or('–').to_string();
            portrait.child(bold(initial, n * 0.4, t.dim))
        };
        self.portrait_marks(portrait, s, i, n)
    }

    fn party_tile(
        &self,
        s: &Session,
        i: usize,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let card = self
            .pal_card(s, i, true, cx)
            .w_full()
            .h(px(72.))
            .px_2()
            .gap(px(if narrow { 5. } else { 8. }))
            .justify_start()
            .child(mono(s.world.slot_text(&s.world.pals[i]), 11., t.dim))
            .child(self.icon(s, i, if narrow { 39. } else { 49. }))
            .child(
                col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        bold(s.labels[i].clone(), if narrow { 13. } else { 14. }, t.fg).truncate(),
                    )
                    .child(txt(format!("Lv.{}", value(s.stats(i).level)), 13., t.dim)),
            );
        let card = card.child(self.markers(s, i).absolute().top_1().right_1());
        let p = &s.world.pals[i];
        let spot = Spot {
            location: p.location,
            slot: p.slot,
        };
        self.pal_target(self.pal_source(card, s, i), spot, cx)
    }
    fn party(&self, s: &Session, narrow: bool, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let ids = s
            .world
            .pals
            .iter()
            .enumerate()
            .take_while(|(_, p)| p.location == Location::Party)
            .filter(|(_, p)| s.visible(p))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let mut pane = col()
            .w(px(if narrow { 176. } else { 216. }))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .px_3()
            .pb_4()
            .gap_2()
            .child(
                row()
                    .h(px(53.))
                    .flex_none()
                    .px_1()
                    .gap_2()
                    .child(bold("手持ちパル", 16., t.fg))
                    .child(t.badge(format!("{} 体", ids.len()), t.dim)),
            );
        if s.world.players.len() > 1 {
            pane = pane.child(
                act("player", cx, |e, _| {
                    let s = e.data.as_mut().unwrap();
                    s.multi = false;
                    s.marked.clear();
                    s.player = (s.player + 1) % s.world.players.len();
                    s.grid = Grid::new(Location::Box);
                    e.roster_filter.clear();
                    if let Some(idx) = s.world.pals.iter().position(|p| p.player == Some(s.player))
                    {
                        if s.world.pals[idx].location == Location::Dimension {
                            s.grid = Grid::new(Location::Dimension);
                        }
                        e.select(idx);
                        e.first_page();
                    } else {
                        e.panel = Panel::Roster;
                        e.warn("このプレイヤーには手持ち・ボックスの個体がありません".into());
                    }
                })
                .aria_label(tr(format!(
                    "プレイヤー　{}　次のプレイヤーに切り替え",
                    s.world.players[s.player]
                )))
                .w_full()
                .gap_2()
                .h(px(30.))
                .bg(rgb(t.soft))
                .child(txt(s.world.players[s.player].clone(), 13., t.fg).truncate())
                .child(symbol(NEXT, 14., t.dim)),
            );
        }
        // Only as tall as the party, so a dragged Pal lights just the list.
        let team = col()
            .flex_shrink(1.)
            .min_h_0()
            .gap_1()
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(t.surface));
        // Dropped on the list but not on a Pal, one joins the party.
        let team = self.pal_target(
            team,
            Spot {
                location: Location::Party,
                slot: 0,
            },
            cx,
        );
        let effects = self.party_effects(s, &ids);
        pane = pane.child(
            team.id("team").scroll_y("team").children(
                ids.into_iter()
                    .map(|i| self.party_tile(s, i, narrow, cx))
                    .collect::<Vec<_>>(),
            ),
        );
        pane = pane.when_some(effects, |d, e| d.child(e));
        pane = pane.child(div().flex_1().min_h_0());
        if self.game.is_some() {
            let (n, restricted) = s.issue_counts();
            let color = if n + restricted > 0 {
                t.gold
            } else {
                t.success
            };
            pane = pane.child(
                act("review", cx, |e, _| {
                    e.panel = Panel::Review;
                    e.resolve = None;
                    e.filter.clear();
                })
                .aria_label(tr(if n > 0 {
                    format!("要確認　{n} 体　内訳を開く")
                } else if restricted > 0 {
                    format!("Extended mode 専用　{restricted} 体　内訳を開く")
                } else {
                    "判定内訳を開く".to_string()
                }))
                .px_2()
                .py(px(10.))
                .w_full()
                .min_w_0()
                .flex_none()
                .overflow_hidden()
                .border_1()
                .border_color(rgb(t.line))
                .hover(move |d| d.bg(rgb(t.base)))
                .gap_2()
                .justify_start()
                .child(symbol(
                    if n > 0 {
                        ALERT
                    } else if restricted > 0 {
                        LOCK
                    } else {
                        CHECK
                    },
                    16.,
                    color,
                ))
                .child(
                    // Shrinks with the narrow column; long lines end in an
                    // ellipsis, the whole text stays in the name above.
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        // The words give way before the counts, which
                        // stay whole in any language.
                        .child(
                            row()
                                .gap_2()
                                .min_w_0()
                                .child(bold("要確認", 13., color).min_w_0().truncate())
                                .child(bold(format!("{n} 体"), 13., color).flex_none()),
                        )
                        .child(if restricted > 0 {
                            row()
                                .gap_2()
                                .min_w_0()
                                .child(txt("Extended 専用", 12., t.dim).min_w_0().truncate())
                                .child(txt(format!("{restricted} 体"), 12., t.dim).flex_none())
                        } else {
                            row().min_w_0().child(
                                txt(
                                    format!("全 {} 体の判定内訳", s.world.pals.len()),
                                    12.,
                                    t.dim,
                                )
                                .min_w_0()
                                .truncate(),
                            )
                        }),
                )
                .child(div().flex_none().child(symbol(NEXT, 12., t.dim))),
            );
        }
        pane
    }
    fn filter_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut bar = row().w_full().gap_2().flex_none().child(self.filter.view(
            window,
            t,
            false,
            if matches!(self.panel, Panel::Picker(..)) {
                "名前・ID・効果・取得経路で検索"
            } else {
                "名前・ID で検索"
            },
            cx,
        ));
        if !self.filter.text.is_empty() {
            bar = bar.child(t.tool("clear", Icon::Close, "クリア", t.dim, cx, |e, _| {
                e.filter.clear()
            }));
        }
        bar
    }
    fn detail(&self, s: &Session, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let p = s.pal();
        let stats = s.current();
        let allowed = s.world.may_edit(s.player, p);
        let editable = allowed && (self.mode == Mode::Cheat || !cheat_only(p));
        let g = self.game.as_ref();
        let mut title = row()
            .w_full()
            .flex_none()
            .gap_2()
            .child({
                let title = div().id("detail-place").child(bold(
                    format!("{}　/　{}", place(p.location), s.world.slot_text(p)),
                    13.,
                    t.fg,
                ));
                match p.location {
                    Location::Camp(n) => self.camp_card(title, s, n),
                    _ => title,
                }
            })
            .child(gap());
        if let Some(i) = p.player
            && s.world.players.len() > 1
        {
            title = title.child(txt(format!("P{}", i + 1), 12., t.dim));
        }
        // The state badge or the reset sits before the make-up tools, so
        // those tools keep their place whether or not the pal is edited.
        if cheat_only(p) && allowed && self.mode == Mode::Normal {
            title = title.child(t.badge("Extended mode 専用", t.gold));
        } else if !allowed {
            title = title.child(t.badge("読み取り専用", t.dim));
        } else if s.selected >= s.world.original_count() {
            if stats == &p.stats {
                title = title.child(t.badge("複製", t.blue));
            } else {
                title = title.child(t.tool(
                    "reset-copy",
                    Icon::Reset,
                    "複製時に戻す",
                    t.fg,
                    cx,
                    |e, _| {
                        let initial = e.data.as_ref().unwrap().pal().stats.clone();
                        e.change(initial);
                    },
                ));
            }
        } else if s.edits.contains_key(&s.selected) {
            title = title.child(t.tool(
                "reset",
                Icon::Reset,
                "この個体を戻す",
                t.fg,
                cx,
                |e, _| {
                    if !confirm("この個体の保存していない変更をすべて取り消しますか？")
                    {
                        return;
                    }
                    let s = e.data.as_mut().unwrap();
                    let id = s.selected;
                    s.edits.remove(&id);
                    if let Some(issues) = s.original_issues.get(&id) {
                        s.issues.insert(id, issues.clone());
                    } else {
                        s.issues.remove(&id);
                    }
                    e.select(id);
                    e.notice = "選択個体を読込時の値に戻しました".into();
                    e.warning = false;
                },
            ));
        }
        // Changes to this pal's make-up sit by its title: training, a saved
        // set, and its species or form. Its storage is in the row under the
        // level, and what its species is in the chips under its name.
        if let Some(game) = g {
            title = title.child(
                t.tool(
                    "training",
                    Icon::Adjust,
                    "育成・適性",
                    t.fg,
                    cx,
                    |e, _| {
                        e.filter.clear();
                        e.panel = Panel::Training(Page::Basic);
                    },
                )
                .h(px(27.)),
            );
            if editable && !game.learn.is_human(&p.id) {
                title = title.child(
                    t.tool(
                        "transform",
                        Icon::ComponentVariant,
                        if self.mode == Mode::Normal {
                            "種族・形態の変更　Standard mode ではプレビューのみ"
                        } else {
                            "種族・形態の変更"
                        },
                        t.fg,
                        cx,
                        |e, cx| e.open_transform(cx),
                    )
                    .h(px(27.)),
                );
            }
        }
        // The scroll area clips what it holds: widen it by the reach of the
        // portrait's aura and pad the content back into place.
        let room = px((94. * pal_edit::assets::icon_art::AURA_REACH).ceil() + 2.);
        let sheet = g.and_then(|game| game.pal_stats(p, stats));
        let mut list = col()
            .id(("detail", s.selected))
            .follow(&self.detail_scroll)
            .on_drag_move(cx.listener(Self::scroll_skills))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .pb_4()
            .mx(-room)
            .px(room)
            .mt(px(-4.))
            .pt(room)
            .child(self.sheet_header(s, editable, cx));
        if g.is_some() {
            // Where this pal is kept: copy, move, protect and, set apart,
            // delete. Each with its name, as the row's only buttons.
            let protected = s.selected_ids().iter().any(|&i| {
                self.labels
                    .labels(&s.world.pals[i])
                    .is_some_and(|v| v.protected)
            });
            // Wraps when the words are long (German, Russian…), so the
            // last button never runs past the pane.
            let mut actions = row().flex_none().flex_wrap().gap_1();
            if editable {
                actions = actions
                    .child(t.labeled(
                        "duplicate",
                        Icon::Duplicate,
                        ("複製", "複製（Ctrl+D）"),
                        t.fg,
                        cx,
                        |e, _| e.panel = Panel::Duplicate(Draft::default()),
                    ))
                    .child(t.labeled(
                        "move",
                        Icon::Move,
                        ("移動", "移動・入替（Ctrl+M）"),
                        t.fg,
                        cx,
                        |e, _| e.arrange(0, None),
                    ));
            }
            actions = actions.child(t.labeled(
                "tags",
                Icon::LockClosed,
                (if protected { "保護中" } else { "保護" }, "タグ・削除保護"),
                if protected { t.blue } else { t.fg },
                cx,
                |e, _| e.open_labels(),
            ));
            if editable {
                actions = actions.child(gap()).child(t.labeled(
                    "remove",
                    Icon::Trash,
                    ("削除", "削除（Delete）"),
                    t.fg,
                    cx,
                    |e, _| e.arrange(2, None),
                ));
            }
            list = list.child(actions);
        }
        if matches!(p.location, Location::Global | Location::Dimension) {
            let msg = if !p.editable {
                "閲覧のみ　対応形式と個体ID、次元保管では所有者とロッカーの照合が必要です"
            } else if p.location == Location::Global {
                "グローバルパルボックス　変更はアカウント側の保管ファイルに保存します"
            } else {
                "パル次元ストレージ　所有者とロッカーの個体IDを照合済み"
            };
            list = list.child(
                note(msg, if p.editable { t.dim } else { t.gold })
                    .p_2()
                    .bg(rgb(t.base))
                    .rounded_md(),
            );
        }
        if p.editable && !allowed && matches!(p.location, Location::Camp(_)) {
            list = list.child(note("拠点パルの所属・操作権限を確認できません", t.dim));
        }
        if cheat_only(p) && allowed {
            let hint = if editable {
                "Extended mode 専用　仲間用とは異なる種別 ID です"
            } else {
                "Standard mode では閲覧のみです。編集するには「設定」で Extended mode を有効にしてください。"
            };
            list = list.child(note(hint, t.gold).rounded_md().bg(rgb(t.warn_bg)).p_2());
        }
        let ok = self.report.issues.is_empty();
        let ink = if self.game.is_none() {
            t.dim
        } else if ok {
            t.success
        } else {
            t.gold
        };
        let label = if self.game.is_none() {
            "判定対象外".to_string()
        } else if !ok {
            format!("要確認  {} 項目", self.report.issues.len())
        } else if self.report.evidence.is_empty() {
            "育成条件を確認".into()
        } else {
            "育成・取得経路を確認".into()
        };
        list = list.child(t.line()).child(
            act("audit", cx, |e, _| e.panel = Panel::Proof)
                .w_full()
                .gap_2()
                .h(px(34.))
                .px_2()
                .bg(rgb(if ink == t.gold { t.warn_bg } else { t.base }))
                .hover(move |d| d.bg(rgb(t.soft)))
                .child(symbol(if ok { SHIELD } else { ALERT }, 15., ink))
                .hint(t, "判定を見る")
                .aria_label(tr(format!("{label}　判定を見る")))
                .child(bold(label, 12., ink))
                .child(gap())
                .child(symbol(NEXT, 12., t.dim)),
        );
        let drag_list = editable.then(|| SkillList::new(s, self.mode));
        if let Some(partner) = self.partner_skill(s) {
            list = list.child(partner);
        }
        for (k, field) in [(1, Field::Equipped), (0, Field::Passive)] {
            list = list.child(self.skill_section(s, field, k, editable, drag_list.as_ref(), cx));
        }
        if g.is_some() {
            let i = s.selected;
            let ready = self.needs_restore(s, i);
            let ink = if ready { t.fg } else { t.dim };
            let restore = t
                .labeled(
                    "restore-one",
                    Icon::Heal,
                    (
                        "全回復",
                        match (ready, self.mode == Mode::Cheat) {
                            (false, _) => "回復が必要な値はありません",
                            (true, true) => {
                                "HP・満腹度・SAN を最大まで回復（戦闘不能の蘇生と病気の治療を含む）"
                            }
                            (true, false) => {
                                "満腹度・SAN を最大まで回復（HP は Extended mode のみ）"
                            }
                        },
                    ),
                    ink,
                    cx,
                    move |e, cx| e.restore(Some(i), cx),
                )
                .h(px(26.));
            list = list
                .child(heading_line(t, "状態").child(restore))
                .child(self.vitals(s, sheet.as_ref()))
                .child(self.stat_rows(s, sheet.as_ref(), editable, cx));
            if let Some(work) = self.work_grid(s, cx) {
                list = list.child(work);
            }
            if let Some(food) = self.food_row(s) {
                list = list.child(food);
            }
        }
        list =
            list.child(self.skill_section(s, Field::Learned, 2, editable, drag_list.as_ref(), cx));
        col()
            .h_full()
            .flex_none()
            .w(px(385.))
            .bg(rgb(t.surface))
            .px_4()
            .pt_3()
            .gap_1()
            .child(title.h(px(31.)))
            .child(list)
    }

    /// Equipped moves, passives (two to a row, as in the game) or learnt
    /// moves, with their controls. Effects and sources are on hover; only a
    /// skill that cannot be obtained shows a warning.
    fn skill_section(
        &self,
        s: &Session,
        field: Field,
        k: usize,
        editable: bool,
        drag_list: Option<&Arc<SkillList>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let p = s.pal();
        let stats = s.current();
        let g = self.game.as_ref();
        let v = field.values(stats);
        let passive = field == Field::Passive;
        let mut out = col().gap_1().flex_none();
        let mut section = row()
            .gap_2()
            .pt_2()
            .flex_none()
            .child(bold(field.title(), 13., t.fg))
            .child(txt(
                if field == Field::Learned {
                    (v.len() + self.implicit_moves(s).len()).to_string()
                } else {
                    format!("{} / {}", v.len(), field.limit())
                },
                12.,
                t.dim,
            ))
            .child(div().flex_1().h(px(1.)).bg(rgb(t.line)));
        if editable && field != Field::Learned && g.is_some() {
            let open = self.preset_view.as_ref().is_some_and(|v| v.field == field);
            section = section.child(
                t.labeled(
                    ("presets", k),
                    Icon::Clipboard,
                    ("プリセット", format!("{}のプリセット", field.title())),
                    t.fg,
                    cx,
                    move |e, _| e.toggle_presets(field),
                )
                .aria_expanded(open)
                .when(open, |d| d.bg(rgb(t.soft)))
                .h(px(24.)),
            );
        }
        if editable && v.len() < field.limit() {
            section = section.child(
                t.labeled(
                    ("add", k),
                    Icon::Plus,
                    ("追加", format!("{}を追加", field.title())),
                    t.fg,
                    cx,
                    move |e, _| e.choices(field, None),
                )
                .h(px(24.)),
            );
        }
        if editable && field == Field::Equipped && v.len() < field.limit() {
            out = out.child(
                self.skill_target(
                    section
                        .id("equip-drop")
                        .rounded(px(5.))
                        .hint(t, "習得技をここへドラッグして空き枠に装備"),
                    field,
                    None,
                    cx,
                ),
            );
        } else {
            out = out.child(section);
        }
        if let Some(list) = self.preset_list(s, field, cx) {
            out = out.child(list);
        }
        let mut grid = div().flex().flex_wrap().w_full().gap_y(px(4.));
        for (j, id) in v.iter().enumerate() {
            let route =
                g.map(|game| game.skill_choice(p, stats, field.slot(), Some(j), id, self.mode));
            let art = self.art(id, passive);
            // A move of no element: its power and buttons sit on a liquid
            // plate, in the light theme's ink.
            let burn = self.burns(id, passive);
            let on_plate = if burn { Palette::light() } else { t };
            let bg = self.skill_bg(art, t.base);
            let tip = self
                .skill_tip(id, passive)
                .source(route.as_ref().map(|r| r.source.clone()).unwrap_or_default());
            let invalid = route.as_ref().filter(|r| !r.valid);
            // The row's buttons name the skill and carry the card's text, so
            // a screen reader hears which skill a button acts on.
            let (skill, about) = (tip.name().to_owned(), tr(tip.speech()));
            let can_drag = editable && (v.len() > 1 || field == Field::Learned);
            // The game's move row: name, then the element and power.
            let power = (!passive)
                .then(|| g.and_then(|game| game.skill_power(id)))
                .flatten()
                .map(|power| {
                    // The game prints the power plainly beside the name.
                    row()
                        .flex_none()
                        .px_1()
                        .child(bold(power.to_string(), 13., on_plate.fg))
                });
            let body = row()
                .flex_1()
                .min_w_0()
                .gap_1()
                .py_1()
                // Passives reorder by drag and Alt+arrows as the moves do,
                // and carry the same grip.
                .when(can_drag, |d| d.child(Icon::Grip.view(13., t.disabled)))
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .child(self.skill_name(id, passive, true, bg, 13.))
                        .when_some(invalid.filter(|_| !passive), |d, r| {
                            if r.route.is_empty() {
                                d.child(note(r.source.clone(), t.gold).text_size(px(11.)))
                            } else {
                                d.child(self.breed_chain(&r.route, r.source.clone(), k * 4096 + j))
                            }
                        }),
                )
                .when(passive && invalid.is_some(), |d| {
                    d.child(symbol(ALERT, 13., t.gold))
                })
                .when_some(power, |d, chip| d.child(chip));
            let mut item = row()
                .flex_none()
                .px_1()
                .gap_1()
                .rounded(px(5.))
                .border_1()
                .relative()
                .when_some(self.skill_glow(id, passive, 5., Rim::Ground), |d, glow| {
                    d.child(glow)
                });
            // A clear border, so the effects reach the edge (see `Rim`).
            item = item
                .border_color(transparent_black())
                .bg(rgb(bg))
                .when(burn, |d| d.child(self.liquid_row(5.)));
            if let Some(list) = drag_list.filter(|_| can_drag) {
                let drag = SkillDrag {
                    list: list.clone(),
                    field,
                    index: j,
                };
                item = item.child(self.skill_source(body, drag));
            } else {
                item = item.child(body);
            }
            // The row's buttons sit on the plate.
            let t = on_plate;
            if can_drag {
                // Keyboard reordering from any control in the row: Alt with
                // an arrow moves the skill one place earlier or later.
                let count = v.len();
                item = item.on_key_down(cx.listener(move |e, k: &KeyDownEvent, window, cx| {
                    let m = k.keystroke.modifiers;
                    if !m.alt || m.control || m.shift || m.platform || e.busy {
                        return;
                    }
                    let (to, step) = match k.keystroke.key.as_str() {
                        "up" | "left" if j > 0 => (j, keys_ui::Step::Up),
                        "down" | "right" if j + 1 < count => (j + 1, keys_ui::Step::Down),
                        _ => return,
                    };
                    cx.stop_propagation();
                    e.move_skill_up(field, to);
                    // Focus goes with the skill to its new row, so the
                    // next press moves the same skill again.
                    if let Some(next) = keys_ui::step_from(window.focused(cx).as_ref(), step) {
                        window.focus(&next, cx);
                    }
                    cx.notify();
                }));
            }
            let mark = keys_ui::focus_mark();
            if editable {
                if field != Field::Learned {
                    item = item.child(
                        t.mini(
                            ("replace", k * 4096 + j),
                            Icon::ArrowLeftArrowRight,
                            format!("{skill}を交換"),
                            t.dim,
                            cx,
                            move |e, _| e.choices(field, Some(j)),
                        )
                        .aria_description(about.clone())
                        .h(px(23.)),
                    );
                } else if stats.equipped.contains(id) {
                    item = item.child(
                        div()
                            .id(("active", j))
                            .size(px(22.))
                            .child(Icon::Check.view(16., t.success))
                            .hint(t, "装備中"),
                    );
                } else if stats.equipped.len() < 3 {
                    if g.is_some_and(|game| {
                        game.skill_choice(p, stats, SkillSlot::Equipped, None, id, self.mode)
                            .valid
                    }) {
                        let key = id.clone();
                        item = item.child(
                            t.mini(
                                ("equip", j),
                                Icon::Skill,
                                format!("{skill}を装備"),
                                t.fg,
                                cx,
                                move |e, _| e.choose_skill(Field::Equipped, None, &key),
                            )
                            .aria_description(about.clone())
                            .h(px(23.)),
                        );
                    } else {
                        item = item.child(txt("装備不可", 11., t.disabled).cursor_not_allowed());
                    }
                }
                item = item.child(
                    t.mini(
                        ("remove", k * 4096 + j),
                        Icon::Close,
                        if field == Field::Equipped {
                            format!("{skill}を外す")
                        } else {
                            format!("{skill}を削除")
                        },
                        t.dim,
                        cx,
                        move |e, _| {
                            let mut st = e.data.as_ref().unwrap().current().clone();
                            let game = e.game.as_ref().unwrap();
                            if field == Field::Learned
                                && game.learn.high_moves.contains(&st.learned[j])
                                && !confirm(
                                    "ハイ技は 7 種セットです。習得済みのハイ技とその装備をまとめて外しますか？",
                                )
                            {
                                return;
                            }
                            if let Err(err) = game.apply_skill(&mut st, field.slot(), Some(j), None) {
                                return e.warn(err.to_string());
                            }
                            e.change(st);
                        },
                    )
                    .aria_description(about.clone())
                    .h(px(23.)),
                );
            }
            let tip = tip.note(match (can_drag, field) {
                (false, _) => "",
                (true, Field::Learned) => {
                    "ドラッグか Alt+矢印キーで並べ替え・ドラッグで装備技の枠へ移動"
                }
                _ => "ドラッグか Alt+矢印キーで並べ替え",
            });
            let card = keys_ui::keyboard_focus_since(mark).map(|born| tip.shown(born, cx));
            let item = item
                .id(("skill-row", k * 4096 + j))
                .role(Role::ListItem)
                .skill_hint(tip);
            let item = if editable {
                self.skill_target(item, field, Some(j), cx)
            } else {
                item
            };
            // One to a row, as the moves are, so long names show whole.
            grid = grid.child(focus_card(item.w_full(), card));
        }
        if field == Field::Learned {
            grid = self.known_moves(s, editable, grid, cx);
            grid = self.coming_moves(s, grid);
        }
        out.child(grid)
    }

    /// The species' moves above the individual's level, greyed, in level
    /// order: what raising the level will teach.
    fn coming_moves(&self, s: &Session, mut grid: Div) -> Div {
        let t = self.colors;
        let Some(g) = self.game.as_ref() else {
            return grid;
        };
        let st = s.current();
        let level = st.level.unwrap_or(1);
        let mut seen: Vec<&str> = vec![];
        for (j, (lv, id)) in g.native(s.pal()).iter().enumerate() {
            if *lv <= level
                || !g.learn.actions.contains(id)
                || st
                    .learned
                    .iter()
                    .chain(&st.equipped)
                    .any(|v| v.eq_ignore_ascii_case(id))
                || seen.iter().any(|v| v.eq_ignore_ascii_case(id))
            {
                continue;
            }
            seen.push(id);
            let power = g.skill_power(id);
            let tip = self
                .skill_tip(id, false)
                .note(format!("Lv.{lv} で習得（まだ届いていません）"));
            let item = row()
                .id(("coming-move", j))
                .w_full()
                .flex_none()
                .px_1()
                .gap_1()
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(t.line))
                .opacity(0.5)
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .py_1()
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(self.skill_name(id, false, true, t.surface, 13.)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px_1()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(t.border))
                                .child(txt(format!("Lv.{lv}"), 11., t.dim)),
                        )
                        .when_some(power, |d, p| {
                            d.child(
                                row()
                                    .flex_none()
                                    .px_1()
                                    .child(bold(p.to_string(), 13., t.dim)),
                            )
                        }),
                );
            grid = grid.child(div().w_full().child(item.skill_hint(tip)));
        }
        grid
    }

    /// Moves the individual knows without a row of its own in the save:
    /// its species' moves up to its level, and equipped moves. The game
    /// counts them as learned, so the list shows them after the saved ones.
    pub(super) fn implicit_moves(&self, s: &Session) -> Vec<(String, Option<u8>)> {
        let Some(g) = self.game.as_ref() else {
            return vec![];
        };
        let st = s.current();
        let level = st.level.unwrap_or(1);
        let known = |id: &str, out: &[(String, Option<u8>)]| {
            st.learned.iter().any(|v| v.eq_ignore_ascii_case(id))
                || out.iter().any(|(v, _)| v.eq_ignore_ascii_case(id))
        };
        let mut out: Vec<(String, Option<u8>)> = vec![];
        for (lv, id) in g.native(s.pal()) {
            if *lv <= level && g.learn.actions.contains(id) && !known(id, &out) {
                out.push((id.clone(), Some(*lv)));
            }
        }
        for id in &st.equipped {
            if !known(id, &out) {
                out.push((id.clone(), None));
            }
        }
        out
    }

    fn known_moves(
        &self,
        s: &Session,
        editable: bool,
        mut grid: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let st = s.current();
        let g = self.game.as_ref();
        for (j, (id, level)) in self.implicit_moves(s).into_iter().enumerate() {
            let art = self.art(&id, false);
            let burn = self.burns(&id, false);
            let on_plate = if burn { Palette::light() } else { t };
            let bg = self.skill_bg(art, t.base);
            let power = g.and_then(|game| game.skill_power(&id));
            let equipped = st.equipped.iter().any(|v| v.eq_ignore_ascii_case(&id));
            let why = match level {
                Some(lv) => {
                    format!("Lv.{lv} で習得（セーブには行がなく、ゲームは習得済みとして扱います）")
                }
                None => "装備中（セーブの習得技の行にはありません）".to_string(),
            };
            let tip = self.skill_tip(&id, false).note(why.clone());
            let mut item = row()
                .id(("known-move", j))
                .w_full()
                .flex_none()
                .px_1()
                .gap_1()
                .rounded(px(5.))
                .border_1()
                .relative()
                .border_color(transparent_black())
                .bg(rgb(bg))
                .when_some(self.skill_glow(&id, false, 5., Rim::Ground), |d, glow| {
                    d.child(glow)
                })
                .when(burn, |d| d.child(self.liquid_row(5.)))
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .py_1()
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(self.skill_name(&id, false, true, bg, 13.)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px_1()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(on_plate.border))
                                .child(txt(
                                    match level {
                                        Some(lv) => format!("Lv.{lv}"),
                                        None => "装備".into(),
                                    },
                                    11.,
                                    on_plate.dim,
                                )),
                        )
                        .when_some(power, |d, p| {
                            d.child(row().flex_none().px_1().child(bold(
                                p.to_string(),
                                13.,
                                on_plate.fg,
                            )))
                        }),
                );
            let mark = keys_ui::focus_mark();
            if equipped {
                item = item.child(
                    div()
                        .id(("known-active", j))
                        .size(px(22.))
                        .child(Icon::Check.view(16., on_plate.success))
                        .hint(on_plate, "装備中"),
                );
            } else if editable && st.equipped.len() < 3 {
                let key = id.clone();
                item = item.child(
                    on_plate
                        .mini(
                            ("known-equip", j),
                            Icon::Skill,
                            format!("{}を装備", tip.name()),
                            on_plate.fg,
                            cx,
                            move |e, _| e.choose_skill(Field::Equipped, None, &key),
                        )
                        .aria_description(tr(tip.speech()))
                        .h(px(23.)),
                );
            }
            let card = keys_ui::keyboard_focus_since(mark).map(|born| tip.shown(born, cx));
            grid = grid.child(focus_card(item.skill_hint(tip), card));
        }
        grid
    }

    fn center(&self, s: &Session, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut panel = col().h_full().flex_1().min_w_0().px_4().py_4().gap_3();
        let heading = |title: &str, cx: &mut Context<Self>| {
            row()
                .justify_between()
                .flex_none()
                .child(bold(title.to_string(), 17., t.fg))
                .child(t.back(cx))
        };
        match &self.panel {
            Panel::Labels => return self.labels_view(s, window, cx),
            Panel::Parents(_)
            | Panel::Transform(_)
            | Panel::Compare(_)
            | Panel::Create(_)
            | Panel::Preferences(_)
            | Panel::Settings(_)
            | Panel::Backups(_)
            | Panel::Shops(_)
            | Panel::Dex(_) => {
                unreachable!()
            }
            Panel::Impact(index, page) => {
                let list = &s.journal[*index].details;
                let pages = list.len().div_ceil(25).max(1);
                let index = *index;
                let page = (*page).min(pages - 1);
                panel = panel
                    .child(
                        row()
                            .flex_none()
                            .gap_2()
                            .child(bold("設定の反映内容", 16., t.fg))
                            .child(gap())
                            .when(pages > 1, |v| {
                                v.child(t.tool(
                                    "prev-impact",
                                    Icon::ChevronLeft,
                                    "前のページ",
                                    t.fg,
                                    cx,
                                    move |e, _| {
                                        e.panel = Panel::Impact(index, (page + pages - 1) % pages)
                                    },
                                ))
                                .child(mono(format!("{} / {pages}", page + 1), 12., t.dim))
                                .child(t.tool(
                                    "next-impact",
                                    Icon::ChevronRight,
                                    "次のページ",
                                    t.fg,
                                    cx,
                                    move |e, _| e.panel = Panel::Impact(index, (page + 1) % pages),
                                ))
                            })
                            .child(t.tool(
                                "back-changes",
                                Icon::ArrowLeft,
                                "変更に戻る",
                                t.fg,
                                cx,
                                |e, _| e.panel = Panel::Summary,
                            )),
                    )
                    .child(t.help(
                        "impact-hint",
                        "差分の範囲",
                        "指定した操作と再読込時の表示項目の差分です。内部の参照更新は含みません。",
                        cx,
                    ));
                let mut rows = col()
                    .id(("impact", page))
                    .flex_1()
                    .min_h_0()
                    .scroll_y(("impact", page))
                    .gap_2();
                for (n, d) in list.iter().enumerate().skip(page * 25).take(25) {
                    rows = rows.child(self.detail_view(d, n));
                }
                return panel.child(rows);
            }
            Panel::Arrange(a) => return self.arrange_view(s, *a, cx),
            Panel::Duplicate(draft) => return self.duplicate_view(s, *draft, cx),
            Panel::Training(page) => return self.training_view(s, *page, window, cx),
            Panel::Roster => return self.roster(s, window, cx),
            Panel::Review => {
                if let Some(list) = self.resolve_view(s, cx) {
                    return panel.child(list);
                }
                panel = panel.child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(bold("個体の判定", 17., t.fg))
                        .child(gap())
                        .child(t.tool(
                            "audit-json",
                            Icon::Download,
                            "全個体の判定・差分を JSON 保存",
                            t.fg,
                            cx,
                            Self::export_audit,
                        ))
                        .child(t.back(cx)),
                );
                let (flagged, _) = s.issue_counts();
                if flagged > 0 {
                    panel = panel.child(
                        t.button(
                            "resolve-all",
                            "要確認を一括で解消…",
                            t.fg,
                            cx,
                            |e, _| e.plan_resolve(),
                        )
                        .flex_none(),
                    );
                }
                let residual = s.world.residual_progress(s.player, &s.edits).len();
                if residual > 0 {
                    panel = panel.child(
                        t.button(
                            "reset-max-progress",
                            format!("★4 の残存進捗を 0 に戻す　{residual} 体"),
                            t.gold,
                            cx,
                            Self::reset_max_progress,
                        )
                        .flex_none(),
                    );
                }
                let (count, restricted) = s.issue_counts();
                panel=panel.child(row().gap_1().flex_wrap().flex_none()
                    .child(t.badge(format!("全 {} 体",s.world.pals.len()),t.dim))
                    .child(t.badge(format!("指摘なし  {} 体",s.world.pals.len()-count-restricted),t.success))
                    .child(t.badge(format!("要確認  {count} 体"),if count>0{t.gold}else{t.success}))
                    .when(restricted > 0, |d| d.child(t.badge(format!("Extended mode 専用  {restricted} 体"),t.gold))))
                  .child(t.help("audit-hint","判定基準","個体を選ぶと判定理由が開きます。Extended mode 専用は編集に必要なモードを示します。過去の編集の有無は判別できません。",cx));
                let mut rows = col()
                    .id("review-list")
                    .min_h_0()
                    .flex_1()
                    .scroll_y("review-list")
                    .gap_2();
                for (&id, issues) in &s.issues {
                    let pal = &s.world.pals[id];
                    rows = rows.child(
                        act(("review-pal", id), cx, move |e, _| {
                            e.reveal(id);
                            e.panel = Panel::Proof;
                        })
                        .aria_label(tr(format!(
                            "{}　{} / {}　{}",
                            s.labels[id],
                            place(pal.location),
                            s.world.slot_text(pal),
                            issues.join("　")
                        )))
                        .p_3()
                        .gap_3()
                        .w_full()
                        .bg(rgb(t.surface))
                        .border_1()
                        .border_color(rgb(t.line))
                        .hover(move |d| d.border_color(rgb(t.dim)))
                        .child(self.icon(s, id, 44.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .when(cheat_only(pal), |d| {
                                            d.child(t.badge("Extended mode 専用", t.gold))
                                        })
                                        .child(bold(s.labels[id].clone(), 14., t.fg).truncate())
                                        .child(txt(
                                            format!(
                                                "{} / {}",
                                                place(pal.location),
                                                s.world.slot_text(pal)
                                            ),
                                            12.,
                                            t.dim,
                                        )),
                                )
                                .child(mono(pal.id.clone(), 11., t.dim).truncate())
                                .child(note(issues.join("　／　"), t.gold)),
                        )
                        .child(symbol(NEXT, 14., t.dim)),
                    );
                }
                if count + restricted == 0 {
                    rows = rows.child(note("要確認の個体はありません。", t.success));
                }
                panel = panel.child(rows);
            }
            Panel::Proof => {
                panel=panel.child(heading("取得経路の判定",cx))
                    .child(row().gap_2().flex_none().child(bold(s.labels[s.selected].clone(),15.,t.fg))
                      .child(mono(s.pal().id.clone(),11.,t.dim).flex_1().min_w_0().truncate()))
                  .child(t.help("proof-hint","取得経路の判定基準","育成条件・レベル・技の実・手術台・出生経路を検査します。配合では親が対象技を装備する前提です。",cx));
                let mut rows = col()
                    .id(("proof", s.selected))
                    .flex_1()
                    .min_h_0()
                    .scroll_y(("proof", s.selected))
                    .gap_2();
                for (label, entries, color) in [
                    ("矛盾・未確認", &self.report.issues, t.gold),
                    ("取得経路", &self.report.evidence, t.fg),
                ] {
                    if entries.is_empty() {
                        continue;
                    }
                    rows = rows.child(bold(label, 14., color).flex_none());
                    for text in entries {
                        rows = rows.child(
                            note(text.clone(), t.fg)
                                .p_3()
                                .rounded_md()
                                .bg(rgb(t.surface))
                                .border_1()
                                .border_color(rgb(t.line)),
                        );
                    }
                }
                panel = panel.child(rows);
            }
            Panel::Summary => {
                panel = panel.child(heading("変更一覧", cx));
                if s.edits.is_empty() && !s.world.pending() {
                    return panel.child(txt("変更はありません", 14., t.dim));
                }
                let mut counts = [0usize; 3];
                for &i in s.edits.keys() {
                    counts[match s.world.pals[i].location {
                        Location::Dimension => 1,
                        Location::Global => 2,
                        _ => 0,
                    }] += 1;
                }
                let mut files = col()
                    .flex_none()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.line))
                    .child(
                        row()
                            .gap_2()
                            .child(bold("保存で変更するファイル", 13., t.fg))
                            .child(gap())
                            .child(t.mini(
                                "export-history",
                                Icon::Download,
                                "変更履歴をJSONに保存（名前や設定値を含みます）",
                                t.fg,
                                cx,
                                Self::save_history,
                            )),
                    );
                // One line per file: the Pals edited in it, and whether
                // the world's own data in it changes too.
                let mut lines: Vec<(String, Vec<String>)> = vec![];
                for (name, n) in ["Level.sav", "Players/*_dps.sav", "GlobalPalStorage.sav"]
                    .into_iter()
                    .zip(counts)
                {
                    if n > 0 {
                        lines.push((name.into(), vec![format!("個体 {n} 体")]));
                    }
                }
                if s.world.pending() {
                    for name in s.world.change_files(&BTreeMap::new()) {
                        let name = name.to_string();
                        let dps = name.starts_with("Players/") && name.ends_with("_dps.sav");
                        match lines
                            .iter_mut()
                            .find(|l| l.0 == name || (dps && l.0 == "Players/*_dps.sav"))
                        {
                            Some(l) => l.1.push("世界の変更".into()),
                            None => lines.push((name, vec!["世界の変更".into()])),
                        }
                    }
                }
                for (name, what) in lines {
                    files = files.child(
                        row()
                            .justify_between()
                            .child(mono(name, 12., t.dim))
                            .child(txt(what.join("・"), 12., t.fg)),
                    );
                }
                if counts[2] > 0 && counts[0] + counts[1] > 0 {
                    files = files.child(note(
                        "グローバル保管とワールドフォルダを同じ出力先に並べます。",
                        t.dim,
                    ));
                }
                if let Some(last) = s.batches.last() {
                    if s.world.pals[s.world.original_count()..]
                        .iter()
                        .any(|p| p.location == Location::Dimension)
                    {
                        files = files.child(note(
                            "次元への複製は Level.sav のロッカーも更新します。",
                            t.dim,
                        ));
                    }
                    files = files.child(
                        row()
                            .mt_1()
                            .justify_between()
                            .child(bold(
                                format!(
                                    "複製  {} 体",
                                    s.world.pals.len() - s.world.original_count()
                                ),
                                13.,
                                t.blue,
                            ))
                            .child(t.button(
                                "cancel-batch",
                                format!("直前の {} 体を取り消す", last.len()),
                                t.fg,
                                cx,
                                |e, _| e.cancel_copies(false),
                            )),
                    );
                }
                if s.world.pending() && s.rollback.is_some() {
                    files = files.child(t.tool(
                        "rollback",
                        Icon::Reset,
                        "直前の一括操作を戻す",
                        t.fg,
                        cx,
                        |e, _| e.rollback(),
                    ));
                }
                panel = panel.child(files);
                let mut rows = col()
                    .id("changes-list")
                    .flex_1()
                    .min_h_0()
                    .scroll_y("changes-list")
                    .gap_2();
                for (index, entry) in s.journal.iter().enumerate().rev() {
                    rows = rows.child(
                        col()
                            .flex_none()
                            .gap_2()
                            .child(note(entry.title.clone(), t.fg))
                            .when(!entry.details.is_empty(), |v| {
                                v.child(t.tool(
                                    ("impact-link", index),
                                    Icon::ListTree,
                                    "指定・連動の内訳",
                                    t.fg,
                                    cx,
                                    move |e, _| e.panel = Panel::Impact(index, 0),
                                ))
                            })
                            .p_3()
                            .rounded_md()
                            .bg(rgb(t.surface))
                            .border_1()
                            .border_color(rgb(t.line)),
                    );
                }
                for (&i, st) in &s.edits {
                    let p = &s.world.pals[i];
                    let g = self.game.as_ref().unwrap();
                    let changes = s.edit_summary(g, i, false);
                    let safe = g.validate_change(&s.world, i, st, Mode::Normal).is_ok();
                    rows = rows.child(
                        act(("changed", i), cx, move |e, _| e.reveal(i))
                            .aria_label(tr(format!(
                                "{}　{} / {}　変更 {} 件{}",
                                s.labels[i],
                                place(p.location),
                                s.world.slot_text(p),
                                changes.len(),
                                if safe { "" } else { "　Extended" }
                            )))
                            .bg(rgb(t.surface))
                            .p_3()
                            .gap_2()
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .child(self.icon(s, i, 49.))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        bold(
                                            format!(
                                                "{}　{} / {}",
                                                s.labels[i],
                                                place(p.location),
                                                s.world.slot_text(p)
                                            ),
                                            14.,
                                            if safe { t.fg } else { t.gold },
                                        )
                                        .truncate(),
                                    )
                                    .child(
                                        changes.iter().enumerate().fold(
                                            row()
                                                .id(("changed-values", i))
                                                .role(Role::List)
                                                .flex_wrap()
                                                .gap_x_3()
                                                .gap_y_1()
                                                .mt_1(),
                                            |r, (k, c)| r.child(self.change_view(c, k, true)),
                                        ),
                                    ),
                            )
                            .when(!safe, |d| d.child(t.badge("Extended", t.gold))),
                    );
                }
                panel = panel.child(rows).child(t.button(
                    "undo",
                    "すべての変更を戻す",
                    t.gold,
                    cx,
                    |e, cx| {
                        if confirm("すべての変更を破棄し、読込時の状態に戻しますか？")
                        {
                            if let Some(s) = e.data.as_ref()
                                && s.world.pending()
                            {
                                e.load_world(s.dir.clone(), cx);
                                return;
                            }
                            e.cancel_copies(true);
                            let s = e.data.as_mut().unwrap();
                            s.edits.clear();
                            s.issues = s.original_issues.clone();
                            let i = s.selected;
                            e.select(i);
                            e.warning = false;
                            e.notice = "変更を破棄しました".into();
                        }
                    },
                ));
            }
            Panel::Picker(field, at, items) => {
                let (f, k) = (*field, *at);
                let passive = f == Field::Passive;
                panel = panel
                    .child(heading(
                        &format!(
                            "{}を{}",
                            f.title(),
                            if k.is_some() { "交換" } else { "追加" }
                        ),
                        cx,
                    ))
                    .child(self.filter_row(window, cx))
                    .child(self.skill_filters(items, passive, cx))
                    .child(note(
                        match f {
                            Field::Equipped => "選んだ技は習得技にも追加されます。",
                            _ => "選択時に他の技・パッシブとの両立も検査します。",
                        },
                        t.dim,
                    ));
                let query = roster_ui::fold(&self.filter.text);
                let mut rows = col()
                    .id(("options", f as usize))
                    .flex_1()
                    .min_h_0()
                    .scroll_y(("options", f as usize))
                    .gap_2();
                let mut count = 0;
                for (j, item) in items.iter().enumerate() {
                    let art = self.art(&item.id, passive);
                    if self
                        .skill_filter
                        .as_ref()
                        .is_some_and(|key| !art.is_some_and(|a| a.label == *key))
                    {
                        continue;
                    }
                    let bg = self.skill_bg(art, t.surface);
                    let info = if passive {
                        art.map(|a| a.label.clone())
                    } else {
                        self.game.as_ref().and_then(|g| g.skill_info(&item.id))
                    };
                    let description = self
                        .game
                        .as_ref()
                        .and_then(|g| g.skill_description(&item.id, passive));
                    if !query.is_empty()
                        && ![
                            item.id.as_str(),
                            description.as_deref().unwrap_or_default(),
                            item.name.as_str(),
                            item.source.as_str(),
                            info.as_deref().unwrap_or_default(),
                        ]
                        .iter()
                        .any(|t| roster_ui::fold(t).contains(&query))
                    {
                        continue;
                    }
                    let key = item.id.clone();
                    let enabled = item.valid;
                    let card = act(("choice", j), cx, move |e, _| {
                        if !enabled {
                            return;
                        }
                        e.choose_skill(f, k, &key);
                    })
                    .w_full()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.line))
                    .when(enabled, |d| {
                        d.bg(rgb(bg)).hover(move |d| d.bg(rgb(t.hover)))
                    })
                    .when(!enabled, |d| d.bg(rgb(t.soft)).cursor_not_allowed())
                    .relative()
                    .when_some(
                        enabled
                            .then(|| self.skill_glow(&item.id, passive, 6., Rim::Line))
                            .flatten(),
                        |d, glow| d.child(glow),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.skill_name(&item.id, passive, enabled, bg, 14.)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .when(item.known, |d| d.child(t.badge("習得済み", t.fg))),
                            )
                            .child(if item.route.is_empty() && enabled {
                                // Where it comes from, in one line; the
                                // effect and the full text are in the tip.
                                txt(item.source.clone(), 12., t.dim)
                                    .truncate()
                                    .into_any_element()
                            } else if item.route.is_empty() {
                                // Why it cannot be chosen stays in full.
                                note(item.source.clone(), t.disabled).into_any_element()
                            } else {
                                self.breed_chain(&item.route, item.source.clone(), j)
                                    .into_any_element()
                            }),
                    )
                    .skill_hint(
                        self.skill_tip(&item.id, passive)
                            .source(item.source.clone())
                            .note(if enabled {
                                "押すと選択"
                            } else {
                                "取得できません"
                            }),
                    )
                    .child(
                        if enabled {
                            Icon::Plus
                        } else {
                            Icon::LockClosed
                        }
                        .view(16., if enabled { t.fg } else { t.disabled }),
                    );
                    rows = rows.child(card);
                    count += 1;
                }
                if count == 0 {
                    rows = rows.child(txt("該当する候補がありません", 14., t.dim));
                }
                panel = panel.child(rows);
            }
        }
        panel
    }
}

impl Editor {
    /// What the screen shows, as far as an entrance goes: the kind of screen
    /// and the tab or page open in it.
    fn view_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&self.panel).hash(&mut h);
        match &self.panel {
            Panel::Dex(page) => page.view_key().hash(&mut h),
            Panel::Settings(console) => console.tab_index().hash(&mut h),
            Panel::Training(page) => std::mem::discriminant(page).hash(&mut h),
            Panel::Impact(a, b) => (a, b).hash(&mut h),
            _ => {}
        }
        self.data.is_some().hash(&mut h);
        h.finish()
    }
}

impl Editor {
    /// A piece of the game's interface art under Pal/Content/Pal/Texture/UI,
    /// made once through the same processing as the other icons.
    pub(crate) fn game_ui(&self, path: &'static str) -> Option<Arc<RenderImage>> {
        // Prepared with the game data; a path not listed is missing later.
        debug_assert!(pal_edit::assets::ui_art_listed(path), "{path}");
        let game = self.game.as_ref()?;
        self.game_ui
            .borrow_mut()
            .entry(path)
            .or_insert_with(|| {
                game.assets
                    .ui_art(&format!("Pal/Content/Pal/Texture/UI/{path}"))
                    .ok()
                    .map(image_source)
            })
            .clone()
    }

    /// The game's partner skill badge of a species or, failing that, of
    /// the species a variant is drawn from.
    pub(crate) fn partner_badge(&self, species: &str) -> Option<Arc<RenderImage>> {
        let game = self.game.as_ref()?;
        let key = species.to_ascii_lowercase();
        self.partner_badges
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let base = pal_edit::dex::base_species(species);
                game.assets
                    .partner_badge(species)
                    .or_else(|| game.assets.partner_badge(base))
                    .map(image_source)
            })
            .clone()
    }

    /// The game's own "?" picture, for a character or item the game has
    /// no art for, `size` pixels square.
    pub(crate) fn unknown_pic(&self, size: f32) -> Option<Img> {
        let pic = self.game_ui("Main_Menu/T_icon_unknown")?;
        Some(
            img(self.fitted(&pic, size))
                .object_fit(ObjectFit::Contain)
                .size(px(size))
                .flex_none(),
        )
    }
}

/// How long a theme change takes to settle.
const THEME_FADE: std::time::Duration = std::time::Duration::from_millis(280);

impl Editor {
    /// Moves to the current theme's colours, through a short cross-fade
    /// unless motion is off.
    pub(crate) fn recolor(&mut self, window: &mut Window) {
        let to = self.theme.apply(window);
        if self.motion.moving() {
            self.theme_fade = Some((self.colors, to, std::time::Instant::now()));
        } else {
            self.colors = to;
        }
    }
    /// Sets this frame's colours during a theme change.
    fn fade_theme(&mut self, window: &mut Window) {
        let Some((from, to, at)) = self.theme_fade else {
            return;
        };
        let p = at.elapsed().as_secs_f32() / THEME_FADE.as_secs_f32();
        if p >= 1. {
            self.theme_fade = None;
            self.colors = to;
            return;
        }
        self.colors = from.toward(&to, motion::ease_in_out(p));
        window.request_animation_frame();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.refresh_theme {
            self.recolor(window);
            self.refresh_theme = false;
        }
        self.fade_theme(window);
        self.ensure_dex(cx);
        self.ensure_sheets(cx);
        self.keep_keys(window, cx);
        keys_ui::begin(window, cx, self.colors);
        let t = self.colors;
        if !matches!(
            self.panel,
            Panel::Training(Page::Rename | Page::Experience)
                | Panel::Settings(_)
                | Panel::Preferences(_)
        ) && self.filter.naming
        {
            self.filter.clear();
        }
        self.scale = window.scale_factor();
        FIT_SCALE.with(|c| c.set(self.scale));
        self.animate = self.motion.moving();
        glass::set_mode(glass::see_through(), self.animate);
        // The opening screen covers everything until it starts to slide.
        let splash = self.splash(window, cx);
        if self.splash.as_ref().is_some_and(|s| !s.sliding()) {
            // Only the footer shows beside it.
            return col()
                .size_full()
                .bg(rgb(t.base))
                .font(sans())
                .text_color(rgb(t.fg))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .children(splash),
                )
                .child(
                    self.status_bar(cx)
                        .pr_0()
                        .child(self.theme_switcher(cx))
                        .region(),
                );
        }
        // A new screen or tab rises into place.
        let key = self.view_key();
        self.screen_shift.see(key, 0.);
        let body = if let Panel::Compare(view) = &self.panel {
            self.comparison(self.data.as_ref().unwrap(), *view, cx)
        } else if let Panel::Transform(view) = &self.panel {
            self.transform_body(view, window, cx)
        } else if let Panel::Parents(view) = &self.panel {
            self.parents_body(view, window, cx)
        } else if let Panel::Create(page) = &self.panel {
            self.create_body(page, window, cx)
        } else if let Panel::Shops(page) = &self.panel {
            self.shop_body(page, window, cx)
        } else if let Panel::Dex(page) = &self.panel {
            self.dex_body(page, window, cx)
        } else if let Panel::Preferences(p) = &self.panel {
            self.preference_body(p, window, cx)
        } else if let Panel::Backups(b) = &self.panel {
            self.backup_panel(b, cx)
        } else if let Panel::Settings(c) = &self.panel {
            self.console(c, window, cx)
        } else if let Some(s) = &self.data {
            row()
                .w_full()
                .flex_1()
                .min_h_0()
                .when(!s.world.global_only(), |d| {
                    d.child(
                        self.party(s, f32::from(window.viewport_size().width) < 1120., cx)
                            .region(),
                    )
                })
                .child(self.center(s, window, cx).region())
                .child(
                    if s.multi
                        && matches!(
                            self.panel,
                            Panel::Roster | Panel::Arrange(_) | Panel::Labels
                        )
                    {
                        self.multi_view(s, cx)
                    } else if let Some(info) = self.storage_info(s) {
                        info
                    } else {
                        // Another Pal's details fade in where the last ones were.
                        let mut shift = self.detail_shift.get();
                        shift.see(s.selected as u64, 0.);
                        self.detail_shift.set(shift);
                        shift.enter(self.detail(s, cx), self.animate)
                    }
                    .region(),
                )
        } else {
            self.start(cx)
        };
        let body = self.screen_shift.enter(body, self.animate);
        if [
            self.screen_shift,
            self.grid_shift.get(),
            self.detail_shift.get(),
        ]
        .iter()
        .any(|s| s.progress(self.animate) < 1.)
        {
            window.request_animation_frame();
        }
        self.load_dex_pics(cx);
        let mut bottom = self.status_bar(cx);
        if !matches!(self.panel, Panel::Preferences(_)) {
            bottom = bottom.pr_0().child(self.theme_switcher(cx));
        }
        self.next_effect_frame(window, cx);
        col()
            .size_full()
            .track_focus(&self.grid_focus)
            .on_key_down(cx.listener(Self::tab_key))
            .on_key_down(cx.listener(Self::step_key))
            .on_key_down(cx.listener(Self::roster_key))
            .on_key_down(cx.listener(Self::top_key))
            .bg(rgb(t.base))
            .font(sans())
            .text_color(rgb(t.fg))
            .child(
                // The opening screen slides off this part; the footer stays.
                col()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.top(window, cx).region())
                    .child(body.region())
                    .child(keys_ui::scrollbars(t))
                    .children(splash),
            )
            .child(bottom.region())
            .children(self.card_menu(window, cx))
            .child(
                canvas(
                    |_, window, _| keys_ui::follow_focus(window),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
    }
}
