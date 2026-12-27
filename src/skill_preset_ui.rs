//! Presets for the passive and equipped-move sections, beside each heading
//! as 作業適性「編集」 and 状態「全回復」 are. Passive sets are shared by every
//! individual; move sets belong to one species (Pal or human), as the moves
//! they can learn differ. Each set is checked against the selected
//! individual with the same safety gate as a hand edit: one that adds an
//! issue is shown greyed with the reason and cannot be applied. A move set
//! with a move learned at a level the individual has not reached carries a
//! warning. Sets are kept in the editor's data folder (skill-presets.json) and
//! named, renamed and deleted from the editor settings too.
use super::*;
use pal_edit::home::ProfileFile;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

const FILE: &str = "skill-presets.json";
const LIMIT: u64 = 1024 * 1024;

/// One named set.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Set {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) ids: Vec<String>,
    /// An item set's stacks, by slot; empty for skill sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) stacks: Vec<pal_edit::save::ItemStack>,
    /// The game version an item set was taken from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) game: String,
}

/// A set as stored: named, or a bare list from the first version.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    // A derived struct also accepts positional arrays. Decode those first.
    Bare(Vec<String>),
    Named(Set),
}

fn sets_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Set>, D::Error> {
    Ok(Vec::<Stored>::deserialize(d)?
        .into_iter()
        .map(|s| match s {
            Stored::Named(set) => set,
            Stored::Bare(ids) => Set {
                name: String::new(),
                ids,
                ..Set::default()
            },
        })
        .collect())
}

fn groups_in<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<Set>>, D::Error> {
    #[derive(Deserialize)]
    struct Group(#[serde(deserialize_with = "sets_in")] Vec<Set>);
    Ok(BTreeMap::<String, Group>::deserialize(d)?
        .into_iter()
        .map(|(k, v)| (k, v.0))
        .collect())
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Store {
    #[serde(default, deserialize_with = "sets_in")]
    passives: Vec<Set>,
    /// Move sets by character ID, lower case.
    #[serde(default, deserialize_with = "groups_in")]
    moves: BTreeMap<String, Vec<Set>>,
    /// Item sets for the bag, food pouch and chests, shared by them all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) items: Vec<Set>,
    /// Put a move set's moves in a random order when it is applied. The
    /// first version had one switch for both; it is read as this one.
    #[serde(default)]
    shuffle: bool,
    /// The same for passive sets; unset follows `shuffle`, as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shuffle_passives: Option<bool>,
    /// Why the file on disk could not be read. It is kept under another
    /// name before anything is written over it.
    #[serde(skip)]
    broken: Option<String>,
    #[serde(skip)]
    source: Option<ProfileFile>,
}

/// Which list a set belongs to: the passives, or one species' moves.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Group {
    Passive,
    Moves(String),
    Items,
}

/// The kinds of preset, each a page of the presets tab. A new kind adds a
/// variant here, its words and its sets in `preset_settings`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PresetKind {
    #[default]
    Passive,
    Moves,
    Items,
}
impl PresetKind {
    pub(crate) const ALL: [PresetKind; 3] = [Self::Passive, Self::Moves, Self::Items];
    fn label(self) -> &'static str {
        match self {
            Self::Passive => "パッシブ",
            Self::Moves => "装備技",
            Self::Items => "所持品",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Passive => Icon::Passive,
            Self::Moves => Icon::Skill,
            Self::Items => Icon::Bag,
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Passive => "個体詳細の「プリセット」で登録したパッシブの組み合わせです。",
            Self::Moves => {
                "個体詳細の「プリセット」で登録した装備技の組み合わせです。種族ごとに分かれます。"
            }
            Self::Items => "プレイヤー・世界の収納先で登録した所持品の組み合わせです。",
        }
    }
}

impl Group {
    fn of(field: Field, species: &str) -> Group {
        if field == Field::Passive {
            Group::Passive
        } else {
            Group::Moves(species.to_owned())
        }
    }
}

impl Store {
    fn load() -> Store {
        let source = Preferences::data_file(FILE).and_then(|path| ProfileFile::read(&path, LIMIT));
        let mut store = match source {
            Ok(source) => {
                let mut store = source.data().map_or_else(Self::default, |data| {
                    serde_json::from_slice(data).unwrap_or_else(|e| Store {
                        broken: Some(format!("{e:#}")),
                        ..Store::default()
                    })
                });
                store.source = Some(source);
                store
            }
            Err(e) => Self {
                broken: Some(format!("{e:#}")),
                ..Self::default()
            },
        };
        store.shuffle_passives.get_or_insert(store.shuffle);
        store
    }
    fn save(&mut self) -> Result<()> {
        self.save_to(&Preferences::data_file(FILE)?)
    }

