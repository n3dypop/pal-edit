//! The editor's control symbols. Where the game has a symbol of its own for
//! the same thing (search, delete, the status marks and so on), the game's
//! white UI symbol is drawn, read from the local game and painted in the
//! text colour; the rest, and every symbol when no game is loaded, are the
//! editor's own drawings in glyphs/ (16 px grid, filled or 1.75 px lines).
//!
//! Every symbol in a row uses the same frame and visible long edge,
//! including the SVG fallback. Fit the ink without stretching the drawing,
//! then centre it on physical pixels. Interactive controls own the frame,
//! focus and halo, so no state change moves the glyph.
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;

macro_rules! icons {
    ($($name:ident => $file:literal $(| $game:literal)?),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub(crate) enum Icon { $($name),* }
        impl Icon {
            const ALL: &[Icon] = &[$(Icon::$name),*];
            fn drawing(self) -> &'static [u8] {
                match self { $(Self::$name => include_bytes!(concat!("glyphs/", $file, ".svg")),)* }
            }
            /// The game's symbol for the same thing, by its path in
            /// `ui_glyphs::TEXTURES`.
            fn game(self) -> Option<&'static str> {
                match self { $(Self::$name => icons!(@game $($game)?),)* }
            }
        }
    };
    (@game) => { None };
    (@game $g:literal) => { Some($g) };
}
icons! {
    GlobalBox => "global-box",
    PalBox => "pal-box",
    Dimension => "dimension",
    OtherStorage => "other-storage",
    AllStorage => "all-storage",
    Language => "language",
    Gallery => "gallery",
    WorldMap => "world-map",
    Pin => "pin",
    Dock => "dock",
    NewPal => "new-pal",
    SelectPage => "select-page",
    SelectResults => "select-results",
    Density => "density",
    Bag => "bag",
    Technology => "chip",
    Passive => "passive",
    Export => "export",
    Template => "template",
    Proof => "proof",
    ShiftArea => "shift-area",
    Batch => "batch",
    Random => "shuffle",
    Changes => "changes",
    Progress => "progress",
    Research => "research",
    Pal => "paw",
    Version => "version",
    Build => "building",
    Recharge => "restock",
    Boost => "boost",
    Calculate => "calculate",
    Tag => "tag",
    LockClosed => "lock" | "Main_Menu/T_Icon_lock",
    Settings => "settings",
    Folder => "folder" | "InGame/T_FolderIcon",
    SaveAs => "save-as",
    Archive => "archive",
    Plus => "plus" | "Main_Menu/T_icon_plus",
    Globe => "globe",
    Card => "coin" | "Main_Menu/T_icon_money",
    Download => "download" | "Main_Menu/T_icon_drop",
    List => "list",
    Duplicate => "copy" | "Main_Menu/T_icon_option_copy",
    ArrowLeftArrowRight => "swap",
    Move => "move",
    Grip => "grip",
    Tools => "tools" | "Main_Menu/T_icon_repair",
    Crown => "crown",
    Trash => "trash" | "Main_Menu/T_icon_garbage",
    Egg => "egg" | "IngameMenu/Research/EffectIcon/T_icon_Research_EggHatchingSpeed",
    ComponentVariant => "variant",
    Adjust => "sliders",
    Filter => "filter" | "Main_Menu/T_icon_Filter",
    PenSquare => "edit" | "Main_Menu/T_icon_Guild_Edit",
    LightningBolt => "bolt",
    Square => "square",
    Reset => "reset",
    Close => "close",
    Check => "check",
    TwoPages => "two-pages",
    SelectMany => "select-many",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    ArrowLeft => "arrow-left",
    ThemeSystem => "theme-system",
    ThemeDark => "moon",
    Sun => "sun",
    TimeDay => "daytime" | "Main_Menu/T_icon_timezone_daytime",
    TimeNight => "nighttime" | "Main_Menu/T_icon_timezone_night",
    InfoCircle => "info",
    Eye => "eye" | "Main_Menu/T_icon_option_visibility_show",
    Hidden => "eye-off" | "Main_Menu/T_icon_option_visibility_hide",
    Import => "import",
    Grid => "grid" | "IngameMenu/T_icon_ItemCategory_All",
    ListTree => "list-tree",
    Paldex => "book" | "Main_Menu/T_icon_paldex_num_get",
    PlusMinusSquare => "plus-minus",
    Search => "search" | "Main_Menu/T_icon_search",
    Maximize => "maximize",
    Minus => "minus",
    ArrowUp => "arrow-up",
    RankUp => "rank-up" | "Main_Menu/T_icon_skillstatus_rank_arrow_01",
    ArrowDown => "arrow-down",
    MapPin => "map-pin",
    Camp => "camp" | "IngameMenu/T_icon_camp",
    File => "file",
    Clipboard => "clipboard",
    Warning => "warning" | "Main_Menu/T_icon_caution_tri",
    Recent => "clock" | "Main_Menu/T_Icon_PalSkillCoolTime",
    Account => "account",
    Star => "star",
    Target => "target",
    Rename => "rename",
    Shield => "mode-shield",
    CircleCheckFilled => "circle-check",
    CircleCross => "ban" | "IngameMenu/T_icon_Ban_L",
    Heal => "heal" | "InGame/SkillIcon/T_icon_skill_pal_HPRecovery",
    Skill => "sword" | "InGame/SkillIcon/T_icon_skill_pal_00",
    StatHp => "heart" | "Main_Menu/T_icon_status_00",
    StatSanity => "pulse" | "Main_Menu/T_icon_status_01",
    StatAttack => "burst" | "Main_Menu/T_icon_status_02",
    StatDefense => "shield" | "Main_Menu/T_icon_status_03",
    StatWork => "hammer" | "Main_Menu/T_icon_status_05",
    StatFood => "bread" | "InGame/T_gauge_icon_hunger",
    WorkRelax => "relax" | "IngameMenu/T_prt_monitoring_button_0",
    WorkNormal => "work-normal" | "IngameMenu/T_prt_monitoring_button_1",
    WorkHard => "work-hard" | "IngameMenu/T_prt_monitoring_button_2",
    WorkVeryHard => "overdrive" | "IngameMenu/T_prt_monitoring_button_3",
    CampAlarm => "alarm" | "IngameMenu/T_icon_basecamp_info_alarmmode_0",
    CampWork => "camp-work",
    MissionCheck => "mission-check" | "IngameMenu/T_prt_mission_check",
    GaugeHp => "hp-plus" | "InGame/T_gauge_icon_HP",
    Weight => "weight" | "Main_Menu/T_icon_weight",
    RelicCapture => "capture" | "IngameMenu/Buildup/T_icon_Buildup_Player_00",
    RelicHunger => "hunger" | "IngameMenu/Buildup/T_icon_Buildup_Player_01",
    RelicSwim => "swim" | "IngameMenu/Buildup/T_icon_Buildup_Player_02",
    RelicFoodKeep => "food-keep" | "IngameMenu/Buildup/T_icon_Buildup_Player_03",
    RelicJump => "jump" | "IngameMenu/Buildup/T_icon_Buildup_Player_04",
    RelicGlide => "glide" | "IngameMenu/Buildup/T_icon_Buildup_Player_05",
    RelicClimb => "climb" | "IngameMenu/Buildup/T_icon_Buildup_Player_06",
    RelicResist => "resist" | "IngameMenu/Buildup/T_icon_Buildup_Player_07",
    RelicStamina => "stamina" | "IngameMenu/Buildup/T_icon_Buildup_Player_08",
    RelicHoming => "homing" | "IngameMenu/Buildup/T_icon_Buildup_Player_09",
    RelicExp => "exp" | "IngameMenu/Buildup/T_icon_Buildup_Player_10",
    RelicRainbow => "rainbow" | "IngameMenu/Buildup/T_icon_Buildup_Player_11",
    RelicMove => "speed" | "IngameMenu/Buildup/T_icon_Buildup_Player_12",
}

