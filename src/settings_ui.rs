use super::*;
use pal_edit::save::settings::{Changes as Values, Control, Setting};
use std::collections::HashMap;
#[path = "atlas_ui.rs"]
mod atlas_ui;
#[path = "buff_ui.rs"]
mod buff_ui;
#[path = "item_set_ui.rs"]
mod item_set_ui;
#[path = "player_ui.rs"]
mod player_ui;
pub(crate) use atlas_ui::Artwork;
use atlas_ui::Viewer;
pub(super) use player_ui::short_count;
const CHUNK: usize = 50;

/// Preserve navigation across an apply or overwrite, never the old field
/// indices or the editable values. Both can change on a world rebuild.
pub(crate) struct PlayerView {
    art: Arc<Artwork>,
    section: String,
    key: Option<String>,
    query: String,
    page: usize,
    folded: std::collections::BTreeSet<&'static str>,
    key_filter: u8,
    buff_group: usize,
}

impl PlayerView {
    pub(crate) fn reload(
        self,
        next: &Session,
        game: &Game,
        player: usize,
        mode: Mode,
    ) -> Result<(Box<Console>, String)> {
        let fields = next.world.settings(player, game, mode)?;
        Ok(self.rebuild(next.world.clone(), game, player, fields))
    }

    fn rebuild(
        self,
        source: Arc<World>,
        g: &Game,
        player: usize,
        fields: Vec<Setting>,
    ) -> (Box<Console>, String) {
        let mut c = Console::new(source, fields, self.art, g, player);
        let target = self
            .key
            .and_then(|key| c.fields.iter().position(|f| f.key == key));
        let section = c
            .tabs
            .iter()
            .position(|(name, _)| *name == self.section && name != "変更予定");
        let tab = section
            .or_else(|| target.and_then(|i| c.tabs.iter().position(|(_, rows)| rows.contains(&i))));
        c.folded = self.folded;
        c.key_filter = self.key_filter;
        c.buff_group = self.buff_group;
        let mut query = String::new();
        if let Some(t) = tab {
            c.select_tab(t);
            if section.is_some() {
                c.page = self.page;
                query = self.query;
            }
            if let Some(i) = target.filter(|i| c.tabs[t].1.contains(i)) {
                c.active = Some(i);
                if c.list_on()
                    && let Some(row) = c
                        .matching_rows(&query.to_lowercase())
                        .iter()
                        .position(|&j| i == j)
                {
                    c.page = row / CHUNK;
                }
            }
            c.sync_list(&query);
        }
        (Box::new(c), query)
    }
}

pub(crate) struct Console {
    limits: pal_edit::save::ItemLimits,
    slot_defaults: Values,
    item_preview: Option<item_set_ui::Preview>,
    view: Viewer,
    source: Arc<World>,
    fields: Arc<[Setting]>,
    tabs: Vec<(String, Vec<usize>)>,
    tab: usize,
    active: Option<usize>,
    page: usize,
    picking: bool,
    input_field: Option<usize>,
    return_to_input: std::cell::Cell<Option<usize>>,
    rail_counts: Vec<usize>,
    saved_query: String,
    saved_page: usize,
    pub(crate) changes: Values,
    index: Vec<String>,
    /// The player page's fields by key, and the icons of the items in its
    /// slots by item ID.
    player_keys: HashMap<String, usize>,
    items: HashMap<String, Arc<RenderImage>>,
    wanted_items: std::cell::RefCell<std::collections::BTreeSet<String>>,
    requested_items: std::collections::BTreeSet<String>,
    /// The tile waiting for the other of a keyboard or click 入れ替え.
    swap_from: Option<player_ui::At>,
    /// Which key items show: all, carried or not carried.
    key_filter: u8,
    key_catalog: std::cell::OnceCell<Vec<(String, String)>>,
    acceptance: std::cell::RefCell<Option<Arc<player_ui::Accept>>>,
    /// The rows of バフ: each character's food and time fields.
    buffs: Vec<buff_ui::Row>,
    /// The group of バフ shown: all, party, camps or the rest.
    buff_group: usize,
    /// Groups of tabs folded away in the rail.
    folded: std::collections::BTreeSet<&'static str>,
    /// Which rows of a list show: all, editable, changed or read-only.
    only: usize,
    /// Each tab's groupings (place, kind) and the chosen value of each.
    facets: Vec<Arc<Vec<Facet>>>,
    narrow: Vec<Option<String>>,
    /// The rows last matched with what they were matched by, so a frame
    /// that changes none of it does not search every field again.
    matched: std::cell::RefCell<Option<(MatchKey, Arc<Vec<usize>>)>>,
}

/// What a list's rows are matched by: the tab, the words, the groupings,
/// and the row filter. Any change to pending values invalidates this cache.
type MatchKey = (usize, String, Vec<Option<String>>, usize);

/// One way to group a tab's rows, read from their names: a camp or box,
/// a building, a kind of record.
pub(crate) struct Facet {
    title: &'static str,
    of: Grouping,
    values: Vec<(String, usize)>,
}

type Grouping = fn(&Setting) -> Option<&str>;

/// The place a row belongs to: `拠点 3`, `パルボックス`.
fn facet_place(name: &str) -> Option<&str> {
    name.split_once(' ')
        .map(|(a, _)| a)
        .filter(|a| !a.is_empty())
}
/// The thing a row is about, after the place: a building, a chest.
fn facet_thing(name: &str) -> Option<&str> {
    let rest = name.split_once(' ').map_or(name, |(_, b)| b);
    let rest = rest.split(['　', '#']).next()?.trim();
    let rest = rest
        .trim_start_matches('の')
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
    (!rest.is_empty() && !rest.chars().all(|c| c.is_ascii_digit())).then_some(rest)
}
/// The field a row edits: the last part of its name (`SAN`, `採集`).
fn facet_field(name: &str) -> Option<&str> {
    name.rsplit_once('　')
        .map(|(_, b)| b.trim())
        .or_else(|| name.rsplit_once(' ').map(|(_, b)| b.trim()))
        .map(|v| {
            let v = v.trim_start_matches('#');
            let tail = v
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start();
            if tail.starts_with("再出現") {
                tail
            } else {
                v.trim_start_matches('の')
            }
        })
        .filter(|b| !b.is_empty() && !b.chars().all(|c| c.is_ascii_digit()))
}
/// The kind of a record: `捕獲数` of `捕獲数・シラヌイ`.
fn facet_kind(name: &str) -> Option<&str> {
    name.split_once('・')
        .map(|(a, _)| a.trim())
        .map(|v| {
            if v.strip_prefix("ピン ")
                .is_some_and(|n| n.parse::<usize>().is_ok())
            {
                "ピン"
            } else {
                v
            }
        })
        .filter(|a| !a.is_empty())
}

fn facets_of(fields: &[Setting], rows: &[usize], cross_tab: bool) -> Vec<Facet> {
    const WAYS: [(&str, Grouping); 4] = [
        ("場所", |f| facet_place(&f.name)),
        ("種類", |f| facet_kind(&f.name)),
        ("対象", |f| {
            if f.section == "パルを見せる依頼" {
                let region = f
                    .key
                    .rsplit('/')
                    .next()?
                    .strip_prefix("Area_")?
                    .split_once('_')?
                    .0;
                return region.strip_suffix('1');
            }
            f.category.as_deref().or_else(|| facet_thing(&f.name))
        }),
        ("項目", |f| {
            if f.section == "拠点倉庫" || f.section == "ギルド倉庫" {
                return match f.key.rsplit('/').next()? {
                    "item" | "view" => Some("品物"),
                    "wear" => Some("耐久"),
                    "count" => Some("数量"),
                    _ => None,
                };
            }
            facet_field(&f.name)
        }),
    ];
    let mut out: Vec<Facet> = vec![];
    if rows.len() < 12 {
        return out;
    }
    let cross: [(&str, Grouping); 1] = [("分類", |f| Some(&f.section))];
    let ways = if cross_tab { &cross[..] } else { &WAYS[..] };
    for &(mut title, of) in ways {
        if title == "対象" && fields[rows[0]].section == "拠点倉庫" {
            title = "収納先";
        }
        if title == "対象" && fields[rows[0]].section == "建築物" {
            title = "建築の種類";
        }
        let mut values: Vec<(String, usize)> = vec![];
        let mut at: HashMap<&str, usize> = HashMap::new();
        let mut covered = 0;
        for &i in rows {
            let Some(v) = of(&fields[i]) else {
                continue;
            };
            covered += 1;
            match at.get(v) {
                Some(&k) => values[k].1 += 1,
                None => {
                    at.insert(v, values.len());
                    values.push((v.to_owned(), 1));
                }
            }
        }
        if matches!(
            fields[rows[0]].section.as_str(),
            "ダンジョン"
                | "マップ"
                | "手持ちプリセット"
                | "野外イベント"
                | "フィールド"
                | "拠点・ギルド"
        ) && !cross_tab
        {
            values.retain(|(_, count)| *count > 1);
        }
        // Distinct categories may have the same row counts.
        if values.len() < 2
            || (title != "分類" && (covered * 2 < rows.len() || values.len() * 3 > covered))
        {
            continue;
        }
        out.push(Facet { title, of, values });
    }
    out
}

/// The kinds of row the list can be narrowed to.
const ONLY: [&str; 4] = ["すべて", "編集できる項目", "変更予定あり", "読み取り専用"];

/// The rail's groups, in order, and the tabs each holds by name. A tab
/// not named here goes under その他.
const GROUPS: [(&str, &[&str]); 5] = [
    (
        "プレイヤー",
        &[
            "プレイヤー",
            "バフ",
            "外見",
            "スキン",
            "位置",
            "テクノロジー",
            "収納拡張",
            "手持ちプリセット",
        ],
    ),
    (
        "パル",
        &["パルの状態", "パルの個性", "パルの回復", "作業の許可"],
    ),
    (
        "進行・依頼",
        &[
            "クエスト",
            "クエスト報酬",
            "NPC加入",
            "NPC報酬",
            "パルを見せる依頼",
            "遠征",
            "遠征先",
            "遠征候補",
            "実績",
            "記録",
            "ダンジョン",
            "野外イベント",
            "マップ",
            "フィールド",
        ],
    ),
    (
        "拠点・ギルド",
        &[
            "拠点・ギルド",
            "研究",
            "ギルド移行",
            "拠点倉庫",
            "ギルド倉庫",
            "建築物",
            "建築移設",
            "配置交換",
            "設備",
            "設備の解体",
            "設備の新設",
            "一括塗装",
            "建築色",
            "看板",
        ],
    ),
    (
        "ワールド",
        &["ワールド", "共通設定", "ローカル", "保存内訳"],
    ),
];

fn group_of(name: &str) -> &'static str {
    GROUPS
        .iter()
        .find(|(_, tabs)| tabs.contains(&name))
        .map_or("その他", |(g, _)| g)
}

fn slot_default<'a>(field: &'a Setting, defaults: &'a Values) -> &'a String {
    defaults.get(&field.key).unwrap_or(&field.value)
}

// Inventory::edit uses one unit and full durability on replacement.
// Keep those defaults separate from explicit edits, including an explicit
// request for the same quantity or wear as the previous item.
fn stage_setting(
    field: &Setting,
    value: String,
    changes: &mut Values,
    defaults: &mut Values,
    limits: &pal_edit::save::ItemLimits,
    fields: &[Setting],
) -> Result<()> {
    let reset = *slot_default(field, defaults) == value;
    if !reset {
        field.check_with_limit(&value, field.pending_limit(changes, limits, fields))?;
    }
    if field.key.starts_with("inventory/")
        && let Some(base) = field.key.strip_suffix("/item")
    {
        let count = format!("{base}/count");
        let wear = format!("{base}/wear");
        if value == "-" && !reset {
            for key in [count, wear] {
                changes.remove(&key);
                defaults.insert(key, "0".into());
            }
        } else if reset {
            for key in [count, wear] {
                defaults.remove(&key);
                if value == "-"
                    || changes
                        .get(&key)
                        .is_some_and(|v| fields.iter().any(|f| f.key == key && &f.value == v))
                {
                    changes.remove(&key);
                }
            }
        } else {
            let Some(&(_, durability)) = limits.get(&value.to_ascii_lowercase()) else {
                anyhow::bail!("品物の上限を確認できません");
            };
            defaults.insert(count, "1".into());
            defaults.insert(wear, durability.to_string());
        }
    }
    if reset {
        changes.remove(&field.key);
    } else {
        changes.insert(field.key.clone(), value);
    }
    Ok(())
}