    fn save_to(&mut self, path: &std::path::Path) -> Result<()> {
        self.shuffle_passives.get_or_insert(self.shuffle);
        let text = serde_json::to_vec_pretty(self)?;
        ensure!(
            text.len() as u64 <= LIMIT,
            "プリセットのファイルが大きすぎます"
        );
        self.source
            .as_mut()
            .context("設定ファイルが変更されました。開き直してください")?
            .replace(path, text, self.broken.is_some())?;
        self.broken = None;
        Ok(())
    }
    /// Whether applying a set puts it in a random order.
    fn toggle(&mut self, passive: bool) {
        let other = self.shuffle_passives.get_or_insert(self.shuffle);
        let flag = if passive { other } else { &mut self.shuffle };
        *flag = !*flag;
    }
    fn shuffles(&self, passive: bool) -> bool {
        if passive {
            self.shuffle_passives.unwrap_or(self.shuffle)
        } else {
            self.shuffle
        }
    }
    fn sets(&self, group: &Group) -> &[Set] {
        match group {
            Group::Passive => &self.passives,
            Group::Moves(species) => self
                .moves
                .get(species)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            Group::Items => &self.items,
        }
    }
    fn sets_mut(&mut self, group: &Group) -> &mut Vec<Set> {
        match group {
            Group::Passive => &mut self.passives,
            Group::Moves(species) => self.moves.entry(species.clone()).or_default(),
            Group::Items => &mut self.items,
        }
    }
}

/// A set's name, or a numbered one when it has none.
pub(crate) fn label(set: &Set, index: usize) -> String {
    if set.name.trim().is_empty() {
        format!("セット {}", index + 1)
    } else {
        set.name.clone()
    }
}

/// One set as it stands for the selected individual.
struct Row {
    index: usize,
    name: String,
    ids: Vec<String>,
    ok: bool,
    /// Why it cannot be applied, if so.
    reason: String,
    /// Moves above the individual's level.
    warn: String,
}

fn matches_skills(now: &[String], ids: &[String], shuffle: bool) -> bool {
    if now.len() != ids.len() {
        return false;
    }
    if !shuffle {
        return now
            .iter()
            .zip(ids)
            .all(|(v, id)| v.eq_ignore_ascii_case(id));
    }
    let sorted = |v: &[String]| {
        let mut values = v
            .iter()
            .map(|id| id.to_ascii_lowercase())
            .collect::<Vec<_>>();
        values.sort_unstable();
        values
    };
    sorted(now) == sorted(ids)
}

/// One dialog bound to the individual and the section that opened it.
pub(crate) struct View {
    pub(crate) field: Field,
    pal: usize,
    rows: Vec<Row>,
    born: std::time::Instant,
}