/// The statue skills' symbols, in the game's order of the kinds (the
/// player page of WBP_Buildup_Player draws T_icon_Buildup_Player_00 to _12
/// so).
pub(crate) const RELIC_ICONS: [Icon; 13] = [
    Icon::RelicCapture,
    Icon::RelicHunger,
    Icon::RelicSwim,
    Icon::RelicFoodKeep,
    Icon::RelicJump,
    Icon::RelicGlide,
    Icon::RelicClimb,
    Icon::RelicResist,
    Icon::RelicStamina,
    Icon::RelicHoming,
    Icon::RelicExp,
    Icon::RelicRainbow,
    Icon::RelicMove,
];

type Painted = HashMap<(Icon, u32, u32), Arc<RenderImage>>;

thread_local! {
    static MASKS: RefCell<HashMap<Icon, Arc<image::RgbaImage>>> = Default::default();
    static PAINTED: RefCell<Painted> = Default::default();
}

fn ink_bounds(mask: &image::RgbaImage, threshold: u8) -> Option<[u32; 4]> {
    let (w, h) = mask.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in mask.enumerate_pixels() {
        if p[3] > threshold {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

// Downsampling can lose the faint edge of an asymmetric game glyph.
// Centre the visible pixels once at cache creation, never during layout.
fn center_ink(mask: &mut image::RgbaImage) {
    let Some([x0, y0, x1, y1]) = ink_bounds(mask, 95) else {
        return;
    };
    let dx = (i64::from(mask.width()) - i64::from(x0 + x1)) / 2;
    let dy = (i64::from(mask.height()) - i64::from(y0 + y1)) / 2;
    if dx != 0 || dy != 0 {
        let mut aligned = image::RgbaImage::new(mask.width(), mask.height());
        image::imageops::replace(&mut aligned, mask, dx, dy);
        *mask = aligned;
    }
}

/// Use the symbols of `game` (or only the editor's drawings without one).
pub(crate) fn install(game: Option<&Game>) {
    let mut masks = HashMap::new();
    if let Some(game) = game {
        let glyphs = game.assets.glyphs();
        for &icon in Icon::ALL {
            if let Some(mask) = icon.game().and_then(|p| glyphs.get(p)).and_then(trim_ink) {
                masks.insert(icon, Arc::new(mask));
            }
        }
    }
    debug_assert!(
        Icon::ALL
            .iter()
            .filter_map(|i| i.game())
            .all(|p| { pal_edit::assets::ui_glyphs::TEXTURES.contains(&p) })
    );
    MASKS.with(|m| *m.borrow_mut() = masks);
    PAINTED.with(|m| m.borrow_mut().clear());
}

/// Trim once, before downsampling. Thin tips and strokes keep their aspect ratio.
fn trim_ink(mask: &image::RgbaImage) -> Option<image::RgbaImage> {
    let [x0, y0, x1, y1] = ink_bounds(mask, 48)?;
    Some(image::imageops::crop_imm(mask, x0, y0, x1 - x0, y1 - y0).to_image())
}

fn mask_for(icon: Icon) -> Option<Arc<image::RgbaImage>> {
    MASKS.with_borrow_mut(|m| {
        if let Some(mask) = m.get(&icon) {
            return Some(mask.clone());
        }
        let svg = std::str::from_utf8(icon.drawing()).ok()?;
        let mask = Arc::new(trim_ink(&super::splash::raster(svg, 128)?)?);
        m.insert(icon, mask.clone());
        Some(mask)
    })
}

fn fit_ink(mask: &image::RgbaImage, side: u32) -> image::RgbaImage {
    // One physical pixel of padding at 1× for 12–20 px icons. Equal
    // insets also keep an odd-sized frame aligned at fractional scaling.
    let inset = (side as f32 * 0.05).round() as u32;
    let target = side - 2 * inset;
    // A spike or a single thin stroke can disappear after resampling.
    // Recover that edge within the frame, without changing the aspect ratio.
    let mut glyph = pal_edit::assets::icon_art::fit(mask, target);
    let extent = |glyph: &image::RgbaImage| {
        ink_bounds(glyph, 95).map_or(0, |[l, t, r, b]| (r - l).max(b - t))
    };
    let mut length = extent(&glyph);
    for n in target + 1..=side {
        if length >= target {
            break;
        }
        let candidate = pal_edit::assets::icon_art::fit(mask, n);
        let actual = extent(&candidate);
        if actual.abs_diff(target) < length.abs_diff(target) {
            glyph = candidate;
            length = actual;
        }
        if actual >= target {
            break;
        }
    }
    let mut small = image::RgbaImage::new(side, side);
    image::imageops::replace(
        &mut small,
        &glyph,
        ((side - glyph.width()) / 2).into(),
        ((side - glyph.height()) / 2).into(),
    );
    center_ink(&mut small);
    small
}

fn painted(icon: Icon, size: f32, color: u32) -> Option<Arc<RenderImage>> {
    let scale = FIT_SCALE.with(std::cell::Cell::get);
    let side = ((size * scale).round() as u32).clamp(1, 256);
    let key = (icon, color, side);
    if let Some(image) = PAINTED.with_borrow(|m| m.get(&key).cloned()) {
        return Some(image);
    }
    let mask = mask_for(icon)?;
    let mut small = fit_ink(&mask, side);
    // The renderer takes BGRA.
    let [r, g, b] = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
    for p in small.pixels_mut() {
        *p = image::Rgba([b, g, r, p[3]]);
    }
    let made = Arc::new(RenderImage::new(vec![image::Frame::new(small)]));
    PAINTED.with(|m| {
        let mut map = m.borrow_mut();
        if map.len() > 2048 {
            map.clear();
        }
        map.insert(key, made.clone());
    });
    Some(made)
}

impl Icon {
    const SMALL: f32 = 12.;
    const INLINE: f32 = 16.;
    const ACTION: f32 = 18.;
    pub(super) const TOOL: f32 = 20.;

    pub(crate) fn view(self, size: f32, color: u32) -> Div {
        let size = if size < 14. {
            Self::SMALL
        } else if size < 17. {
            Self::INLINE
        } else if size < 19. {
            Self::ACTION
        } else {
            Self::TOOL
        };
        let frame = div().flex_none().size(px(size));
        let scale = FIT_SCALE.with(std::cell::Cell::get).max(1.);
        let content = match painted(self, size, color) {
            Some(image) => img(image).size(px(size)).into_any_element(),
            None => svg()
                .data(self.drawing())
                .size(px(size))
                .text_color(rgb(color))
                .into_any_element(),
        };
        // The crescent's ink is concentrated below and left of its
        // geometric centre. Keep the hit box and its halo on the grid.
        let optical = if self == Self::ThemeDark {
            (size * scale / 16.).round() / scale
        } else {
            0.
        };
        if optical == 0. {
            return frame.child(content);
        }
        frame.relative().child(
            div()
                .absolute()
                .top(px(-optical))
                .left(px(optical))
                .size(px(size))
                .child(content),
        )
    }
}

/// A hint split as the skill cards are laid out: a bold name, the keys
/// that do the same as a keycap, and any detail in the secondary colour.
/// "名前（Ctrl+S）" puts Ctrl+S on the keycap; "名前　詳細" or a second line
/// is the detail. A long hint with neither is shown as one paragraph.
struct TipParts {
    title: Option<String>,
    keys: Option<String>,
    detail: Option<String>,
}

fn tip_parts(label: &str) -> TipParts {
    let mut text = label.trim().to_owned();
    let mut keys = None;
    if let Some(open) = text.rfind('（')
        && text.ends_with('）')
    {
        let inner = &text[open + '（'.len_utf8()..text.len() - '）'.len_utf8()];
        let key = |s: &str| {
            ["Ctrl+", "Shift+", "Alt+", "F6", "Delete", "Enter", "Esc"]
                .iter()
                .any(|k| s.starts_with(k))
        };
        if !inner.is_empty() && inner.split(['・', '/']).all(|s| key(s.trim())) {
            keys = Some(inner.to_owned());
            text.truncate(open);
        }
    }
    let split = text.find(['\n', '　']);
    let (title, detail) = match split {
        Some(at) => {
            let (a, b) = text.split_at(at);
            let b = b.trim_start_matches(['\n', '　']).trim();
            (
                a.trim().to_owned(),
                Some(b.to_owned()).filter(|s| !s.is_empty()),
            )
        }
        None if text.chars().count() > 28 && keys.is_none() => {
            return TipParts {
                title: None,
                keys: None,
                detail: Some(text),
            };
        }
        None => (text.trim().to_owned(), None),
    };
    TipParts {
        title: Some(title).filter(|s| !s.is_empty()),
        keys,
        detail,
    }
}

enum TipContent {
    Label(Palette, SharedString),
    Notice(WeakEntity<Editor>),
}

struct Tip(TipContent, std::time::Instant);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A hoverable tooltip stays alive briefly after the pointer leaves.
        // Keep a live status message in sync even across consecutive jobs.
        let (t, label) = match &self.0 {
            TipContent::Label(t, label) => (*t, label.clone()),
            TipContent::Notice(editor) => {
                let Some(editor) = editor.upgrade() else {
                    return div();
                };
                let e = editor.read(cx);
                if e.notice.is_empty() {
                    return div();
                }
                (e.colors, tr(e.notice.clone()))
            }
        };
        let dim = glass::dim(t);
        let parts = tip_parts(&label);
        const WIDTH: f32 = 320.;
        let mut body = col()
            .font(sans())
            .max_w(px(WIDTH))
            .gap_1()
            .py(px(10.))
            .px_3();
        let headed = parts.title.is_some() || parts.keys.is_some();
        if headed {
            // Even a short title can exceed the card in a wide script. Let
            // GPUI wrap the measured text and move the keycap as a unit.
            let mut head = row().flex_wrap().gap_x_2().gap_y_1().min_w_0();
            if let Some(title) = parts.title {
                head = head.child(bold(title, 13., t.fg).min_w_0().whitespace_normal());
            }
            if let Some(keys) = parts.keys {
                head = head.child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .max_w(px(WIDTH - 24.))
                        .child(mono(keys, 11., dim).min_w_0().whitespace_normal()),
                );
            }
            body = body.child(head);
        }
        if let Some(detail) = parts.detail {
            body = body.child(
                note(detail, if headed { dim } else { t.fg })
                    .text_size(font_px(12.))
                    .line_height(px(18.)),
            );
        }
        if matches!(self.0, TipContent::Notice(_)) {
            body = glass::scrollable(body, window);
        }
        glass::card(t, None, self.1, window, body)
    }
}
pub(super) trait Hint {
    fn hint(self, theme: Palette, label: impl Into<SharedString>) -> Self;
    fn notice_hint(self, cx: &Context<Editor>) -> Self;
}

