//! The player's own page in プレイヤー・世界: who they are, their status
//! points and skills, what they carry and wear, drawn as the game draws
//! them: bars with steps for the points, item tiles with their icons,
//! counts and wear for the weapons, armour, bag, food pouch and key items.
//! It replaces the plain lists of the same fields; 一覧 still shows those.
//! A tile or a row picks its field for the panel on the right, which edits
//! it as before and now also offers the slot's count and wear; every
//! change waits in 変更予定 for 検査して反映. Tiles move by drag and drop,
//! or by 入れ替え and then a click or Enter on the other tile; key items
//! list everything the game has, carried or not, and add one with a click.
use super::*;
use pal_edit::save::atlas::Atlas;
use pal_edit::save::{RESERVED_NOTE, WITHDRAW_NOTE};
use std::collections::HashSet;

/// The tab, which gathers the sections below.
pub(super) const TAB: &str = "プレイヤー";
pub(super) const SECTIONS: [&str; 6] = [
    "プレイヤー",
    "能力値",
    "スキル",
    "装備",
    "持ち物",
    "大事なもの",
];
/// The containers in the order the page shows them, with their headings.
const BAGS: [(&str, &str); 5] = [
    ("loadout", "武器"),
    ("gear", "防具・アクセサリー・グライダー"),
    ("bag", "バッグ"),
    ("food", "エサぶくろ"),
    ("key", "大事なもの"),
];
/// Items to a row of the bag, as the game's inventory lays them out
/// (WBP_InventoryEquipment and the widgets it holds): the list is 549 px
/// wide, its wrap box 8 px in from each side, each slot 76 px with 12 px
/// between them (WBP_PalItemListBlock's ChildrenPadding), so six fit.
const BAG_COLUMNS: usize = 6;
/// The game's slot and the gap between two, in its own pixels.
const BAG_SLOT: f32 = 76.;
const BAG_GAP: f32 = 12.;
/// The tile size on the player page: the bag and the equipment share it,
/// as in the game, so a drag between them lands on a slot of one size.
const SLOT: f32 = 52.;
/// The weapon slots as WBP_InventoryEquipment stacks them, row by row:
/// the first four down the left, the two unlocked later beside the first
/// two.
const WEAPON_ROWS: [&[usize]; 4] = [&[0, 4], &[1, 5], &[2], &[3]];
/// The accessories' 2 by 2 grid, row by row (slots 1 and 3 on top).
const ACCESSORY_ROWS: [[(usize, &str); 2]; 2] = [
    [(2, "アクセサリー 1"), (6, "アクセサリー 3")],
    [(3, "アクセサリー 2"), (7, "アクセサリー 4")],
];
/// The column the game puts right of the character, top to bottom.
const ARMOUR_COLUMN: [(usize, &str); 5] = [
    (0, "頭"),
    (1, "体"),
    (4, "盾"),
    (5, "グライダー"),
    (8, "スフィアモジュール"),
];
/// The status points the unused points pay for.
const SPENT: &str = "player/GotStatusPointList/";
const UNUSED: &str = "player/UnusedStatusPoint";
const LEVEL: &str = "player/Level";
/// The drags staged so far, as `bag/n>bag/m` pairs.
pub(super) const SWAP: &str = "inventory/swap";
/// A container and a slot number.
pub(super) type At = (String, usize);

/// One slot of a container: its item (or a read-only view) and, when the
/// item has them, its count and wear.
#[derive(Clone, Copy)]
struct Slot {
    index: usize,
    item: usize,
    count: Option<usize>,
    wear: Option<usize>,
}

/// What a tile may take in a drag: each slot's item list (none when it is
/// read-only or edited by hand), what it shows now, and the lists of each
/// container's empty slots, which take any class of item.
pub(super) struct Accept {
    slots: HashMap<At, (Option<Choices>, String)>,
    spare: HashMap<String, Vec<Choices>>,
    /// Places now holding a quest reward: read-only, but it may move
    /// within its own container.
    pinned: std::collections::HashSet<At>,
    withdraw: HashSet<At>,
    reserved: HashSet<At>,
    edited: HashSet<At>,
}

/// A slot's item list: ids and names.
type Choices = Arc<Vec<(String, String)>>;

impl Accept {
    fn holds(&self, at: &At, id: &str) -> bool {
        if matches!(id, "-" | "") {
            return true;
        }
        let Some((Some(list), _)) = self.slots.get(at) else {
            return false;
        };
        list.iter().any(|(v, _)| v == id)
            || at.0 != "gear"
                && self
                    .spare
                    .get(&at.0)
                    .is_some_and(|l| l.iter().any(|l| l.iter().any(|(v, _)| v == id)))
    }
    fn rejection(&self, from: &At, to: &At) -> Option<&'static str> {
        let (Some((_, a)), Some((_, b))) = (self.slots.get(from), self.slots.get(to)) else {
            return Some("使用できない枠です");
        };
        if self.edited.contains(from) || self.edited.contains(to) {
            return Some("個別の変更予定がある枠です。先に反映するか変更を戻してください");
        }
        if !self.movable(from) || !self.movable(to) {
            return Some("読み取り専用の枠です");
        }
        if from == to || (matches!(a.as_str(), "-" | "") && matches!(b.as_str(), "-" | "")) {
            return Some("別の枠を選んでください。空き枠同士は入れ替えられません");
        }
        if from.0 != to.0 && (self.pinned.contains(from) || self.pinned.contains(to)) {
            return Some("報酬の品は同じ入れ物の中でのみ移動できます");
        }
        // The reward follows the content. The bag's acceptance rules stay
        // with the physical slot even after the reward has left it.
        let fits = |at: &At, id: &str, origin: &At| {
            if self.withdraw.contains(at) {
                matches!(id, "-" | "")
            } else {
                self.pinned.contains(origin)
                    || self.holds(at, id)
                    || (at.0 == "bag" && at.0 == origin.0 && self.reserved.contains(at))
            }
        };
        (!fits(to, a, from) || !fits(from, b, to)).then_some("品の種類が枠に合いません")
    }
    /// Whether the content at `at` may be picked up.
    fn movable(&self, at: &At) -> bool {
        self.withdraw.contains(at)
            || self.reserved.contains(at)
            || self.slots.get(at).is_some_and(|(list, _)| list.is_some())
    }
}

/// An item tile picked up.
pub(super) struct ItemDrag {
    from: At,
    accept: Arc<Accept>,
    name: String,
    picture: Option<Arc<RenderImage>>,
    theme: Palette,
}

struct ItemPreview {
    name: String,
    picture: Option<Arc<RenderImage>>,
    origin: Point<Pixels>,
    theme: Palette,
}