/// The items of every kept item set, so the player page has their icons.
pub(crate) fn item_preset_ids() -> Vec<String> {
    let store = Store::load();
    let mut ids: Vec<String> = store
        .items
        .iter()
        .flat_map(|s| s.stacks.iter().map(|v| v.id.clone()))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

impl Editor {
    pub(crate) fn presets(&self) -> std::cell::RefMut<'_, Option<Store>> {
        let mut store = self.preset_store.borrow_mut();
        if store.is_none() {
            *store = Some(Store::load());
        }
        store
    }

    /// The stats with `ids` in place of the section's skills.
    fn with_set(&self, s: &Session, field: Field, ids: &[String]) -> Stats {
        let mut st = s.current().clone();
        match field {
            Field::Passive => st.passives = ids.to_vec(),
            _ => {
                st.equipped = ids.to_vec();
                for id in ids {
                    if !st.learned.iter().any(|v| v.eq_ignore_ascii_case(id)) {
                        st.learned.push(id.clone());
                    }
                }
            }
        }
        st
    }

    pub(super) fn presets_open(&self, field: Field) -> bool {
        self.preset_view.as_ref().is_some_and(|v| {
            v.field == field && self.data.as_ref().and_then(Session::selection) == Some(v.pal)
        })
    }

    pub(crate) fn toggle_presets(&mut self, field: Field) {
        if self.presets_open(field) {
            self.preset_view = None;
        } else {
            self.feedback.preset = None;
            self.refresh_presets(field);
        }
    }

    pub(super) fn sync_preset_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = &self.preset_view
            && (!matches!(self.panel, Panel::Roster)
                || self.game.is_none()
                || self.busy
                || !self.presets_open(v.field))
        {
            self.preset_view = None;
            self.interaction.preset_return.take();
        }
        if self.preset_view.is_none()
            && let Some(button) = self.interaction.preset_return.take()
            && matches!(self.panel, Panel::Roster)
            && button.is_rendered(window)
        {
            window.focus(&button, cx);
        }
    }

    /// Checks every set of the section against the selected individual.
    pub(crate) fn refresh_presets(&mut self, field: Field) {
        let (Some(s), Some(g)) = (&self.data, &self.game) else {
            return;
        };
        let species = s.pal().id.to_ascii_lowercase();
        let sets = self
            .presets()
            .as_ref()
            .unwrap()
            .sets(&Group::of(field, &species))
            .to_vec();
        let before = s.issues.get(&s.selected).cloned().unwrap_or_default();
        let level = s.current().level.unwrap_or(1);
        let native = g.native(s.pal());
        let mut rows = vec![];
        for (index, set) in sets.into_iter().enumerate() {
            let name = label(&set, index);
            let ids = set.ids;
            let st = self.with_set(s, field, &ids);
            let (ok, reason) = match g.validate_change(&s.world, s.selected, &st, self.mode) {
                Err(e) => (false, e.to_string()),
                Ok(r) => {
                    let new = r
                        .issues
                        .into_iter()
                        .filter(|x| !before.contains(x))
                        .collect::<Vec<_>>();
                    (new.is_empty(), new.join("　"))
                }
            };
            let warn = if field == Field::Passive {
                String::new()
            } else {
                native
                    .iter()
                    .filter(|(lv, id)| {
                        *lv > level && ids.iter().any(|x| x.eq_ignore_ascii_case(id))
                    })
                    .map(|(lv, id)| format!("{} は Lv.{lv} で覚える技です", g.name(id, false)))
                    .collect::<Vec<_>>()
                    .join("　")
            };
            let warn = if warn.is_empty() {
                warn
            } else {
                format!("{warn}（現在 Lv.{level}）")
            };
            rows.push(Row {
                name,
                index,
                ids,
                ok,
                reason,
                warn,
            });
        }
        self.preset_view = Some(View {
            field,
            pal: s.selected,
            rows,
            born: self
                .preset_view
                .as_ref()
                .map_or_else(std::time::Instant::now, |v| v.born),
        });
    }

    pub(crate) fn keep_preset(&mut self, field: Field) {
        let Some(s) = &self.data else { return };
        let ids = field.values(s.current()).to_vec();
        if ids.is_empty() {
            return self.warn(format!("{}がないため登録できません", field.title()));
        }
        let species = s.pal().id.to_ascii_lowercase();
        let saved = {
            let mut store = self.presets();
            let mut draft = store.as_ref().unwrap().clone();
            let sets = draft.sets_mut(&Group::of(field, &species));
            if sets.iter().any(|x| matches_skills(&x.ids, &ids, false)) {
                None
            } else {
                sets.push(Set {
                    ids,
                    ..Set::default()
                });
                Some(draft.save().map(|()| *store = Some(draft)))
            }
        };
        match saved {
            None => {
                self.warning = false;
                self.notice = "同じ組み合わせが登録済みです".into();
            }
            Some(Err(e)) => {
                return {
                    self.preset_store.get_mut().take();
                    self.preset_view = None;
                    self.warn(format!("プリセットを保存できません　{e:#}"))
                };
            }
            Some(Ok(())) => {
                self.warning = false;
                self.notice = format!("現在の{}をプリセットに登録しました", field.title());
            }
        }
        self.refresh_presets(field);
    }

    /// Edits the stored sets and saves them; the open list is checked
    /// again.
    pub(crate) fn edit_presets(&mut self, edit: impl FnOnce(&mut Store)) -> bool {
        let saved = {
            let mut store = self.presets();
            let mut draft = store.as_ref().unwrap().clone();
            edit(&mut draft);
            draft.save().map(|()| *store = Some(draft))
        };
        if let Err(e) = saved {
            {
                self.preset_store.get_mut().take();
                self.preset_view = None;
                self.warn(format!("プリセットを保存できません　{e:#}"))
            };
            return false;
        }
        self.warning = false;
        self.notice = "プリセットを保存しました".into();
        self.feedback.preset = Some(self.notice.clone());
        if let Some(field) = self.preset_view.as_ref().map(|v| v.field) {
            self.refresh_presets(field);
        }
        true
    }

    pub(crate) fn drop_preset(&mut self, group: Group, index: usize) {
        // Deleting saves at once and cannot be undone.
        if !confirm("このプリセットを削除しますか？\n削除はすぐに保存され、元に戻せません。")
        {
            return;
        }
        self.edit_presets(|store| {
            let sets = store.sets_mut(&group);
            if index < sets.len() {
                sets.remove(index);
            }
            if let Group::Moves(species) = &group
                && sets.is_empty()
            {
                store.moves.remove(species);
            }
        });
        if !self.warning {
            if let Some((ref editing, ref mut position)) = self.preset_rename
                && *editing == group
            {
                if *position == index {
                    self.preset_rename = None;
                    self.filter.clear();
                } else if *position > index {
                    *position -= 1;
                }
            }
            self.notice = "プリセットを削除しました".into();
            self.feedback.preset = Some(self.notice.clone());
        }
    }

    fn drop_selected_preset(&mut self, field: Field, index: usize) {
        let Some(s) = &self.data else { return };
        let group = Group::of(field, &s.pal().id.to_ascii_lowercase());
        self.drop_preset(group, index);
    }

    /// Starts naming a set in the editor settings.
    pub(crate) fn name_preset(
        &mut self,
        group: Group,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let name = self
            .presets()
            .as_ref()
            .unwrap()
            .sets(&group)
            .get(index)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        self.preset_rename = Some((group, index));
        self.filter.start_name(&name, window, cx);
    }

    /// Keeps the name typed for the set being named.
    pub(crate) fn keep_preset_name(&mut self) {
        if self.filter.composing() {
            return;
        }
        let Some((group, index)) = self.preset_rename.clone() else {
            return;
        };
        let name = self.filter.text.trim().chars().take(40).collect::<String>();
        self.edit_presets(|store| {
            if let Some(set) = store.sets_mut(&group).get_mut(index) {
                set.name = name;
            }
        });
        if !self.warning {
            self.preset_rename = None;
            self.filter.clear();
            self.notice = "プリセットの名前を変更しました".into();
            self.feedback.preset = Some(self.notice.clone());
        }
    }

    pub(crate) fn toggle_shuffle(&mut self, passive: bool) {
        self.edit_presets(|store| store.toggle(passive));
    }

    fn shuffles(&self, field: Field) -> bool {
        self.presets()
            .as_ref()
            .unwrap()
            .shuffles(field == Field::Passive)
    }

    fn use_preset(&mut self, field: Field, index: usize) {
        if !self.presets_open(field) {
            return;
        }
        self.refresh_presets(field);
        let Some(s) = &self.data else { return };
        let Some(set) = self
            .preset_view
            .as_ref()
            .and_then(|v| v.rows.iter().find(|r| r.index == index))
        else {
            return;
        };
        let shuffle = self.shuffles(field);
        if !set.ok || (!shuffle && matches_skills(field.values(s.current()), &set.ids, false)) {
            return;
        }
        let mut ids = set.ids.clone();
        if shuffle && ids.len() > 1 {
            let before = field.values(s.current()).to_vec();
            let mut rng = rand::rng();
            // A new order each time, never the one the individual has.
            for _ in 0..8 {
                ids.shuffle(&mut rng);
                if !matches_skills(&ids, &before, false) {
                    break;
                }
            }
            if matches_skills(&ids, &before, false) {
                ids.rotate_left(1);
            }
        }
        let st = self.with_set(s, field, &ids);
        self.change(st.clone());
        if self.data.as_ref().is_some_and(|s| s.current() == &st) {
            self.preset_view = None;
        } else {
            self.feedback.preset = Some(self.notice.clone());
        }
    }

    /// Keep the roster and the details scroll position intact behind the dialog.
    pub(super) fn preset_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.preset_view.as_ref()?;
        let s = self.data.as_ref()?;
        let field = view.field;
        let t = self.colors;
        let passive = field == Field::Passive;
        let g = self.game.as_ref()?;
        let shuffle = self.shuffles(field);
        let title = tr(format!("{}のプリセット", field.title()));
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 40.).clamp(1., 536.);
        let height = (f32::from(viewport.height) - 64.).clamp(1., 600.);
        let mut handles = Vec::new();
        let close = t.tool(
            "preset-close",
            Icon::Close,
            "閉じる",
            t.dim,
            cx,
            |e, _| e.preset_view = None,
        );
        handles.extend(keys_ui::last_built());
        let heading = row()
            .w_full()
            .flex_none()
            .gap_2()
            .child(Icon::Clipboard.view(17., t.dim))
            .child(
                verbatim(title.clone(), 15., t.fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal(),
            )
            .child(t.badge(view.rows.len().to_string(), t.dim))
            .child(close);
        keys_ui::begin_dialog();
        let mut list = col().id("preset-options").min_h_0().gap_1().scroll_y((
            "preset-options",
            field as usize,
            view.pal,
        ));
        if view.rows.is_empty() {
            list = list.child(
                row()
                    .flex_none()
                    .justify_center()
                    .py_4()
                    .child(note("登録した組み合わせはありません", t.dim)),
            );
        }
        for set in &view.rows {
            let index = set.index;
            let names = set
                .ids
                .iter()
                .map(|id| g.name(id, passive))
                .collect::<Vec<_>>();
            let chips = self.preset_chips(&set.ids, passive);
            let current = matches_skills(field.values(s.current()), &set.ids, shuffle);
            let ok = set.ok && (!current || shuffle);
            // Why a set is held back and what needs care, alike on both
            // sections: one caution mark at the row's top right corner, as
            // a card of the Pal list carries it, the reasons on its hover.
            let why = [
                (!set.ok).then_some(set.reason.as_str()),
                (!set.warn.is_empty()).then_some(set.warn.as_str()),
            ]
            .into_iter()
            .flatten()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>();
            let pick = act(("use-preset", index), cx, move |e, _| {
                e.use_preset(field, index)
            })
            .aria_label(tr(format!(
                "{}　{}{}",
                names.join("・"),
                if current {
                    "適用中"
                } else if ok {
                    "適用"
                } else {
                    "適用できません"
                },
                if why.is_empty() {
                    String::new()
                } else {
                    format!("　{}", why.join("　"))
                }
            )))
            .relative()
            .flex_1()
            .min_w_0()
            .flex_col()
            .items_start()
            .gap(px(3.))
            .px_2()
            .py_2()
            // A set: a head line with the mark of the set in use and its
            // name, then its skills across the whole width. The set in use
            // is shaded, the others on hover.
            .rounded(px(6.))
            .when(current, |d| d.bg(rgb(t.soft)))
            .when(ok, |d| d.hover(move |d| d.bg(rgb(t.hover))))
            .when(!set.ok, |d| d.cursor_not_allowed())
            .child(
                row()
                    .w_full()
                    .min_h(px(19.))
                    .gap_1()
                    .pr(px(18.))
                    .child(
                        row()
                            .w(px(12.))
                            .flex_none()
                            .justify_center()
                            .when(current, |d| d.child(Icon::Check.view(12., t.success))),
                    )
                    .child(
                        txt(
                            set.name.clone(),
                            12.,
                            if set.ok { t.dim } else { t.disabled },
                        )
                        .min_w_0()
                        .whitespace_normal(),
                    ),
            )
            .child(chips.w_full().when(!set.ok, |d| d.opacity(0.55)))
            .when(!why.is_empty(), |d| {
                d.child(
                    div()
                        .id(("preset-why", index))
                        .absolute()
                        .top(px(1.))
                        .right(px(1.))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(symbol(WARN, 13., t.gold))
                        .hint(t, why.join("\n")),
                )
            });
            handles.extend(keys_ui::last_built());
            let remove = t.tool(
                ("drop-preset", index),
                Icon::Trash,
                format!("{}　{}を削除", field.title(), set.name),
                t.dim,
                cx,
                move |e, _| e.drop_selected_preset(field, index),
            );
            handles.extend(keys_ui::last_built());
            list = list.child(row().w_full().flex_none().gap_1().child(pick).child(remove));
        }
        if let Some(why) = self.presets().as_ref().and_then(|s| s.broken.clone()) {
            list = list.child(note(
                format!(
                    "プリセットのファイルを読めませんでした（{why}）。次に保存すると、元のファイルは別名で残します。"
                ),
                t.gold,
            ));
        }
        let switch = self.shuffle_switch(passive, shuffle, cx).min_w_0();
        handles.extend(keys_ui::last_built());
        let keep = t.labeled(
            ("keep-preset", field as usize),
            Icon::Plus,
            (
                "登録",
                format!(
                    "現在の{}をプリセットに登録（{}安全ゲートを通る組だけ選べます）",
                    field.title(),
                    if shuffle {
                        "並び順はランダム・"
                    } else if passive {
                        ""
                    } else {
                        "種族ごとに保存・"
                    }
                ),
            ),
            t.fg,
            cx,
            move |e, _| {
                e.keep_preset(field);
                e.feedback.preset = Some(e.notice.clone());
            },
        );
        handles.extend(keys_ui::last_built());
        let controls = row()
            .flex_none()
            .w_full()
            .gap_2()
            .justify_between()
            .child(switch)
            .child(keep);
        // Rebuild the focus order with the list, including after removal of
        // the focused row. Never pass tab or editor shortcuts to the roster.
        if !handles.iter().any(|h| h.is_focused(window))
            && let Some(first) = handles.first()
        {
            window.focus(first, cx);
        }
        let dialog = col()
            .w(px(width))
            .max_h(px(height))
            .p_3()
            .gap_2()
            .child(heading)
            .child(div().flex_none().h(px(1.)).bg(rgb(t.line)))
            .child(list)
            .child(div().flex_none().h(px(1.)).bg(rgb(t.line)))
            .when_some(self.feedback.preset.as_ref(), |d, message| {
                d.child(note(
                    message.clone(),
                    if self.warning { t.gold } else { t.dim },
                ))
            })
            .child(controls);
        let card = glass::card(t, None, view.born, window, dialog)
            .id("preset-dialog")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .on_key_down(cx.listener(move |e, k: &KeyDownEvent, window, cx| {
                if k.keystroke.key == "escape" {
                    e.preset_view = None;
                } else if let Some(i) = handles.iter().position(|h| h.is_focused(window)) {
                    let n = handles.len();
                    let to = match k.keystroke.key.as_str() {
                        "tab" if k.keystroke.modifiers.shift => (i + n - 1) % n,
                        "tab" => (i + 1) % n,
                        "home" => 0,
                        "end" => n - 1,
                        "up" | "left" => i.saturating_sub(1),
                        "down" | "right" => (i + 1).min(n - 1),
                        _ => i,
                    };
                    window.focus(&handles[to], cx);
                }
                cx.stop_propagation();
                cx.notify();
            }));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .child(
                    div()
                        .id("preset-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(hsla(0., 0., 0., 0.36))
                        .on_click(cx.listener(|e, _, _, cx| {
                            e.preset_view = None;
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
                .child(card)
                .child(keys_ui::scrollbars(t)),
        )
    }

    /// A set's skills as the status screen shows them: glyph and name on
    /// the rank's or element's own tint, and the world tree's rising light
    /// behind a rank-5 passive, so the sets read apart at a glance.
    fn preset_chips(&self, ids: &[String], passive: bool) -> Div {
        let t = self.colors;
        let mut chips = div().flex().flex_wrap().gap_1().min_w_0();
        for (n, id) in ids.iter().enumerate() {
            let art = self.art(id, passive);
            // A move of no element has the moving plate it has on the
            // status screen reaching in past the chip's middle, its name
            // inverted to the plate's ink, and the chip as long as a
            // passive's.
            let burn = self.burns(id, passive);
            let bg = if burn {
                self.plate_ground()
            } else {
                self.skill_bg(art, t.base)
            };
            chips = chips.child(
                div()
                    .id((SharedString::from(format!("preset-chip-{id}")), n))
                    .relative()
                    .overflow_hidden()
                    .px_1()
                    .py(px(1.))
                    .rounded(px(5.))
                    // A clear border, so the clip takes it in and the
                    // effects reach the edge (see `Rim`).
                    .border_1()
                    .border_color(transparent_black())
                    .bg(rgb(bg))
                    .when_some(self.skill_glow(id, passive, 5., Rim::Ground), |d, glow| {
                        d.child(glow)
                    })
                    .when(burn, |d| d.child(self.liquid_chip(5.)))
                    .child(
                        self.skill_name_in(
                            id,
                            passive,
                            true,
                            bg,
                            12.,
                            if burn { PLATE_INK } else { t.fg },
                        )
                        .relative(),
                    )
                    .skill_hint(self.skill_tip(id, passive)),
            );
        }
        chips
    }

    /// A set's items as small tiles with their counts, the first dozen.
    pub(crate) fn item_chips(
        &self,
        stacks: &[pal_edit::save::ItemStack],
        pictures: &std::collections::HashMap<String, Arc<RenderImage>>,
    ) -> Div {
        const SHOWN: usize = 12;
        let t = self.colors;
        let mut chips = div().flex().flex_wrap().gap_1().min_w_0();
        for v in stacks.iter().take(SHOWN) {
            let name = self
                .game
                .as_ref()
                .and_then(|g| g.assets.item(&v.id))
                .unwrap_or_else(|| v.id.clone());
            let face = pictures.get(&v.id).map(|pic| {
                img(fitted(pic, 22.))
                    .size(px(22.))
                    .object_fit(ObjectFit::Contain)
            });
            let mark = self.rarity_mark(&v.id, 4.);
            chips = chips.child(
                div()
                    .id(SharedString::from(format!(
                        "item-preset-{}-{}",
                        v.slot, v.id
                    )))
                    .relative()
                    .flex_none()
                    .size(px(30.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.surface))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hint(
                        t,
                        format!(
                            "{}番　{name}　{} 個{}",
                            v.slot,
                            v.count,
                            self.rarity_words(&v.id)
                        ),
                    )
                    .when_some(mark, |d, mark| d.child(mark))
                    .child(match face {
                        Some(pic) => pic.into_any_element(),
                        None => txt(name.chars().take(1).collect::<String>(), 11., t.dim)
                            .into_any_element(),
                    })
                    .child(div().absolute().right(px(1.)).bottom(px(0.)).child(mono(
                        super::settings_ui::short_count(i64::from(v.count)),
                        9.,
                        t.fg,
                    ))),
            );
        }
        if stacks.len() > SHOWN {
            chips = chips.child(mono(format!("+{}", stacks.len() - SHOWN), 11., t.dim));
        }
        chips
    }

    fn shuffle_switch(&self, passive: bool, on: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let what = if passive { "パッシブ" } else { "装備技" };
        act(
            if passive {
                "preset-shuffle-passive"
            } else {
                "preset-shuffle-moves"
            },
            cx,
            move |e, _| e.toggle_shuffle(passive),
        )
        .checked(Role::Switch, on)
        .aria_label(tr(format!(
            "{what}の適用時に順番をランダムにする　{}",
            if on { "オン" } else { "オフ" }
        )))
        .gap_2()
        .flex_shrink(1.)
        .min_h(px(32.))
        .justify_start()
        .child(
            txt("適用時に順番をランダムにする", 13., t.fg)
                .min_w_0()
                .whitespace_normal(),
        )
        .child(
            row()
                .w(px(40.))
                .flex_none()
                .h(px(23.))
                .rounded_full()
                .px(px(3.))
                .bg(rgb(if on { t.fg } else { t.border_hover }))
                .when(on, |d| d.justify_end())
                .child(div().rounded_full().bg(rgb(t.surface)).size(px(17.))),
        )
    }

    /// The editor-settings card: every set, named, renamed or deleted, and
    /// whether applying one shuffles its order.
    pub(crate) fn preset_settings(
        &self,
        kind: PresetKind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let store = self.presets();
        let store = store.as_ref().unwrap();
        // The kinds down the side, with how many sets each holds.
        let mut rail = col()
            .id("skill_preset_ui-tabs")
            .role(Role::TabList)
            .aria_label(tr("プリセット"))
            .w(px(210.))
            .flex_none()
            .gap_1()
            .p_2()
            .border_r_1()
            .border_color(rgb(t.line));
        for (k, each) in PresetKind::ALL.into_iter().enumerate() {
            let on = each == kind;
            let n = match each {
                PresetKind::Passive => store.passives.len(),
                PresetKind::Moves => store.moves.values().map(Vec::len).sum(),
                PresetKind::Items => store.items.len(),
            };
            rail = rail.child(
                act(("preset-kind", k), cx, move |e, _| {
                    if let Panel::Preferences(p) = &mut e.panel {
                        if p.preset_kind != each && e.preset_rename.take().is_some() {
                            e.filter.clear();
                        }
                        p.preset_kind = each;
                    }
                })
                .role(Role::Tab)
                .aria_label(tr(format!("{}　{n} 件", each.label())))
                .aria_selected(on)
                .min_h(px(34.))
                .py_1()
                .flex_none()
                .px_2()
                .gap_2()
                .rounded(px(6.))
                .justify_start()
                .when(on, |d| d.bg(rgb(t.soft)))
                .when(!on, |d| d.hover(move |d| d.bg(rgb(t.hover))))
                .child(each.icon().view(15., if on { t.fg } else { t.dim }))
                .child(
                    bold(each.label(), 13., if on { t.fg } else { t.dim })
                        .min_w_0()
                        .whitespace_normal()
                        .flex_1(),
                )
                .child(mono(n.to_string(), 11., t.dim)),
            );
        }
        let switch_row = match kind {
            PresetKind::Passive => Some(self.shuffle_switch(true, store.shuffles(true), cx)),
            PresetKind::Moves => Some(self.shuffle_switch(false, store.shuffles(false), cx)),
            PresetKind::Items => None,
        };
        let mut card = col().flex_1().min_w_0().child(
            col()
                .gap_3()
                .px_4()
                .py_3()
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(bold(kind.label(), 14., t.fg))
                        .child(note(
                            format!("{}名前の変更と削除はすぐに保存します。", kind.hint()),
                            t.dim,
                        )),
                )
                .when_some(switch_row, |d, s| d.child(s)),
        );
        let g = self.game.as_deref();
        let mut groups: Vec<(String, Group, &[Set], bool)> = vec![];
        if kind == PresetKind::Passive {
            groups.push(("パッシブ".into(), Group::Passive, &store.passives, true));
        }
        if kind == PresetKind::Moves {
            for (species, sets) in &store.moves {
                let name = g
                    .and_then(|g| g.assets.character(species, None))
                    .unwrap_or_else(|| species.clone());
                groups.push((name, Group::Moves(species.clone()), sets, false));
            }
        }
        let pictures = g
            .filter(|_| kind == PresetKind::Items)
            .map(|g| {
                crate::item_pictures(
                    g,
                    store
                        .items
                        .iter()
                        .flat_map(|s| s.stacks.iter().map(|v| v.id.as_str())),
                )
            })
            .unwrap_or_default();
        if kind == PresetKind::Items {
            groups.push(("所持品".into(), Group::Items, &store.items, false));
        }
        let mut any = false;
        for (n, (title, group, sets, passive)) in groups.into_iter().enumerate() {
            if sets.is_empty() {
                continue;
            }
            any = true;
            let mut block = col().gap_1().px_4().py_3().child(bold(title, 13., t.fg));
            for (i, set) in sets.iter().enumerate() {
                let naming = self.preset_rename.as_ref() == Some(&(group.clone(), i));
                let rename_group = group.clone();
                let drop_group = group.clone();
                let head = if naming {
                    row()
                        .gap_1()
                        .w(px(220.))
                        .flex_none()
                        .child(
                            self.filter
                                .view(window, t, true, "名前を入力（Enter で確定）", cx),
                        )
                } else {
                    row().gap_1().w(px(220.)).flex_none().child(
                        bold(label(set, i), 13., t.fg)
                            .whitespace_normal()
                            .min_w_0()
                            .flex_1(),
                    )
                };
                block = block.child(
                    row()
                        .id(("preset-set", n * 1000 + i))
                        .gap_2()
                        .px_2()
                        .py(px(6.))
                        // A row of the section, divided by a rule rather
                        // than framed as a card in the card.
                        .border_b_1()
                        .border_color(rgb(t.line))
                        .child(head)
                        .child(if group == Group::Items {
                            self.item_chips(&set.stacks, &pictures).flex_1()
                        } else {
                            self.preset_chips(&set.ids, passive).flex_1()
                        })
                        .when(!naming, |d| {
                            d.child(
                                t.tool(
                                    ("rename-preset", n * 1000 + i),
                                    Icon::Rename,
                                    format!("{}の名前を変更", label(set, i)),
                                    t.fg,
                                    cx,
                                    |_, _| {},
                                )
                                .on_click(cx.listener(
                                    move |e, _, window, cx| {
                                        e.name_preset(rename_group.clone(), i, window, cx);
                                        cx.notify();
                                    },
                                )),
                            )
                        })
                        .child(t.tool(
                            ("delete-preset", n * 1000 + i),
                            Icon::Trash,
                            format!("{}を削除", label(set, i)),
                            t.dim,
                            cx,
                            move |e, _| e.drop_preset(drop_group.clone(), i),
                        )),
                );
            }
            card = card.child(t.line()).child(block);
        }
        if let Some(why) = &store.broken {
            card=card.child(t.line()).child(note(format!("プリセットのファイルを読めませんでした（{why}）。次に保存すると、元のファイルは別名で残します。"),t.gold).p_3());
        } else if !any {
            card = card.child(t.line()).child(
                div()
                    .px_4()
                    .py_3()
                    .child(note("登録したプリセットはありません。", t.dim)),
            );
        }
        row()
            .flex_none()
            .items_start()
            .rounded_lg()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.line))
            .child(rail)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .id(("preset-list", kind as usize))
                    .max_h(px(
                        (f32::from(window.viewport_size().height) - 205.).max(260.)
                    ))
                    .scroll_y(("preset-list", kind as usize))
                    .child(card.flex_none()),
            )
    }
}