impl Hint for Stateful<Div> {
    /// A tooltip that also names the element for screen readers. Set a
    /// fuller `aria_label` after this call when the tip is only a summary.
    fn hint(self, theme: Palette, label: impl Into<SharedString>) -> Self {
        let label = tr(label);
        self.aria_label(label.clone())
            .tooltip(move |_, cx| {
                cx.new(|_| {
                    Tip(
                        TipContent::Label(theme, label.clone()),
                        std::time::Instant::now(),
                    )
                })
                .into()
            })
            .tooltip_show_delay(std::time::Duration::from_millis(310))
    }

    /// Notices can include multiple errors and unbroken file paths.
    fn notice_hint(self, cx: &Context<Editor>) -> Self {
        let editor = cx.weak_entity();
        self.hoverable_tooltip(move |_, cx| {
            cx.new(|_| {
                Tip(
                    TipContent::Notice(editor.clone()),
                    std::time::Instant::now(),
                )
            })
            .into()
        })
        .tooltip_show_delay(std::time::Duration::from_millis(310))
    }
}

#[derive(IntoElement)]
struct Disclosure {
    theme: Palette,
    key: SharedString,
    title: SharedString,
    body: SharedString,
}
impl RenderOnce for Disclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key.clone(), cx, |_, _| false);
        let open = *state.read(cx);
        let t = self.theme;
        col()
            .gap_1()
            .min_w_0()
            .flex_none()
            .child(
                row()
                    .id(SharedString::from(format!("toggle-{}", self.key)))
                    .gap_1()
                    .min_w_0()
                    .cursor_pointer()
                    .text_color(rgb(t.dim))
                    .hover(move |d| d.text_color(rgb(t.fg)))
                    .child(Icon::InfoCircle.view(16., t.dim))
                    .child(txt(self.title.clone(), 12., t.dim).min_w_0().truncate())
                    .child(
                        if open {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        }
                        .view(16., t.dim),
                    )
                    .press(self.key.clone(), cx)
                    .aria_label(tr(self.title))
                    .aria_expanded(open)
                    .on_click(move |_, _, cx| {
                        state.update(cx, |value, cx| {
                            *value = !*value;
                            cx.notify();
                        })
                    }),
            )
            .when(open, |d| {
                d.child(
                    note(self.body, t.dim)
                        .text_size(font_px(12.))
                        .line_height(px(19.)),
                )
            })
    }
}