impl Render for ItemPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .pl(self.origin.x + px(10.))
            .pt(self.origin.y + px(8.))
            .child(glass::still(
                t,
                None,
                row()
                    .font(sans())
                    .gap_2()
                    .px_2()
                    .py_1()
                    .max_w(px(240.))
                    .when_some(self.picture.clone(), |d, pic| {
                        d.child(
                            img(fitted(&pic, 28.))
                                .size(px(28.))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(bold(self.name.clone(), 13., t.fg).truncate()),
            ))
    }
}

impl Console {
    pub(super) fn player_on(&self) -> bool {
        !self.picking && !self.view.list && self.tabs[self.tab].0 == TAB
    }
    fn at(&self, key: &str) -> Option<usize> {
        self.player_keys.get(key).copied()
    }
    /// A container's slots in number order. A slot that cannot be used
    /// (an accessory slot not unlocked) has no field and leaves a gap, and
    /// the slots after it still show.
    fn slots(&self, bag: &str) -> Vec<Slot> {
        let prefix = format!("inventory/{bag}/");
        let numbers = self
            .player_keys
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix)?.split('/').next()?.parse().ok())
            .collect::<std::collections::BTreeSet<usize>>();
        numbers
            .into_iter()
            .filter_map(|n| self.slot_at(bag, n))
            .collect()
    }
    pub(super) fn needs_item(&self, i: usize) -> bool {
        let key = &self.fields[i].key;
        key.starts_with("inventory/")
            && key
                .strip_suffix("/count")
                .and_then(|base| self.at(&format!("{base}/item")))
                .is_some_and(|item| self.value(item) == "-")
    }
    fn slot_at(&self, bag: &str, n: usize) -> Option<Slot> {
        let base = format!("inventory/{bag}/{n}");
        Some(Slot {
            index: n,
            item: self
                .at(&format!("{base}/item"))
                .or_else(|| self.at(&format!("{base}/view")))?,
            count: self.at(&format!("{base}/count")),
            wear: self.at(&format!("{base}/wear")),
        })
    }
    fn edited(&self, s: Slot) -> bool {
        [Some(s.item), s.count, s.wear]
            .into_iter()
            .flatten()
            .any(|i| self.changed(i))
    }
    /// Where each slot's content comes from after the drags staged so far.
    fn moved(&self) -> HashMap<At, At> {
        self.at(SWAP)
            .map(|i| Self::moves(self.value(i)))
            .unwrap_or_default()
    }

    fn moves(value: &str) -> HashMap<At, At> {
        let mut map: HashMap<At, At> = HashMap::new();
        let at = |s: &str| -> Option<At> {
            let (bag, n) = s.split_once('/')?;
            Some((bag.to_owned(), n.parse().ok()?))
        };
        for token in value.split_whitespace() {
            let Some((a, b)) = token
                .split_once('>')
                .and_then(|(a, b)| Some((at(a)?, at(b)?)))
            else {
                continue;
            };
            let from_a = map.get(&a).cloned().unwrap_or_else(|| a.clone());
            let from_b = map.get(&b).cloned().unwrap_or_else(|| b.clone());
            map.insert(a, from_b);
            map.insert(b, from_a);
        }
        map.retain(|to, from| to != from);
        map
    }
    /// The slot whose content shows at `at` now.
    fn content(&self, moved: &HashMap<At, At>, at: &At, here: Slot) -> Slot {
        moved
            .get(at)
            .and_then(|(bag, n)| self.slot_at(bag, *n))
            .unwrap_or(here)
    }
    fn shown_id(&self, s: Slot) -> String {
        item_id(&self.fields[s.item], self.value(s.item))
    }
    fn accept(&self) -> Arc<Accept> {
        if let Some(cached) = self.acceptance.borrow().as_ref() {
            return cached.clone();
        }
        let moved = self.moved();
        let mut slots = HashMap::new();
        let mut spare: HashMap<String, Vec<Choices>> = HashMap::new();
        let mut pinned = std::collections::HashSet::new();
        let mut withdraw = HashSet::new();
        let mut reserved = HashSet::new();
        let mut edited = HashSet::new();
        for (bag, _) in BAGS {
            for s in self.slots(bag) {
                let at = (bag.to_owned(), s.index);
                if self.edited(s) {
                    edited.insert(at.clone());
                }
                if self.fields[s.item].key.ends_with("/view")
                    && self.fields[s.item].detail.starts_with(RESERVED_NOTE)
                {
                    reserved.insert(at.clone());
                }
                let list = match &self.fields[s.item].control {
                    Control::Choice(list) if !self.edited(s) => Some(list.clone()),
                    _ => None,
                };
                if let Some(list) = &list
                    && !moved.contains_key(&at)
                    && matches!(self.value(s.item), "-" | "")
                    && !spare
                        .get(bag)
                        .is_some_and(|v| v.iter().any(|l| Arc::ptr_eq(l, list)))
                {
                    spare.entry(bag.to_owned()).or_default().push(list.clone());
                }
                if self.fields[s.item].detail.starts_with(WITHDRAW_NOTE) {
                    withdraw.insert(at.clone());
                }
                let content = self.content(&moved, &at, s);
                let f = &self.fields[content.item];
                if f.key.ends_with("/view") && f.detail.starts_with(RESERVED_NOTE) {
                    pinned.insert(at.clone());
                }
                let shown = self.shown_id(content);
                slots.insert(at, (list, shown));
            }
        }
        let accept = Arc::new(Accept {
            slots,
            spare,
            pinned,
            withdraw,
            reserved,
            edited,
        });
        *self.acceptance.borrow_mut() = Some(accept.clone());
        accept
    }
    /// The unused status points once the staged level and points apply:
    /// the editor stages only the points, and the save works this out.
    fn unused_points(&self) -> Option<i64> {
        let u = self.at(UNUSED)?;
        if self.changed(u) {
            return Some(self.number(u));
        }
        let mut left = self.number(u);
        if let Some(l) = self.at(LEVEL) {
            left += self.number(l) - self.fields[l].value.parse::<i64>().unwrap_or_default();
        }
        for &i in self.player_keys.values() {
            let f = &self.fields[i];
            if f.section == "能力値" && f.key.starts_with(SPENT) {
                left -= self.number(i) - f.value.parse::<i64>().unwrap_or_default();
            }
        }
        Some(left)
    }
    fn number(&self, i: usize) -> i64 {
        self.value(i).parse().unwrap_or_default()
    }
    /// The other half of a status's points: the extra points for the
    /// normal ones and the other way round.
    fn point_partner(&self, i: usize) -> Option<usize> {
        let key = &self.fields[i].key;
        let partner = match key.strip_prefix(SPENT) {
            Some(name) => format!("player/GotExStatusPointList/{name}"),
            None => format!(
                "{SPENT}{}",
                key.strip_prefix("player/GotExStatusPointList/")?
            ),
        };
        self.at(&partner)
    }
    /// The highest value field `i` may take now. Outside Extended mode a
    /// status's normal and extra points share one limit (50).
    pub(super) fn point_cap(&self, i: usize, cheat: bool) -> Option<i64> {
        let (_, max) = bounds(&self.fields[i])?;
        if cheat || self.fields[i].section != "能力値" {
            return Some(max);
        }
        let partner = self.point_partner(i).map(|j| self.number(j));
        let unused = if self.fields[i].key.starts_with(SPENT) {
            self.unused_points()
        } else {
            None
        };
        Some(status_cap(max, self.number(i), partner, unused))
    }

    pub(super) fn changed(&self, i: usize) -> bool {
        let field = &self.fields[i];
        self.changes.contains_key(&field.key) || self.value(i) != field.value
    }
    /// The slot whose item, count or wear field `i` is.
    pub(super) fn moved_slot(&self, i: usize) -> bool {
        self.swapped(i).is_some()
    }

    fn swapped(&self, i: usize) -> Option<Slot> {
        let slot = self.slot_of(i)?;
        let bag = self.fields[i].key.split('/').nth(1)?;
        let (src, n) = self.moved().remove(&(bag.to_owned(), slot.index))?;
        self.slot_at(&src, n)
    }

    fn slot_of(&self, i: usize) -> Option<Slot> {
        let key = self.fields[i].key.strip_prefix("inventory/")?;
        let mut parts = key.split('/');
        let (bag, n) = (parts.next()?, parts.next()?);
        if !BAGS.iter().any(|(b, _)| *b == bag) {
            return None;
        }
        self.slot_at(bag, n.parse().ok()?)
    }
}

/// The item a slot field holds: its value, or for a read-only view the ID
/// its note ends with.
pub(super) fn swap_label(value: &str) -> String {
    let name = |token: &str| {
        let (key, index) = token.split_once('/')?;
        let (_, title) = BAGS.iter().find(|(bag, _)| *bag == key)?;
        Some(format!(
            "{title} {:02}",
            index.parse::<usize>().ok()?.checked_add(1)?
        ))
    };
    value
        .split_whitespace()
        .filter_map(|op| {
            let (a, b) = op.split_once('>')?;
            Some(format!("{} ⇄ {}", name(a)?, name(b)?))
        })
        .collect::<Vec<_>>()
        .join("、")
}

fn next_swap(value: &str, from: &At, to: &At) -> String {
    let a = format!("{}/{}", from.0, from.1);
    let b = format!("{}/{}", to.0, to.1);
    let mut ops: Vec<_> = value.split_whitespace().collect();
    let adds = format!("{a}>{b}");
    let touches = ops
        .iter()
        .rposition(|op| op.split('>').any(|v| v == a || v == b));
    if let Some(i) = touches
        && (ops[i] == adds || ops[i] == format!("{b}>{a}"))
    {
        ops.remove(i);
    } else {
        ops.push(&adds);
    }
    let plan = ops.join(" ");
    if Console::moves(&plan).is_empty() {
        String::new()
    } else {
        plan
    }
}

pub(super) fn item_id(f: &Setting, value: &str) -> String {
    if f.key.ends_with("/view") {
        f.detail.rsplit('　').next().unwrap_or_default().to_owned()
    } else {
        value.to_owned()
    }
}
/// The pal a skill-unlock item teaches to ride or use, whose face the tile
/// shows over the item's glove.
pub(super) fn taught(item: &str) -> Option<&str> {
    item.strip_prefix("SkillUnlock_")
}

/// The range a number field allows.
fn bounds(f: &Setting) -> Option<(i64, i64)> {
    match f.control {
        Control::Number { min, max, .. } => Some((min, max)),
        _ => None,
    }
}

pub(super) fn slot_bounds(
    field: &Setting,
    changes: &Values,
    limits: &pal_edit::save::ItemLimits,
) -> Option<(i64, i64)> {
    let (min, max) = bounds(field)?;
    Some((
        min,
        field.pending_limit(changes, limits, &[]).unwrap_or(max),
    ))
}

impl Editor {
    /// Picks field `i` for the panel on the right.
    pub(super) fn pick_field(&mut self, i: usize) {
        if matches!(&self.panel,Panel::Settings(c) if c.picking) {
            self.stop_setting_input();
        }
        if self.filter.naming {
            self.stage_input();
            if self.filter.naming {
                return;
            }
        }
        if let Panel::Settings(c) = &mut self.panel {
            c.active = Some(i);
            c.picking = false;
        }
    }