impl Console {
    /// The open tab, for the screen's entrance.
    pub(crate) fn tab_index(&self) -> usize {
        self.tab
    }
}

fn event_action(field: &Setting) -> Option<&'static str> {
    if field.key.starts_with("player/join/") {
        Some("加入会話まで進める")
    } else if field.key.starts_with("player/claim/") {
        Some("加入を確定する")
    } else if field.key.starts_with("quest/claim/") {
        Some("最終報告と報酬の受領")
    } else if field.key.starts_with("player/return/") {
        Some("ペアをボックスへ戻す")
    } else if field.key == "egg/claim" {
        Some("タマゴと設計図を受け取る")
    } else if field
        .key
        .starts_with("exploration/record/NpcItemTradeFlag/")
        || field
            .key
            .starts_with("exploration/record/NPCAchivementRewardFlag/")
    {
        Some("報酬を受け取る")
    } else {
        None
    }
}

fn inactive_tool(id: impl Into<ElementId>, icon: Icon, label: String, t: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Image)
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .child(icon.view(Icon::TOOL, t.disabled))
        .aria_label(tr(label.clone()))
        .hint(t, label)
}
// Preserve the target and the consequences when focus moves from the
// current field to an individual candidate. Clearing or keeping an item
// does not create a new stack.
fn choice_note(field: &Setting, candidate: Option<&str>) -> Option<SharedString> {
    let note = if field.key.starts_with("inventory/") && field.key.ends_with("/item") {
        if candidate.is_some_and(|v| v == "-" || v == field.value) {
            return None;
        }
        field.detail.rsplit('　').next()?
    } else if field.key.starts_with("structures/dismantle/") && candidate != Some("keep") {
        description(field)
    } else {
        return None;
    };
    if note.is_empty() {
        return None;
    }
    Some(if candidate.is_some() {
        format!("{}　{}", tr(field.name.clone()), tr(note.to_owned())).into()
    } else {
        tr(note.to_owned())
    })
}

fn description(field: &Setting) -> &str {
    if field.key.starts_with("inventory/") && field.key.ends_with("/view") {
        return field
            .detail
            .rsplit_once('　')
            .map_or(&field.detail, |(desc, _)| desc);
    }
    let tail = match field.section.as_str() {
        "パルを見せる依頼" => "　対象ID=",
        "NPC報酬" => "　報酬ID=",
        "NPC加入" => "　NPC ID=",
        _ => return &field.detail,
    };
    field
        .detail
        .rsplit_once(tail)
        .map_or(&field.detail, |(text, _)| text)
}
fn label(field: &Setting, value: &str) -> String {
    if field.key == player_ui::SWAP {
        return if value.is_empty() {
            "指定なし".into()
        } else {
            player_ui::swap_label(value)
        };
    }
    if field.key.starts_with("condition/") && field.key.ends_with("/IsRarePal") {
        return if value == "1" {
            "希少個体"
        } else {
            "通常個体"
        }
        .into();
    }
    if field.key.starts_with("structures/lock/") {
        return if value == "1" {
            "施錠中"
        } else {
            "解錠済み"
        }
        .into();
    }
    if field.key.starts_with("condition/")
        && field.key.ends_with("/Hp")
        && let Ok(hp) = value.parse::<i64>()
    {
        return format!("{:.3} HP", hp as f64 / 1000.);
    }
    if field.key.starts_with("inventory/") && field.key.ends_with("/item") && value == "-" {
        return "空き".into();
    }
    if field.key.starts_with("structures/coat/") && value == "clear" {
        return "未塗装".into();
    }
    if field.key.starts_with("structures/build/") && value.is_empty() {
        return "予定なし".into();
    }
    if field.key.starts_with("structures/move/")
        && value.contains('.')
        && let Ok(n) = value.parse::<f64>()
    {
        return format!("{n:.2}");
    }
    if field.section == "パルを見せる依頼" {
        match value {
            "0" => return "未達成".into(),
            "1" => return "受領済み".into(),
            "order" => {
                return if field.value == "order" {
                    "受注済み"
                } else {
                    "受注予定"
                }
                .into();
            }
            _ => {}
        }
    }
    if matches!(field.control, Control::ReadOnly) {
        if field.key.starts_with("player/join/") && field.detail.contains("　加入ペア確認済み")
        {
            return "加入済み".into();
        }
        if field.key.starts_with("player/stage/")
            && let Ok(n) = value.parse::<u16>()
        {
            return format!("第{}段階", u32::from(n) + 1);
        }
        if field.key.starts_with("player/active/") && matches!(value, "0" | "1") {
            return if value == "1" { "達成" } else { "未達成" }.into();
        }
    }
    if event_action(field).is_some() {
        if matches!(field.control, Control::Toggle) {
            return if value == "1" {
                "反映予定"
            } else {
                "未指定"
            }
            .into();
        }
        if matches!(field.section.as_str(), "NPC報酬" | "クエスト報酬") && value == "1" {
            return "受領済み".into();
        }
        if matches!(value, "0" | "1") {
            return if field.key.starts_with("player/join/") && value == "1" {
                "会話待ち"
            } else {
                "保護"
            }
            .into();
        }
    }
    match &field.control {
        Control::Fog(mask) => mask.label(value),
        Control::Choice(c) => c
            .iter()
            .find(|(k, _)| k == value)
            .map(|v| v.1.clone())
            .unwrap_or_else(|| value.into()),
        Control::Toggle => {
            if value == "1" {
                "ON".into()
            } else {
                "OFF".into()
            }
        }
        _ => value.into(),
    }
}
impl Editor {
    /// The pal a choice names: a pal shown for a request, or one of a
    /// party preset's slots.
    fn choice_pal(&self, s: &Session, c: &Console, field: usize, key: &str) -> Option<usize> {
        if key.len() != 32 {
            return None;
        }
        let f = &c.fields[field];
        if f.section == "パルを見せる依頼" {
            s.world.pals.iter().position(|p| {
                p.location == Location::Party
                    && p.player == Some(s.player)
                    && p.selection_id() == key
            })
        } else if f.key.starts_with("condition/preset/") {
            s.world.pals.iter().position(|p| p.setting_id() == key)
        } else {
            None
        }
    }

    /// The picture of a choice, where the game has one: the item or dish,
    /// the pal, the species a skin or a rescued pal belongs to, a character
    /// maker choice or swatch.
    pub(super) fn choice_face(
        &self,
        s: &Session,
        c: &Console,
        field: usize,
        key: &str,
        size: f32,
    ) -> Option<AnyElement> {
        let k = &c.fields[field].key;
        if (k.starts_with("inventory/")
            || k.ends_with("/buff/food")
            || k.starts_with("player/outfit/"))
            && let Some(pic) = c.item_picture(key)
        {
            return Some(
                div()
                    .relative()
                    .flex_none()
                    .size(px(size))
                    .when_some(self.rarity_mark(key, size * 0.2), |d, mark| d.child(mark))
                    .child(
                        img(fitted(pic, size))
                            .size(px(size))
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
            );
        }
        if let Some(j) = self.choice_pal(s, c, field, key) {
            return Some(self.icon(s, j, size).into_any_element());
        }
        // A camp's work mode and battle mode, by the game's own symbols.
        let mode = if k.ends_with("/workhard") {
            [
                Icon::WorkRelax,
                Icon::WorkNormal,
                Icon::WorkHard,
                Icon::WorkVeryHard,
            ]
            .get(key.parse::<usize>().unwrap_or(9))
            .copied()
        } else if k.starts_with("exploration/") && k.ends_with("/battle") {
            match key {
                "0" => Some(Icon::CampAlarm),
                "1" => Some(Icon::CampWork),
                _ => None,
            }
        } else {
            None
        };
        if let Some(icon) = mode {
            return Some(icon.view(size * 0.8, self.colors.fg).into_any_element());
        }
        // A character maker swatch: its colour, in a bordered square.
        if k.ends_with("/swatch")
            && let Some(hex) = key.split(':').nth(1)
            && let Ok(colour) = u32::from_str_radix(hex, 16)
        {
            return Some(
                div()
                    .flex_none()
                    .size(px(size))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(self.colors.line))
                    .bg(rgb(colour))
                    .into_any_element(),
            );
        }
        if let Some(look) = [
            "BodyMeshName",
            "HeadMeshName",
            "HairMeshName",
            "EyeMaterialName",
        ]
        .into_iter()
        .find(|f| k == &format!("player/{f}"))
        .or_else(|| (k == "player/look/preset").then_some("preset"))
            && let Some(pic) = c.view.art.icon(&format!("look/{look}/{key}"))
        {
            return Some(
                img(pic.clone())
                    .size(px(size))
                    .flex_none()
                    .rounded(px(4.))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
            );
        }
        let species = if k.ends_with("/SkinName") {
            key.split("_Skin").next().filter(|_| key.contains("_Skin"))
        } else if k.starts_with("events/rescue/") {
            key.split('/').nth(1)
        } else {
            None
        }?;
        Some(self.pal_face(species, size).into_any_element())
    }
}

