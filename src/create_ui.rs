//! Candidates come from this installation. Product search uses the same
//! validated dialogue and shop links as the owned merchant catalogue.
use super::*;
use pal_edit::gate::{Game, SkillSlot};
use pal_edit::preset::Preset;
use pal_edit::{
    assets::{
        Character,
        shops::{Kind, Stock},
    },
    save::transfer::{Generate, Target},
};
use roster_ui::fold;
use std::collections::HashMap;

/// Talents, sex and skills chosen before generation instead of the game's
/// rolls. Kept for one species; choosing another goes back to the rolls.
#[derive(Clone)]
struct Custom {
    species: String,
    iv: [u8; 3],
    gender: String,
    passives: Vec<String>,
    equipped: Vec<String>,
    /// Conditions to give it: injury, hunger, sickness (see `Training`).
    health: u8,
    hunger: u8,
    sick: Option<u8>,
    /// The open list of choices: for which slot, with the current gate results.
    picking: Option<(SkillSlot, Vec<SkillChoice>)>,
}

/// The chosen values on a fresh row of this species at this level, checked
/// as a template would be.
fn customised(
    g: &Game,
    id: &str,
    level: u8,
    k: &Custom,
    mode: Mode,
) -> anyhow::Result<(Preset, pal_edit::save::Pal)> {
    let base = g.generation_preview(id, None, level, mode)?;
    let mut st = base.stats.clone();
    st.iv = k.iv.map(Some);
    st.training.gender.clone_from(&k.gender);
    st.passives.clone_from(&k.passives);
    st.equipped.clear();
    for m in &k.equipped {
        g.apply_skill(&mut st, SkillSlot::Equipped, None, Some(m))?;
    }
    let mut preset = Preset::capture(id, &st);
    preset.health = k.health;
    preset.hunger = k.hunger;
    preset.sick = k.sick;
    let pal = preset.generation_preview(g, mode)?;
    Ok((preset, pal))
}

#[derive(Clone)]
struct Candidate {
    character: Character,
    category: usize,
    stock: Option<Stock>,
    query: String,
    /// The game's element numbers, 1 (無) to 9 (竜); 0 is none.
    elements: [u8; 2],
}

/// Element names by the game's number, for labels and speech.
pub(super) const ELEMENT_NAMES: [&str; 10] =
    ["", "無", "炎", "水", "草", "雷", "氷", "地", "闇", "竜"];
pub(super) fn element_label(index: u8) -> &'static str {
    ELEMENT_NAMES
        .get(usize::from(index))
        .copied()
        .unwrap_or("不明")
}

pub(crate) struct Create {
    template: Option<(Preset, String)>,
    catalog: Vec<Candidate>,
    icons: Arc<HashMap<String, Arc<RenderImage>>>,
    goods: Arc<HashMap<String, Arc<RenderImage>>>,
    targets: Vec<Target>,
    target: usize,
    level: u8,
    count: usize,
    first: usize,
    category: usize,
    rows: Vec<usize>,
    selected: Option<usize>,
    page: usize,
    /// The size of the card area last drawn, for how many cards a page
    /// holds without scrolling.
    area: Arc<std::sync::Mutex<(f32, f32)>>,
    /// Only candidates of this element, if chosen.
    element: Option<u8>,
    custom: Option<Custom>,
}
/// What the create page lists, the same in either mode: every candidate
/// with whether Standard mode may create it, and the art. Building it
/// checks each character the game has, so it is made once per game and
/// kept, and made in the background as soon as a game is read.
struct Shelf {
    catalog: Vec<(Candidate, bool)>,
    icons: Arc<HashMap<String, Arc<RenderImage>>>,
    goods: Arc<HashMap<String, Arc<RenderImage>>>,
}
static SHELF: std::sync::Mutex<Option<(std::sync::Weak<Game>, Arc<Shelf>)>> =
    std::sync::Mutex::new(None);

/// The shelf for this game, made now if it was not made yet.
fn shelf(g: &Arc<Game>) -> Result<Arc<Shelf>> {
    let mut kept = SHELF.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((w, s)) = kept.as_ref()
        && w.upgrade().is_some_and(|k| Arc::ptr_eq(&k, g))
    {
        return Ok(s.clone());
    }
    let s = Arc::new(make_shelf(g)?);
    *kept = Some((Arc::downgrade(g), s.clone()));
    Ok(s)
}

/// Makes the shelf in the background, so the page opens at once.
pub(crate) fn warm(g: Arc<Game>) {
    std::thread::spawn(move || {
        let _ = shelf(&g);
    });
}

fn any_level(top: u8, mut passes: impl FnMut(u8) -> bool) -> bool {
    passes(1) || (top > 1 && passes(top)) || (2..top).any(passes)
}

fn make_shelf(g: &Game) -> Result<Shelf> {
    let mut catalog = vec![];
    let mut shops = BTreeSet::new();
    let mut icons = HashMap::new();
    let mut characters = g.assets.characters().iter().collect::<Vec<_>>();
    characters.sort_by_key(|v| v.npc.is_none());
    for c in characters {
        let stock = if c.human {
            g.assets.shop(&c.id, c.npc.as_deref())?.cloned()
        } else {
            None
        };
        let raw = c.id.to_ascii_lowercase();
        let mut query = format!("{} {} {}", c.name, c.id, c.npc.as_deref().unwrap_or(""));
        if let Some(info) = g.learn.pal_info.get(&raw) {
            query.push('\n');
            query.push_str(&super::roster_ui::pal_search_info(info));
        }
        let category = if let Some(s) = &stock {
            if shops.contains(&(raw.clone(), s.table.clone())) {
                continue;
            }
            query.push_str(&format!(" {}", s.table));
            for item in &s.products {
                query.push_str(&format!(" {} {}", item.name, item.id));
            }
            match &s.kind {
                Kind::Items { currency } => {
                    query.push_str(&format!(" {}", currency.as_deref().unwrap_or("金貨")));
                    3
                }
                Kind::Pals { .. } => 4,
            }
        } else if c.human {
            2
        } else if g
            .assets
            .species_id(&c.id)
            .is_some_and(|species| !species.eq_ignore_ascii_case(&c.id))
            || raw.starts_with("boss_")
            || raw.starts_with("gym_")
        {
            1
        } else {
            0
        };
        let allowed = |mode| {
            any_level(g.pal_level_limit(), |level| {
                g.generation_preview(&c.id, c.npc.as_deref(), level, mode)
                    .is_ok()
            })
        };
        let locked = !allowed(Mode::Normal);
        if locked && !allowed(Mode::Cheat) {
            continue;
        }
        if let Some(s) = &stock {
            shops.insert((raw, s.table.clone()));
        }
        if !icons.contains_key(&c.id)
            && let Ok(image) = g.assets.portrait(&c.id, None)
        {
            let small = pal_edit::assets::icon_art::fit(&image, 128);
            icons.insert(c.id.clone(), image_source(small));
        }
        let elements = g
            .learn
            .growth
            .get(&c.id.to_ascii_lowercase())
            .map_or([0; 2], |v| v.elements);
        catalog.push((
            Candidate {
                character: c.clone(),
                category,
                stock,
                query: fold(&query),
                elements,
            },
            !locked,
        ));
    }
    let items = catalog
        .iter()
        .filter(|(v, _)| v.category == 3)
        .filter_map(|(v, _)| v.stock.as_ref())
        .flat_map(|s| s.products.iter().map(|v| v.id.as_str()))
        .collect::<BTreeSet<_>>();
    let goods = item_pictures(g, items.into_iter());
    Ok(Shelf {
        catalog,
        icons: Arc::new(icons),
        goods: Arc::new(goods),
    })
}