#[cfg(test)]
mod shuffle_tests {
    use super::Store;

    #[test]
    fn preset_order_and_legacy_singletons() {
        use super::{Store, matches_skills};
        let old: Store = serde_json::from_str(
            r#"{"passives":[["A"],{"name":"paired","ids":["A","B"]}],"moves":{"species":[["B"]]}}"#,
        )
        .unwrap();
        for data in [
            &old,
            &serde_json::from_slice::<Store>(&serde_json::to_vec(&old).unwrap()).unwrap(),
        ] {
            assert_eq!(data.passives[0].ids, ["A"]);
            assert_eq!(data.moves["species"][0].ids, ["B"]);
            let pair = &data.passives[1].ids;
            assert!(matches_skills(pair, &["a".into(), "b".into()], false));
            assert!(!matches_skills(pair, &["b".into(), "a".into()], false));
            assert!(matches_skills(pair, &["b".into(), "a".into()], true));
            assert!(!matches_skills(pair, &["b".into(), "b".into()], true));
        }
    }
    #[test]
    fn byte_limit_applies_to_the_whole_serialized_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(super::FILE);
        let mut store = Store {
            source: Some(super::ProfileFile::read(&path, super::LIMIT).unwrap()),
            shuffle_passives: Some(true),
            passives: vec![super::Set {
                name: "一".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let spare = super::LIMIT as usize - serde_json::to_vec_pretty(&store).unwrap().len();
        store.passives[0].name.push_str(&"a".repeat(spare));
        store.save_to(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len() as u64, super::LIMIT);
        let read = serde_json::from_slice::<Store>(&bytes).unwrap();
        assert_eq!(read.passives[0].name, store.passives[0].name);
        store.passives[0].name.push('a');
        assert!(store.save_to(&path).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    #[test]
    fn preset_recovery_only_replaces_after_a_valid_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(super::FILE);
        std::fs::write(&path, b"{broken").unwrap();
        let mut store = Store {
            source: Some(super::ProfileFile::read(&path, super::LIMIT).unwrap()),
            broken: Some("json".into()),
            ..Default::default()
        };
        store.passives.push(super::Set {
            name: "a".repeat(super::LIMIT as usize),
            ..Default::default()
        });
        assert!(store.save_to(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        assert!(store.broken.is_some());
        store.passives.clear();
        store.save_to(&path).unwrap();
        assert!(store.broken.is_none());
        assert!(serde_json::from_slice::<Store>(&std::fs::read(&path).unwrap()).is_ok());
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("skill-presets.unreadable-")
            })
            .unwrap();
        assert_eq!(std::fs::read(backup.path()).unwrap(), b"{broken");
    }

    #[test]
    fn legacy_shuffle_is_split_before_either_switch_changes() {
        for legacy in ["{}", r#"{"shuffle":true}"#, r#"{"shuffle":false}"#] {
            for moves in [false, true] {
                for passives in [false, true] {
                    let mut store: Store = serde_json::from_str(legacy).unwrap();
                    let previous = store.shuffles(true);
                    if store.shuffles(false) != moves {
                        store.toggle(false);
                    }
                    assert_eq!(store.shuffles(true), previous);
                    if previous != passives {
                        store.toggle(true);
                    }
                    let saved = serde_json::to_string(&store).unwrap();
                    let read: Store = serde_json::from_str(&saved).unwrap();
                    assert_eq!(
                        (read.shuffles(false), read.shuffles(true)),
                        (moves, passives)
                    );
                }
            }
        }
    }
}