fn party_report(before: &World, after: &World, player: usize, game: &Game) -> Vec<Detail> {
    let mut result = vec![];
    for p in before
        .pals
        .iter()
        .filter(|p| p.location == Location::Party && p.player == Some(player))
    {
        let id = p.selection_id();
        let Some(next) = after.pals.iter().find(|v| {
            v.location == Location::Party && v.player == Some(player) && v.selection_id() == id
        }) else {
            continue;
        };
        let a = &p.stats;
        let b = &next.stats;
        let gain = b.exp.unwrap_or(0) - a.exp.unwrap_or(0);
        if gain <= 0 {
            continue;
        }
        let name = if a.training.nickname.is_empty() {
            game.assets
                .character(&p.id, p.npc.as_deref())
                .unwrap_or_else(|| p.id.clone())
        } else {
            a.training.nickname.clone()
        };
        let mut changes = vec![
            Change::set("Lv.", a.level.unwrap_or(1), b.level.unwrap_or(1)),
            Change::set("経験値", a.exp.unwrap_or(0), b.exp.unwrap_or(0)),
        ];
        for skill in b.learned.iter().filter(|s| !a.learned.contains(s)) {
            changes.push(Change::Add {
                what: "習得".into(),
                name: game.assets.action(skill).unwrap_or_else(|| skill.clone()),
                skill: Some((skill.clone(), false)),
            });
        }
        let head = format!("手持ち {}　{}　経験値 +{}", p.slot, name, gain);
        result.push((p.slot, Detail::new("連動", head, changes)));
    }
    result.sort_by_key(|(slot, _)| *slot);
    result.into_iter().map(|(_, line)| line).collect()
}
fn changes_report(
    before: &[Setting],
    after: &[Setting],
    changes: &Values,
    mut related: Vec<Detail>,
    plans: Option<(
        &pal_edit::save::structures::FloorPlan,
        &pal_edit::save::structures::FloorPlan,
    )>,
) -> JournalEntry {
    let mut remaining = after
        .iter()
        .map(|f| {
            (
                plans.and_then(|(_, p)| p.report_key(&f.key)).map_or_else(
                    || std::borrow::Cow::Borrowed(f.key.as_str()),
                    std::borrow::Cow::Owned,
                ),
                f,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut specified = Vec::new();
    for old in before {
        let object = plans.and_then(|(p, _)| p.report_key(&old.key));
        let updated = remaining.remove(object.as_deref().unwrap_or(&old.key));
        if let Some(value) = changes.get(&old.key) {
            let result = if value == "1" && old.key.starts_with("player/return/") {
                "ボックスへ移動済み".into()
            } else if value == "1" && old.key.starts_with("player/claim/") {
                "NPC と相棒が加入".into()
            } else if value == "1" && old.key.starts_with("quest/claim/") {
                "報告・報酬受領済み".into()
            } else if old.section == "パルを見せる依頼" && value.len() == 32 {
                format!("{} を見せて報酬を受領済み", label(old, value))
            } else if matches!(old.control, Control::Fog(_))
                && value.starts_with("area/")
                && let Some(f) = updated
            {
                format!("{} （{}）", label(f, &f.value), label(old, value))
            } else {
                updated
                    .filter(|f| &f.value == value)
                    .map_or_else(|| label(old, value), |f| label(f, value))
            };
            specified.push(Detail::new(
                "指定",
                format!("{}　{}", old.section, old.name),
                vec![Change::set("", label(old, &old.value), result)],
            ));
        } else if let Some(f) = updated
            && object.is_none()
            && f.name != old.name
        {
            related.push(Detail::new(
                "連動",
                old.section.clone(),
                vec![Change::set(
                    "",
                    format!("{}　{}", old.name, label(old, &old.value)),
                    format!("{}　{}", f.name, label(f, &f.value)),
                )],
            ));
        } else if updated.is_none_or(|f| f.value != old.value) {
            let change = match updated {
                Some(f) => Change::set("", label(old, &old.value), label(f, &f.value)),
                None => Change::Remove {
                    what: String::new(),
                    name: label(old, &old.value),
                    skill: None,
                },
            };
            related.push(Detail::new(
                "連動",
                format!("{}　{}", old.section, old.name),
                vec![change],
            ));
        }
    }
    for f in remaining.values() {
        related.push(Detail::new(
            "連動",
            format!("{}　{}", f.section, f.name),
            vec![Change::Add {
                what: String::new(),
                name: label(f, &f.value),
                skill: None,
            }],
        ));
    }
    // The first setting with its values, so the row says what changed
    // without being opened.
    let first = before
        .iter()
        .find_map(|f| changes.get(&f.key).map(|v| (f, v)))
        .map_or_else(String::new, |(f, v)| {
            if f.key == player_ui::SWAP {
                format!("{}　{}", f.name, label(f, v))
            } else {
                format!("{}　{} から {}", f.name, label(f, &f.value), label(f, v))
            }
        });
    let title = format!(
        "設定 {} 件　連動 {} 件　{}{}",
        specified.len(),
        related.len(),
        first,
        if specified.len() > 1 { " ほか" } else { "" }
    );
    specified.extend(related);
    JournalEntry {
        title,
        details: specified.into(),
    }
}
impl Console {
    fn new(
        source: Arc<World>,
        fields: Vec<Setting>,
        art: Arc<Artwork>,
        g: &Game,
        player: usize,
    ) -> Self {
        let mut tabs: Vec<(String, Vec<usize>)> = Vec::new();
        let mut index = Vec::with_capacity(fields.len());
        for (i, f) in fields.iter().enumerate() {
            if let Some((_, v)) = tabs.iter_mut().find(|v| v.0 == f.section) {
                v.push(i);
            } else {
                tabs.push((f.section.clone(), vec![i]));
            }
            let value = label(f, &f.value);
            let mut searchable =
                format!("{} {} {} {} {}", f.section, f.name, f.detail, f.key, value);
            for word in [f.section.as_str(), &f.name, &f.detail, &value] {
                if let Some(t) = pal_edit::i18n::tr(word) {
                    searchable.push('\n');
                    searchable.push_str(&t);
                }
            }
            index.push(searchable.to_lowercase());
        }
        if let Some((_, rows)) = tabs.iter_mut().find(|(name, _)| name == "NPC報酬") {
            rows.sort_by_key(|&i| fields[i].key != "egg/claim");
        }
        for section in ["パルを見せる依頼", "NPC報酬", "クエスト報酬"] {
            if let Some(i) = tabs.iter().position(|(name, _)| name == section)
                && tabs.iter().any(|(name, _)| name == "クエスト")
            {
                let entry = tabs.remove(i);
                let pos = tabs
                    .iter()
                    .position(|(name, _)| name == "クエスト")
                    .unwrap();
                tabs.insert(pos + 1, entry);
            }
        }
        // The player's own sections become one page, shown first.
        let mut mine = vec![];
        tabs.retain(|(name, rows)| {
            let take = player_ui::SECTIONS.contains(&name.as_str());
            if take {
                mine.extend(rows.iter().copied());
            }
            !take
        });
        let player_keys = mine
            .iter()
            .copied()
            .chain(
                fields
                    .iter()
                    .position(|f| f.key == "exploration/options/ItemWeightRate"),
            )
            .map(|i| (fields[i].key.clone(), i))
            .collect::<HashMap<_, _>>();
        let buffs = buff_ui::rows(&fields, &source.pals);
        let dishes = buffs
            .iter()
            .filter_map(|r| match &fields[r.food].control {
                Control::Choice(opts) => Some(opts.iter().map(|(id, _)| id.clone())),
                _ => None,
            })
            .flatten()
            .collect::<std::collections::BTreeSet<_>>();
        let held = mine
            .iter()
            .map(|&i| &fields[i])
            .filter(|f| {
                f.key.starts_with("inventory/")
                    && (f.key.ends_with("/item") || f.key.ends_with("/view"))
            })
            .map(|f| player_ui::item_id(f, &f.value))
            .chain(dishes)
            .chain(
                // The outfits sit on the 外見 page, outside the player's own.
                fields
                    .iter()
                    .filter(|f| {
                        f.key.starts_with("inventory/key/") || f.key.starts_with("player/outfit/")
                    })
                    .filter_map(|f| match &f.control {
                        Control::Choice(opts) => Some(opts.iter().map(|(id, _)| id.clone())),
                        _ => None,
                    })
                    .flatten()
                    .collect::<std::collections::BTreeSet<_>>(),
            )
            .chain(skill_preset_ui::item_preset_ids())
            .filter(|v| v != "-" && !v.is_empty())
            .collect::<Vec<_>>();
        // An outfit row may be named by the item's actor: shown by the
        // item's picture all the same.
        let outfit_items = pal_edit::save::outfit_items(g);
        let held: Vec<String> = held
            .into_iter()
            .flat_map(|id| {
                let item = outfit_items.get(&id).filter(|i| **i != id).cloned();
                std::iter::once(id).chain(item)
            })
            .collect();
        let mut items = item_pictures(g, held.iter().map(String::as_str));
        for (row, item) in &outfit_items {
            if row != item
                && let Some(pic) = items.get(item).cloned()
            {
                items.insert(row.clone(), pic);
            }
        }
        for pal in held.iter().filter_map(|id| player_ui::taught(id)) {
            if let Ok(face) = g.assets.portrait(pal, None) {
                items.insert(format!("pal:{pal}"), image_source(face));
            }
        }
        if !mine.is_empty() {
            mine.sort_unstable();
            tabs.insert(0, (player_ui::TAB.into(), mine));
        }
        tabs.push(("横断検索".into(), (0..fields.len()).collect()));
        tabs.push(("変更予定".into(), vec![]));
        let last = tabs.len() - 2;
        let facets: Vec<Arc<Vec<Facet>>> = tabs
            .iter()
            .enumerate()
            .map(|(n, (_, rows))| {
                Arc::new(if n <= last {
                    facets_of(&fields, rows, n == last)
                } else {
                    vec![]
                })
            })
            .collect();
        let narrow = vec![None; facets[0].len()];
        let plan = source.floor_plan(player, g).ok();
        let view = Viewer::new(art, g, &fields, &mut index, plan);
        let mut console = Self {
            limits: pal_edit::save::item_limits(g).unwrap_or_default(),
            slot_defaults: Values::new(),
            item_preview: None,
            view,
            active: tabs.first().and_then(|(_, rows)| rows.first().copied()),
            source,
            fields: fields.into(),
            tabs,
            index,
            tab: 0,
            page: 0,
            picking: false,
            input_field: None,
            return_to_input: Default::default(),
            rail_counts: Vec::new(),
            saved_query: String::new(),
            saved_page: 0,
            changes: Values::new(),
            matched: Default::default(),
            player_keys,
            items,
            wanted_items: Default::default(),
            requested_items: Default::default(),
            swap_from: None,
            key_filter: 0,
            key_catalog: Default::default(),
            acceptance: Default::default(),
            buffs,
            buff_group: 0,
            folded: Default::default(),
            only: 0,
            facets,
            narrow,
        };
        console.rail_counts = console
            .tabs
            .iter()
            .map(|(name, group)| console.rail_count(name, group))
            .collect();
        console
    }
    pub(crate) fn has_unapplied_input(&self) -> bool {
        !self.changes.is_empty() || self.item_preview.is_some()
    }

    pub(super) fn apply_count(&self) -> usize {
        self.item_preview
            .as_ref()
            .map_or(self.changes.len(), |p| p.plan.rows.len())
    }

    pub(super) fn item_picture(&self, key: &str) -> Option<&Arc<RenderImage>> {
        let pic = self.items.get(key);
        if pic.is_none() && !matches!(key, "" | "-") && !self.requested_items.contains(key) {
            self.wanted_items.borrow_mut().insert(key.to_owned());
        }
        pic
    }

    pub(super) fn value(&self, i: usize) -> &str {
        let f = &self.fields[i];
        self.changes
            .get(&f.key)
            .unwrap_or_else(|| slot_default(f, &self.slot_defaults))
    }
    fn paint_label(&self, field: &Setting, key: &str, current: String) -> String {
        if field.key.starts_with("structures/coat/")
            && let Ok(slot) = key.parse::<u8>()
            && let Some(color) = self.changes.get(&format!("structures/palette/{slot}"))
        {
            return format!("色 {slot:02}　{color}");
        }
        current
    }
    fn display(&self, i: usize) -> String {
        let field = &self.fields[i];
        let key = self.value(i);
        let text = label(field, key);
        if key == field.value {
            text
        } else {
            self.paint_label(field, key, text)
        }
    }
    fn set(&mut self, i: usize, v: String) -> Result<()> {
        let f = &self.fields[i];
        let v = f.normalize(&v);
        if self.moved_slot(i) && f.value != v {
            anyhow::bail!("入れ替え予定の枠は編集できません");
        }
        if self.needs_item(i) && v != f.value {
            anyhow::bail!("先に品物を選んでください");
        }
        if self.needs_dish(i) && v != f.value && v != "0" {
            anyhow::bail!("先に料理を選んでください");
        }
        if let Control::Fog(mask) = &f.control {
            self.view.update_mask(i, mask, &v)?;
        }
        if f.value == v
            && let Some(row) = self.buffs.iter().find(|r| r.food == i)
        {
            self.changes.remove(&self.fields[row.time].key);
        }
        stage_setting(
            f,
            v,
            &mut self.changes,
            &mut self.slot_defaults,
            &self.limits,
            &self.fields,
        )?;
        self.refresh();
        Ok(())
    }
    fn matches_words(&self, i: usize, words: &[&str]) -> bool {
        let mut pending = None;
        words.iter().all(|word| {
            self.index[i].contains(word)
                || (self.changed(i)
                    && pending
                        .get_or_insert_with(|| {
                            let label = self.display(i);
                            format!(
                                "{} {} {}",
                                self.value(i),
                                label,
                                pal_edit::i18n::tr(&label).unwrap_or_default()
                            )
                            .to_lowercase()
                        })
                        .contains(word))
        })
    }

    fn matching_rows(&self, query: &str) -> Arc<Vec<usize>> {
        let fields = &self.tabs[self.tab].1;
        let words = query.split_whitespace().collect::<Vec<_>>();
        let key: MatchKey = (self.tab, query.to_owned(), self.narrow.clone(), self.only);
        let hit = self
            .matched
            .borrow()
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, rows)| rows.clone());
        if let Some(rows) = hit {
            rows
        } else {
            let rows = fields
                .iter()
                .copied()
                .filter(|&i| self.matches_words(i, &words))
                .filter(|&i| {
                    self.facets[self.tab]
                        .iter()
                        .zip(&self.narrow)
                        .all(|(f, want)| {
                            want.as_deref()
                                .is_none_or(|w| (f.of)(&self.fields[i]) == Some(w))
                        })
                })
                .filter(|&i| {
                    let read = matches!(self.fields[i].control, Control::ReadOnly);
                    match self.only {
                        1 => !read,
                        2 => self.changed(i),
                        3 => read,
                        _ => true,
                    }
                })
                .collect::<Vec<_>>();
            let rows = Arc::new(rows);
            *self.matched.borrow_mut() = Some((key, rows.clone()));
            rows
        }
    }

    fn list_on(&self) -> bool {
        !(self.picking
            || self.item_preview.is_some()
            || self.map_on()
            || self.player_on()
            || self.buff_on()
            || self.tech_on()
            || self.lab_on()
            || self.route_on())
    }

    pub(super) fn sync_list(&mut self, query: &str) {
        if !self.list_on() {
            return;
        }
        let rows = self.matching_rows(&query.to_lowercase());
        self.page = self.page.min(rows.len().saturating_sub(1) / CHUNK);
        let shown = &rows[self.page * CHUNK..];
        if !self
            .active
            .is_some_and(|id| shown.iter().take(CHUNK).any(|i| *i == id))
        {
            self.active = shown.first().copied();
        }
    }

    fn refresh(&mut self) {
        self.matched.get_mut().take();
        self.acceptance.get_mut().take();
        self.tabs.last_mut().unwrap().1 = self
            .fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| self.changes.contains_key(&f.key).then_some(i))
            .collect();
    }
}
/// A row laid on the game's banner for what it lists, as the game's
/// expedition stage list does: the picture faint behind the row, the
/// left kept nearly solid so the text reads on every banner.
fn banner_behind(row: Stateful<Div>, pic: Arc<RenderImage>, t: Palette) -> Stateful<Div> {
    let wash = |ink: u32| {
        linear_gradient(
            90.,
            linear_color_stop(skill_ui::with_alpha(ink, 0.97), 0.),
            linear_color_stop(skill_ui::with_alpha(ink, 0.74), 1.),
        )
    };
    row.relative()
        .overflow_hidden()
        .group("banner-row")
        .child(
            img(pic)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(wash(t.surface))
                .group_hover("banner-row", move |s| s.bg(wash(t.hover))),
        )
}