impl Palette {
    pub(super) fn help(
        self,
        key: impl Into<SharedString>,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        _: &mut Context<Editor>,
    ) -> Div {
        div().min_w_0().flex_none().child(Disclosure {
            theme: self,
            key: key.into(),
            title: title.into(),
            body: body.into(),
        })
    }

    #[track_caller]
    pub(super) fn tool(
        self,
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let label: SharedString = label.into();
        act(id, cx, f)
            .size(px(32.))
            .hover(move |d| {
                d.bg(rgb(if color == self.surface {
                    self.primary_hover
                } else if color == self.gold {
                    self.warn_bg
                } else {
                    self.soft
                }))
            })
            .group("tool-button")
            .child(
                icon.view(Icon::TOOL, color)
                    .rounded_full()
                    .when(color != self.gold, |d| {
                        let light = (self.surface > 0x808080) != (color == self.surface);
                        d.group_hover("tool-button", move |s| {
                            s.shadow(lighting::mono_halo(light, 0.14))
                        })
                    }),
            )
            .aria_label(tr(label.clone()))
            .hint(self, label)
    }

    /// Persistent toolbar choices use the same selected ink, background,
    /// hover treatment and accessibility state in both themes.
    #[track_caller]
    pub(super) fn toggle_tool(
        self,
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        selected: bool,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let ink = if selected { self.surface } else { self.fg };
        self.tool(id, icon, label, ink, cx, f)
            .when(selected, |d| d.bg(rgb(self.fg)))
            .aria_selected(selected)
    }