const GROUPS: [&str; 5] = ["パル", "アルファ・特殊", "人間", "道具商人", "パル商人"];
/// A catalog card and the space between cards.
const TILE_W: f32 = 108.;
const TILE_H: f32 = 116.;
const TILE_GAP: f32 = 8.;
impl Create {
    /// Cards on one page: as many as fill the card area without scrolling.
    pub(crate) fn per_page(&self) -> usize {
        let (w, h) = self.area.lock().map(|a| *a).unwrap_or_default();
        if w <= 0. || h <= 0. {
            return 24;
        }
        let cols = ((w - keys_ui::GUTTER + TILE_GAP) / (TILE_W + TILE_GAP))
            .floor()
            .max(1.);
        let rows = ((h + TILE_GAP) / (TILE_H + TILE_GAP)).floor().max(1.);
        (cols * rows) as usize
    }
    /// The page shown, kept inside the pages there are.
    fn shown_page(&self) -> usize {
        self.selected
            .and_then(|i| self.rows.iter().position(|v| *v == i))
            .map_or(0, |pos| pos / self.per_page())
    }
    fn build(g: &Arc<Game>, mode: Mode, targets: Vec<Target>) -> Result<Self> {
        let mut targets = targets;
        ensure!(
            !targets.is_empty(),
            "このプレイヤーには利用できる保管先がありません"
        );
        for t in &mut targets {
            t.free.sort_unstable();
        }
        let target = targets
            .iter()
            .position(|t| t.location == Location::Box)
            .unwrap_or(0);
        let shelf = shelf(g)?;
        let mut catalog: Vec<Candidate> = shelf
            .catalog
            .iter()
            .filter(|(_, normal)| *normal || mode == Mode::Cheat)
            .map(|(c, _)| c.clone())
            .collect();
        // Paldeck order, as the game lists pals; people and merchants by name.
        catalog.sort_by_cached_key(|c| {
            (
                g.dex_order(&c.character.id),
                c.character.name.clone(),
                c.character.id.clone(),
            )
        });
        ensure!(!catalog.is_empty(), "本体の生成可能な個体を照合できません");
        let mut result = Self {
            catalog,
            icons: shelf.icons.clone(),
            goods: shelf.goods.clone(),
            targets,
            target,
            template: None,
            level: 1,
            count: 1,
            first: 0,
            category: 0,
            rows: vec![],
            selected: None,
            page: 0,
            area: Default::default(),
            element: None,
            custom: None,
        };
        result.search("");
        Ok(result)
    }
    pub(crate) fn search(&mut self, text: &str) {
        if self.template.is_some() {
            return;
        }
        let q = fold(text);
        self.rows = self
            .catalog
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.category == self.category
                    // Only pals and bosses have the element filter; humans
                    // and merchants are listed whatever it was left at.
                    && (self.category > 1 || self.element.is_none_or(|e| c.elements.contains(&e)))
                    && q.split_whitespace().all(|word| c.query.contains(word))
            })
            .map(|(i, _)| i)
            .collect();
        self.page = 0;
        self.selected = self.rows.first().copied();
    }
    fn turn(&mut self, forward: bool) {
        let per = self.per_page();
        let last = self.rows.len().saturating_sub(1) / per;
        let now = self.shown_page();
        // Past either end it comes round to the other.
        self.page = if forward {
            if now >= last { 0 } else { now + 1 }
        } else if now == 0 {
            last
        } else {
            now - 1
        };
        self.selected = self.rows.get(self.page * per).copied();
    }
    fn avatar(&self, c: &Character, size: f32, e: &Editor) -> Div {
        let t = e.colors;
        let d = row()
            .size(px(size))
            .justify_center()
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(rgb(t.ring))
            .bg(rgb(t.avatar));
        if let Some(pic) = self.icons.get(&c.id) {
            d.child(
                gpui::img(fitted(pic, size - 2.))
                    .rounded_full()
                    .size(px(size - 2.)),
            )
        } else if let Some(unknown) = e.unknown_pic(size * 0.7) {
            d.child(unknown)
        } else {
            d.child(txt(c.name.chars().take(1).collect::<String>(), 14., t.dim))
        }
    }
    fn request(&self, player: usize) -> Result<Generate> {
        let c = &self.catalog[self.selected.context("生成する個体を選択してください")?];

        let t = &self.targets[self.target];
        ensure!(!t.free.is_empty(), "空き枠がありません");
        if self.first == 0 {
            ensure!(t.free.len() >= self.count, "空き枠が足りません");
        }
        let first = first_slot(&t.free, self.first).context("開始位置が空いていません")?;
        ensure!(
            t.free.len().saturating_sub(self.first.saturating_sub(1)) >= self.count,
            "指定した位置からの空き枠が足りません"
        );
        Ok(Generate {
            player,
            id: c.character.id.clone(),
            npc: c.character.npc.clone(),
            level: self.level,
            count: self.count,
            destination: t.location,
            first,
        })
    }
}

impl Editor {
    pub(super) fn open_create(&mut self, cx: &mut Context<Self>) {
        let (Some(s), Some(g)) = (&self.data, self.game.clone()) else {
            return;
        };
        let mode = self.mode;
        let targets = s.world.targets(&g, s.player);
        self.run(
            cx,
            "本体の種族・商人と生成条件を照合しています…",
            move || Create::build(&g, mode, targets),
            |e, page| {
                e.filter.clear();
                e.notice =
                    "生成後は一覧で選択した状態になります。個体値やスキルはそのまま編集できます"
                        .into();
                e.panel = Panel::Create(Box::new(page));
            },
        );
    }
    pub(super) fn create_template(
        &mut self,
        template: Preset,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let (Some(s), Some(g)) = (&self.data, self.game.clone()) else {
            return;
        };
        let mode = self.mode;
        let targets = s.world.targets(&g, s.player);
        self.run(
            cx,
            "テンプレートの種族と育成条件を照合しています…",
            move || {
                template.generation_preview(&g, mode)?;
                let mut page = Create::build(&g, mode, targets)?;
                page.selected = Some(
                    page.catalog
                        .iter()
                        .position(|c| {
                            c.character.id == template.species && c.character.npc.is_none()
                        })
                        .context("生成候補にこの種族がありません")?,
                );
                page.level = template.level;
                page.template = Some((template, label));
                Ok(page)
            },
            |e, page| {
                e.filter.clear();
                e.notice = "生成先と体数を選んでください。新しい個体IDを発行します".into();
                e.panel = Panel::Create(Box::new(page));
            },
        );
    }
    fn generate_pal(&mut self, cx: &mut Context<Self>) {
        let Panel::Create(page) = &self.panel else {
            return;
        };
        let s = self.data.as_ref().unwrap();
        let request = match page.request(s.player) {
            Ok(r) => r,
            Err(e) => return self.warn(e.to_string()),
        };
        let c = &page.catalog[page.selected.unwrap()].character;
        let custom = page
            .custom
            .as_ref()
            .filter(|k| page.template.is_none() && !c.human && k.species == c.id);
        let template = match custom {
            Some(k) => {
                match customised(self.game.as_ref().unwrap(), &c.id, page.level, k, self.mode) {
                    Ok((preset, _)) => Some((preset, "指定".to_string())),
                    Err(e) => return self.warn(e.to_string()),
                }
            }
            None => page.template.clone(),
        };
        let chosen = custom.is_some();
        let title = format!(
            "{}　Lv.{} を{}に {} 体生成",
            c.name,
            request.level,
            place(request.destination),
            request.count
        );
        let title = if chosen {
            format!("指定値　{title}")
        } else if template.is_some() {
            format!("テンプレート　{title}")
        } else {
            title
        };
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let game = self.game.clone().unwrap();
        let mode = self.mode;
        self.run(
            cx,
            "個体を生成し、所有者・所属・保管枠と新規IDを照合しています…",
            move || {
                let (next, focus) = world.generate_with_preset(
                    &game,
                    mode,
                    &edits,
                    request,
                    template.as_ref().map(|(t, _)| t),
                )?;
                Ok((Session::from_world(Some(&game), &dir, next, false)?, focus))
            },
            move |e, (next, focus)| e.finish_action(next, focus, title.into()),
        );
    }