fn swatch(t: Palette, field: &Setting, text: &str) -> Option<Div> {
    if !field.key.starts_with("structures/coat/") && !field.key.starts_with("structures/palette/") {
        return None;
    }
    let hex = text.split_whitespace().next_back()?.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let color = u32::from_str_radix(hex, 16).ok()?;
    Some(
        div()
            .flex_none()
            .size(px(18.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(t.border_hover))
            .bg(rgb(color)),
    )
}
// Names and signs belong to the save, even if the full text or a
// fragment of it also occurs in the editor's translation catalog.
fn custom_text(f: &Setting) -> bool {
    f.key.starts_with("structures/sign/")
        || (f.key.starts_with("exploration/level/camp/") && f.key.ends_with("/title"))
}

fn display_value(t: Palette, f: &Setting, value: String, ink: u32) -> Div {
    if custom_text(f) {
        return verbatim(value, 13., ink).whitespace_normal();
    }
    let color = swatch(t, f, &value);
    if let Some(square) = color {
        row().gap_2().child(square).child(note(value, ink))
    } else {
        note(value, ink)
    }
}
/// What opening the player and world screens gathered, to open them
/// again at once while nothing they depend on has changed.
pub(crate) struct SettingsCache {
    key: (usize, usize, usize, Mode),
    edits: BTreeMap<usize, Stats>,
    world: Arc<World>,
    fields: Vec<Setting>,
    /// The page itself, built ahead while the list was shown.
    ready: Option<Box<Console>>,
}

/// The inputs of the player and world page, taken from the editor so
/// they can be read on another thread.
struct SettingsSource {
    world: Arc<World>,
    edits: BTreeMap<usize, Stats>,
    player: usize,
    game: Arc<Game>,
    mode: Mode,
    art: Option<Arc<Artwork>>,
    key: (usize, usize, usize, Mode),
    hit: Option<(Arc<World>, Vec<Setting>)>,
}

impl SettingsSource {
    /// The fields and the map art, read side by side.
    fn prepare(self) -> Result<(SettingsCache, Arc<Artwork>)> {
        let Self {
            world,
            edits,
            player,
            game,
            mode,
            art,
            key,
            hit,
        } = self;
        let (read, art) = std::thread::scope(|scope| {
            let art = scope.spawn(|| art.unwrap_or_else(|| Arc::new(Artwork::load(&game))));
            let read = match hit {
                Some(hit) => Ok(hit),
                None => (|| {
                    let w = if edits.is_empty() {
                        world
                    } else {
                        Arc::new(world.materialize(&game, mode, &edits)?)
                    };
                    let fields = w.settings(player, &game, mode)?;
                    Ok::<_, anyhow::Error>((w, fields))
                })(),
            };
            (
                read,
                art.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            )
        });
        let (world, fields) = read?;
        Ok((
            SettingsCache {
                key,
                edits,
                world,
                fields,
                ready: None,
            },
            art,
        ))
    }
}

impl Editor {
    /// What the player and world page is built from, for the session as
    /// it stands, and whether the kept copy still matches it.
    fn settings_source(&self) -> Option<SettingsSource> {
        let s = self.data.as_ref()?;
        let game = self.game.clone()?;
        let key = (
            Arc::as_ptr(&s.world) as usize,
            Arc::as_ptr(&game) as usize,
            s.player,
            self.mode,
        );
        let hit = self
            .settings_cache
            .as_ref()
            .filter(|c| c.key == key && c.edits == s.edits)
            .map(|c| (c.world.clone(), c.fields.clone()));
        Some(SettingsSource {
            world: s.world.clone(),
            edits: s.edits.clone(),
            player: s.player,
            game,
            mode: self.mode,
            art: self.atlas.clone(),
            key,
            hit,
        })
    }
    /// Collect missing pictures as the list is drawn, then load a page at a time.
    pub(crate) fn load_setting_pictures(&mut self, cx: &mut Context<Self>) {
        let (Panel::Settings(c), Some(g)) = (&mut self.panel, self.game.clone()) else {
            return;
        };
        let wanted = std::mem::take(c.wanted_items.get_mut());
        if wanted.is_empty() {
            return;
        }
        c.requested_items.extend(wanted.iter().cloned());
        let fields = Arc::downgrade(&c.fields);
        let task = cx
            .background_spawn(async move { item_pictures(&g, wanted.iter().map(String::as_str)) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            settle(&this, cx, move |e, cx| {
                if let Panel::Settings(c) = &mut e.panel
                    && fields.ptr_eq(&Arc::downgrade(&c.fields))
                    && !found.is_empty()
                {
                    c.items.extend(found);
                    cx.notify();
                }
            })
            .await;
        })
        .detach();
    }

    /// Prepare the settings view after the save opens.
    pub(crate) fn warm_settings(&mut self, cx: &mut Context<Self>) {
        let Some(src) = self.settings_source() else {
            return;
        };
        if src.hit.is_some() && src.art.is_some() {
            return;
        }
        let (game, player) = (src.game.clone(), src.player);
        let task = cx.background_spawn(async move {
            let (mut cache, art) = src.prepare()?;
            let page = Console::new(
                cache.world.clone(),
                cache.fields.clone(),
                art.clone(),
                &game,
                player,
            );
            cache.ready = Some(Box::new(page));
            anyhow::Ok((cache, art))
        });
        cx.spawn(async move |this, cx| {
            let Ok((cache, art)) = task.await else {
                return;
            };
            let _ = this.update(cx, |e, _| {
                if e.atlas.is_none() {
                    e.atlas = Some(art);
                }
                let current = e.settings_source().map(|s| s.key);
                let kept = e.settings_cache.as_ref().map(|c| c.key);
                if current == Some(cache.key) && kept != current {
                    e.settings_cache = Some(cache);
                }
            });
        })
        .detach();
    }
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let Some(src) = self.settings_source() else {
            return;
        };
        // Built ahead: open at once.
        if src.hit.is_some()
            && let Some(page) = self.settings_cache.as_mut().and_then(|c| c.ready.take())
        {
            self.show_settings(*page);
            return;
        }
        self.run(
            cx,
            "プレイヤー・持ち物・ワールドのデータを照合しています…",
            move || {
                let (game, player) = (src.game.clone(), src.player);
                let (cache, art) = src.prepare()?;
                let c = Console::new(
                    cache.world.clone(),
                    cache.fields.clone(),
                    art,
                    &game,
                    player,
                );
                Ok((c, cache))
            },
            |e, (c, cache)| {
                e.settings_cache = Some(cache);
                e.show_settings(c);
            },
        );
    }
    fn show_settings(&mut self, mut c: Console) {
        self.filter.clear();
        self.notice = format!(
            "{} 項目　・　値を変更した後に「検査して反映」で安全ゲートを通してください",
            c.fields.len()
        );
        self.atlas = Some(c.view.art.clone());
        if let Some(reason) = c.view.art.data.warnings.first() {
            self.notice = format!("一部の地図データを表示できません　{reason}");
        }
        if let Some(key) = self.studio_jump() {
            if let Some(i) = c
                .fields
                .iter()
                .position(|f| f.key == key || f.key.starts_with(&key))
                && let Some(t) = c.tabs.iter().position(|(_, rows)| rows.contains(&i))
            {
                c.select_tab(t);
                c.active = Some(i);
                self.effects.show(Cue::Setting(i), self.animate);
                if c.fields[i].key == key {
                    self.filter.text = c.fields[i].name.clone();
                    c.sync_list(&self.filter.text);
                    c.active = Some(i);
                }
            } else {
                self.warn("該当なし".into());
            }
        }
        self.panel = Panel::Settings(Box::new(c));
    }
    pub(super) fn close_settings(&mut self) {
        if self.cancel_item_set() {
            return;
        }
        if let Panel::Settings(c) = &self.panel
            && (!c.changes.is_empty() || self.filter.naming)
            && !confirm("反映していない設定を破棄して一覧に戻りますか？")
        {
            return;
        }
        self.filter.clear();
        self.panel = Panel::Roster;
        self.notice = "パル一覧に戻りました".into();
        self.warning = false;
    }
    pub(super) fn warn_unapplied_world(&mut self) {
        if let Some(c) = self.pending_console() {
            let count = c.apply_count();
            self.warn(if count == 0 {
                "検査して反映".into()
            } else {
                format!("変更予定が {count} 件あります。先に「検査して反映」を押してください")
            });
        }
    }

    pub(super) fn review_pending_fields(&mut self) {
        if let Panel::Settings(c) = &mut self.panel
            && !self.filter.naming
            && c.item_preview.is_none()
        {
            self.filter.clear();
            c.select_tab(c.tabs.len() - 1);
            self.warning = false;
            self.notice.clear();
            return;
        }
        self.warn_unapplied_world();
    }

    pub(crate) fn player_view(&self) -> Option<PlayerView> {
        let Panel::Settings(c) = &self.panel else {
            return None;
        };
        Some(PlayerView {
            art: c.view.art.clone(),
            section: c.tabs[c.tab].0.clone(),
            key: c.active.map(|i| c.fields[i].key.clone()),
            query: if c.picking {
                c.saved_query.clone()
            } else {
                self.filter.text.clone()
            },
            page: if c.picking { c.saved_page } else { c.page },
            folded: c.folded.clone(),
            key_filter: c.key_filter,
            buff_group: c.buff_group,
        })
    }

    pub(crate) fn resume_player(&mut self, (page, query): (Box<Console>, String)) {
        self.settings_cache = None;
        self.panel = Panel::Settings(page);
        self.filter.clear();
        self.filter.text = query;
    }

    pub(super) fn apply_settings(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.panel,Panel::Settings(c) if c.item_preview.is_some()) {
            self.accept_item_set(cx);
            return;
        }
        if self.filter.naming {
            self.stage_input();
            if self.filter.naming {
                return;
            }
        }
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        if c.changes.is_empty() {
            self.warn("変更する値を選択してください".into());
            return;
        }
        let issues = pal_edit::save::settings::conflicts(&c.changes);
        if !issues.is_empty() {
            let n = issues.len();
            if let Panel::Settings(c) = &mut self.panel {
                self.filter.clear();
                c.only = 0;
                c.select_tab(c.tabs.len() - 1);
            }
            self.warn(format!(
                "一緒に反映できない組み合わせが {n} 件あります。変更予定を確認してください"
            ));
            return;
        }
        if c.changes
            .iter()
            .any(|(key, value)| key.starts_with("player/completed/") && value == "0")
            && !confirm(
                "完了記録を解除しますか？ ゲーム内で再受注・報酬の再取得が可能になる場合があります。",
            )
        {
            return;
        }
        if c.changes
            .get("options/bVoiceChatPushToTalk")
            .is_some_and(|v| v == "0")
            && !confirm(
                "すべてのワールドで「押して話す」をオフにしますか？\nボイスチャットが有効な場合、ボタンを押さずに音声が送信される可能性があります。",
            )
        {
            return;
        }
        let view = self.player_view().unwrap();
        let changes = c.changes.clone();
        let before = c.fields.clone();
        let w = c.source.clone();
        let s = self.data.as_ref().unwrap();
        let player = s.player;
        let focus = s
            .selection()
            .map(|_| s.pal())
            .map(|p| (p.player, p.location, p.slot));
        let path = s.dir.clone();
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        self.run(
            cx,
            "関連ファイルの整合性を検査し、連動する変更を確認しています…",
            move || {
                let (updated, after) = w.configure_checked(player, &g, mode, &changes)?;
                let selected = focus.and_then(|key| {
                    updated
                        .pals
                        .iter()
                        .position(|p| (p.player, p.location, p.slot) == key)
                });
                let plans = changes
                    .keys()
                    .any(|k| {
                        k.starts_with("structures/dismantle/") || k.starts_with("structures/build/")
                    })
                    .then(|| {
                        w.floor_plan(player, &g)
                            .ok()
                            .zip(updated.floor_plan(player, &g).ok())
                    })
                    .flatten();
                let entry = changes_report(
                    &before,
                    &after,
                    &changes,
                    party_report(&w, &updated, player, &g),
                    plans.as_ref().map(|(a, b)| (a.as_ref(), b.as_ref())),
                );
                let next = Session::from_world(Some(&g), &path, updated, false)?;
                let page = view.rebuild(next.world.clone(), &g, player, after);
                Ok((next, selected, entry, page))
            },
            move |e, (next, selected, entry, page)| {
                e.finish_action(next, selected, entry);
                e.resume_player(page);
            },
        );
    }
    fn setting_value(&mut self, i: usize, v: String) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        if c.fields[i].section == "能力値"
            && v != c.fields[i].value
            && let Ok(n) = c.fields[i].normalize(&v).parse::<i64>()
            && let Some(max) = c.point_cap(i, self.mode == Mode::Cheat)
            && n > max
            && n > c.value(i).parse().unwrap_or_default()
        {
            return self.warn(format!(
                "未使用ポイントと合計上限を確認してください。現在の上限は {max} です"
            ));
        }
        if let Err(err) = c.set(i, v) {
            self.warn(err.to_string());
            return;
        }
        self.warning = false;
        if let Some(issue) = pal_edit::save::settings::conflicts(&c.changes).first() {
            self.notice = issue.reason.into();
            return;
        }
        self.notice = "変更予定に反映しました。関連する条件は「検査して反映」で確認します".into();
    }
    pub(crate) fn stage_input(&mut self) {
        if !self.filter.naming || self.filter.composing() || self.busy {
            return;
        }
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let Some(i) = c.active else {
            return;
        };
        if c.input_field != Some(i) {
            self.stop_setting_input();
            return self.warn("入力対象が変わったため、値を反映しませんでした".into());
        }
        self.setting_value(i, self.filter.text.trim().to_owned());
        if !self.warning {
            self.stop_setting_input();
        }
    }
    pub(crate) fn stop_setting_input(&mut self) {
        if let Panel::Settings(c) = &mut self.panel {
            self.filter.clear();
            c.return_to_input.set(c.input_field.take());
            self.filter.text = std::mem::take(&mut c.saved_query);
            c.page = c.saved_page;
            c.picking = false;
        }
    }
    pub(crate) fn setting_query(&mut self) {
        if let Panel::Create(page) = &mut self.panel {
            page.search(&self.filter.text);
            return;
        }
        if let Panel::Settings(c) = &mut self.panel
            && !self.filter.naming
        {
            c.page = 0;
            c.view.search();
        }
    }
    fn setting_choice(&mut self, i: usize) {
        if let Panel::Settings(c) = &mut self.panel {
            c.active = Some(i);
            c.saved_query = std::mem::take(&mut self.filter.text);
            self.filter.clear();
            c.saved_page = c.page;
            c.page = 0;
            c.picking = true;
        }
    }
    fn setting_detail(&self, c: &Console, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let pane = col()
            .flex_none()
            .w(px(340.))
            .h_full()
            .gap_3()
            .p_4()
            .bg(rgb(t.surface));
        let Some(i) = c.active else {
            c.return_to_input.take();
            return pane.child(note(
                if c.tab + 1 == c.tabs.len() && c.changes.is_empty() {
                    "変更予定はありません"
                } else {
                    "左の一覧から項目を選択してください。"
                },
                t.dim,
            ));
        };
        if c.return_to_input.get().is_some_and(|id| id != i) {
            c.return_to_input.take();
        }
        let f = &c.fields[i];
        let v = c.value(i);
        if let Some(preview) = self.swapped_detail(c, i, cx) {
            return pane.child(preview);
        }
        let limit = f.pending_limit(&c.changes, &c.limits, &c.fields);
        let mut notices = col().gap_1().flex_none();
        if !c.picking && !self.filter.naming {
            let mut links = std::collections::BTreeSet::new();
            for problem in pal_edit::save::settings::conflicts(&c.changes) {
                notices = notices.child(note(problem.reason, t.gold));
                links.extend(problem.keys);
            }
            for key in links {
                if let Some(j) = c.fields.iter().position(|f| f.key == key) {
                    notices = notices.child(self.item_link(c, j, cx));
                }
            }
        }
        let mut details = col()
            .id(("setting-detail", i))
            .gap_3()
            .min_h_0()
            .flex_1()
            .scroll_y(("setting-detail", i))
            .child(notices)
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .when_some(c.icon(i, 51., t), |d, image| d.child(image))
                    .child(t.badge(f.section.clone(), t.dim))
                    .when(c.changed(i), |d| d.child(t.badge("変更予定", t.blue))),
            )
            .child(
                note(f.name.clone(), t.fg)
                    .text_size(font_px(17.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .when(limit.is_none() && !description(f).is_empty(), |d| {
                let desc = description(f);
                if desc.chars().count() > 38 && !matches!(f.control, Control::ReadOnly) {
                    d.child(t.help(
                        format!("setting-desc-{}", f.key),
                        "条件・連動する項目",
                        desc.to_owned(),
                        cx,
                    ))
                } else {
                    d.child(note(desc.to_owned(), t.dim))
                }
            })
            .when(f.section == "パルを見せる依頼", |d| {
                d.child(note(
                    "パルは手持ちに残り、経験値はプレイヤーのみ獲得します。",
                    t.dim,
                ))
            })
            .when(
                f.key.starts_with("quest/claim/")
                    || (f.key.starts_with("player/claim/")
                        && f.detail.contains("初回加入・基礎経験値")),
                |d| d.child(note("経験値はプレイヤーと現在の手持ちに入ります。", t.dim)),
            )
            .child(t.line())
            .child(txt("読み込み時の値", 12., t.dim).flex_none())
            .child(display_value(t, f, label(f, &f.value), t.fg));
        if !c.changed(i) && matches!(f.control, Control::Text(_) | Control::Number { .. }) {
            details = details.child(div().flex_none().h(px(48.)));
        }
        if c.changed(i) {
            details = details
                .child(txt("変更後", 12., t.dim).flex_none())
                .child(display_value(t, f, c.display(i), t.blue));
        }
        if c.needs_item(i) {
            details = details.child(note("先に品物を選んでください", t.dim));
        } else if c.needs_dish(i) {
            details = details.child(note("先に料理を選んでください", t.dim));
        } else {
            match &f.control {
                Control::Fog(_) => details = details.child(self.fog_controls(c, i, cx)),
                Control::Toggle => {
                    let action = if let Some(action) = event_action(f) {
                        if v == "1" {
                            "指定を取り消す"
                        } else {
                            action
                        }
                    } else if v == "1" {
                        "OFF にする"
                    } else {
                        "ON にする"
                    };
                    details = details.child(
                        t.button("toggle-value", action, t.fg, cx, move |e, _| {
                            let Panel::Settings(c) = &e.panel else {
                                return;
                            };
                            e.setting_value(i, if c.value(i) == "1" { "0" } else { "1" }.into());
                        })
                        .aria_label(tr(format!("{}　{}　{action}", f.name, c.display(i))))
                        .aria_description(tr(description(f).to_owned())),
                    );
                }
                Control::Choice(_) => {
                    if c.picking {
                        details = details.child(t.tool(
                            "stop-choice",
                            Icon::Close,
                            format!("{}　候補を閉じる", f.name),
                            t.fg,
                            cx,
                            |e, _| e.stop_setting_input(),
                        ));
                    } else {
                        details = details.child(
                            t.tool(
                                "choice",
                                Icon::List,
                                format!(
                                    "{}　{}　{}",
                                    f.name,
                                    c.display(i),
                                    if f.section == "パルを見せる依頼" {
                                        "依頼を受けて見せるパルを選択"
                                    } else {
                                        "候補から選択"
                                    }
                                ),
                                t.fg,
                                cx,
                                move |e, _| e.setting_choice(i),
                            )
                            .gap_2()
                            .child(
                                txt(
                                    if f.section == "パルを見せる依頼" {
                                        "依頼を受けて見せるパルを選択"
                                    } else {
                                        "候補から選択"
                                    },
                                    13.,
                                    t.fg,
                                )
                                .truncate(),
                            )
                            .aria_description(tr(description(f).to_owned()))
                            .w_full()
                            .bg(rgb(t.soft)),
                        );
                    }
                }
                Control::Number { .. } | Control::Text(_) => {
                    if let Control::Number { min, max, step } = f.control {
                        let max = if f.section == "能力値" {
                            c.point_cap(i, self.mode == Mode::Cheat)
                        } else {
                            limit
                        }
                        .unwrap_or(max)
                        .max(min);
                        details = details.child(note(format!("入力範囲　{min} 〜 {max}"), t.dim));
                        if !self.filter.naming {
                            let scale = if f.half_hours() { 2 } else { 1 };
                            let min = min.saturating_mul(scale);
                            let max = max.saturating_mul(scale);
                            let current = if scale == 2 {
                                (v.parse::<f64>().unwrap_or_default() * 2.).round() as i64
                            } else {
                                v.parse::<i64>().unwrap_or_else(|_| {
                                    v.parse::<f64>().unwrap_or_default().round() as i64
                                })
                            };
                            let label = if scale == 2 {
                                "0.5".to_string()
                            } else {
                                step.to_string()
                            };
                            let mut steps = row().gap_1().flex_wrap().flex_none();
                            for (j, (caption, x)) in [
                                ("最小".into(), min),
                                (
                                    format!("−{label}"),
                                    current.saturating_sub(step).clamp(min, max),
                                ),
                                (
                                    format!("+{label}"),
                                    current.saturating_add(step).clamp(min, max),
                                ),
                                ("最大".into(), max),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if current == x || (j == 2 && x < current) {
                                    let reason = format!("{}　{caption}　変更できません", f.name);
                                    let mut muted = div()
                                        .id(("set-num", j))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .h(px(32.))
                                        .aria_label(tr(reason.clone()))
                                        .hint(t, reason);
                                    muted = if j == 0 || j == 3 {
                                        muted.w(px(32.)).child(
                                            if j == 0 {
                                                Icon::ArrowDown
                                            } else {
                                                Icon::ArrowUp
                                            }
                                            .view(20., t.disabled),
                                        )
                                    } else {
                                        muted.px_3().child(txt(caption, 13., t.disabled))
                                    };
                                    steps = steps.child(muted);
                                    continue;
                                }
                                let x = if scale == 2 {
                                    (x as f64 / 2.).to_string()
                                } else {
                                    x.to_string()
                                };
                                let value = x.clone();
                                let change = move |e: &mut Editor, _: &mut Context<Editor>| {
                                    e.setting_value(i, value.clone())
                                };
                                steps = if j == 0 || j == 3 {
                                    steps.child(
                                        t.tool(
                                            ("set-num", j),
                                            if j == 0 {
                                                Icon::ArrowDown
                                            } else {
                                                Icon::ArrowUp
                                            },
                                            format!("{caption}　{x}"),
                                            t.fg,
                                            cx,
                                            change,
                                        )
                                        .aria_label(tr(
                                            format!("{}　{caption}　{x} にする", f.name),
                                        )),
                                    )
                                } else {
                                    steps.child(
                                        t.button(("set-num", j), caption.clone(), t.fg, cx, change)
                                            .aria_label(tr(format!(
                                                "{}　{caption}　{x} にする",
                                                f.name
                                            ))),
                                    )
                                };
                            }
                            details = details.child(steps);
                        }
                    }
                    if self.filter.naming {
                        details = details
                            .child(
                                row().flex_none().child(
                                    self.filter
                                        .view(window, t, true, "値を入力", cx)
                                        .aria_label(format!(
                                            "{}　{}",
                                            tr(f.name.clone()),
                                            tr("値を入力")
                                        ))
                                        .aria_description(tr(description(f).to_owned())),
                                ),
                            )
                            .child(
                                row()
                                    .gap_2()
                                    .flex_none()
                                    .child(t.tool(
                                        "cancel-value",
                                        Icon::Close,
                                        "取消",
                                        t.dim,
                                        cx,
                                        |e, _| e.stop_setting_input(),
                                    ))
                                    .child(t.tool(
                                        "set-value",
                                        Icon::Check,
                                        "値を確定",
                                        t.fg,
                                        cx,
                                        |e, _| e.stage_input(),
                                    )),
                            );
                    } else {
                        let initial = v.to_owned();
                        details = details.child(
                            act("edit-value", cx, |_, _| {})
                                .h(px(32.))
                                .bg(rgb(t.soft))
                                .border_1()
                                .border_color(rgb(t.line))
                                .on_click(cx.listener(move |e, _, win, cx| {
                                    if !e.busy
                                        && let Panel::Settings(c) = &mut e.panel
                                    {
                                        c.input_field = Some(i);
                                        c.saved_query = e.filter.text.clone();
                                        c.saved_page = c.page;
                                        e.filter.start_name(&initial, win, cx);
                                        cx.notify();
                                    }
                                }))
                                .child(Icon::PenSquare.view(16., t.fg))
                                .gap_2()
                                .child(txt("値を入力", 13., t.fg))
                                .map(|button| {
                                    if custom_text(f) {
                                        button.hint(t, format!("{}　値を入力", f.name)).aria_label(
                                            format!(
                                                "{}　{}　{}",
                                                tr(f.name.clone()),
                                                c.display(i),
                                                tr("値を入力")
                                            ),
                                        )
                                    } else {
                                        button.hint(
                                            t,
                                            format!("{}　{}　値を入力", f.name, c.display(i)),
                                        )
                                    }
                                })
                                .aria_description(tr(description(f).to_owned())),
                        );
                        if c.return_to_input.take() == Some(i)
                            && let Some(handle) = keys_ui::last_built()
                        {
                            window.focus(&handle, cx);
                        }
                    }
                }
                Control::ReadOnly => details = details.child(t.badge("読み取り専用", t.dim)),
            }
        }
        if c.changes.contains_key(&f.key) && !self.filter.naming && !c.picking {
            details = details.child(t.tool(
                "reset-setting",
                Icon::Reset,
                format!("{}　この変更を戻す", f.name),
                t.dim,
                cx,
                move |e, cx| {
                    if let Panel::Settings(c) = &e.panel {
                        e.replace_preview(
                            i,
                            slot_default(&c.fields[i], &c.slot_defaults).clone(),
                            cx,
                        );
                    }
                },
            ));
        }
        details = details
            .child(self.visual_detail(c, i, cx))
            .when_some(self.slot_detail(c, i, cx), |d, more| d.child(more))
            .when_some(self.thousandths_detail(c, i, cx), |d, more| d.child(more))
            .when_some(self.item_set_controls(c, f, cx), |d, controls| {
                d.child(controls)
            })
            .when_some(
                {
                    let targets = self.setting_targets(f, v);
                    self.dex_card(&targets, cx)
                },
                |d, card| d.child(card),
            )
            .child(t.line())
            .child(t.help("setting-key", "内部 ID", f.key.clone(), cx));
        pane.child(details)
    }
    fn world_rules_file(&mut self, save: bool) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let (Some(game), Some(session)) = (&self.game, &self.data) else {
            return;
        };
        let preview = |changes: &Values| {
            c.source
                .preview_rules(session.player, game, self.mode, changes)
        };
        let dialog =
            FileDialog::new().add_filter(pal_edit::i18n::text("Pal Edit ワールド設定"), &["json"]);
        let result = if save {
            let Some(path) = dialog.set_file_name("world-rules.json").save_file() else {
                return;
            };
            pal_edit::world_rules::save(&path, &c.fields, &c.changes, preview)
                .map(|n| format!("変更予定を含むワールド設定 {n} 件を保存しました"))
        } else {
            let Some(path) = dialog.pick_file() else {
                return;
            };
            pal_edit::world_rules::plan_with_notices(&path, &c.fields, &c.changes, preview).map(
                |(delta, skipped)| {
                    let extra = if skipped.is_empty() {
                        String::new()
                    } else {
                        format!("\n除外した項目\n{}", skipped.join("\n"))
                    };
                    let n = delta.len();
                    if n == 0 {
                        return format!("読み込んだ設定による変更はありません{extra}");
                    }
                    c.changes.extend(delta);
                    c.refresh();
                    self.filter.clear();
                    c.select_tab(c.tabs.len() - 1);
                    format!(
                        "ワールド設定 {n} 件を変更予定に追加しました。差分を確認してください{extra}"
                    )
                },
            )
        };
        match result {
            Ok(msg) => {
                self.notice = msg;
                self.warning = false;
            }
            Err(e) => self.warn(format!("{e:#}")),
        }
    }

    pub(super) fn console(&self, c: &Console, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Some(preview) = &c.item_preview {
            return self.item_set_preview(c, preview, cx);
        }
        let t = self.colors;
        let s = self.data.as_ref().unwrap();
        let mut tabs = col()
            .id("sections")
            .gap_1()
            .flex_1()
            .scroll_y("sections")
            .min_h_0();
        let mut shortcuts = col().gap_1().flex_none();
        // Tabs by group, each under a heading that folds it away.
        let last = c.tabs.len().saturating_sub(2);
        let mut order = (0..last).collect::<Vec<_>>();
        let rank = |name: &str| {
            let g = group_of(name);
            GROUPS
                .iter()
                .position(|(n, _)| *n == g)
                .unwrap_or(GROUPS.len())
        };
        order.sort_by_key(|&i| rank(&c.tabs[i].0));
        order.extend(last..c.tabs.len());
        let mut heading: Option<&'static str> = None;
        for i in order {
            let (name, group) = &c.tabs[i];
            let on = c.tab == i;
            if i < last {
                let g = group_of(name);
                if heading != Some(g) {
                    heading = Some(g);
                    let folded = c.folded.contains(g);
                    let count = c.tabs[..last]
                        .iter()
                        .filter(|(n, _)| group_of(n) == g)
                        .count();
                    tabs = tabs.child(
                        act(("rail-group", rank(name)), cx, move |e, _| {
                            if let Panel::Settings(c) = &mut e.panel
                                && !c.folded.remove(g)
                            {
                                c.folded.insert(g);
                            }
                        })
                        .aria_label(tr(format!("{g}　{count} 件")))
                        .aria_expanded(!folded)
                        .gap_1()
                        .h(px(26.))
                        .px_1()
                        .mt_1()
                        .hover(move |d| d.bg(rgb(t.hover)))
                        .child(
                            if folded {
                                Icon::ChevronRight
                            } else {
                                Icon::ChevronDown
                            }
                            .view(12., t.dim),
                        )
                        .child(bold(g, 11.5, t.dim))
                        .child(div().flex_1().h(px(1.)).bg(rgb(t.line))),
                    );
                }
                if c.folded.contains(g) && !on {
                    continue;
                }
            }
            let count = if i + 1 == c.tabs.len() {
                group.len()
            } else if on {
                c.visible_count(group)
            } else {
                c.rail_counts[i]
            };
            let entry = act(("section", i), cx, move |e, _| {
                if e.filter.naming {
                    e.stage_input();
                    if e.filter.naming {
                        return;
                    }
                }
                if let Panel::Settings(c) = &mut e.panel {
                    c.select_tab(i);
                    e.filter.clear();
                }
            })
            .role(Role::Tab)
            .group("category")
            .hint(t, name.clone())
            .aria_label(tr(format!("{name}　{count} 項目")))
            .aria_selected(on)
            .gap_1()
            .min_h(px(31.))
            .flex_none()
            .px_2()
            .bg(rgb(if on { t.soft } else { t.surface }))
            .hover(move |d| d.bg(rgb(if on { t.soft } else { t.hover })))
            .child(
                txt(
                    name.clone(),
                    13.,
                    if on || i + 1 == c.tabs.len() {
                        t.fg
                    } else {
                        t.dim
                    },
                )
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .min_w_0()
                .pr(px(2.))
                .line_height(px(20.))
                .whitespace_normal(),
            )
            .child(gap())
            .child(t.category_count(count, on));
            if i + 2 >= c.tabs.len() {
                shortcuts = shortcuts.child(entry);
            } else {
                tabs = tabs.child(entry);
            }
        }
        let rail = col()
            .region()
            .id("settings-tabs")
            .role(Role::TabList)
            .aria_label(tr("プレイヤー・世界"))
            .w(px(198.))
            .flex_none()
            .p_3()
            .gap_2()
            .h_full()
            .bg(rgb(t.surface))
            .border_r_1()
            .border_color(rgb(t.line))
            .child(
                verbatim(s.world.players[s.player].clone(), 15., t.fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .flex_none(),
            )
            .child(t.line())
            .child(tabs)
            .child(t.line())
            .child(shortcuts);
        let mut center = col().p_4().h_full().flex_1().min_w_0().gap_3();
        let query = if self.filter.naming {
            &c.saved_query
        } else {
            &self.filter.text
        }
        .to_lowercase();
        let words = query.split_whitespace().collect::<Vec<_>>();
        let (tab, fields) = &c.tabs[c.tab];
        let choices = if c.picking {
            c.active.and_then(|i| {
                if let Control::Choice(opts) = &c.fields[i].control {
                    Some(opts)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let matching = if let Some(opts) = choices {
            Arc::new(
                opts.iter()
                    .enumerate()
                    .filter_map(|(i, (v, label))| {
                        if words.is_empty() {
                            return Some(i);
                        }
                        let entry = format!(
                            "{} {} {}",
                            label,
                            v,
                            pal_edit::i18n::tr(label).unwrap_or_default()
                        )
                        .to_lowercase();
                        words.iter().all(|w| entry.contains(w)).then_some(i)
                    })
                    .collect::<Vec<_>>(),
            )
        } else {
            c.matching_rows(&query)
        };
        let pages = if c.tech_on()
            || c.lab_on()
            || c.route_on()
            || c.map_on()
            || c.player_on()
            || c.buff_on()
        {
            1
        } else {
            matching.len().div_ceil(CHUNK).max(1)
        };
        let page = c.page.min(pages - 1);
        let mut heading = row()
            .flex_none()
            .gap_2()
            .child(bold(
                if c.picking {
                    "候補を選択".to_string()
                } else {
                    tab.clone()
                },
                16.,
                t.fg,
            ))
            .child(t.badge(format!("{} 件", c.visible_count(&matching)), t.dim))
            .child(gap());
        heading = self.view_header(c, heading, cx);
        let no_options = tab == "ワールド"
            && !fields
                .iter()
                .any(|&i| c.fields[i].key.starts_with("exploration/options/"));
        if no_options {
            center = center.child(note(
                "WorldOption.sav がないためワールド設定は編集できません",
                t.dim,
            ));
        }
        if tab == "ワールド" && !no_options && !c.picking && !self.filter.naming {
            heading = heading
                .child(t.tool(
                    "export-world-rules",
                    Icon::Export,
                    "ワールド設定をJSONに保存（変更予定を含む）",
                    t.fg,
                    cx,
                    |e, _| e.world_rules_file(true),
                ))
                .child(t.tool(
                    "load-world-rules",
                    Icon::Import,
                    "ワールド設定の差分を読み込む",
                    t.fg,
                    cx,
                    |e, _| e.world_rules_file(false),
                ));
        }
        if pages > 10 {
            heading = heading.child(
                t.button("set-back10", "−10", t.dim, cx, move |e, _| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.page = (page + pages - 10 % pages) % pages;
                    }
                })
                .aria_label(tr("10 ページ戻る")),
            );
        }
        if pages > 1 {
            heading = heading
                .child(t.tool(
                    "prev-set",
                    Icon::ChevronLeft,
                    "前のページ",
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.page = (page + pages - 1) % pages;
                        }
                    },
                ))
                .child(mono(format!("{} / {pages}", page + 1), 12., t.dim))
                .child(t.tool(
                    "next-set",
                    Icon::ChevronRight,
                    "次のページ",
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.page = (page + 1) % pages;
                        }
                    },
                ));
        }
        if pages > 10 {
            heading = heading.child(
                t.button("set-fwd10", "+10", t.dim, cx, move |e, _| {
                    if let Panel::Settings(c) = &mut e.panel {
                        c.page = (page + 10) % pages;
                    }
                })
                .aria_label(tr("10 ページ進む")),
            );
        }
        center = center.child(heading);
        let special =
            c.tech_on() || c.lab_on() || c.route_on() || c.map_on() || c.player_on() || c.buff_on();
        if !c.picking && !special && fields.len() > 8 {
            let mut chips = row()
                .id("setting-only")
                .flex_none()
                .gap_1()
                .flex_wrap()
                .role(Role::RadioGroup)
                .aria_label(tr("表示する項目"));
            for (k, name) in ONLY.into_iter().enumerate() {
                let on = c.only == k;
                chips = chips.child(
                    t.button(
                        ("setting-only", k),
                        name,
                        if on { t.surface } else { t.fg },
                        cx,
                        move |e, _| {
                            if let Panel::Settings(c) = &mut e.panel {
                                c.only = k;
                                c.page = 0;
                            }
                        },
                    )
                    .h(px(26.))
                    .checked(Role::RadioButton, on)
                    .when(on, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg))),
                );
            }
            center = center.child(chips);
            for (n, facet) in c.facets[c.tab].iter().enumerate() {
                let chosen = c.narrow[n].clone();
                let mut chips = div()
                    .id(("setting-facet", n))
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_1()
                    .max_h(px(80.))
                    .pr(px(keys_ui::GUTTER))
                    .scroll_y(("setting-facet", c.tab, n))
                    .role(Role::RadioGroup)
                    .aria_label(tr(facet.title));
                let all = chosen.is_none();
                chips = chips
                    .child(
                        bold(facet.title, 12., t.dim)
                            .min_w(px(40.))
                            .flex_none()
                            .pt_1(),
                    )
                    .child(
                        t.button(
                            ("setting-facet-all", n),
                            "すべて",
                            if all { t.surface } else { t.fg },
                            cx,
                            move |e, _| {
                                if let Panel::Settings(c) = &mut e.panel {
                                    c.narrow[n] = None;
                                    c.page = 0;
                                }
                            },
                        )
                        .h(px(24.))
                        .checked(Role::RadioButton, all)
                        .when(all, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg))),
                    );
                let shown = (facet.values.len() > 16 && !words.is_empty()).then(|| {
                    fields
                        .iter()
                        .copied()
                        .filter(|&i| c.matches_words(i, &words))
                        .filter_map(|i| (facet.of)(&c.fields[i]))
                        .collect::<std::collections::HashSet<_>>()
                });
                for (k, (value, count)) in facet.values.iter().enumerate() {
                    // Reuse the list's search terms to narrow a long chip
                    // list to the groups still represented in the results.
                    if let Some(ref shown) = shown
                        && !shown.contains(value.as_str())
                        && chosen.as_ref() != Some(value)
                    {
                        continue;
                    }
                    let on = chosen.as_deref() == Some(value.as_str());
                    let pick = value.clone();
                    chips = chips.child(
                        t.count_chip(
                            ("setting-facet-value", n * fields.len() + k),
                            (value.clone(), *count),
                            on,
                            pal_edit::gate::WORK_LABELS
                                .iter()
                                .position(|w| *w == value)
                                .and_then(|i| self.pal_glyph(PalIcon::Work(i), 16.))
                                .map(|pic| pic.into_any_element()),
                            cx,
                            move |e, _| {
                                if let Panel::Settings(c) = &mut e.panel {
                                    c.narrow[n] = (!on).then(|| pick.clone());
                                    c.page = 0;
                                }
                            },
                        ),
                    );
                }
                center = center.child(chips);
            }
        }
        if self.filter.naming && !c.map_on() && !c.player_on() && !c.buff_on() {
            center = center.child(
                row()
                    .flex_none()
                    .h(px(32.))
                    .px_2()
                    .bg(rgb(t.soft))
                    .rounded_md()
                    .child(
                        txt(
                            if query.is_empty() {
                                "項目名・値・ID で検索".to_owned()
                            } else {
                                c.saved_query.clone()
                            },
                            13.,
                            t.dim,
                        )
                        .truncate(),
                    ),
            );
        } else if !c.map_on() && !c.player_on() && !c.buff_on() {
            center = center.child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(self.filter.view(
                        window,
                        t,
                        false,
                        if c.picking {
                            "候補名・ID で検索"
                        } else {
                            "項目名・値・ID で検索"
                        },
                        cx,
                    ))
                    .when(!query.is_empty(), |d| {
                        d.child(t.tool(
                            "clear-query",
                            Icon::Close,
                            "クリア",
                            t.dim,
                            cx,
                            |e, _| {
                                e.filter.clear();
                                e.setting_query();
                            },
                        ))
                    }),
            );
        }
        if c.player_on() || c.buff_on() {
            let page = if c.player_on() {
                self.player_page(c, cx)
            } else {
                self.buff_page(c, cx)
            };
            return row()
                .h_full()
                .flex_1()
                .min_h_0()
                .child(rail)
                .child(center.child(page).region())
                .child(self.setting_detail(c, window, cx).region());
        }
        if let Some(visual) = self.center_visual(c, &matching, window, cx) {
            return row()
                .h_full()
                .flex_1()
                .min_h_0()
                .child(rail)
                .child(center.child(visual).region())
                .child(self.setting_detail(c, window, cx).region());
        }
        if tab == "マップ" && !self.filter.naming && !c.picking {
            let mut row = row().flex_none().gap_2();
            for (j, (group, name)) in [
                ("FindAreaFlagMap", "全エリアを発見"),
                ("FastTravelPointUnlockFlag", "既存の移動先を全解放"),
            ]
            .into_iter()
            .enumerate()
            {
                let subset = fields
                    .iter()
                    .copied()
                    .filter(|&i| {
                        c.fields[i]
                            .key
                            .starts_with(&format!("exploration/record/{group}/"))
                            && matches!(c.fields[i].control, Control::Toggle)
                            && c.value(i) != "1"
                    })
                    .collect::<Vec<_>>();
                if !subset.is_empty() {
                    row = row.child(t.button(
                        ("bulk-map", j),
                        format!("{}  +{}", pal_edit::i18n::text(name), subset.len()),
                        t.fg,
                        cx,
                        move |e, _| {
                            if let Panel::Settings(c) = &mut e.panel {
                                for &i in &subset {
                                    let f = &c.fields[i];
                                    if f.value == "1" {
                                        c.changes.remove(&f.key);
                                    } else {
                                        c.changes.insert(f.key.clone(), "1".into());
                                    }
                                }
                                c.refresh();
                                e.warning = false;
                                e.notice = format!(
                                    "{} 件を変更予定に追加しました。変更予定から内容を確認できます",
                                    subset.len()
                                );
                            }
                        },
                    ));
                }
            }
            center = center.child(row);
        }
        let mut list = col()
            .id((
                "settings-list",
                page + 1000 * c.tab + usize::from(c.picking) * 100000,
            ))
            .min_h_0()
            .flex_1()
            .scroll_y((page, c.tab, c.picking))
            .role(if choices.is_some() {
                Role::RadioGroup
            } else {
                Role::List
            })
            .aria_label(tr(if choices.is_some() {
                "候補から選択".to_owned()
            } else {
                tab.to_owned()
            }))
            .gap_1();
        if matching.is_empty() && (c.tab + 1 != c.tabs.len() || !c.changes.is_empty()) {
            list = list.child(note("該当する項目はありません。", t.dim));
        }
        let visible = matching.iter().skip(page * CHUNK).take(CHUNK);
        let mut repeats = BTreeMap::new();
        if choices.is_none() {
            if tab == "共通設定" {
                center = center.child(note(
                    "全ワールド共通です。接続履歴を含むためファイルの共有は避けてください。",
                    t.gold,
                ));
            }
            for &i in visible.clone() {
                *repeats.entry(description(&c.fields[i])).or_insert(0usize) += 1;
            }
        }
        for &i in visible {
            if let Some(opts) = choices {
                let (key, name) = &opts[i];
                let id = c.active.unwrap();
                let v = key.clone();
                let name = c.paint_label(&c.fields[id], key, name.clone());
                let color = swatch(t, &c.fields[id], &name);
                let display = c.fields[id].section == "パルを見せる依頼";
                let pal = self.choice_pal(s, c, id, key).filter(|_| display);
                let face = self.choice_face(s, c, id, key, 32.);
                list = list.child(
                    act(("pick-value", i), cx, move |e, cx| {
                        e.setting_value(id, v.clone());
                        let item = matches!(&e.panel, Panel::Settings(c)
                            if c.fields[id].key.starts_with("inventory/"));
                        if item {
                            e.want_item_icon(v.clone(), cx);
                        }
                        e.food_picked(id);
                        e.stop_setting_input();
                    })
                    .checked(Role::RadioButton, c.value(id) == key)
                    .aria_label(tr(format!(
                        "{name}{}{}",
                        self.rarity_words(key),
                        if pal.is_some_and(|j| s.world.pals[j].stats.training.awakened) {
                            "　覚醒"
                        } else {
                            ""
                        }
                    )))
                    .when_some(choice_note(&c.fields[id], Some(key)), |d, note| {
                        d.aria_description(note)
                    })
                    .gap_2()
                    .h(px(47.))
                    .px_3()
                    .when_some(color, |d, s| d.child(s))
                    .when_some(face, |d, face| d.child(face))
                    .bg(rgb(t.surface))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(bold(name, 13., t.fg).truncate())
                            .when(!display, |d| {
                                d.child(mono(key.clone(), 11., t.dim).truncate())
                            })
                            .when_some(pal, |d, j| {
                                let p = &s.world.pals[j];
                                let mut subtitle = gender_name(&p.stats.training.gender).to_owned();
                                if p.id.starts_with("BOSS_") {
                                    subtitle.push_str("　アルファパル");
                                }
                                if !p.stats.training.nickname.is_empty() {
                                    subtitle.push_str(&format!("　{}", s.labels[j]));
                                }
                                d.child(txt(subtitle, 11., t.dim).truncate())
                            }),
                    )
                    .when(c.value(id) == key, |d| d.child(symbol(CHECK, 16., t.blue))),
                );
            } else {
                let f = &c.fields[i];
                let v = c.value(i);
                let on = c.active == Some(i);
                let edited = c.changed(i);
                // Repeated guidance belongs in the detail pane. Keep distinct
                // warnings and anything needed to tell similar rows apart.
                let desc = if c.slot_defaults.contains_key(&f.key) {
                    ""
                } else {
                    description(f)
                };
                let subtitle = !desc.is_empty()
                    && (repeats.get(desc).copied().unwrap_or(0) < 2
                        || matches!(f.control, Control::ReadOnly)
                        || f.key == "options/bVoiceChatPushToTalk");
                let mut sel = act(("setting", i), cx, move |e, _| {
                    if e.filter.naming {
                        e.stage_input();
                        if e.filter.naming {
                            return;
                        }
                    }
                    if let Panel::Settings(c) = &mut e.panel {
                        c.active = Some(i);
                    }
                })
                .aria_label({
                    let changes = if edited { "　変更あり" } else { "" };
                    let access = if matches!(f.control, Control::ReadOnly) {
                        "　読み取り専用"
                    } else {
                        ""
                    };
                    if custom_text(f) {
                        format!(
                            "{}　{}{}{}",
                            tr(f.name.clone()),
                            c.display(i),
                            tr(changes),
                            tr(access)
                        )
                        .into()
                    } else {
                        tr(format!("{}　{}{changes}{access}", f.name, c.display(i)))
                    }
                })
                .role(Role::ListItem)
                .aria_description(tr(desc.to_owned()))
                .aria_selected(on)
                .gap_2()
                .px_3()
                .py_1()
                .min_h(px(if f.section == "遠征先" {
                    72.
                } else if subtitle {
                    54.
                } else {
                    42.
                }))
                .flex_none()
                .when_some(
                    c.view.art.icon(&format!("banner:{}", f.key)).cloned(),
                    |d, pic| banner_behind(d, pic, t),
                )
                .when_some(c.icon(i, 35., t), |d, image| d.child(image))
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(t.surface))
                .when(on, |d| {
                    d.when_some(self.cue_phase(Cue::Setting(i)), |d, p| {
                        d.shadow(lighting::mono_halo(
                            self.light_ground(),
                            lighting::flare(p) * 0.28,
                        ))
                    })
                })
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(bold(f.name.clone(), 13., t.fg).whitespace_normal())
                        .when(subtitle, |d| {
                            d.child(txt(desc.to_owned(), 11.5, t.dim).whitespace_normal())
                        }),
                );
                if edited {
                    sel = sel.child(dot(t.blue));
                }
                if matches!(f.control, Control::ReadOnly) {
                    sel = sel.child(symbol(LOCK, 13., t.dim));
                }
                let display = c.display(i);
                // A choice shows the picture of what is chosen: the item, the
                // pal or the species. A skin's count shows its pal.
                let face = match &f.control {
                    _ if f.section == "遠征候補" => f
                        .key
                        .strip_prefix("expedition/box/")
                        .and_then(|id| id.parse().ok())
                        .and_then(|slot: usize| {
                            s.world.pals.iter().find(|p| {
                                p.player == Some(s.player)
                                    && p.location == Location::Box
                                    && p.slot as usize == slot
                            })
                        })
                        .map(|p| self.pal_face(&p.id, 24.).into_any_element()),
                    _ if f.section == "作業の許可" => f
                        .key
                        .rsplit('/')
                        .next()
                        .and_then(|id| pal_edit::save::WORK_IDS.iter().position(|&w| w == id))
                        .and_then(|i| self.pal_glyph(PalIcon::Work(i), 20.))
                        .map(|pic| pic.into_any_element()),
                    _ if f.key.starts_with("inventory/")
                        && (f.key.ends_with("/item") || f.key.ends_with("/view")) =>
                    {
                        self.choice_face(s, c, i, &player_ui::item_id(f, v), 24.)
                    }
                    Control::Choice(_) => self.choice_face(s, c, i, v, 24.),
                    _ if f.key.starts_with("player/skin/") => f
                        .key
                        .strip_prefix("player/skin/")
                        .and_then(|k| k.split("_Skin").next())
                        .map(|p| self.pal_face(p, 24.).into_any_element()),
                    _ => None,
                };
                list = list.child(
                    sel.when_some(swatch(t, f, &display), |d, s| d.child(s))
                        .when_some(face, |d, face| d.child(face))
                        .child(
                            verbatim(
                                if custom_text(f) {
                                    display.into()
                                } else {
                                    tr(display)
                                },
                                13.,
                                if edited { t.blue } else { t.fg },
                            )
                            .min_w_0()
                            .map(|d| match f.section.as_str() {
                                "手持ちプリセット" | "配置交換" => {
                                    d.max_w(px(260.)).whitespace_normal()
                                }
                                _ => d.max_w(px(150.)).truncate(),
                            }),
                        )
                        .child(symbol(NEXT, 13., t.dim)),
                );
            }
        }
        row()
            .h_full()
            .flex_1()
            .min_h_0()
            .child(rail)
            .child(center.child(list).region())
            .child(self.setting_detail(c, window, cx).region())
    }
}