    /// A button with its symbol and its name in words, `ink` for both.
    /// `words` is the name and a hint shown while the pointer rests on the
    /// button (empty for none); a screen reader reads both.
    #[track_caller]
    pub(super) fn labeled(
        self,
        id: impl Into<ElementId>,
        icon: Icon,
        words: (impl Into<SharedString>, impl Into<SharedString>),
        ink: u32,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let label: SharedString = words.0.into();
        let hint: SharedString = words.1.into();
        let speech = if hint.is_empty() {
            label.clone()
        } else if hint.starts_with(label.as_ref()) {
            hint.clone()
        } else {
            format!("{label}　{hint}").into()
        };
        let button = act(id, cx, f)
            .h(px(28.))
            .px_2()
            .gap_1()
            .border_1()
            .border_color(rgb(self.border))
            .bg(rgb(self.surface))
            .hover(move |d| d.bg(rgb(self.hover)).border_color(rgb(self.border_hover)))
            .child(icon.view(15., ink))
            .child(txt(label, 12., ink));
        let button = if hint.is_empty() {
            button
        } else {
            button.hint(self, hint)
        };
        button.aria_label(tr(speech))
    }

    #[track_caller]
    pub(super) fn mini(
        self,
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Editor>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let label: SharedString = label.into();
        act(id, cx, f)
            .size(px(24.))
            .rounded(px(5.))
            .hover(move |d| d.bg(rgb(self.soft)))
            .child(icon.view(16., color))
            .aria_label(tr(label.clone()))
            .hint(self, label)
    }