    pub(super) fn create_body(
        &self,
        page: &Create,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        if let Some((preset, label)) = &page.template {
            let mut rows = col()
                .id("template-preview")
                .flex_1()
                .min_h_0()
                .scroll_y("template-preview")
                .gap_3();
            for (name, value) in self.template_summary(preset) {
                rows = rows.child(
                    row()
                        .flex_none()
                        .items_start()
                        .gap_3()
                        .child(txt(name, 13., t.dim).w(px(110.)).flex_none())
                        .child(value.flex_1().min_w_0()),
                );
            }
            return row()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(
                    col()
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .p_4()
                        .child(
                            row()
                                .gap_2()
                                .flex_none()
                                .child(Icon::Clipboard.view(20., t.fg))
                                .child(bold("テンプレートから生成", 17., t.fg))
                                .child(gap())
                                .child(t.tool(
                                    "template-catalog",
                                    Icon::Template,
                                    "通常の個体生成に戻る",
                                    t.fg,
                                    cx,
                                    |e, cx| e.open_create(cx),
                                )),
                        )
                        .child(bold(label.clone(), 14., t.dim).truncate())
                        .child(t.line())
                        .child(rows),
                )
                .child(self.creation_detail(page, cx));
        }
        let mut tabs = row()
            .id("create_ui-tabs")
            .role(Role::TabList)
            .aria_label(tr("個体を生成"))
            .gap_1()
            .flex_none()
            .flex_wrap();
        for (i, name) in GROUPS.iter().enumerate() {
            let selected = i == page.category;
            let n = page.catalog.iter().filter(|c| c.category == i).count();
            tabs = tabs.child(
                act(("catalog-kind", i), cx, move |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.category = i;
                        p.search(&e.filter.text);
                    }
                })
                .role(Role::Tab)
                .aria_label(tr(format!("{name}　{n} 件")))
                .aria_selected(selected)
                .h(px(30.))
                .px_2()
                .gap_1()
                .when(selected, |d| d.bg(rgb(t.fg)))
                .when(!selected, |d| d.hover(move |d| d.bg(rgb(t.hover))))
                .child(bold(*name, 13., if selected { t.surface } else { t.dim }))
                .child(txt(
                    n.to_string(),
                    11.,
                    if selected { t.surface } else { t.dim },
                )),
            );
        }
        let mut bar = row().gap_2().flex_none().child(self.filter.view(
            window,
            t,
            false,
            if page.category >= 3 {
                "商人名・取扱品・販売パル・通貨で検索"
            } else {
                "名前・ID・騎乗装備・牧場の品"
            },
            cx,
        ));
        if !self.filter.text.is_empty() {
            bar = bar.child(t.tool(
                "clear-catalog",
                Icon::Close,
                "クリア",
                t.dim,
                cx,
                |e, _| {
                    e.filter.clear();
                    if let Panel::Create(p) = &mut e.panel {
                        p.search("");
                    }
                },
            ));
        }
        let per = page.per_page();
        let shown = page.shown_page();
        let total = page.rows.len().div_ceil(per).max(1);
        bar = bar
            .child(txt(format!("{} 件", page.rows.len()), 12., t.dim))
            .child(t.tool(
                "previous-create",
                Icon::ChevronLeft,
                "前のページ",
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.turn(false)
                    }
                },
            ))
            .child(mono(format!("{} / {}", shown + 1, total), 12., t.dim))
            .child(t.tool(
                "next-create",
                Icon::ChevronRight,
                "次のページ",
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.turn(true)
                    }
                },
            ));
        let area = page.area.clone();
        let mut cards = col()
            .id(("catalog", page.category * 10000 + shown))
            .relative()
            .flex_1()
            .min_h_0()
            .scroll_y(("catalog", page.category * 10000 + shown))
            .gap_2()
            .child(
                // Measures the area so the next frame fills it.
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        let size = (f32::from(b.size.width), f32::from(b.size.height));
                        if let Ok(mut a) = area.lock()
                            && *a != size
                        {
                            *a = size;
                            window.refresh();
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        if page.rows.is_empty() {
            cards=cards.child(note("一致する個体はありません。商人を探すときは道具商人またはパル商人を選択してください。",t.dim));
        }
        let cols = if f32::from(window.viewport_size().width) >= 1170. {
            3
        } else {
            2
        };
        let matches = &page.rows[shown * per..(shown * per + per).min(page.rows.len())];
        // Portrait tiles, as in the game's Paldeck: the face is how a pal is
        // recognised; the name and form follow.
        let mut tiles = row().flex_wrap().gap(px(TILE_GAP)).flex_none().w_full();
        for &i in matches {
            let c = &page.catalog[i];
            let selected = page.selected == Some(i);
            let subtitle = if let Some(stock) = &c.stock {
                format!("{} 件　{}", stock.products.len(), stock.table)
            } else {
                c.character
                    .npc
                    .clone()
                    .unwrap_or_else(|| c.character.id.clone())
            };
            let elements = c
                .elements
                .iter()
                .filter(|&&e| e != 0)
                .map(|&e| element_label(e))
                .collect::<Vec<_>>()
                .join("・");
            let speech = [
                c.character.name.as_str(),
                elements.as_str(),
                subtitle.as_str(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("　");
            tiles = tiles.child(
                act(("candidate", i), cx, move |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.selected = Some(i)
                    }
                })
                .hint(t, speech.clone())
                .aria_label(tr(speech))
                .aria_selected(selected)
                .relative()
                .flex_col()
                .items_center()
                .w(px(TILE_W))
                .h(px(TILE_H))
                .gap_1()
                .overflow_hidden()
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(if selected { t.fg } else { t.line }))
                .bg(rgb(if selected { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                // As in the box: a top line (elements, and the lock where
                // only Extended mode creates it), the face, the name.
                .child(
                    row()
                        .w_full()
                        .h(px(16.))
                        .px(px(5.))
                        .mt(px(2.))
                        .flex_none()
                        .child(
                            row().gap(px(2.)).children(
                                c.elements
                                    .iter()
                                    .filter(|&&e| e != 0)
                                    .filter_map(|&e| self.element_pic(e, ELEMENT_INLINE)),
                            ),
                        )
                        .child(gap()),
                )
                .child(page.avatar(&c.character, 60., self))
                .child(
                    bold(c.character.name.clone(), 12., t.fg)
                        .max_w_full()
                        .px(px(2.))
                        .truncate(),
                ),
            );
        }
        cards = cards.child(tiles);
        if page.rows.len() <= cols * 2
            && let Some(c) = page.selected.map(|i| &page.catalog[i])
            && let Some(stock) = &c.stock
        {
            cards = cards.child(t.line()).child(bold(
                format!("{} の取扱品", c.character.name),
                15.,
                t.fg,
            ));
            let pal = matches!(stock.kind, Kind::Pals { .. });
            for (r, chunk) in stock.products.chunks(cols).enumerate() {
                let mut line = row().gap_2().flex_none();
                for (j, item) in chunk.iter().enumerate() {
                    let img = if pal {
                        page.icons.get(&item.id)
                    } else {
                        page.goods.get(&item.id)
                    };
                    let highlight = fold(&self.filter.text)
                        .split_whitespace()
                        .any(|word| fold(&format!("{} {}", item.name, item.id)).contains(word));
                    let name = item.name.clone();
                    let cost = match (&stock.kind, item.cost) {
                        (
                            Kind::Items {
                                currency: Some(unit),
                            },
                            Some(n),
                        ) => format!("{n} {unit}"),
                        (
                            Kind::Pals {
                                min_level,
                                max_level,
                            },
                            _,
                        ) => format!("Lv.{min_level}〜{max_level}"),
                        (Kind::Items { currency: None }, Some(n)) => format!("{n} 金貨"),
                        _ => "価格不明".to_owned(),
                    };
                    line = line.child(
                        act(("show-sellers", r * cols + j), cx, move |e, _| {
                            e.filter.clear();
                            e.filter.text = name.clone();
                            if let Panel::Create(p) = &mut e.panel {
                                p.search(&e.filter.text);
                            }
                        })
                        .aria_label(tr(format!("{}　{cost}　扱う商人を探す", item.name)))
                        .h(px(60.))
                        .min_w_0()
                        .flex_1()
                        .gap_2()
                        .px_2()
                        .border_1()
                        .border_color(rgb(if highlight { t.success } else { t.line }))
                        .bg(rgb(if highlight { t.success_bg } else { t.surface }))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .when_some(img, |d, im| {
                            d.child(
                                row()
                                    .relative()
                                    .size(px(40.))
                                    .flex_none()
                                    .justify_center()
                                    .when(pal, |a| {
                                        a.rounded_full()
                                            .bg(rgb(t.avatar))
                                            .border_1()
                                            .border_color(rgb(t.ring))
                                    })
                                    .when_some(
                                        self.rarity_mark(&item.id, 6.).filter(|_| !pal),
                                        |a, mark| a.child(mark),
                                    )
                                    .child(
                                        gpui::img(self.fitted(im, 38.))
                                            .size(px(38.))
                                            .when(pal, |a| a.rounded_full()),
                                    ),
                            )
                        })
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(bold(item.name.clone(), 13., t.fg).truncate())
                                .child(txt(cost, 11., t.dim).truncate()),
                        ),
                    );
                }
                for _ in chunk.len()..cols {
                    line = line.child(div().flex_1().px_2().border_1().border_color(rgb(t.base)));
                }
                cards = cards.child(line);
            }
        }
        row()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(
                col()
                    .p_4()
                    .gap_3()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(
                        row()
                            .flex_none()
                            .child(bold("個体を生成", 19., t.fg))
                            .child(gap())
                            .child(t.tool(
                                "load-template",
                                Icon::Folder,
                                "テンプレートから生成",
                                t.fg,
                                cx,
                                |e, cx| e.pick_template(cx),
                            )),
                    )
                    .child(tabs)
                    .child(bar)
                    .when(page.category <= 1, |d| {
                        d.child(self.element_filter(page, cx))
                    })
                    .child(cards),
            )
            .child(self.creation_detail(page, cx))
    }
    /// The game's element glyph by its number.
    pub(super) fn element_pic(&self, element: u8, size: f32) -> Option<Img> {
        let label = self.game.as_ref()?.element_art(element)?.label.clone();
        self.skill_pic(&label, size)
    }

    /// Element toggles for the pal lists: the game's glyphs, one at a time.
    fn element_filter(&self, page: &Create, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut chips = row()
            .gap_1()
            .flex_none()
            .flex_wrap()
            .child(txt("属性", 12., t.dim).mr_1());
        for e in 1..=9u8 {
            let on = page.element == Some(e);
            let name = element_label(e);
            let glyph = self.element_pic(e, ELEMENT_BUTTON);
            chips = chips.child(
                act(("element-filter", usize::from(e)), cx, move |ed, _| {
                    if let Panel::Create(p) = &mut ed.panel {
                        p.element = if p.element == Some(e) { None } else { Some(e) };
                        p.search(&ed.filter.text);
                    }
                })
                .checked(Role::CheckBox, on)
                .size(px(30.))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(if on { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .map(|d| match glyph {
                    Some(g) => d.child(g),
                    None => d.child(txt(name, 12., t.fg)),
                })
                .hint(
                    t,
                    format!(
                        "{name}属性{}",
                        if on {
                            "（もう一度押すと解除）"
                        } else {
                            ""
                        }
                    ),
                )
                .aria_label(tr(format!("属性で絞り込む　{name}"))),
            );
        }
        chips
    }

    fn custom_mode(&mut self, on: bool) {
        let Some(g) = self.game.clone() else { return };
        let mode = self.mode;
        let Panel::Create(p) = &mut self.panel else {
            return;
        };
        if !on {
            p.custom = None;
            return;
        }
        let Some(i) = p.selected else { return };
        let id = p.catalog[i].character.id.clone();
        if p.custom.as_ref().is_some_and(|k| k.species == id) {
            return;
        }
        match g.generation_preview(&id, None, p.level, mode) {
            Ok(pal) => {
                p.custom = Some(Custom {
                    species: id,
                    iv: [50; 3],
                    gender: pal.stats.training.gender.clone(),
                    passives: pal.stats.passives.clone(),
                    equipped: pal.stats.equipped.clone(),
                    health: 0,
                    hunger: 0,
                    sick: None,
                    picking: None,
                })
            }
            Err(e) => {
                let e = e.to_string();
                self.warn(e)
            }
        }
    }

    fn custom(&mut self) -> Option<&mut Custom> {
        let Panel::Create(p) = &mut self.panel else {
            return None;
        };
        let id = &p.catalog[p.selected?].character.id;
        p.custom.as_mut().filter(|k| &k.species == id)
    }

    /// Open (or close) the valid choices for a passive or move slot.
    fn custom_pick(&mut self, slot: SkillSlot) {
        if let Some(k) = self.custom()
            && k.picking.as_ref().is_some_and(|(s, _)| *s == slot)
        {
            k.picking = None;
            return;
        }
        self.load_custom_choices(slot);
    }
    fn refresh_creation(&mut self) {
        if let Some((slot, _)) = self.custom().and_then(|k| k.picking.take()) {
            self.load_custom_choices(slot);
        }
    }
    fn load_custom_choices(&mut self, slot: SkillSlot) {
        let Some(g) = self.game.clone() else { return };
        let mode = self.mode;
        let Panel::Create(p) = &self.panel else {
            return;
        };
        let level = p.level;
        let Some(k) = self.custom() else { return };
        let k = k.clone();
        let Ok(base) = g.generation_preview(&k.species, None, level, mode) else {
            return;
        };
        let mut st = base.stats.clone();
        st.passives.clone_from(&k.passives);
        st.equipped.clear();
        for m in &k.equipped {
            let _ = g.apply_skill(&mut st, SkillSlot::Equipped, None, Some(m));
        }
        let list = g.skill_choices(&base, &st, slot, None, mode);
        if let Some(k) = self.custom() {
            k.picking = Some((slot, list));
        }
    }

    fn custom_add(&mut self, slot: SkillSlot, id: String) {
        self.refresh_creation();
        let Some(k) = self.custom() else { return };
        if !k
            .picking
            .as_ref()
            .is_some_and(|(s, list)| *s == slot && list.iter().any(|c| c.valid && c.id == id))
        {
            return;
        }
        let (list, limit) = match slot {
            SkillSlot::Passive => (&mut k.passives, 4),
            _ => (&mut k.equipped, 3),
        };
        if list.len() < limit && !list.iter().any(|v| v.eq_ignore_ascii_case(&id)) {
            list.push(id.clone());
        }
        if list.len() >= limit {
            k.picking = None;
        } else {
            self.refresh_creation();
        }
    }

    fn custom_remove(&mut self, slot: SkillSlot, n: usize) {
        let Some(k) = self.custom() else { return };
        let list = match slot {
            SkillSlot::Passive => &mut k.passives,
            _ => &mut k.equipped,
        };
        if n < list.len() {
            list.remove(n);
        }
        self.refresh_creation();
    }

    /// Talents, sex, passives and moves chosen before generation.
    fn custom_section(&self, page: &Create, c: &Character, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let g = self.game.as_ref().unwrap();
        let active = page.custom.as_ref().filter(|k| k.species == c.id);
        let mut choice = row()
            .id("create_ui-choice")
            .role(Role::RadioGroup)
            .aria_label(tr("個体を生成"))
            .gap_1()
            .flex_none();
        for (j, label) in ["抽選", "指定"].into_iter().enumerate() {
            let on = active.is_some() == (j == 1);
            choice = choice.child(
                act(("custom-mode", j), cx, move |e, _| e.custom_mode(j == 1))
                    .checked(Role::RadioButton, on)
                    .aria_label(tr(if j == 0 {
                        "個体値・性別・パッシブ・技をゲームと同じく抽選し、状態は健康で生成する"
                    } else {
                        "個体値・性別・状態・パッシブ・技を指定して生成する"
                    }))
                    .px_3()
                    .h(px(26.))
                    .border_1()
                    .border_color(rgb(if on { t.fg } else { t.line }))
                    .bg(rgb(if on { t.soft } else { t.surface }))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(txt(label, 12., if on { t.fg } else { t.dim })),
            );
        }
        let mut section = col().gap_2().flex_none().child(
            row()
                .flex_none()
                .child(txt("個体の設定", 12., t.dim))
                .child(gap())
                .child(choice),
        );
        let Some(k) = active else {
            return section;
        };
        // Sex, when the species has both.
        let base = g
            .generation_preview(&c.id, None, page.level, self.mode)
            .ok();
        let both = base.as_ref().is_some_and(|b| {
            g.can_be(b, pal_edit::save::MALE) && g.can_be(b, pal_edit::save::FEMALE)
        });
        if both {
            let mut sexes = row()
                .id("create_ui-sexes")
                .role(Role::RadioGroup)
                .aria_label(tr("性別"))
                .gap_1()
                .flex_none();
            for (j, (value, key)) in [
                (pal_edit::save::MALE, PalIcon::Male),
                (pal_edit::save::FEMALE, PalIcon::Female),
            ]
            .into_iter()
            .enumerate()
            {
                let on = k.gender == value;
                let name = gender_name(value);
                sexes = sexes.child(
                    act(("custom-gender", j), cx, move |e, _| {
                        if let Some(k) = e.custom() {
                            k.gender = value.to_owned();
                        }
                    })
                    .checked(Role::RadioButton, on)
                    .aria_label(tr(format!("性別　{name}")))
                    .size(px(30.))
                    .border_1()
                    .border_color(rgb(if on { t.fg } else { t.line }))
                    .bg(rgb(if on { t.soft } else { t.surface }))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .map(|d| match self.pal_glyph(key, 16.) {
                        Some(glyph) => d.child(glyph),
                        None => d.child(txt(name, 12., t.fg)),
                    }),
                );
            }
            section = section.child(
                row()
                    .flex_none()
                    .child(txt("性別", 12., t.dim))
                    .child(gap())
                    .child(sexes),
            );
        }
        // Conditions to give it, as the status screen tags them (戦闘不能
        // is not offered: it needs the revive timer and no HP).
        {
            use super::training_ui::{Cond, condition_label};
            let name = |c| condition_label(g, c);
            let sick: Vec<Cond> = std::iter::once(Cond::Sick(None))
                .chain((0..pal_edit::save::SICKNESSES.len() as u8).map(|n| Cond::Sick(Some(n))))
                .collect();
            for (j, (title, list)) in [
                ("けが", (0..=2u8).map(Cond::Health).collect::<Vec<_>>()),
                ("空腹", (0..=2u8).map(Cond::Hunger).collect()),
                ("病気", sick),
            ]
            .into_iter()
            .enumerate()
            {
                let mut chips = row()
                    .id(("custom-state", j))
                    .role(Role::RadioGroup)
                    .aria_label(tr(title))
                    .gap_1()
                    .flex_wrap();
                for (n, c) in list.into_iter().enumerate() {
                    let on = match c {
                        Cond::Health(v) => k.health == v,
                        Cond::Hunger(v) => k.hunger == v,
                        Cond::Sick(v) => k.sick == v,
                    };
                    let label = name(c);
                    chips = chips.child(
                        act(("custom-cond", j * 16 + n), cx, move |e, _| {
                            if let Some(k) = e.custom() {
                                match c {
                                    Cond::Health(v) => k.health = v,
                                    Cond::Hunger(v) => k.hunger = v,
                                    Cond::Sick(v) => k.sick = v,
                                }
                            }
                        })
                        .checked(Role::RadioButton, on)
                        .aria_label(tr(format!("{title}　{label}")))
                        .px_2()
                        .h(px(26.))
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if on { t.fg } else { t.line }))
                        .bg(rgb(if on { t.soft } else { t.surface }))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(txt(
                            label,
                            12.,
                            if on { t.fg } else { t.dim },
                        )),
                    );
                }
                section = section.child(
                    col()
                        .gap_1()
                        .flex_none()
                        .child(txt(title, 12., t.dim))
                        .child(chips),
                );
            }
        }
        // Move and passive slots, in the game's order, then the open list of
        // choices.
        for (slot, title, ids, limit) in [
            (SkillSlot::Equipped, "装備技", &k.equipped, 3usize),
            (SkillSlot::Passive, "パッシブ", &k.passives, 4),
        ] {
            let passive = slot == SkillSlot::Passive;
            let key = usize::from(!passive);
            let mut slots = col().gap_1().flex_none().items_start();
            for (n, id) in ids.iter().enumerate() {
                let name = g.name(id, passive);
                slots = slots.child(
                    row()
                        .flex_none()
                        .gap_1()
                        .pl_1()
                        .w_full()
                        .min_h(px(28.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .child(
                            div()
                                .id(("custom-skill", key * 8 + n))
                                .min_w_0()
                                .flex_1()
                                .child(self.skill_full_name(id, passive))
                                .skill_hint(self.skill_tip(id, passive)),
                        )
                        .child(
                            act(("custom-remove", key * 8 + n), cx, move |e, _| {
                                e.custom_remove(slot, n)
                            })
                            .aria_label(tr(format!("{title}　{name}　を外す")))
                            .size(px(24.))
                            .child(Icon::Close.view(12., t.dim)),
                        ),
                );
            }
            if ids.len() < limit {
                let open = k.picking.as_ref().is_some_and(|(s, _)| *s == slot);
                slots = slots.child(
                    act(("custom-add", key), cx, move |e, _| e.custom_pick(slot))
                        .checked(Role::CheckBox, open)
                        .aria_label(tr(if open {
                            format!("{title}の追加候補を閉じる")
                        } else {
                            format!("{title}の追加候補を開く")
                        }))
                        .px_2()
                        .h(px(28.))
                        .gap_1()
                        .border_1()
                        .border_color(rgb(if open { t.fg } else { t.line }))
                        .bg(rgb(if open { t.soft } else { t.surface }))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(Icon::Plus.view(12., t.fg))
                        .child(txt(format!("{}/{limit}", ids.len()), 12., t.dim)),
                );
            }
            section = section.child(
                col()
                    .gap_1()
                    .flex_none()
                    .child(txt(title, 12., t.dim))
                    .child(slots),
            );
            if let Some((s, list)) = &k.picking
                && *s == slot
            {
                let mut wrap = row().gap_1().flex_wrap();
                if list.is_empty() {
                    wrap = wrap.child(note(
                        "この種族・レベル・モードで追加できる候補はありません",
                        t.dim,
                    ));
                }
                for (n, choice) in list.iter().enumerate() {
                    let id = &choice.id;
                    let enabled = choice.valid;
                    let name = g.name(id, passive);
                    let pick = id.clone();
                    wrap = wrap.child(
                        act(("custom-choice", key * 1000 + n), cx, move |e, _| {
                            if enabled {
                                e.custom_add(slot, pick.clone())
                            }
                        })
                        .px_1()
                        .h(px(26.))
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .when(!enabled, |d| d.cursor_not_allowed().opacity(0.65))
                        .child(self.skill_name(id, passive, enabled, t.surface, 12.))
                        .skill_hint(self.skill_tip(id, passive).source(choice.source.clone()))
                        .aria_label(tr(format!("{title}　{name}　{}", choice.source))),
                    );
                }
                section = section.child(
                    div()
                        .id(("custom-choices", key))
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .p_1()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .child(wrap),
                );
            }
        }
        // Talents last, as on the status screen: a slider each.
        let mut talents = col().gap_1().flex_none().child(
            row()
                .flex_none()
                .child(txt("個体値", 12., t.dim))
                .child(gap())
                .child(
                    t.button("custom-iv-max", "すべて 100", t.fg, cx, |e, _| {
                        if let Some(k) = e.custom() {
                            k.iv = [100; 3];
                        }
                    })
                    .h(px(24.)),
                ),
        );
        // Attack, defense, then HP: the order of the pal's detail (the
        // index is where the save keeps each).
        for (j, label) in TALENTS {
            let v = k.iv[j];
            let set: slider_ui::SliderSet = std::rc::Rc::new(move |e: &mut Editor, x: i32| {
                if let Some(k) = e.custom() {
                    k.iv[j] = x.clamp(0, 100) as u8;
                }
            });
            let bar = self
                .slider(
                    ("talent-bar", j),
                    format!("{label}の個体値　現在 {v}"),
                    i32::from(v),
                    0..=100,
                    t.fg,
                    true,
                    cx,
                    set,
                )
                .flex_1();
            let mut r = row()
                .gap_1()
                .flex_none()
                .child(txt(label, 12., t.fg).w(px(30.)))
                .child(bar)
                .child(mono(v.to_string(), 12., t.fg).w(px(26.)).justify_end());
            for (n, (step, name)) in [(-1, "−1"), (1, "+1")].into_iter().enumerate() {
                r = r.child(
                    t.button(("custom-iv", j * 2 + n), name, t.fg, cx, move |e, _| {
                        if let Some(k) = e.custom() {
                            k.iv[j] = (i32::from(k.iv[j]) + step).clamp(0, 100) as u8;
                        }
                    })
                    .aria_label(tr(format!("{label}の個体値を{name}　現在 {v}")))
                    .h(px(24.))
                    .min_w(px(30.)),
                );
            }
            talents = talents.child(r);
        }
        section = section.child(talents);
        section
    }

    /// The portrait inside the growth ring: 80 marks around it, filled up to
    /// the level, with larger marks in the move's element colour where the
    /// species learns a move. Decorative; the level and moves are also text.
    fn growth_ring(&self, page: &Create, c: &Character, learn: &[(u8, String)]) -> Div {
        let t = self.colors;
        let level = page.level;
        let game = self.game.clone();
        let marks: Vec<(u8, u32)> = learn
            .iter()
            .map(|(lv, id)| {
                let accent = game
                    .as_ref()
                    .and_then(|g| g.skill_art(id, false))
                    .map_or(t.dim, |a| a.accent);
                (*lv, accent)
            })
            .collect();
        let top = self.game.as_ref().unwrap().pal_level_limit();
        let side = 156.;
        div()
            .size(px(side))
            .flex_none()
            .relative()
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        let r = f32::from(b.size.width) / 2. - 6.;
                        let c0 = b.center();
                        for i in 0..top {
                            let lv = i + 1;
                            let angle = -std::f32::consts::FRAC_PI_2
                                + f32::from(i) / f32::from(top) * std::f32::consts::TAU;
                            let mark = marks.iter().find(|(l, _)| *l == lv);
                            let reached = lv <= level;
                            let (d, color) = match mark {
                                Some((_, accent)) if reached => (7., *accent),
                                Some(_) => (6., t.border),
                                None if reached => (3.4, t.fg),
                                None => (3., t.line),
                            };
                            let (x, y) = (
                                f32::from(c0.x) + r * angle.cos(),
                                f32::from(c0.y) + r * angle.sin(),
                            );
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(x - d / 2.), px(y - d / 2.)),
                                        size(px(d), px(d)),
                                    ),
                                    rgb(color),
                                )
                                .corner_radii(px(d / 2.)),
                            );
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px((side - 116.) / 2.))
                    .left(px((side - 116.) / 2.))
                    .child(page.avatar(c, 116., self)),
            )
    }

    /// The level as a track from 1 to 80: drag or click it, or use the
    /// buttons below. The moves the species learns sit on it at their level;
    /// rest the pointer on one for its card.
    fn level_track(&self, page: &Create, learn: &[(u8, String)], cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let level = page.level;
        let mut markers = div().relative().h(px(20.)).w_full();
        for (n, (lv, id)) in learn.iter().enumerate() {
            let at = f32::from(lv.saturating_sub(1)) / 79.;
            let Some(glyph) = self
                .game
                .as_ref()
                .and_then(|g| g.skill_art(id, false))
                .and_then(|a| self.skill_pic(&a.label, ELEMENT_INLINE))
            else {
                continue;
            };
            markers = markers.child(
                div()
                    .id(("learn-mark", n))
                    .absolute()
                    .top_0()
                    .left(relative(at))
                    .ml(px(-8.))
                    .size(px(16.))
                    .when(*lv > level, |d| d.opacity(0.4))
                    .child(glyph)
                    .skill_hint(self.skill_tip(id, false).source(format!("Lv.{lv} で習得"))),
            );
        }
        let top = self.game.as_ref().unwrap().pal_level_limit();
        let set: slider_ui::SliderSet = std::rc::Rc::new(move |e: &mut Editor, v: i32| {
            if let Panel::Create(p) = &mut e.panel {
                p.level = v.clamp(1, i32::from(top)) as u8;
                e.refresh_creation();
            }
        });
        let bar = self
            .slider(
                "level-track",
                format!("レベル　現在 Lv.{level}"),
                i32::from(level),
                1..=i32::from(top),
                t.fg,
                true,
                cx,
                set,
            )
            .w_full();
        let mut steps = row().gap_1().flex_none();
        let max = top.to_string();
        let max_label = format!("レベルを {top} にする");
        for (j, (label, speech)) in [
            ("1", "レベルを 1 にする"),
            ("−10", "レベルを 10 下げる"),
            ("−1", "レベルを 1 下げる"),
            ("+1", "レベルを 1 上げる"),
            ("+10", "レベルを 10 上げる"),
            (max.as_str(), max_label.as_str()),
        ]
        .into_iter()
        .enumerate()
        {
            steps = steps.child(
                t.button(("create-level", j), label, t.fg, cx, move |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.level = match j {
                            0 => 1,
                            5 => top,
                            _ => (i32::from(p.level) + [0, -10, -1, 1, 10][j])
                                .clamp(1, i32::from(top)) as u8,
                        };
                        e.refresh_creation();
                    }
                })
                .aria_label(tr(format!("{speech}　現在 Lv.{level}")))
                .h(px(26.))
                .min_w(px(34.)),
            );
        }
        col()
            .gap_1()
            .flex_none()
            .px_2()
            .child(
                row()
                    .flex_none()
                    .child(txt("レベル", 12., t.dim))
                    .child(gap())
                    .child(bold(format!("Lv.{level}"), 20., t.fg)),
            )
            .when(!learn.is_empty(), |d| d.child(markers))
            .child(bar)
            .child(steps)
    }

    /// One faint portrait for each pal that will be made, with the slot it
    /// goes to. New ones rise into place unless motion is off.
    fn creation_ghosts(&self, page: &Create, c: &Character) -> Div {
        let t = self.colors;
        let target = &page.targets[page.target];
        let start = page.first.saturating_sub(1);
        let mut row_ = row().flex_wrap().gap_1().flex_none();
        for n in 0..page.count {
            let slot = target.free.get(start + n).copied();
            let ghost = col()
                .items_center()
                .w(px(36.))
                .relative()
                .child(page.avatar(c, 30., self).opacity(0.75))
                .child(mono(
                    slot.map_or_else(|| "—".into(), |s| s.to_string()),
                    10.,
                    t.dim,
                ));
            row_ = if self.animate {
                row_.child(
                    ghost
                        .with_animation(
                            ("creation-ghost", n),
                            Animation::new(motion::ENTER).with_easing(motion::ease_out),
                            |d, v| d.opacity(v).top(px(motion::RISE * (1. - v))),
                        )
                        .into_any_element(),
                )
            } else {
                row_.child(ghost.into_any_element())
            };
        }
        row_
    }

    fn creation_detail(&self, page: &Create, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let game = self.game.as_ref().unwrap();
        let mut pane = col()
            .w(px(380.))
            .h_full()
            .p_4()
            .gap_3()
            .flex_none()
            .bg(rgb(t.surface));
        let Some(i) = page.selected else {
            return pane.child(note("生成する個体を選択してください", t.dim));
        };
        let candidate = &page.catalog[i];
        let c = &candidate.character;
        let target = &page.targets[page.target];
        let id = if let Some(npc) = &c.npc {
            format!("{}　/　{npc}", c.id)
        } else {
            c.id.clone()
        };
        let learn: Vec<(u8, String)> = if c.human {
            vec![]
        } else {
            game.learn
                .levels
                .get(&c.id.to_ascii_lowercase())
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|(lv, _)| (1..=game.pal_level_limit()).contains(lv))
                .collect()
        };
        // The stage: the pal itself is the focal point.
        let mut elements = row().gap_2().flex_none().justify_center();
        for &e in candidate.elements.iter().filter(|&&e| e != 0) {
            elements = elements.child(
                row()
                    .gap_1()
                    .when_some(self.element_pic(e, ELEMENT_INLINE), |d, g| d.child(g))
                    .child(txt(element_label(e), 12., t.dim)),
            );
        }
        let stage = col()
            .items_center()
            .gap_1()
            .flex_none()
            .pt_1()
            .child(self.growth_ring(page, c, &learn))
            .child(
                bold(c.name.clone(), 18., t.fg)
                    .max_w_full()
                    .whitespace_normal(),
            )
            .when_some(game.gender_percentages(&c.id), |d, (male, female)| {
                let name = format!("オス {male}%　メス {female}%");
                d.child(
                    txt(name.clone(), 12., t.dim)
                        .id("sex-odds")
                        .role(Role::Group)
                        .aria_label(tr(name)),
                )
            })
            .child(elements)
            .child(mono(id, 11., t.dim).max_w_full().truncate());
        let mut content = col()
            .id(("generation-options", i))
            .flex_1()
            .min_h_0()
            .scroll_y(("generation-options", i))
            .gap_4()
            .child(stage);
        if page.template.is_some() {
            if let Some((p, _)) = &page.template {
                content = content.child(bold(
                    format!("Lv.{}　テンプレートの育成値を使用", p.level),
                    13.,
                    t.fg,
                ));
            }
        } else {
            content = content.child(self.level_track(page, &learn, cx));
            if !c.human {
                content = content.child(self.custom_section(page, c, cx));
            }
        }
        // Where and how many.
        let mut dest = row()
            .id("create_ui-dest")
            .role(Role::RadioGroup)
            .aria_label(tr("生成先"))
            .gap_1()
            .flex_none()
            .flex_wrap();
        for (index, a) in page.targets.iter().enumerate() {
            let selected = index == page.target;
            dest = dest.child(
                act(("generate-to", index), cx, move |e, _| {
                    if let Panel::Create(p) = &mut e.panel {
                        p.target = index;
                        p.first = 0;
                    }
                })
                .checked(Role::RadioButton, selected)
                .aria_label(tr(format!(
                    "生成先　{}　空き {} / {}",
                    place(a.location),
                    a.free.len(),
                    a.capacity
                )))
                .px_3()
                .h(px(28.))
                .border_1()
                .border_color(rgb(if selected { t.fg } else { t.line }))
                .bg(rgb(if selected { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(
                    place(a.location),
                    12.,
                    if selected { t.fg } else { t.dim },
                )),
            );
        }
        let start = match first_slot(&target.free, page.first) {
            Some(0) => "自動".to_string(),
            Some(slot) => format!("{slot} 番"),
            None => "—".to_string(),
        };
        let stepper = |k: usize,
                       title: &str,
                       value: String,
                       labels: [&'static str; 5],
                       cx: &mut Context<Self>| {
            let mut r = row()
                .gap_1()
                .flex_none()
                .child(txt(title.to_owned(), 12., t.dim))
                .child(gap())
                .child(bold(value.clone(), 13., t.fg).mr_2());
            for (j, label) in labels.into_iter().enumerate() {
                let title = title.to_owned();
                r = r.child(
                    t.button(
                        ("create-adjust", k * 5 + j),
                        label,
                        t.fg,
                        cx,
                        move |e, _| {
                            let Panel::Create(p) = &mut e.panel else {
                                return;
                            };
                            let step = if k == 0 { 30 } else { 10 };
                            let delta = [-step, -1, 1, step, 0][j];
                            if k == 0 {
                                p.first = if j == 4 {
                                    0
                                } else {
                                    p.first
                                        .saturating_add_signed(delta)
                                        .min(p.targets[p.target].free.len())
                                };
                            } else {
                                p.count = if j == 4 {
                                    30
                                } else {
                                    p.count.saturating_add_signed(delta).clamp(1, 30)
                                };
                            }
                        },
                    )
                    .aria_label(tr(format!("{title}　{label}　現在 {value}")))
                    .h(px(26.))
                    .min_w(px(32.)),
                );
            }
            r
        };
        content = content.child(
            col()
                .gap_2()
                .flex_none()
                .child(
                    row()
                        .flex_none()
                        .child(txt("生成先", 12., t.dim))
                        .child(gap())
                        .child(txt(
                            format!("空き {} / {}", target.free.len(), target.capacity),
                            12.,
                            t.dim,
                        )),
                )
                .child(dest)
                .child(stepper(
                    2,
                    "体数",
                    format!("{} 体", page.count),
                    ["−10", "−1", "+1", "+10", "30"],
                    cx,
                ))
                .child(stepper(
                    0,
                    "開始枠",
                    start,
                    ["−30", "−1", "+1", "+30", "自動"],
                    cx,
                ))
                .child(self.creation_ghosts(page, c)),
        );
        let custom = page
            .custom
            .as_ref()
            .filter(|k| page.template.is_none() && !c.human && k.species == c.id);
        let preview = if let Some((p, _)) = &page.template {
            p.generation_preview(game, self.mode)
        } else if let Some(k) = custom {
            customised(game, &c.id, page.level, k, self.mode).map(|(_, p)| p)
        } else {
            game.generation_preview(&c.id, c.npc.as_deref(), page.level, self.mode)
        };
        if preview.as_ref().is_ok_and(|p| game.has_parents(p)) {
            let id = c.id.clone();
            content = content.child(
                t.button(
                    "search-parents",
                    "配合の親候補",
                    t.fg,
                    cx,
                    move |e, cx| e.open_parents(id.clone(), cx),
                )
                .child(symbol(NEXT, 13., t.dim)),
            );
        }
        let mut problem = preview.as_ref().err().map(|e| e.to_string());
        if problem.is_none() {
            problem = page
                .request(self.data.as_ref().unwrap().player)
                .err()
                .map(|e| e.to_string());
        }
        if let Some(stock) = &candidate.stock {
            let label = match &stock.kind {
                Kind::Items { currency } => format!(
                    "取扱品　{} 件　/　{}",
                    stock.products.len(),
                    currency.as_deref().unwrap_or("金貨")
                ),
                Kind::Pals {
                    min_level,
                    max_level,
                } => format!(
                    "販売候補　{} 種　/　Lv.{min_level}〜{max_level}",
                    stock.products.len()
                ),
            };
            content = content.child(t.line()).child(bold(label, 13., t.fg));
            let query = fold(&self.filter.text);
            let mut merchandise = row().flex_wrap().gap_1().flex_none();
            for (j, item) in stock.products.iter().enumerate() {
                let term = fold(&format!("{} {}", item.name, item.id));
                let hit = query.split_whitespace().any(|w| term.contains(w));
                let name = item.name.clone();
                merchandise = merchandise.child(
                    act(("merchandise", j), cx, move |e, _| {
                        e.filter.clear();
                        e.filter.text = name.clone();
                        if let Panel::Create(p) = &mut e.panel {
                            p.search(&e.filter.text);
                        }
                    })
                    .aria_label(tr(format!("{}　扱う商人を探す", item.name)))
                    .gap_1()
                    .when_some(
                        page.goods
                            .get(&item.id)
                            .or_else(|| page.icons.get(&item.id))
                            .map(|pic| img(fitted(pic, 20.)).size(px(20.)))
                            .or_else(|| self.unknown_pic(20.)),
                        |d, pic| d.child(pic),
                    )
                    .px_2()
                    .py_1()
                    .bg(rgb(if hit { t.success_bg } else { t.soft }))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(txt(
                        item.name.clone(),
                        12.,
                        if hit { t.success } else { t.fg },
                    )),
                );
            }
            content = content.child(merchandise).child(t.help(
                "shop-hint",
                "販売候補と在庫",
                "商品名で他の商人も検索できます。実際の在庫はゲーム内の抽選で変わります。",
                cx,
            ));
        }
        if let Ok(p) = &preview
            && custom.is_none()
        {
            // Names and glyphs only; each card is on hover.
            content = content.child(
                col()
                    .gap_2()
                    .flex_none()
                    // Moves, then passives: the order of the pal's detail.
                    .child(txt("装備技", 12., t.dim))
                    .child(self.skill_list(&p.stats.equipped, false))
                    .child(txt("パッシブ", 12., t.dim))
                    .child(self.skill_list(&p.stats.passives, true)),
            );
        }
        content = content.child(t.help(
            "create-hint",
            "初期値と進行記録",
            if c.human {"選んだ人物のレベルと生成先、体数を指定します。会話やクエストは進みません。"}else if page.template.is_some(){"希少フラグ・スキン・名前・所有履歴は継承しません。経験値はレベル下限です。初期HPは推定値です。捕獲数・会話・クエスト進行は変わりません。"}else if custom.is_some(){"指定した個体値・性別・パッシブ・装備技で生成します。体数分すべて同じ値です。入手経路を確認できない組み合わせは生成できません。初期HPは推定値です。捕獲数・会話・クエスト進行は変わりません。"}else{"性別と個体値を抽選します。「指定」で生成前に決められます。初期HPは推定値です。習得技はレベルの目盛りに並び、マウスを重ねると内容を表示します。捕獲数・会話・クエスト進行は変わりません。"},
            cx,
        ));
        let level = page.template.as_ref().map_or(page.level, |(p, _)| p.level);
        let summary = format!(
            "{}　Lv.{level}　{}に {} 体",
            c.name,
            place(target.location),
            page.count
        );
        pane = pane
            .child(content)
            .child(t.line())
            .child(txt(summary, 12., t.dim).truncate());
        if let Some(reason) = problem {
            pane.child(note(reason, t.gold).flex_none())
        } else {
            let label = format!("{} 体を生成", page.count);
            pane.child(
                act("apply-create", cx, |e, cx| e.generate_pal(cx))
                    .aria_label(tr(format!("検査して{label}")))
                    .w_full()
                    .h(px(36.))
                    .gap_2()
                    .bg(rgb(t.fg))
                    .hover(move |d| d.bg(rgb(t.primary_hover)))
                    .child(bold(label, 14., t.surface)),
            )
        }
    }
}

/// The selector counts vacant slots, not physical slots.
fn first_slot(free: &[u32], choice: usize) -> Option<u32> {
    match choice {
        0 => Some(0),
        n => free.get(n - 1).copied(),
    }
}

#[cfg(test)]
mod slot_tests {
    use super::first_slot;
    #[test]
    fn creation_start_uses_one_based_vacancies() {
        let free = [1, 3, 5];
        assert_eq!(
            [0, 1, 2, 3, 4].map(|n| first_slot(&free, n)),
            [Some(0), Some(1), Some(3), Some(5), None]
        );
    }
}

#[cfg(test)]
mod eligibility_tests {
    #[test]
    fn candidates_can_have_a_middle_level_only() {
        assert!(super::any_level(80, |lv| lv == 45));
        assert!(!super::any_level(44, |lv| lv == 45));
        assert!(super::any_level(1, |lv| lv == 1));
    }
}