#[cfg(test)]
mod facet_tests {
    use super::{Control, Setting, facets_of};

    #[::core::prelude::v1::test]
    fn replacements_use_the_new_limit_and_keep_explicit_old_values() {
        use super::{Values, player_ui::slot_bounds, slot_default, stage_setting};
        use pal_edit::save::ItemLimits;
        for (kind, old, old_max, new_max, default) in [
            ("count", "0", 999_999_999, 8, "1"),
            ("count", "30", 99, 500, "1"),
            ("count", "30", 99, 12, "1"),
            ("wear", "50", 100, 300, "300"),
            ("wear", "50", 100, 75, "75"),
        ] {
            let limits = ItemLimits::from([("new".into(), (new_max, new_max))]);
            let original = if old == "0" { "-" } else { "Old" };
            let item = Setting {
                category: None,
                section: "持ち物".into(),
                key: "inventory/bag/0/item".into(),
                name: "item".into(),
                value: original.into(),
                detail: String::new(),
                control: Control::Choice(std::sync::Arc::new(vec![("New".into(), "New".into())])),
            };
            let number = Setting {
                key: format!("inventory/bag/0/{kind}"),
                value: old.into(),
                control: Control::Number {
                    min: 0,
                    max: old_max,
                    step: 1,
                },
                ..item.clone()
            };
            let fields = [item.clone(), number.clone()];
            let mut defaults = Values::new();
            let mut edits = Values::new();
            let set = |f: &Setting, v: &str, edits: &mut Values, defaults: &mut Values| {
                stage_setting(f, f.normalize(v), edits, defaults, &limits, &fields)
            };
            assert_eq!(slot_bounds(&number, &edits, &limits), Some((0, old_max)));
            set(&item, "New", &mut edits, &mut defaults).unwrap();
            assert_eq!(slot_default(&number, &defaults), default);
            assert!(!edits.contains_key(&number.key));
            let max = slot_bounds(&number, &edits, &limits).unwrap().1;
            assert_eq!(max, i64::from(new_max));
            set(&number, &max.to_string(), &mut edits, &mut defaults).unwrap();
            assert_eq!(
                edits
                    .get(&number.key)
                    .unwrap_or_else(|| slot_default(&number, &defaults)),
                &max.to_string()
            );
            set(&number, default, &mut edits, &mut defaults).unwrap();
            assert!(!edits.contains_key(&number.key));
            if old != "0" {
                if old.parse::<i64>().unwrap() > max {
                    assert!(set(&number, old, &mut edits, &mut defaults).is_err());
                    assert!(!edits.contains_key(&number.key));
                } else {
                    set(&number, old, &mut edits, &mut defaults).unwrap();
                    assert_eq!(edits[&number.key], old);
                }
            }
            set(&item, original, &mut edits, &mut defaults).unwrap();
            assert!(edits.is_empty() && defaults.is_empty());
        }
    }