    pub(super) fn divider(self) -> Div {
        self.rule(4., 4.)
    }

    /// A divider with its own margins, for neighbours whose ink sits at
    /// different depths inside their boxes (a field edge on one side, an
    /// icon inside its button's padding on the other): the margins even out
    /// the space either side of the line.
    pub(super) fn rule(self, left: f32, right: f32) -> Div {
        div()
            .h(px(18.))
            .w(px(1.))
            .flex_none()
            .ml(px(left))
            .mr(px(right))
            .bg(rgb(self.border))
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::{center_ink, ink_bounds};
    use image::{Rgba, RgbaImage};

    #[test]
    fn distinct_icons_have_distinct_sources_and_silhouettes() {
        use super::{Icon, fit_ink, mask_for};
        use std::collections::HashMap;
        let mut game = HashMap::new();
        let mut silhouettes = HashMap::new();
        for &icon in Icon::ALL {
            if let Some(key) = icon.game() {
                assert_eq!(
                    game.insert(key, icon),
                    None,
                    "shared game texture: {icon:?}"
                );
            }
            let mask = mask_for(icon).unwrap();
            for size in [12, 16, 18, 20] {
                let pixels = fit_ink(&mask, size);
                let alpha: Vec<_> = pixels.pixels().map(|p| p[3] >= 95).collect();
                assert_eq!(
                    silhouettes.insert((size, alpha), icon),
                    None,
                    "shared silhouette: {icon:?} at {size}px"
                );
            }
        }
    }

    #[test]
    fn glyph_frames_share_visible_size_and_centre() {
        use super::{Icon, fit_ink, mask_for};
        for &icon in Icon::ALL {
            let mask = mask_for(icon).unwrap_or_else(|| panic!("missing ink for {icon:?}"));
            for side in [12, 15, 16, 18, 20, 24, 25, 30, 32, 40] {
                let glyph = fit_ink(&mask, side);
                let [x, y, right, bottom] = ink_bounds(&glyph, 95).unwrap();
                let expected = side - 2 * (side as f32 * 0.05).round() as u32;
                let long = (right - x).max(bottom - y);
                assert!(
                    long.abs_diff(expected) <= 1,
                    "{icon:?} {side}: expected {expected}, got {long}"
                );
                assert!(
                    (x + right).abs_diff(side) <= 1 && (y + bottom).abs_diff(side) <= 1,
                    "{icon:?} {side}"
                );
            }
        }
    }

    #[test]
    fn mode_icons_have_equal_height() {
        use super::{Icon, fit_ink, mask_for};
        for icon in [Icon::LightningBolt, Icon::Shield] {
            let glyph = fit_ink(&mask_for(icon).unwrap(), 16);
            let [_, top, _, bottom] = ink_bounds(&glyph, 95).unwrap();
            assert_eq!(bottom - top, 14);
        }
    }

    #[test]
    fn uneven_margins_center_without_cropping_ink() {
        let mut mask = RgbaImage::new(16, 16);
        for y in 1..13 {
            for x in 4..16 {
                mask.put_pixel(x, y, Rgba([255; 4]));
            }
        }
        center_ink(&mut mask);
        assert_eq!(ink_bounds(&mask, 95), Some([2, 2, 14, 14]));
        let aligned = mask.clone();
        center_ink(&mut mask);
        assert_eq!(mask, aligned);
    }

    #[test]
    fn transparent_and_half_pixel_margins_stay_put() {
        let mut mask = RgbaImage::new(16, 16);
        center_ink(&mut mask);
        assert!(ink_bounds(&mask, 95).is_none());
        mask.put_pixel(8, 7, Rgba([255; 4]));
        center_ink(&mut mask);
        assert_eq!(ink_bounds(&mask, 95), Some([8, 7, 9, 8]));
    }
}
