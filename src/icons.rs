//! The editor's control symbols. Where the game has a symbol of its own for
//! the same thing (search, delete, the status marks and so on), the game's
//! white UI symbol is drawn, read from the local game and painted in the
//! text colour; the rest, and every symbol when no game is loaded, are the
//! editor's own drawings in glyphs/ (16 px grid, filled or 1.75 px lines).
//!
//! Every symbol fills its square the same way, so one size shows one size
//! whichever drawing is used: the visible part is centred with its long
//! side 92% of the square (the game's are redrawn so, and each file in
//! glyphs/ has its viewBox set so), and the line operators (check, close,
//! minus, the chevrons and arrows, the grip) 80%. Sizes by role: 12 beside
//! 11-12 px text and in chips, 16 at the head of a row, 18 beside a
//! section title, 20 in a 32 px tool button.
//!
//! A narrow or flat symbol (the paldex book, an eye, a lock) still looks
//! smaller than a square one with the same long side. Such a symbol is
//! drawn larger about its centre, until the side of a square of its visible
//! area is `OPTICAL` of the frame, by at most 15% and with its long side at
//! most 104% (it may spill 2% past the frame, which keeps its layout size).
//! The operators keep their size.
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
            fn file(self) -> &'static str {
                match self { $(Self::$name => $file,)* }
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
    Copy => "copy" | "Main_Menu/T_icon_option_copy",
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
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    ArrowLeft => "arrow-left",
    ThemeSystem => "theme-system",
    ThemeDark => "moon",
    Sun => "sun",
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
    RankUp => "arrow-up" | "Main_Menu/T_icon_skillstatus_rank_arrow_01",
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
    Rename => "edit" | "Main_Menu/T_icon_Guild_Edit",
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
    WorkRelax => "pulse" | "IngameMenu/T_prt_monitoring_button_0",
    WorkNormal => "hammer" | "IngameMenu/T_prt_monitoring_button_1",
    WorkHard => "hammer" | "IngameMenu/T_prt_monitoring_button_2",
    WorkVeryHard => "bolt" | "IngameMenu/T_prt_monitoring_button_3",
    CampAlarm => "sword" | "IngameMenu/T_icon_basecamp_info_alarmmode",
    CampWork => "hammer" | "IngameMenu/T_icon_basecamp_info_workmode",
    MissionCheck => "circle-check" | "IngameMenu/T_prt_mission_check",
    GaugeHp => "heart" | "InGame/T_gauge_icon_HP",
    Weight => "weight" | "Main_Menu/T_icon_weight",
    RelicCapture => "target" | "IngameMenu/Buildup/T_icon_Buildup_Player_00",
    RelicHunger => "bread" | "IngameMenu/Buildup/T_icon_Buildup_Player_01",
    RelicSwim => "pulse" | "IngameMenu/Buildup/T_icon_Buildup_Player_02",
    RelicFoodKeep => "bread" | "IngameMenu/Buildup/T_icon_Buildup_Player_03",
    RelicJump => "arrow-up" | "IngameMenu/Buildup/T_icon_Buildup_Player_04",
    RelicGlide => "move" | "IngameMenu/Buildup/T_icon_Buildup_Player_05",
    RelicClimb => "arrow-up" | "IngameMenu/Buildup/T_icon_Buildup_Player_06",
    RelicResist => "shield" | "IngameMenu/Buildup/T_icon_Buildup_Player_07",
    RelicStamina => "pulse" | "IngameMenu/Buildup/T_icon_Buildup_Player_08",
    RelicHoming => "target" | "IngameMenu/Buildup/T_icon_Buildup_Player_09",
    RelicExp => "star" | "IngameMenu/Buildup/T_icon_Buildup_Player_10",
    RelicRainbow => "star" | "IngameMenu/Buildup/T_icon_Buildup_Player_11",
    RelicMove => "bolt" | "IngameMenu/Buildup/T_icon_Buildup_Player_12",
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