    #[test]
    fn item_choice_warning_only_applies_to_replacements() {
        let mut f = Setting {
            key: "inventory/bag/0/item".into(),
            category: None,
            section: "持ち物".into(),
            name: "持ち物 01".into(),
            value: "old".into(),
            detail: "A　4 個　変更時は数量 1・耐久最大".into(),
            control: Control::ReadOnly,
        };
        assert_eq!(
            super::choice_note(&f, None).unwrap(),
            super::tr("変更時は数量 1・耐久最大")
        );
        assert!(super::choice_note(&f, Some("new")).is_some());
        assert!(super::choice_note(&f, Some("old")).is_none());
        assert!(super::choice_note(&f, Some("-")).is_none());
        f.key = "inventory/bag/0/count".into();
        assert!(super::choice_note(&f, None).is_none());
        f.key = "structures/dismantle/1".into();
        assert!(super::choice_note(&f, Some("keep")).is_none());
        assert!(super::choice_note(&f, Some("remove")).is_some());
    }

    #[test]
    fn separate_region_ids_from_translated_names() {
        let fields = (0..54)
            .map(|i| Setting {
                section: "パルを見せる依頼".into(),
                key: format!(
                    "exploration/record/PalDisplayNPCDataTableProgress/Area_{}1_{}",
                    (b'A' + i / 6) as char,
                    i % 6
                ),
                category: None,
                name: format!("{}01　English name {}", i / 6, i % 2),
                detail: String::new(),
                value: "0".into(),
                control: Control::ReadOnly,
            })
            .collect::<Vec<_>>();
        let facets = facets_of(&fields, &(0..fields.len()).collect::<Vec<_>>(), false);
        let groups = &facets.iter().find(|f| f.title == "対象").unwrap().values;
        assert_eq!(groups.len(), 9);
        assert!(groups.iter().all(|(k, n)| k.len() == 1 && *n == 6));
        assert_eq!(super::facet_kind("ピン 12・種類"), Some("ピン"));
        assert_eq!(
            super::facet_field("ダンジョン　#12 再出現までのゲーム内分"),
            Some("再出現までのゲーム内分")
        );
    }

    #[test]
    fn groups_use_type_metadata_and_do_not_drop_large_or_equal_groups() {
        let mut fields: Vec<Setting> = (0..480)
            .map(|i| Setting {
                section: "建築物".into(),
                key: format!("structures/hp/{i}"),
                category: Some(format!("type {}", i % 120).into()),
                name: format!("camp{} wall　#{} hp", i / 4, i),
                detail: String::new(),
                value: "1".into(),
                control: Control::ReadOnly,
            })
            .collect();
        let rows: Vec<_> = (0..fields.len()).collect();
        let facets = facets_of(&fields, &rows, false);
        for title in ["場所", "建築の種類"] {
            assert_eq!(
                facets
                    .iter()
                    .find(|f| f.title == title)
                    .unwrap()
                    .values
                    .len(),
                120
            );
        }
        fields[0].section = "設備".into();
        let all = facets_of(&fields, &rows, true);
        assert_eq!(all[0].values.len(), 2);
    }
}