    /// Steps number field `i` by `by`. A status point bought takes from the
    /// unused points as in the game; only the point is staged, and the save
    /// works out the unused points from the level and the points.
    fn step_field(&mut self, i: usize, by: i64) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let (Some((min, _)), Some(max)) = (
            bounds(&c.fields[i]),
            c.point_cap(i, self.mode == Mode::Cheat),
        ) else {
            return;
        };
        let now = c.number(i);
        // One step at a time, also out of a value past the limit (a
        // modded save): a step down never jumps to the limit.
        let next = now.saturating_add(by);
        if by > 0 && next > max {
            if max < bounds(&c.fields[i]).map_or(0, |b| b.1) {
                return self.warn(format!(
                    "{} の通常分と追加分は合計{}までです",
                    c.fields[i].name,
                    point_limit()
                ));
            }
            return;
        }
        if by < 0 && next < min {
            return;
        }
        if next == now {
            return;
        }
        // Only a point bought takes from the unused points; giving one
        // back is always allowed, also while they are short.
        let spent = c.fields[i].key.starts_with(SPENT) && c.fields[i].section == "能力値";
        if spent
            && next > now
            && self.mode == Mode::Normal
            && c.unused_points().is_some_and(|left| left < next - now)
        {
            return self.warn("未使用ポイントが足りません".into());
        }
        self.setting_value(i, next.to_string());
    }

    /// Stages one more trade of two tiles' contents.
    fn swap_items(&mut self, from: At, to: At) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let Some(i) = c.at(SWAP) else {
            return self.warn("このワールドでは持ち物を入れ替えられません".into());
        };
        if let Some(reason) = c.accept().rejection(&from, &to) {
            return self.warn(reason.into());
        }
        c.swap_from = None;
        let next = next_swap(c.value(i), &from, &to);
        let cleared = next.is_empty();
        self.setting_value(i, next);
        if !self.warning {
            self.notice = if cleared {
                "入れ替えを元に戻しました"
            } else {
                "入れ替えを変更予定に入れました。「検査して反映」で書き込みます"
            }
            .into();
        }
    }

    /// Takes back the last trade, or every one.
    fn undo_swap(&mut self, all: bool) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let Some(i) = c.at(SWAP) else { return };
        let next = if all {
            String::new()
        } else {
            c.value(i)
                .rsplit_once(' ')
                .map(|(before, _)| before.to_owned())
                .unwrap_or_default()
        };
        self.setting_value(i, next);
    }

    /// A tile clicked or entered: the second tile of a pending 入れ替え;
    /// for a moved tile the first of one more trade (so the keyboard
    /// trades what a drag can), or the trades staged when it cannot move;
    /// else the slot itself.
    fn tile_pressed(&mut self, at: At, field: usize, moved: bool, movable: bool) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        if let Some(from) = c.swap_from.clone() {
            if from == at {
                if let Panel::Settings(c) = &mut self.panel {
                    c.swap_from = None;
                }
                return;
            }
            return self.swap_items(from, at);
        }
        self.pick_field(field);
        if moved
            && movable
            && !self.filter.naming
            && let Panel::Settings(c) = &mut self.panel
        {
            c.swap_from = Some(at);
        }
    }

    fn add_key_item(&mut self, id: String, cx: &mut Context<Self>) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let moved = c.moved();
        let target = c.slots("key").into_iter().find(|s| {
            !moved.contains_key(&("key".to_owned(), s.index))
                && !c.changed(s.item)
                && matches!(c.value(s.item), "-" | "")
                && matches!(&c.fields[s.item].control,
                    Control::Choice(list) if list.iter().any(|(v, _)| *v == id))
        });
        let Some(s) = target else {
            return self.warn("大事なものの空き枠がありません".into());
        };
        self.want_item_icon(id.clone(), cx);
        self.setting_value(s.item, id);
    }

    /// Loads the icon of item `id`, newly chosen for a slot, if it is not
    /// shown yet.
    pub(super) fn want_item_icon(&mut self, id: String, cx: &mut Context<Self>) {
        let (Panel::Settings(c), Some(g)) = (&self.panel, self.game.clone()) else {
            return;
        };
        if id == "-" || c.items.contains_key(&id) {
            return;
        }
        let task = cx.background_spawn(async move {
            let mut out = Atlas::item_icons(&g, std::iter::once(id.as_str()))
                .unwrap_or_default()
                .into_iter()
                .collect::<Vec<_>>();
            if let Some(pal) = taught(&id)
                && let Ok(face) = g.assets.portrait(pal, None)
            {
                out.push((format!("pal:{pal}"), face));
            }
            out
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            if found.is_empty() {
                return;
            }
            settle(&this, cx, move |e, cx| {
                if let Panel::Settings(c) = &mut e.panel {
                    for (key, pic) in found {
                        c.items.insert(key, image_source(pic));
                    }
                    cx.notify();
                }
            })
            .await;
        })
        .detach();
    }

    /// The page itself.
    pub(super) fn player_page(&self, c: &Console, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        // The page's parts, each a child of the scrolled column so the
        // jumps at the top can scroll to it.
        let mut page: Vec<AnyElement> = vec![];
        // Who, as the game's menu heads the player: the level in its
        // experience ring, the name, and the gauges beside it.
        page.push(self.status_head(c, cx).into_any_element());
        // Status points and what they buy, beside the equipment.
        let mut points = col().w(px(320.)).flex_none().gap_1();
        let unused = c.at(UNUSED);
        points = points.child(
            row()
                .gap_2()
                .h(px(26.))
                .child(bold("能力値", 15., t.fg))
                .child(gap())
                .when_some(unused, |d, u| {
                    let left = c.unused_points().unwrap_or_default();
                    let ink = if left < 0 {
                        t.gold
                    } else if left != c.fields[u].value.parse::<i64>().unwrap_or_default() {
                        t.blue
                    } else {
                        t.fg
                    };
                    d.child(
                        act("unused-points", cx, move |e, _| e.pick_field(u))
                            .aria_label(tr(format!("未使用ポイント　{left}")))
                            .gap_1()
                            .px_2()
                            .h(px(26.))
                            .rounded(px(13.))
                            .bg(rgb(t.soft))
                            .child(txt("未使用", 12., t.dim))
                            .child(mono(left.to_string(), 13., ink)),
                    )
                }),
        );
        for f in c
            .fields
            .iter()
            .filter(|f| f.section == "能力値" && f.key != UNUSED)
        {
            if let Some(i) = c.at(&f.key) {
                points = points.child(self.point_row(c, i, point_icon(&f.name), cx));
            }
        }
        let accept = c.accept();
        let moved = c.moved();
        let weight = self.weight_sum(c, &moved);
        let over = weight.as_ref().is_some_and(|w| w.over);
        // The game's inventory screen: the bag on the left, the equipment
        // around where the character stands on its right.
        page.push(
            row()
                .flex_wrap()
                .items_start()
                .gap_6()
                .child(
                    col()
                        .gap_2()
                        .child(self.container(
                            c,
                            "bag",
                            "バッグ",
                            SLOT,
                            &accept,
                            &moved,
                            over.then(|| {
                                // Seen without scrolling down to the bar.
                                row()
                                    .gap_1()
                                    .items_center()
                                    .child(Icon::Warning.view(14., t.gold))
                                    .child(txt("重量超過（参考値）", 12., t.gold))
                                    .into_any_element()
                            }),
                            cx,
                        ))
                        .child(self.weight_bar(c, weight.as_ref(), cx)),
                )
                .child(self.equipment(c, &accept, &moved, cx))
                .into_any_element(),
        );
        // The status points beside the skills they share a screen with.
        // In the order of the game's statue screen (EPalRelicType, which
        // its rank table and icons follow).
        let mut skills = c
            .fields
            .iter()
            .filter(|f| f.section == "スキル")
            .filter_map(|f| c.at(&f.key))
            .collect::<Vec<_>>();
        skills.sort_by_key(|&i| {
            pal_edit::save::relic_skill(&c.fields[i].name).map_or(usize::MAX, |(kind, _)| kind)
        });
        let mut growth = row().flex_wrap().items_start().gap_6().child(points);
        if !skills.is_empty() {
            let mut list = col().w(px(320.)).flex_none().gap_1();
            list = list.child(row().h(px(26.)).child(bold("スキル", 15., t.fg)));
            for i in skills {
                let icon = pal_edit::save::relic_skill(&c.fields[i].name)
                    .and_then(|(kind, _)| icons::RELIC_ICONS.get(kind).copied());
                list = list.child(self.point_row(c, i, icon, cx));
            }
            growth = growth.child(list);
        }
        page.push(growth.into_any_element());
        page.push(self.key_items(c, &accept, &moved, cx).into_any_element());
        // The staged trades float over the bottom of the page, so tiles
        // never move under the pointer when one is dropped; the page keeps
        // room for the bar at its end.
        let bar = c
            .at(SWAP)
            .filter(|&i| !c.value(i).is_empty() || c.swap_from.is_some())
            .map(|i| self.swap_bar(c, i, cx));
        // Jumps to the page's parts, which the bag makes long.
        let mut jumps = row().gap_1().flex_none().pb_2();
        for (n, (ix, name)) in [
            (1, "持ち物・装備"),
            (2, "能力値・スキル"),
            (3, "大事なもの"),
        ]
        .into_iter()
        .enumerate()
        {
            jumps = jumps.child(
                act(("player-jump", n), cx, move |e, _| {
                    e.bag_scroll.scroll_to_top_of_item(ix)
                })
                .hint(t, format!("{name}へ移動"))
                .px_2()
                .h(px(26.))
                .border_1()
                .border_color(rgb(t.border))
                .rounded(px(13.))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(txt(name, 12., t.fg)),
            );
        }
        col()
            .id("player-page-frame")
            .relative()
            .flex_1()
            .min_h_0()
            .child(jumps)
            .child(
                col()
                    .id("player-page")
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .follow(&self.bag_scroll)
                    .overflow_y_scroll()
                    .on_drag_move(cx.listener(Self::scroll_bag))
                    .children(page)
                    .child(div().flex_none().h(px(64.))),
            )
            .when_some(bar, |d, bar| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right(px(keys_ui::GUTTER))
                        .bottom(px(8.))
                        .occlude()
                        .child(bar.shadow(vec![gpui::BoxShadow {
                            color: gpui::hsla(0., 0., 0., 0.35),
                            offset: point(px(0.), px(4.)),
                            blur_radius: px(16.),
                            spread_radius: px(0.),
                            inset: false,
                        }])),
                )
            })
    }

    /// While an item is dragged near the page's top or bottom edge, the
    /// page scrolls, so the bag and the equipment reach each other.
    fn scroll_bag(&mut self, ev: &DragMoveEvent<ItemDrag>, _: &mut Window, cx: &mut Context<Self>) {
        let cursor = ev.event.position;
        if !ev.bounds.contains(&cursor) {
            return;
        }
        let top = cursor.y - ev.bounds.top();
        let bottom = ev.bounds.bottom() - cursor.y;
        let edge = px(48.);
        let delta = if top < edge {
            (edge - top) * 0.4
        } else if bottom < edge {
            (bottom - edge) * 0.4
        } else {
            return;
        };
        let scroll = &self.bag_scroll;
        let mut offset = scroll.offset();
        offset.y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
        cx.notify();
    }

    /// Blue once changed, as elsewhere in 変更予定.
    fn ink(&self, c: &Console, i: usize) -> u32 {
        if c.changed(i) {
            self.colors.blue
        } else {
            self.colors.fg
        }
    }

    /// The head of the page as the game's menu draws the player: the level
    /// inside the experience ring (WBP_Menu_PlayerEXP), then the name with
    /// the arena rank, and under it the gauges of WBP_PlayerStatusGauge
    /// (HP, shield, hunger) and the experience so far.
    fn status_head(&self, c: &Console, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut head = row().gap_4().items_center();
        if let Some(l) = c.at(LEVEL) {
            let level = c.number(l);
            let exp = c
                .at("player/Exp")
                .and_then(|i| c.value(i).parse::<i64>().ok());
            let table = self.game.as_ref().map(|g| g.player_xp()).unwrap_or(&[]);
            let top = pal_edit::assets::baseline_int("CharacterMaxLevel");
            let progress = exp_progress(level, exp, table, top);
            let ink = self.ink(c, l);
            let picked = c.active == Some(l);
            let staged = c.changed(l) || c.at("player/Exp").is_some_and(|i| c.changed(i));
            let (share, full, label) = match progress {
                ExpProgress::AtCap => (1., true, format!("レベル {level}　最高レベル")),
                ExpProgress::InLevel { earned, required } => (
                    earned as f32 / required as f32,
                    false,
                    format!(
                        "レベル {level}　次のレベルまでの進捗 {}%　残り経験値 {}",
                        earned * 100 / required,
                        grouped((required - earned) as usize)
                    ),
                ),
                ExpProgress::Unknown => (0., false, format!("レベル {level}　経験値の進捗は不明")),
            };
            head = head.child(
                act("player-level", cx, move |e, _| e.pick_field(l))
                    .hint(
                        t,
                        if staged {
                            format!("{label}　変更予定")
                        } else {
                            label
                        },
                    )
                    .when(staged, |d| d.child(change_dot(t).top(px(6.)).right(px(6.))))
                    .aria_selected(picked)
                    .relative()
                    .size(px(76.))
                    .rounded_full()
                    .flex_col()
                    .items_center()
                    .when(picked, |d| d.bg(rgb(t.soft)))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(exp_ring(share, full, t.line, ink))
                    .child(mono("Lv", 12., t.dim))
                    .child(bold(level.to_string(), 24., ink)),
            );
        }
        let mut top = row().gap_2().items_center();
        if let Some(i) = c.at("player/NickName") {
            top = top.child(
                act("player-name", cx, move |e, _| e.pick_field(i))
                    .aria_label(tr(if c.changed(i) {
                        format!("プレイヤー名　{}　変更予定", c.value(i))
                    } else {
                        format!("プレイヤー名　{}", c.value(i))
                    }))
                    .relative()
                    .when(c.changed(i), |d| d.child(change_dot(t)))
                    .px_2()
                    .h(px(34.))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(bold(c.value(i).to_owned(), 20., self.ink(c, i))),
            );
        }
        if let Some(i) = c.at("player/ArenaRankPoint") {
            let face = self.arena_emblem(c.value(i));
            let rank = self.arena_rank(c.value(i));
            top = top.child(self.gauge(c, i, None, face, None, None, rank, cx));
        }
        let mut gauges = row().flex_wrap().gap_2().items_center();
        for (key, icon) in [
            ("player/Hp", Icon::GaugeHp),
            ("player/ShieldHP", Icon::StatDefense),
            ("player/FullStomach", Icon::StatFood),
            ("player/Exp", Icon::ArrowUp),
        ] {
            let Some(i) = c.at(key) else { continue };
            let bar = (key == "player/FullStomach")
                .then(|| bounds(&c.fields[i]))
                .flatten()
                .filter(|(lo, hi)| hi > lo)
                .map(|(lo, hi)| ((c.number(i) - lo) as f32 / (hi - lo) as f32).clamp(0., 1.));
            // HP and the shield are kept in thousandths; the game shows
            // whole points.
            let shown = match key {
                "player/Hp" | "player/ShieldHP" => {
                    Some(grouped((c.number(i).max(0) / 1000) as usize))
                }
                "player/Exp" => Some(grouped(c.number(i).max(0) as usize)),
                _ => None,
            };
            gauges = gauges.child(self.gauge(c, i, Some(icon), None, bar, shown, None, cx));
        }
        head.child(col().gap_1().min_w_0().child(top).child(gauges))
    }

    /// One gauge of the head: its symbol (or the game's emblem), its
    /// value as the game shows it (`shown`, else the field's), and for a
    /// value with a limit a bar to it. The tip and the screen reader say
    /// the value as shown; the panel edits the saved one.
    #[allow(clippy::too_many_arguments)]
    fn gauge(
        &self,
        c: &Console,
        i: usize,
        icon: Option<Icon>,
        face: Option<Arc<RenderImage>>,
        bar: Option<f32>,
        shown: Option<String>,
        more: Option<String>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let f = &c.fields[i];
        let picked = c.active == Some(i);
        let ink = self.ink(c, i);
        // The tip and the screen reader say what the chip shows.
        let face_value = shown.clone().unwrap_or_else(|| c.value(i).to_owned());
        let said = match bar {
            Some(_) => format!(
                "{}　{face_value} / {}",
                f.name,
                bounds(f).map_or(0, |(_, max)| max)
            ),
            None => format!("{}　{face_value}", f.name),
        };
        let said = match more {
            Some(more) => format!("{said}　{more}"),
            None => said,
        };
        let staged = c.changed(i);
        let said = if staged {
            format!("{said}　変更予定")
        } else {
            said
        };
        let chip = act(("player-gauge", i), cx, move |e, _| e.pick_field(i))
            .hint(t, said)
            .relative()
            .when(staged, |d| d.child(change_dot(t)))
            .aria_selected(picked)
            .gap_2()
            .px_3()
            .h(px(32.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(if picked { t.fg } else { t.line }))
            .bg(rgb(t.surface))
            .hover(move |d| d.bg(rgb(t.hover)))
            .when_some(icon, |d, icon| d.child(icon.view(16., t.fg)))
            .when_some(face, |d, face| d.child(img(face).size(px(24.)).flex_none()));
        match bar {
            Some(share) => {
                let (_, max) = bounds(f).unwrap_or((0, 0));
                chip.child(
                    div()
                        .flex_none()
                        .w(px(72.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(rgb(t.line))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(ink))
                                .w(relative(share)),
                        ),
                )
                .child(mono(format!("{}/{max}", c.value(i)), 12., ink))
            }
            None => chip.child(mono(
                shown.unwrap_or_else(|| c.value(i).to_owned()),
                13.,
                ink,
            )),
        }
    }

    /// The weight carried against the limit, as the game's inventory
    /// shows it (WBP_PlayerInventoryWeightInfo): the bag, the equipment
    /// and the food pouch (key items weigh nothing), after the staged
    /// trades. A slot whose item the table does not list is left out and
    /// counted, never weighed as nothing in silence.
    fn weight_sum(&self, c: &Console, moved: &HashMap<At, At>) -> Option<WeightSum> {
        let game = self.game.as_ref()?;
        let known = game.item_weights_known();
        let rate = c
            .at("exploration/options/ItemWeightRate")
            .or_else(|| c.at("options/ItemWeightRate"))
            .and_then(|i| c.value(i).parse::<f64>().ok())
            .unwrap_or(100.)
            / 100.;
        let mut carried = 0.;
        let mut unknown = 0;
        let mut parts: Vec<(&str, f64)> = vec![];
        let mut heavy: Vec<(String, f64)> = vec![];
        // The inventory weight pass visits all six personal containers,
        // including essential items and the transient drop slot.
        for (bag, heading) in BAGS.into_iter().chain([("drop", "一時枠")]) {
            let mut sum = 0.;
            for slot in c.slots(bag) {
                let at = (bag.to_owned(), slot.index);
                let content = c.content(moved, &at, slot);
                let id = c.shown_id(content);
                if matches!(id.as_str(), "-" | "") {
                    continue;
                }
                // An item without a count field does not stack: one.
                let count = match content.count {
                    Some(n) => c.value(n).trim().parse::<f64>().ok(),
                    None => Some(1.),
                };
                match (game.item_weight(&id), count) {
                    (Some(w), Some(n)) => {
                        // World scaling happens before per-stack multiplication.
                        let w = f64::from(w as f32 * rate as f32);
                        sum += w * n;
                        if w * n > 0. {
                            // The item's name, without the stack limit its
                            // choice carries.
                            let name = label(&c.fields[content.item], &id);
                            let name = match name.split_once("　上限 ") {
                                Some((name, _)) => name.to_owned(),
                                None => name,
                            };
                            heavy.push((name, w * n));
                        }
                    }
                    _ => unknown += 1,
                }
            }
            carried += sum;
            parts.push((heading, sum));
        }
        let setting = |name: &str| game.settings.values.get(name).copied();
        let points: i64 = ["GotStatusPointList", "GotExStatusPointList"]
            .iter()
            .filter_map(|list| c.at(&format!("player/{list}/所持重量")))
            .map(|i| c.number(i).max(0))
            .sum();
        let rule = setting("DefaultMaxInventoryWeight")
            .zip(setting("AddMaxInventoryWeightPerStatusPoint"));
        let limit = rule.map(|(base, per)| base + per * points as f64);
        heavy.sort_by(|a, b| b.1.total_cmp(&a.1));
        let tenth = |w: f64| (w * 10.).round() / 10.;
        // Judged on what is shown: 300.04 of 300 reads 300 / 300, not over.
        let over = known && limit.is_some_and(|l| tenth(carried) > tenth(l));
        Some(WeightSum {
            known,
            carried,
            unknown,
            parts,
            heavy,
            rule,
            limit,
            over,
        })
    }

    /// The weight bar under the bag. Pressing it opens the weight status
    /// point; its tip breaks the weight down.
    fn weight_bar(&self, c: &Console, w: Option<&WeightSum>, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some(w) = w else {
            return div();
        };
        let WeightSum {
            known,
            carried,
            unknown,
            ref parts,
            ref heavy,
            rule,
            limit,
            over,
        } = *w;
        let fmt = |w: f64| pal_edit::dex::fmt_num((w * 10.).round() / 10.);
        let share = match limit {
            Some(l) if l > 0. && known => (carried / l).clamp(0., 1.) as f32,
            _ => 0.,
        };
        let ink = if over { t.gold } else { t.fg };
        let shown = match (known, limit) {
            (false, _) => "重量を取得できません".to_owned(),
            (true, Some(l)) => format!("{} / {}", fmt(carried), fmt(l)),
            (true, None) => format!("{} / 上限不明", fmt(carried)),
        };
        // A line each: the total, where it comes from, the heaviest, the rule.
        let mut tip = format!("所持重量（参考値）\n{shown}");
        if known {
            if let Some(l) = limit.filter(|_| over) {
                tip.push_str(&format!("　超過 {}", fmt(carried - l)));
            }
            let from: Vec<String> = parts
                .iter()
                .map(|(heading, sum)| {
                    // Whole, before the line is cut into parts to translate.
                    format!("{} {}", pal_edit::i18n::text(heading), fmt(*sum))
                })
                .collect();
            tip.push_str(&format!("\n{}", from.join("　")));
            if unknown > 0 {
                tip.push_str(&format!("\n重さの分からない品 {unknown} 枠は含みません"));
            }
            if !heavy.is_empty() {
                tip.push_str("\n重い品");
                for (name, w) in heavy.iter().take(3) {
                    tip.push_str(&format!("　{name} {}", fmt(*w)));
                }
            }
        }
        if let Some((base, per)) = rule {
            tip.push_str(&format!(
                "\n上限は {} に所持重量 1 ポイントごとに {} を足した値で、パルのスキルやパッシブによる増減は含みません。",
                fmt(base),
                fmt(per)
            ));
        }
        let width = SLOT * BAG_COLUMNS as f32
            + (SLOT * BAG_GAP / BAG_SLOT).round() * (BAG_COLUMNS - 1) as f32;
        let point = c.at(&format!("{SPENT}所持重量"));
        row().w(px(width)).child(
            act("carried-weight", cx, move |e, _| {
                if let Some(i) = point {
                    e.pick_field(i)
                }
            })
            .hint(t, tip)
            .items_center()
            .gap_2()
            .w_full()
            .h(px(28.))
            .px_1()
            .hover(move |d| d.bg(rgb(t.hover)))
            .child(Icon::Weight.view(16., t.fg))
            .child(
                div()
                    .flex_1()
                    .h(px(8.))
                    .rounded_full()
                    .bg(rgb(t.line))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(rgb(ink))
                            .w(relative(share)),
                    ),
            )
            .when(over, |d| d.child(Icon::Warning.view(14., t.gold)))
            .child(mono(shown, 12., ink))
            .child(txt("参考値", 12., t.dim)),
        )
    }

    /// A point: its symbol and name, a bar to its limit, and steps down
    /// and up. Outside Extended mode a status's normal and extra points
    /// share one limit: the bar then holds both, this row's in its ink
    /// and the other's beside it, and the step up names why it is shut.
    fn point_row(&self, c: &Console, i: usize, icon: Option<Icon>, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let f = &c.fields[i];
        let (min, max) = bounds(f).unwrap_or((0, 1));
        let v = c.number(i);
        let cheat = self.mode == Mode::Cheat;
        let cap = c.point_cap(i, cheat).unwrap_or(max);
        let shared = (!cheat && f.section == "能力値")
            .then(|| c.point_partner(i))
            .flatten()
            .map(|j| c.number(j));
        let limit = if shared.is_some() { point_limit() } else { max };
        let part = |n: i64| {
            if limit > min {
                ((n - min) as f32 / (limit - min) as f32).clamp(0., 1.)
            } else {
                0.
            }
        };
        let share = part(v);
        let other = shared.map_or(0., |n| {
            (n as f32 / limit.max(1) as f32).clamp(0., 1. - share)
        });
        let picked = c.active == Some(i);
        let ink = self.ink(c, i);
        let editable = !matches!(f.control, Control::ReadOnly);
        let mut said = format!("{}　{v} / {max}", f.name);
        if let Some(n) = shared {
            said.push_str(&format!("　通常分と追加分の合計 {} / {limit}", v + n));
        }
        let staged = c.changed(i);
        if staged {
            said.push_str("　変更予定");
        }
        let up_tip = if !cheat
            && v >= cap
            && f.key.starts_with(SPENT)
            && c.unused_points().is_some_and(|n| n <= 0)
        {
            format!("{}　未使用ポイントが足りません", f.name)
        } else if v >= cap && shared.is_some() && cap < max {
            format!("{}を 1 上げる（通常分と追加分の合計が上限）", f.name)
        } else {
            format!("{}を 1 上げる", f.name)
        };
        row()
            .gap_2()
            .h(px(38.))
            .child(
                act(("point", i), cx, move |e, _| e.pick_field(i))
                    // Long names (German, Russian…) are cut; the tip and the
                    // screen reader have them whole.
                    .hint(t, said)
                    .aria_selected(picked)
                    .relative()
                    .when(staged, |d| d.child(change_dot(t)))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_2()
                    .gap_2()
                    .rounded(px(6.))
                    .when(picked, |d| d.bg(rgb(t.soft)))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .when_some(icon, |d, icon| d.child(icon.view(16., t.fg)))
                    // The name over its bar, so the name has the row's width.
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(txt(f.name.clone(), 12., t.fg).truncate())
                            .child(
                                div()
                                    .flex()
                                    .w_full()
                                    .h(px(5.))
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(rgb(t.line))
                                    .child(div().h_full().bg(rgb(ink)).w(relative(share)))
                                    // The other half's points, a lighter step of the bar.
                                    .child(div().h_full().bg(rgb(t.dim)).w(relative(other))),
                            ),
                    )
                    .child(
                        mono(format!("{v}/{max}"), 12., ink)
                            .w(px(44.))
                            .flex()
                            .justify_end(),
                    ),
            )
            .when(editable, |d| {
                let down = format!("{}を 1 下げる", f.name);
                let minus = if v > min {
                    t.tool(
                        ("point-down", i),
                        Icon::Minus,
                        down,
                        t.fg,
                        cx,
                        move |e, _| e.step_field(i, -1),
                    )
                } else {
                    inactive_tool(("point-down", i), Icon::Minus, format!("{down}　最小"), t)
                };
                let plus = if v < cap {
                    t.tool(
                        ("point-up", i),
                        Icon::Plus,
                        up_tip,
                        t.fg,
                        cx,
                        move |e, _| e.step_field(i, 1),
                    )
                } else {
                    inactive_tool(
                        ("point-up", i),
                        Icon::Plus,
                        format!("{up_tip}　変更できません"),
                        t,
                    )
                };
                d.child(minus.size(px(26.))).child(plus.size(px(26.)))
            })
    }

    /// The staged trades: how many, and taking back the last or all; or
    /// the tile waiting for its partner.
    fn swap_bar(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let n = c.value(i).split_whitespace().count();
        let mut bar = row()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(t.border))
            .bg(rgb(t.surface))
            .child(Icon::ArrowLeftArrowRight.view(16., t.blue));
        if let Some((bag, n)) = &c.swap_from {
            let heading = BAGS.iter().find(|(b, _)| b == bag).map_or("", |(_, h)| h);
            bar = bar
                .child(txt(
                    format!("{heading} {:02} の入れ替え先を選んでください", n + 1),
                    13.,
                    t.fg,
                ))
                .child(gap())
                .child(t.button("swap-cancel", "やめる", t.fg, cx, |e, _| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.swap_from = None;
                    }
                }));
        } else {
            bar = bar
                .child(txt(
                    format!("入れ替え {n} 件を変更予定に入れています"),
                    13.,
                    t.fg,
                ))
                .child(gap())
                .child(t.button("swap-undo", "1 件戻す", t.fg, cx, |e, _| {
                    e.undo_swap(false)
                }))
                .child(t.button("swap-clear", "すべて戻す", t.fg, cx, |e, _| {
                    e.undo_swap(true)
                }));
        }
        bar
    }

    /// A container's slots as tiles under its heading.
    #[allow(clippy::too_many_arguments)]
    fn container(
        &self,
        c: &Console,
        bag: &str,
        heading: &str,
        size: f32,
        accept: &Arc<Accept>,
        moved: &HashMap<At, At>,
        note: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let slots = c.slots(bag);
        if slots.is_empty() {
            return div();
        }
        let mut used = 0;
        let mut tiles = row().flex_wrap().gap(px(6.));
        let mut tile = |slot: Slot, kind: Option<&'static str>, used: &mut usize| {
            let at = (bag.to_owned(), slot.index);
            let content = c.content(moved, &at, slot);
            if !matches!(c.shown_id(content).as_str(), "-" | "") {
                *used += 1;
            }
            self.item_tile(c, at, slot, content, size, kind, accept, moved, cx)
        };
        if bag == "bag" {
            // The bag in the game's own grid: rows of `BAG_COLUMNS`, the
            // gap between columns scaled from the game's to the tile.
            let gap = (size * BAG_GAP / BAG_SLOT).round();
            let mut grid = col().gap(px(gap));
            for line in slots.chunks(BAG_COLUMNS) {
                let mut cells = row().gap(px(gap));
                for slot in line.iter().copied() {
                    cells = cells.child(tile(slot, None, &mut used));
                }
                grid = grid.child(cells);
            }
            tiles = tiles.child(grid);
        } else {
            for slot in slots.iter().copied() {
                tiles = tiles.child(tile(slot, None, &mut used));
            }
        }
        col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(bold(heading.to_owned(), 15., t.fg))
                    .child(t.badge(format!("{used} / {}", slots.len()), t.dim))
                    .when_some(note, |d, note| d.child(gap()).child(note)),
            )
            .child(tiles)
    }

    /// The equipment as the game's inventory places it around the
    /// character: weapons and accessories on the left, armour, glider and
    /// sphere module down the right, the food pouch along the bottom. A
    /// place whose slot the save lacks (not yet unlocked) shows a lock; a
    /// slot of a number the layout has no place for follows in a row of
    /// its own, so every slot stays on the page.
    fn equipment(
        &self,
        c: &Console,
        accept: &Arc<Accept>,
        moved: &HashMap<At, At>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let weapons = c.slots("loadout");
        let gear = c.slots("gear");
        let food = self.container(c, "food", "エサぶくろ", SLOT, accept, moved, None, cx);
        if weapons.is_empty() && gear.is_empty() {
            return col().child(food);
        }
        let step = (SLOT * BAG_GAP / BAG_SLOT).round();
        let mut used = 0;
        let mut placed: Vec<At> = vec![];
        let mut cell = |bag: &str, slots: &[Slot], index: usize, kind: Option<&'static str>| {
            let Some(slot) = slots.iter().find(|s| s.index == index).copied() else {
                return self.locked_tile(bag, index, kind);
            };
            let at = (bag.to_owned(), slot.index);
            placed.push(at.clone());
            let content = c.content(moved, &at, slot);
            if !matches!(c.shown_id(content).as_str(), "-" | "") {
                used += 1;
            }
            self.item_tile(c, at, slot, content, SLOT, kind, accept, moved, cx)
                .into_any_element()
        };
        let label = |s: &'static str| txt(s, 12., t.dim).h(px(18.));
        let mut arms = col().gap(px(step));
        for line in WEAPON_ROWS {
            let mut cells = row().gap(px(step));
            for &index in line {
                cells = cells.child(cell("loadout", &weapons, index, None));
            }
            arms = arms.child(cells);
        }
        let mut rings = col().gap(px(step));
        for line in ACCESSORY_ROWS {
            let mut cells = row().gap(px(step));
            for (index, kind) in line {
                cells = cells.child(cell("gear", &gear, index, Some(kind)));
            }
            rings = rings.child(cells);
        }
        let mut right = col().items_end().gap_1();
        for (n, (index, kind)) in ARMOUR_COLUMN.into_iter().enumerate() {
            right = right
                .when(n > 0, |d| d.child(div().h(px(4.))))
                .child(label(kind))
                .child(cell("gear", &gear, index, Some(kind)));
        }
        // Slots the layout has no place for, in number order.
        let mut others = row().flex_wrap().gap(px(step));
        let mut more = false;
        for (bag, slots) in [("loadout", &weapons), ("gear", &gear)] {
            for slot in slots.iter().copied() {
                let at = (bag.to_owned(), slot.index);
                if placed.contains(&at) {
                    continue;
                }
                more = true;
                let content = c.content(moved, &at, slot);
                if !matches!(c.shown_id(content).as_str(), "-" | "") {
                    used += 1;
                }
                others = others
                    .child(self.item_tile(c, at, slot, content, SLOT, None, accept, moved, cx));
            }
        }
        let left = col()
            .gap_1()
            .child(label("武器"))
            .child(arms)
            .child(div().h(px(12.)))
            .child(label("アクセサリー"))
            .child(rings);
        let worn = used;
        let total = weapons.len() + gear.len();
        col()
            .gap_2()
            .w(px(SLOT * 5. + step * 4.))
            .flex_none()
            .child(
                row()
                    .gap_2()
                    .child(bold("装備", 15., t.fg))
                    .child(t.badge(format!("{worn} / {total}"), t.dim)),
            )
            .child(row().items_start().child(left).child(gap()).child(right))
            .when(more, |d| d.child(label("その他の装備枠")).child(others))
            .child(div().h(px(4.)))
            .child(food)
    }

    /// A place of the equipment whose slot the save lacks: the game shows
    /// it locked until it is unlocked.
    fn locked_tile(&self, bag: &str, index: usize, kind: Option<&'static str>) -> AnyElement {
        let t = self.colors;
        let what = kind.map_or_else(|| format!("武器 {}", index + 1), str::to_owned);
        let said = format!("{what}　未解放");
        div()
            .id(SharedString::from(format!("locked-{bag}-{index}")))
            .role(Role::Image)
            .aria_label(tr(said.clone()))
            .hint(t, said)
            .size(px(SLOT))
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(t.slot_line))
            .bg(rgb(t.soft))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::LockClosed.view(16., t.dim))
            .into_any_element()
    }

    /// Every key item the game has, carried first, those not carried dimmed
    /// and added with a click; or only one of the two.
    fn key_items(
        &self,
        c: &Console,
        accept: &Arc<Accept>,
        moved: &HashMap<At, At>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let slots = c.slots("key");
        if slots.is_empty() {
            return div();
        }
        // What is carried, by item, with the slot it sits in.
        let mut carried: Vec<(String, At, Slot, Slot)> = vec![];
        for slot in slots.iter().copied() {
            let at = ("key".to_owned(), slot.index);
            let content = c.content(moved, &at, slot);
            let id = c.shown_id(content);
            if !matches!(id.as_str(), "-" | "") {
                carried.push((id, at, slot, content));
            }
        }
        let have = carried
            .iter()
            .map(|(id, ..)| id.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let catalog = c.key_catalog.get_or_init(|| {
            let mut catalog: Vec<(String, String)> = vec![];
            let mut seen = HashSet::new();
            for slot in &slots {
                if let Control::Choice(list) = &c.fields[slot.item].control {
                    for (id, label) in list.iter().filter(|(id, _)| id != "-") {
                        if seen.insert(id.to_ascii_lowercase()) {
                            let name = label.split('　').next().unwrap_or(label).to_owned();
                            catalog.push((id.clone(), name));
                        }
                    }
                }
            }
            catalog
        });
        let missing = catalog
            .iter()
            .filter(|(id, _)| !have.contains(&id.to_ascii_lowercase()))
            .cloned()
            .collect::<Vec<_>>();
        let filter = c.key_filter;
        let mut head = row()
            .gap_2()
            .pr_3()
            .flex_wrap()
            .child(bold("大事なもの", 15., t.fg))
            .child(t.badge(
                format!("所持 {} / {}", carried.len(), carried.len() + missing.len()),
                t.dim,
            ))
            .child(gap());
        for (k, label) in ["すべて", "所持", "未所持"].into_iter().enumerate() {
            let on = filter == k as u8;
            head = head.child(
                t.button(
                    ("key-filter", k),
                    label,
                    if on { t.blue } else { t.dim },
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.key_filter = k as u8;
                        }
                    },
                )
                .aria_selected(on)
                .when(on, |d| d.border_color(rgb(t.fg))),
            );
        }
        let mut tiles = row().flex_wrap().gap(px(6.));
        if filter != 2 {
            for (_, at, slot, content) in carried {
                tiles =
                    tiles.child(self.item_tile(c, at, slot, content, 52., None, accept, moved, cx));
            }
        }
        if filter != 1 {
            for (n, (id, name)) in missing.into_iter().enumerate() {
                tiles = tiles.child(self.missing_key(c, n, id, name, cx));
            }
        }
        col().gap_2().child(head).child(tiles)
    }

    /// A key item not carried: its icon dimmed, a plus to add it.
    fn missing_key(
        &self,
        c: &Console,
        n: usize,
        id: String,
        name: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let size = 52.;
        let face = c.items.get(&id).map(|pic| {
            img(fitted(pic, size - 10.))
                .size(px(size - 10.))
                .object_fit(ObjectFit::Contain)
                .opacity(0.5)
        });
        let add = id.clone();
        act(("key-missing", n), cx, move |e, cx| {
            e.add_key_item(add.clone(), cx)
        })
        .hint(
            t,
            pal_edit::i18n::format("{0}　未所持　クリックで追加", &[&name]),
        )
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px(8.))
        .border_1()
        .border_dashed()
        .border_color(rgb(t.line))
        .bg(rgb(t.base))
        .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
        .justify_center()
        .map(|d| match face {
            Some(face) => d.child(face),
            None => d.child(Icon::Tag.view(22., t.disabled)),
        })
        .child(
            div()
                .absolute()
                .right(px(3.))
                .bottom(px(3.))
                .size(px(16.))
                .rounded_full()
                .bg(rgb(t.surface))
                .border_1()
                .border_color(rgb(t.border))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::Plus.view(11., t.fg)),
        )
    }

    /// Slot `at` (field `place`) showing `slot`'s content: picked up and
    /// dropped on, clicked to pick its field.
    #[allow(clippy::too_many_arguments)]
    fn item_tile(
        &self,
        c: &Console,
        at: At,
        place: Slot,
        slot: Slot,
        size: f32,
        kind: Option<&'static str>,
        accept: &Arc<Accept>,
        moved: &HashMap<At, At>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let is_moved = moved.contains_key(&at);
        let f = &c.fields[slot.item];
        let view = f.key.ends_with("/view");
        let id = item_id(f, c.value(slot.item));
        let empty = !view && matches!(id.as_str(), "-" | "");
        let name = if view {
            let v = c.value(slot.item);
            v.split('　').next().unwrap_or(v).to_owned()
        } else {
            label(f, &id)
        };
        let pal = taught(&id).and_then(|p| c.items.get(&format!("pal:{p}")));
        let count = slot.count.map(|i| c.number(i));
        let wear = slot.wear.and_then(|i| {
            let (_, max) = slot_bounds(&c.fields[i], &c.changes, &c.limits)?;
            (max > 0).then(|| (c.number(i) as f32 / max as f32).clamp(0., 1.))
        });
        let parts = [Some(place.item), place.count, place.wear];
        let changed = is_moved || parts.iter().flatten().any(|&i| c.changed(i));
        let picked =
            c.active.is_some_and(|a| parts.contains(&Some(a))) || c.swap_from.as_ref() == Some(&at);
        let title = kind.map_or_else(|| c.fields[place.item].name.clone(), str::to_owned);
        let mut tip = if empty {
            format!("{title}　空き")
        } else {
            format!("{title}　{name}")
        };
        if let Some(n) = count.filter(|_| !empty) {
            tip.push_str(&format!("　{n} 個"));
        }
        if let Some(w) = wear.filter(|_| !empty) {
            tip.push_str(&format!("　耐久 {:.0}%", w * 100.));
        }
        if !empty {
            tip.push_str(&self.rarity_words(&id));
        }
        // While a trade waits for its second tile: where it may go.
        let goal = c
            .swap_from
            .as_ref()
            .filter(|from| **from != at)
            .map(|from| {
                if let Some(reason) = accept.rejection(from, &at) {
                    tip.push_str(&format!("　{reason}"));
                    false
                } else {
                    true
                }
            });
        if goal == Some(true) {
            tip.push_str("　ここと入れ替えできます");
        }
        if is_moved {
            tip.push_str("　入れ替え予定");
            if accept.movable(&at) && !empty {
                tip.push_str("　押すと続けて入れ替え");
            }
        }
        let face = c.items.get(&id).map(|pic| {
            img(fitted(pic, size - 10.))
                .size(px(size - 10.))
                .object_fit(ObjectFit::Contain)
        });
        let rarity = self.rarity_mark(&id, 7.).filter(|_| !empty);
        let ground = if empty { t.base } else { t.surface };
        let field = place.item;
        let target = at.clone();
        // Picked up by its content; dropped on where the two may trade.
        let movable = accept.movable(&at) && !empty;
        let mut tile = act(("player-slot", place.item), cx, move |e, _| {
            e.tile_pressed(target.clone(), field, is_moved, movable)
        })
        .hint(t, tip)
        .when(!is_moved && c.swap_from.is_none(), |d| {
            d.when_some(choice_note(&c.fields[field], None), |d, note| {
                d.aria_description(note)
            })
        })
        .aria_selected(picked)
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(if picked {
            t.fg
        } else if empty {
            t.slot_line
        } else {
            t.border
        }))
        .bg(rgb(ground))
        .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
        .justify_center();
        if movable {
            let drag = ItemDrag {
                from: at.clone(),
                accept: accept.clone(),
                name: name.clone(),
                picture: c.items.get(&id).cloned(),
                theme: t,
            };
            tile = tile.cursor_move().on_drag(drag, |d, origin, _, cx| {
                cx.new(|_| ItemPreview {
                    name: d.name.clone(),
                    picture: d.picture.clone(),
                    origin,
                    theme: d.theme,
                })
            });
        }
        let to = at.clone();
        tile = tile
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<ItemDrag>()
                    .is_some_and(|d| d.accept.rejection(&d.from, &to).is_none())
            })
            .drag_over::<ItemDrag>(move |style, _, _, _| {
                style.bg(rgb(t.drop_bg)).border_color(rgb(t.border_hover))
            })
            .on_drop(cx.listener({
                let at = at.clone();
                move |e, d: &ItemDrag, _, cx| {
                    e.swap_items(d.from.clone(), at.clone());
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        if let Some(mark) = rarity {
            tile = tile.child(mark);
        }
        tile = match face {
            Some(face) => tile.child(face),
            None if !empty => tile.child(
                txt(name.chars().take(2).collect::<String>(), 13., t.dim)
                    .text_center()
                    .px_1(),
            ),
            // An empty armour slot says what it takes.
            None => match kind {
                Some(k) => tile.when_some(slot_mark(k), |d, m| {
                    d.child(txt(m, 12., t.dim).text_center().px_1())
                }),
                None => tile,
            },
        };
        if let Some(face) = pal {
            let side = (size * 0.46).round();
            tile = tile.child(
                div()
                    .absolute()
                    .right(px(2.))
                    .bottom(px(2.))
                    .size(px(side))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(t.ring))
                    .bg(rgb(t.avatar))
                    .overflow_hidden()
                    .child(img(fitted(face, side)).size_full()),
            );
        }
        if let Some(n) = count.filter(|&n| n > 1 && !empty) {
            tile = tile.child(
                mono(
                    short_count(n),
                    12.,
                    if slot.count.is_some_and(|i| c.changed(i)) {
                        t.blue
                    } else {
                        t.fg
                    },
                )
                .absolute()
                .right(px(2.))
                .bottom(px(2.))
                .px(px(3.))
                .rounded(px(4.))
                .bg(gpui::rgba(t.base << 8 | 0xd0)),
            );
        }
        if let Some(w) = wear.filter(|_| !empty) {
            tile = tile.child(
                // A gauge up the left edge, filled from the foot: the same
                // place on every tile, clear of the rarity line at the foot.
                div()
                    .absolute()
                    .left(px(4.))
                    .top(px(10.))
                    .bottom(px(10.))
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgb(t.line))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(
                        div()
                            .w_full()
                            .rounded_full()
                            .bg(rgb(if w < 0.25 { t.gold } else { t.fg }))
                            .h(relative(w)),
                    ),
            );
        }
        match goal {
            // The mark sits where a staged trade's does, clear of the count.
            Some(true) => {
                tile = tile.border_color(rgb(t.fg)).when(!is_moved, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .left(px(2.))
                            .child(Icon::ArrowLeftArrowRight.view(12., t.fg)),
                    )
                });
            }
            Some(false) => tile = tile.opacity(0.4),
            None => {}
        }
        if is_moved {
            tile = tile.child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(2.))
                    .child(Icon::ArrowLeftArrowRight.view(12., t.blue)),
            );
        } else if changed {
            tile = tile.child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(7.))
                    .rounded_full()
                    .bg(rgb(t.blue)),
            );
        }
        tile
    }

    /// Under the panel on the right, for a slot: its count and its wear
    /// beside the item, with steps.
    pub(super) fn swapped_detail(
        &self,
        c: &Console,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let shown = c.swapped(i)?;
        let t = self.colors;
        let id = c.shown_id(shown);
        let name = if matches!(id.as_str(), "-" | "") {
            "空き".into()
        } else {
            label(&c.fields[shown.item], &id)
        };
        let title = &c.fields[c.slot_of(i)?.item].name;
        Some(
            col()
                .gap_2()
                .child(note(format!("{title}　入れ替え予定"), t.fg))
                .when_some(c.items.get(&id), |d, pic| {
                    d.child(
                        img(fitted(pic, 52.))
                            .size(px(52.))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(note(name, t.fg))
                .when_some(
                    shown.count.filter(|_| !matches!(id.as_str(), "-" | "")),
                    |d, n| d.child(note(format!("{} 個", c.value(n)), t.dim)),
                )
                .child(note(
                    "入れ替え予定の枠です。編集するには先に反映するか、入れ替えを戻してください",
                    t.dim,
                ))
                .child(t.button("undo-one-slot", "1 件戻す", t.fg, cx, |e, _| {
                    e.undo_swap(false)
                })),
        )
    }

    pub(super) fn slot_detail(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.colors;
        let slot = c.slot_of(i)?;
        let others = [Some(slot.item), slot.count, slot.wear]
            .into_iter()
            .flatten()
            .filter(|&j| j != i && (j == slot.item || c.value(slot.item) != "-"))
            .collect::<Vec<_>>();
        let mut out = col().flex_none().gap_2().child(t.line());
        // Trading places without a mouse: pick this tile, then the other.
        let bag = c.fields[slot.item]
            .key
            .strip_prefix("inventory/")
            .and_then(|k| k.split('/').next())
            .unwrap_or_default()
            .to_owned();
        let at = (bag, slot.index);
        if c.at(SWAP).is_some() && c.accept().movable(&at) {
            let waiting = c.swap_from.as_ref() == Some(&at);
            out = out.child(
                t.labeled(
                    "slot-swap",
                    Icon::ArrowLeftArrowRight,
                    if waiting {
                        ("やめる", "入れ替えをやめる".to_owned())
                    } else {
                        ("入れ替え", "この枠と入れ替える枠を次に選ぶ".to_owned())
                    },
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.swap_from = (!waiting).then(|| at.clone());
                        }
                    },
                )
                .h(px(30.)),
            );
        }
        if others.is_empty() {
            return Some(out);
        }
        for j in others {
            let f = &c.fields[j];
            let Some((min, max)) = slot_bounds(f, &c.changes, &c.limits) else {
                out = out.child(
                    act(("slot-item", j), cx, move |e, _| e.pick_field(j))
                        .aria_label(tr(format!("{}　{}", f.name, label(f, c.value(j)))))
                        .gap_2()
                        .px_2()
                        .h(px(30.))
                        .bg(rgb(t.soft))
                        .child(txt(f.name.clone(), 12., t.dim))
                        .child(bold(label(f, c.value(j)), 13., self.ink(c, j)).truncate()),
                );
                continue;
            };
            let v = c.number(j);
            let mut steps = row().gap_1().flex_wrap();
            for (k, (caption, x, how)) in [
                ("−10", (v - 10).max(min), "10 減らす"),
                ("−1", (v - 1).max(min), "1 減らす"),
                ("+1", (v + 1).min(max), "1 増やす"),
                ("+10", (v + 10).min(max), "10 増やす"),
                ("最大", max, "最大にする"),
            ]
            .into_iter()
            .enumerate()
            {
                steps = steps.child(
                    t.button(("slot-step", j * 8 + k), caption, t.fg, cx, move |e, _| {
                        e.setting_value(j, x.to_string())
                    })
                    .aria_label(tr(format!("{}を{how}　現在 {v}", f.name))),
                );
            }
            out = out.child(
                col()
                    .gap_1()
                    .child(
                        act(("slot-number", j), cx, move |e, _| e.pick_field(j))
                            .aria_label(tr(format!("{}　{v} / {max}", f.name)))
                            .gap_2()
                            .px_2()
                            .h(px(28.))
                            .rounded(px(6.))
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .child(txt(f.name.clone(), 12., t.dim))
                            .child(gap())
                            .child(mono(format!("{v} / {max}"), 12., self.ink(c, j))),
                    )
                    .child(steps),
            );
        }
        Some(out)
    }

    /// Under the panel on the right, for the player's HP and shield, which
    /// the save keeps in thousandths: the value as the game shows it, and
    /// steps in the game's whole points. What is below a whole point stays.
    pub(super) fn thousandths_detail(
        &self,
        c: &Console,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = self.colors;
        let f = &c.fields[i];
        if !matches!(f.key.as_str(), "player/Hp" | "player/ShieldHP") {
            return None;
        }
        let (min, max) = bounds(f)?;
        let v = c.number(i);
        let shown = v.max(0) / 1000;
        let mut steps = row().gap_1().flex_wrap();
        for (k, by) in [-100, -10, -1, 1, 10, 100].into_iter().enumerate() {
            let next = v.saturating_add(by * 1000).clamp(min, max);
            let how = if by < 0 {
                format!("ゲームでの値を {} 減らす", -by)
            } else {
                format!("ゲームでの値を {by} 増やす")
            };
            steps = steps.child(
                t.button(
                    ("thousandths-step", k),
                    if by < 0 {
                        format!("−{}", -by)
                    } else {
                        format!("+{by}")
                    },
                    t.fg,
                    cx,
                    move |e, _| e.setting_value(i, next.to_string()),
                )
                .aria_label(tr(format!("{}　{how}　現在 {shown}", f.name))),
            );
        }
        Some(
            col()
                .flex_none()
                .gap_2()
                .child(t.line())
                .child(
                    row()
                        .gap_2()
                        .px_2()
                        .child(txt("ゲームでの表示", 12., t.dim))
                        .child(gap())
                        .child(mono(grouped(shown as usize), 13., self.ink(c, i))),
                )
                .child(note(
                    "セーブには 1000 倍の値で記録されています。ボタンはゲームでの値で増減します。",
                    t.dim,
                ))
                .child(steps),
        )
    }
}