/// A game symbol's mask, and the same painted at one side and ink.
type Painted = HashMap<(&'static str, u32, u32), Arc<RenderImage>>;

thread_local! {
    static MASKS: RefCell<HashMap<&'static str, Arc<image::RgbaImage>>> = Default::default();
    static PAINTED: RefCell<Painted> = Default::default();
    /// Each game symbol's optical enlargement; see `optical`.
    static OPTICAL_GAME: RefCell<HashMap<&'static str, f32>> = Default::default();
}

/// The side of a square of a symbol's visible area, as a share of its
/// frame, that the square symbols have (their long side, 92%, by 86-92%).
const OPTICAL: f32 = 0.86;

/// How much larger to draw a symbol whose visible part is `w` by `h` of
/// its frame. See the module comment.
fn enlarge(w: f32, h: f32) -> f32 {
    let area = (w * h).sqrt();
    if area <= 0. {
        return 1.;
    }
    (OPTICAL / area).min(1.15).min(1.04 / w.max(h)).max(1.)
}

/// The visible part of each of the editor's own drawings that is narrower
/// or flatter than its square, as a share of its frame: width, height.
/// Measured from glyphs/ with the drawings as they ship; the rest fill
/// their squares to 86% or more and are drawn as they are.
fn drawing_extent(file: &str) -> Option<(f32, f32)> {
    Some(match file {
        "pulse" => (0.92, 0.57),
        "eye" => (0.92, 0.66),
        "bolt" | "clipboard" | "camp" => (0.68, 0.92),
        "file" => (0.69, 0.92),
        "hammer" => (0.70, 0.92),
        "lock" => (0.71, 0.92),
        "map-pin" => (0.72, 0.92),
        "egg" => (0.73, 0.92),
        "list" => (0.92, 0.73),
        "folder" => (0.92, 0.74),
        "crown" => (0.92, 0.76),
        "archive" => (0.92, 0.78),
        _ => return None,
    })
}

/// A mask's visible part (alpha over 48) as a share of its square.
fn mask_extent(mask: &image::RgbaImage) -> (f32, f32) {
    let (w, h) = mask.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in mask.enumerate_pixels() {
        if p[3] > 48 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (1., 1.);
    }
    let side = w.max(h) as f32;
    ((x1 - x0) as f32 / side, (y1 - y0) as f32 / side)
}

/// Use the symbols of `game` (or only the editor's drawings without one).
pub(crate) fn install(game: Option<&Game>) {
    let masks: HashMap<&'static str, Arc<image::RgbaImage>> = game
        .map(|g| {
            g.assets
                .glyphs()
                .iter()
                .map(|(&k, v)| (k, Arc::new(v.clone())))
                .collect()
        })
        .unwrap_or_default();
    debug_assert!(
        Icon::ALL
            .iter()
            .filter_map(|i| i.game())
            .all(|p| { pal_edit::assets::ui_glyphs::TEXTURES.contains(&p) })
    );
    OPTICAL_GAME.with(|o| {
        *o.borrow_mut() = masks
            .iter()
            .map(|(&k, v)| {
                let (w, h) = mask_extent(v);
                (k, enlarge(w, h))
            })
            .collect()
    });
    MASKS.with(|m| *m.borrow_mut() = masks);
    PAINTED.with(|m| m.borrow_mut().clear());
}

fn painted(path: &'static str, size: f32, color: u32) -> Option<Arc<RenderImage>> {
    let scale = FIT_SCALE.with(std::cell::Cell::get);
    let side = ((size * scale).round() as u32).clamp(1, 256);
    let key = (path, color, side);
    if let Some(image) = PAINTED.with(|m| m.borrow().get(&key).cloned()) {
        return Some(image);
    }
    let mask = MASKS.with(|m| m.borrow().get(path).cloned())?;
    let mut small = pal_edit::assets::icon_art::fit(&mask, side);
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
    /// The line operators, which keep the 80% of the module comment.
    fn operator(self) -> bool {
        use Icon::*;
        matches!(
            self,
            Close
                | Check
                | Minus
                | Grip
                | ChevronLeft
                | ChevronRight
                | ChevronDown
                | ChevronUp
                | ArrowLeft
                | ArrowUp
                | ArrowDown
        )
    }

    /// How much larger than its frame this symbol is drawn, by whichever
    /// drawing is in use. See the module comment.
    fn optical(self, game: Option<&'static str>) -> f32 {
        if self.operator() {
            return 1.;
        }
        match game {
            Some(path) => OPTICAL_GAME.with(|o| o.borrow().get(path).copied()),
            None => drawing_extent(self.file()).map(|(w, h)| enlarge(w, h)),
        }
        .unwrap_or(1.)
    }

    /// The symbol `size` logical pixels square in `color`.
    pub(crate) fn view(self, size: f32, color: u32) -> Div {
        let frame = div().flex_none().size(px(size));
        let game = self
            .game()
            .filter(|p| MASKS.with(|m| m.borrow().contains_key(p)));
        let k = self.optical(game);
        let drawn = size * k;
        let content = match game.and_then(|p| painted(p, drawn, color)) {
            Some(image) => img(image).size(px(drawn)).into_any_element(),
            None => svg()
                .data(self.drawing())
                .size(px(drawn))
                .text_color(rgb(color))
                .into_any_element(),
        };
        if k == 1. {
            return frame.child(content);
        }
        // Centred on the frame, spilling evenly past it.
        let inset = (size - drawn) / 2.;
        frame.relative().child(
            div()
                .absolute()
                .top(px(inset))
                .left(px(inset))
                .size(px(drawn))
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

struct Tip(Palette, SharedString, std::time::Instant);
impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.0;
        let dim = glass::dim(t);
        let parts = tip_parts(&self.1);
        let mut body = col()
            .font(sans())
            .max_w(px(320.))
            .gap_1()
            .py(px(10.))
            .px_3();
        let headed = parts.title.is_some() || parts.keys.is_some();
        if headed {
            let mut head = row().gap_2().min_w_0();
            if let Some(title) = parts.title {
                head = head.child(bold(title, 13., t.fg).min_w_0());
            }
            if let Some(keys) = parts.keys {
                head = head.child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .child(mono(keys, 11., dim)),
                );
            }
            body = body.child(head);
        }
        if let Some(detail) = parts.detail {
            body = body.child(
                note(detail, if headed { dim } else { t.fg })
                    .text_size(px(12.))
                    .line_height(px(18.)),
            );
        }
        glass::card(t, None, self.2, window, body)
    }
}
pub(super) trait Hint {
    fn hint(self, theme: Palette, label: impl Into<SharedString>) -> Self;
}
impl Hint for Stateful<Div> {
    /// A tooltip that also names the element for screen readers. Set a
    /// fuller `aria_label` after this call when the tip is only a summary.
    fn hint(self, theme: Palette, label: impl Into<SharedString>) -> Self {
        let label = crate::ui::tr(label);
        self.aria_label(tr(label.clone()))
            .tooltip(move |_, cx| {
                let born = std::time::Instant::now();
                cx.new(|_| Tip(theme, label.clone(), born)).into()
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
                        .text_size(px(12.))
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
            .child(icon.view(20., color))
            .aria_label(tr(label.clone()))
            .hint(self, label)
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
        let speech = if hint.is_empty() || hint == label {
            label.clone()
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