/// What an empty equipment tile shows inside: the short kinds and the
/// accessories' numbers. The longer kinds stand in the label above the
/// tile, which is too narrow for them at a readable size.
fn slot_mark(kind: &str) -> Option<String> {
    let mark = kind.strip_prefix("アクセサリー ").unwrap_or(kind);
    (mark.chars().count() <= 2).then(|| mark.to_owned())
}

/// The symbol of a status point, as the game's status menu marks them.
fn point_icon(name: &str) -> Option<Icon> {
    let name = name.trim_end_matches("　追加");
    Some(match name {
        "最大HP" => Icon::StatHp,
        "最大SP" => Icon::StatSanity,
        "攻撃力" => Icon::StatAttack,
        "所持重量" => Icon::Weight,
        "作業速度" => Icon::StatWork,
        "捕獲率" => Icon::RelicCapture,
        _ => return None,
    })
}

/// The experience ring: a thin full circle and, over it, the share of the
/// way to the next level from the top, clockwise, as a band. It only
/// shows; the button around it names the level and the share.
fn exp_ring(share: f32, full: bool, base: u32, ink: u32) -> Div {
    let ring = || div().absolute().inset(px(2.)).rounded_full();
    let mut out = div()
        .absolute()
        .inset_0()
        .child(ring().border_2().border_color(rgb(base)));
    if full {
        return out.child(ring().border(px(5.)).border_color(rgb(ink)));
    }
    if share > 0. {
        out = out.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let side = f32::from(bounds.size.width.min(bounds.size.height));
                    let (cx0, cy0) = (
                        f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.,
                        f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.,
                    );
                    let (outer, inner) = (side / 2. - 2., side / 2. - 7.);
                    let steps = (share * 96.).ceil().max(2.) as usize;
                    let at = |r: f32, k: usize| {
                        let a = share * k as f32 / steps as f32 * std::f32::consts::TAU
                            - std::f32::consts::FRAC_PI_2;
                        point(px(cx0 + r * a.cos()), px(cy0 + r * a.sin()))
                    };
                    let mut band = PathBuilder::fill();
                    band.move_to(at(outer, 0));
                    for k in 1..=steps {
                        band.line_to(at(outer, k));
                    }
                    for k in (0..=steps).rev() {
                        band.line_to(at(inner, k));
                    }
                    band.close();
                    if let Ok(path) = band.build() {
                        window.paint_path(path, rgb(ink));
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
    }
    out
}

/// The weight carried, worked out once per frame for the bar and the
/// bag's heading.
struct WeightSum {
    /// Whether the item table's weights could be read.
    known: bool,
    carried: f64,
    /// Slots whose weight is not known, left out of `carried`.
    unknown: usize,
    /// Each container's share, by heading.
    parts: Vec<(&'static str, f64)>,
    /// The heaviest stacks, heaviest first.
    heavy: Vec<(String, f64)>,
    /// The base limit and what one weight point adds.
    rule: Option<(f64, f64)>,
    limit: Option<f64>,
    over: bool,
}

/// The mark of a value staged to change, as the tiles carry it: a dot
/// at the top right, so a change shows also without its colour.
fn change_dot(t: Palette) -> Div {
    div()
        .absolute()
        .top(px(3.))
        .right(px(3.))
        .size(px(7.))
        .rounded_full()
        .bg(rgb(t.blue))
}

/// A count that fits a tile: up to 99,999 whole; past it cut to one
/// decimal of 万 in Japanese, of K or M in the other languages, never
/// rounded up (the tip has the whole count).
pub(crate) fn short_count(n: i64) -> String {
    let cut = |x: i64, unit: i64, mark: &str| {
        let tenths = x / (unit / 10);
        // A tenth only while the whole part is short, so it fits the tile.
        if tenths % 10 == 0 || tenths >= 1000 {
            format!("{}{mark}", tenths / 10)
        } else {
            format!("{}.{}{mark}", tenths / 10, tenths % 10)
        }
    };
    if n < 100_000 {
        n.to_string()
    } else if !pal_edit::i18n::active() {
        if n < 100_000_000 {
            cut(n, 10_000, "万")
        } else {
            cut(n, 100_000_000, "億")
        }
    } else if n < 1_000_000 {
        cut(n, 1_000, "K")
    } else {
        cut(n, 1_000_000, "M")
    }
}

/// How far the player is through their level.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ExpProgress {
    /// At the game's top level: the table goes on past it, the ring is full.
    AtCap,
    /// `earned` of the `required` points from this level to the next.
    InLevel { earned: i64, required: i64 },
    /// No table, no experience, or experience outside the level (a level
    /// or experience staged without the other).
    Unknown,
}

/// The progress through `level` with `exp` points in total, from the
/// game's table of the points each level starts at.
fn exp_progress(level: i64, exp: Option<i64>, table: &[i64], top: i64) -> ExpProgress {
    if top > 0 && level >= top {
        return ExpProgress::AtCap;
    }
    let (Some(x), Ok(at)) = (exp, usize::try_from(level)) else {
        return ExpProgress::Unknown;
    };
    match (table.get(at), table.get(at + 1)) {
        (Some(&lo), Some(&hi)) if hi > lo && (lo..hi).contains(&x) => ExpProgress::InLevel {
            earned: x - lo,
            required: hi - lo,
        },
        _ => ExpProgress::Unknown,
    }
}

/// The most points one status takes, normal and extra together.
fn status_cap(max: i64, now: i64, partner: Option<i64>, left: Option<i64>) -> i64 {
    let cap = partner.map_or(max, |v| max.min(point_limit().saturating_sub(v)));
    left.map_or(cap, |n| cap.min(now.saturating_add(n.max(0))))
        .max(0)
}
fn point_limit() -> i64 {
    pal_edit::assets::baseline_int("MaxUseablePoint_SumStatusPointAndExStatusPoint_PerParameter")
}

impl Editor {
    /// The arena rank the points reach, by the game's name, and the points
    /// to the next one.
    fn arena_rank(&self, points: &str) -> Option<String> {
        let points: i64 = points.trim().parse().ok()?;
        let game = self.game.as_ref()?;
        let ranks = &game.settings.arena_ranks;
        let at = ranks.iter().rposition(|r| points >= r.1)?;
        let name = game
            .ui_text(&format!("ARENA_RANK_{:02}", at + 1))
            .filter(|n| !n.is_empty())
            .map_or_else(|| ranks[at].0.clone(), str::to_owned);
        Some(match ranks.get(at + 1) {
            Some(next) => format!("{name}　次のランクまで {} pt", next.1 - points),
            None => format!("{name}　最高ランク"),
        })
    }

    /// The game's emblem for the arena rank a point total reaches. The
    /// chip beside it names the rank, so the picture carries no name.
    fn arena_emblem(&self, points: &str) -> Option<Arc<RenderImage>> {
        let points: i64 = points.trim().parse().ok()?;
        let ranks = &self.game.as_ref()?.settings.arena_ranks;
        let at = ranks.iter().rposition(|r| points >= r.1)?;
        self.game_ui(pal_edit::assets::ARENA_EMBLEMS.get(at)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Accept, Arc, ExpProgress, HashMap, HashSet, exp_progress, next_swap, short_count,
        swap_label,
    };

    #[test]
    fn raising_a_stat_uses_both_limits() {
        assert_eq!(super::status_cap(50, 3, Some(2), Some(0)), 3);
        assert_eq!(super::status_cap(50, 3, Some(2), Some(4)), 7);
        assert_eq!(super::status_cap(50, 3, Some(46), Some(4)), 4);
        assert_eq!(super::status_cap(50, 3, Some(50), None), 0);
    }
    #[test]
    fn trades_cancel_without_losing_independent_changes() {
        let a = ("bag".to_owned(), 0);
        let b = ("bag".to_owned(), 1);
        assert_eq!(swap_label("bag/0>bag/1"), "バッグ 01 ⇄ バッグ 02");
        assert_eq!(next_swap("bag/1>bag/0 bag/2>bag/3", &a, &b), "bag/2>bag/3");
        assert!(next_swap("bag/0>bag/2 bag/1>bag/2 bag/0>bag/2", &a, &b).is_empty());
        let mut accept = Accept {
            slots: HashMap::from([
                (a.clone(), (None, "prize".into())),
                (b.clone(), (Some(Arc::default()), "ore".into())),
            ]),
            spare: HashMap::new(),
            reserved: HashSet::from([a.clone()]),
            pinned: HashSet::from([a.clone()]),
            withdraw: HashSet::new(),
            edited: HashSet::new(),
        };
        assert_eq!(accept.rejection(&a, &b), None);
        accept.edited.insert(b.clone());
        assert!(accept.rejection(&a, &b).is_some());
    }
    #[test]
    fn counts_fit_a_tile() {
        assert_eq!(short_count(99_999), "99999");
        assert_eq!(short_count(109_999), "10.9万");
        assert_eq!(short_count(98_324_000), "9832万");
        assert_eq!(short_count(1_234_000), "123万");
    }

    #[test]
    fn progress_through_a_level() {
        let table = [0, 0, 1000, 2000, 3000];
        let at = |x| exp_progress(2, Some(x), &table, 4);
        assert_eq!(
            at(1000),
            ExpProgress::InLevel {
                earned: 0,
                required: 1000
            }
        );
        assert_eq!(
            at(1250),
            ExpProgress::InLevel {
                earned: 250,
                required: 1000
            }
        );
        assert_eq!(
            at(1999),
            ExpProgress::InLevel {
                earned: 999,
                required: 1000
            }
        );
        // Past the level (experience staged without the level) or before it.
        assert_eq!(at(2000), ExpProgress::Unknown);
        assert_eq!(at(999), ExpProgress::Unknown);
        // The top level is full though the table goes on.
        assert_eq!(exp_progress(4, Some(3500), &table, 4), ExpProgress::AtCap);
        // No table, no experience, no top level known.
        assert_eq!(exp_progress(2, Some(1500), &[], 4), ExpProgress::Unknown);
        assert_eq!(exp_progress(2, None, &table, 4), ExpProgress::Unknown);
        assert_eq!(exp_progress(9, Some(1500), &table, 0), ExpProgress::Unknown);
    }
}
