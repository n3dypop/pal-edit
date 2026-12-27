//! Native command palette. A sheet contains read-only data, or a typed
//! proposal whose second click must go through the existing commit path.
use super::*;
#[path = "batch_ui.rs"]
mod batch_ui;
#[path = "workbench_ui.rs"]
mod workbench_ui;
use pal_edit::i18n::text as trn;
use pal_edit::save::transfer;
use pal_edit::studio::{self as ops, BatchOp, Collection, Outcome, Restore, Scope};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
// Indices are the established Ctrl+1/2/3 destinations and parked slots.
// Display the two editing tabs together, followed by the reference guide.
const TAB_ORDER: [usize; 3] = [0, 2, 1];
pub(super) const TABS: [(Icon, &str); 3] = [
    (Icon::Grid, "パル一覧"),
    (Icon::Paldex, "図鑑"),
    (Icon::Globe, "プレイヤー・世界"),
];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Workspace {
    layouts: BTreeMap<String, (bool, u8)>,
    boxes: BTreeMap<String, serde_json::Value>,
    last: serde_json::Value,
    pins: BTreeSet<String>,
    steps: BTreeSet<String>,
    single_page: bool,
    density: u8,
    version: String,
    revision: u32,
}
fn location(s: &Session) -> Option<PathBuf> {
    let bytes = pal_edit::home::normal_path(&s.dir)
        .as_os_str()
        .as_encoded_bytes()
        .to_vec();
    let hash = format!("{:x}", Sha256::digest(bytes));
    Some(pal_edit::home::sub("Workspaces")?.join(format!("{hash}.json")))
}
fn draft_dir(s: &Session) -> Option<PathBuf> {
    Some(location(s)?.with_extension("drafts"))
}
fn drafts(folder: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 5 || out.len() > 256 {
        return;
    }
    if let Ok(list) = fs::read_dir(folder) {
        for f in list.take(512).flatten() {
            let Ok(ty) = f.file_type() else { continue };
            if ty.is_dir() {
                drafts(&f.path(), depth + 1, out)
            } else if ty.is_file()
                && (f.file_name().eq_ignore_ascii_case("Level.sav")
                    || (depth == 1 && f.file_name().eq_ignore_ascii_case("GlobalPalStorage.sav")))
            {
                out.push(f.path())
            }
        }
    }
}
struct Parked {
    world: std::sync::Weak<World>,
    game: std::sync::Weak<Game>,
    player: usize,
    mode: Mode,
    edits: Changes,
    language: String,
}
impl Parked {
    fn matches(&self, e: &Editor) -> bool {
        e.data.as_ref().is_some_and(|s| {
            self.world.as_ptr() == Arc::as_ptr(&s.world)
                && self.player == s.player
                && self.edits == s.edits
        }) && e
            .game
            .as_ref()
            .is_some_and(|g| self.game.as_ptr() == Arc::as_ptr(g))
            && self.mode == e.mode
            && self.language == e.language
    }
}
#[derive(Default)]
pub(crate) struct Studio {
    workspace: Workspace,
    profile: Option<pal_edit::home::ProfileFile>,
    history: Vec<workbench_ui::Bookmark>,
    warnings: Vec<String>,
    pub(super) last_copy: Option<(PalTarget, Draft)>,
    pub(super) dock: Option<pal_edit::save::PalKey>,
    pub(super) metrics: Vec<&'static str>,
    previous: String,
    pages: Vec<Sheet>,
    palette: Option<Sheet>,
    command_scroll: ScrollHandle,
    command_cursor: usize,
    tabs: [Option<(Panel, String)>; TABS.len()],
    parked: Option<Parked>,
    file_origin: Option<usize>,
    jump: Option<String>,
    cursor: usize,
    query: String,
}
#[derive(Clone)]
enum Cmd {
    None,
    Scope,
    Range(Option<Location>),
    Issues,
    Related,
    Alerts,
    Transfer(usize, u8),
    Back,
    DraftDiff(PathBuf),
    Readjust,
    Health,
    Export(Arc<ops::Health>),
    Compare(bool),
    Read(PathBuf, bool, usize),
    Restore(Arc<Restore>),
    Preview(Arc<Restore>, String, String),
    Batch,
    HealAll,
    Ask(BatchOp),
    Evaluate(BatchOp),
    Boxes,
    Collect(Collection),
    Mark(Arc<Vec<usize>>),
    SaveBox,
    Remember,
    ApplyBox(String),
    DropBox(String),
    Pal(usize),
    Proof,
    Pin(usize),
    Pins,
    Parents,
    Progress,
    Missing(Arc<ops::Progress>),
    Jump(String),
    Camps,
    Jobs(usize),
    Plan(usize, usize),
    Move(usize, Arc<Vec<usize>>),
    Tab(usize),
    Undo(bool),
    Density,
    WriteDraft,
    Drafts,
    Resume(PathBuf),
    File(FileAction),
}
struct Item {
    icon: Icon,
    name: String,
    detail: String,
    action: Cmd,
    pal: Option<usize>,
}
fn line(icon: Icon, name: &str, detail: impl Into<String>, action: Cmd) -> Item {
    Item {
        icon,
        name: trn(name),
        detail: detail.into(),
        action,
        pal: None,
    }
}
impl Item {
    fn pal(mut self, i: usize) -> Self {
        self.pal = Some(i);
        self
    }
}
struct Sheet {
    title: String,
    items: Vec<Item>,
    input: Option<Cmd>,
    batch: Option<batch_ui::Review>,
    hint: String,
    search: String,
    position: usize,
}
impl Sheet {
    fn new(title: &str, items: Vec<Item>) -> Self {
        Self {
            title: trn(title),
            items,
            input: None,
            batch: None,
            hint: String::new(),
            search: String::new(),
            position: 0,
        }
    }
    fn input(mut self, action: Cmd, hint: &str) -> Self {
        self.input = Some(action);
        self.hint = hint.into();
        self
    }
    fn view(&self, query: &str) -> Vec<usize> {
        let q = roster_ui::fold(query.trim());
        let mut shown = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                self.input.is_some()
                    || q.is_empty()
                    || q.split_whitespace()
                        .all(|k| roster_ui::fold(&format!("{} {}", v.name, v.detail)).contains(k))
            })
            .map(|(i, _)| i)
            .collect();
        if let Some(batch) = &self.batch {
            batch.project(&mut shown);
        }
        shown
    }
}
fn action_label(kind: BatchOp) -> (&'static str, &'static str) {
    match kind {
        BatchOp::Transfer(..) => ("項目を転写", ""),
        BatchOp::Iv => ("個体値", "IV < 90 → 100"),
        BatchOp::Name => ("ニックネーム", "…01, …02"),
        BatchOp::Add => ("パッシブ追加", "+ ID"),
        BatchOp::Replace => ("パッシブ置換", "A > B"),
        BatchOp::Remove => ("パッシブ削除", "− ID"),
        BatchOp::Forget => ("技を忘れる", "− ID"),
        BatchOp::Repair => ("一括解消", ""),
        BatchOp::Experience => ("経験値", ""),
        BatchOp::Rank => ("濃縮進捗", ""),
        BatchOp::Work => ("作業適性", "MAX"),
    }
}
fn pal_line(s: &Session, i: usize, detail: String, action: Cmd) -> Item {
    let st = s.stats(i);
    let name = if st.training.nickname.is_empty() {
        s.labels[i].clone()
    } else {
        format!("{} · {}", st.training.nickname, s.labels[i])
    };
    Item {
        icon: Icon::Pal,
        name,
        detail,
        action,
        pal: Some(i),
    }
}
fn summary(s: &Session, i: usize) -> String {
    let st = s.stats(i);
    let t = &st.training;
    format!(
        "#{}  Lv.{}  {}  ★{}   IV {}",
        s.world.pals[i].slot,
        st.level.unwrap_or(1),
        if t.gender == MALE {
            "♂"
        } else if t.gender == FEMALE {
            "♀"
        } else {
            "—"
        },
        t.rank.saturating_sub(1),
        st.iv
            .iter()
            .map(|x| x.unwrap_or(0).to_string())
            .collect::<Vec<_>>()
            .join("/")
    )
}
fn scope(e: &Editor, s: &Session) -> Scope {
    Scope {
        player: s.player,
        mode: e.mode,
        protected: s
            .world
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| e.labels.labels(p).is_some_and(|l| l.protected))
            .map(|(i, _)| i)
            .collect(),
    }
}
impl Editor {
    pub(super) fn breeding_key(&self, s: &Session, steps: &[pal_edit::gate::Birth]) -> String {
        use pal_edit::gate::Origin;
        let mut hash = Sha256::new();
        for step in steps {
            hash.update(step.child.as_bytes());
            hash.update([0, step.need_male.map_or(0, |x| 1 + u8::from(x))]);
            for parent in [step.father, step.mother] {
                match parent {
                    Origin::Owned(i) => hash.update(s.world.pals[i].selection_id()),
                    Origin::Hatched(n) => hash.update(n.to_le_bytes()),
                }
            }
        }
        format!("{:x}", hash.finalize())
    }
    pub(super) fn breeding_checked(&self, k: &str) -> bool {
        self.studio.workspace.steps.contains(k)
    }
    pub(super) fn mark_birth(&mut self, k: &str) {
        let steps = &mut self.studio.workspace.steps;
        if !steps.remove(k) {
            steps.insert(k.to_string());
        }
        self.remember_view()
    }
    pub(super) fn paired_roster(&self) -> bool {
        self.roster_wide.get() && !self.studio.workspace.single_page
    }

    pub(super) fn toggle_roster_layout(&mut self) {
        self.studio.workspace.single_page = !self.studio.workspace.single_page;
        self.remember_view();
    }

    pub(super) fn density(&self) -> usize {
        usize::from(self.studio.workspace.density.min(2))
    }
    pub(crate) fn log_warning(&mut self, text: &str) {
        if self.studio.warnings.last().is_none_or(|w| w != text) {
            self.studio.warnings.push(text.chars().take(2048).collect());
            if self.studio.warnings.len() > 24 {
                self.studio.warnings.remove(0);
            }
        }
    }
    pub(crate) fn remember_view(&mut self) {
        let Some(s) = &self.data else { return };
        let Some(path) = location(s) else { return };
        let Some(file) = &mut self.studio.profile else {
            return;
        };
        let w = &mut self.studio.workspace;
        w.last = s.grid.snapshot(&self.roster_filter.text);
        let mut write = || -> Result<()> { file.replace(&path, serde_json::to_vec(w)?, false) };
        if let Err(e) = write() {
            self.warn(e.to_string())
        }
    }
    pub(crate) fn restore_view(&mut self) {
        self.studio = Studio::default();
        let Some(s) = &mut self.data else { return };
        let Some(path) = location(s) else { return };
        let w = &mut self.studio.workspace;
        w.density = 1;
        match pal_edit::home::ProfileFile::read(&path, 2_000_000).and_then(|file| {
            if let Some(data) = file.data() {
                *w = serde_json::from_slice(data)?;
                w.density = w.density.min(2);
            }
            Ok(file)
        }) {
            Ok(file) => self.studio.profile = Some(file),
            Err(err) => {
                self.warn(format!("{}　{err}", path.display()));
                return;
            }
        }
        let version = self.game.as_ref().map_or("", |g| g.assets.version());
        if !w.version.is_empty() && (version != w.version || w.revision != s.world.revision) {
            self.studio.previous = format!(
                "{} / {} → {} / {}",
                w.version, w.revision, version, s.world.revision
            );
        }
        w.version = version.into();
        w.revision = s.world.revision;
        if let Some((grid, query)) = Grid::restore(w.last.clone()) {
            s.grid = grid;
            self.roster_filter.text = query;
            self.resume_roster(None)
        }
    }
    pub(crate) fn studio_invalidate(&mut self) {
        self.studio.file_origin = None;
        self.studio.parked = None;
        self.studio.history.clear();
        self.studio.tabs = Default::default();
    }
    pub(crate) fn expire_tabs(&mut self) {
        self.studio_invalidate();
        self.studio.pages.clear();
        self.studio.jump = None;
    }
    pub(super) fn studio_jump(&mut self) -> Option<String> {
        self.studio.jump.take()
    }
    fn push_sheet(&mut self, page: Sheet) {
        if let Some(old) = self.studio.pages.last_mut() {
            old.position = self.studio.cursor;
            old.search = self.filter.text.clone()
        }
        self.filter.clear();
        self.studio.cursor = 0;
        self.studio.query.clear();
        if self.studio.pages.len() >= 12 {
            self.studio.pages.remove(1);
        }
        self.studio.pages.push(page);
        self.panel = Panel::Studio;
        self.warning = false;
        self.notice = "Ctrl+K  ·  Ctrl+F  ·  ↑ ↓  ·  Enter  ·  Esc".into()
    }
    pub(super) fn studio_back(&mut self) {
        self.filter.clear();
        self.studio.cursor = 0;
        self.studio.pages.pop();
        if let Some(p) = self.studio.pages.last() {
            self.studio.cursor = p.position;
            self.studio.query = p.search.clone();
            self.filter.text = p.search.clone()
        } else {
            self.panel = Panel::Roster;
            self.notice.clear()
        }
    }
    pub(super) fn has_workspace(&self) -> bool {
        self.data.is_some() && self.game.is_some()
    }

    // Secondary views with no pending form may leave through the same
    // navigation. Forms keep their own Apply/Cancel and Back controls.
    fn workspace_page(&self) -> bool {
        matches!(
            self.panel,
            Panel::Roster
                | Panel::Studio
                | Panel::Dex(_)
                | Panel::Settings(_)
                | Panel::Training(_)
                | Panel::Summary
                | Panel::Proof(_)
                | Panel::Impact(..)
                | Panel::Compare(_)
                | Panel::Shops(_)
                | Panel::Backups(_)
        )
    }

    fn can_navigate(&self) -> bool {
        self.workspace_page() && !self.filter.naming && self.pending_console().is_none()
    }

    fn active_tab(&self) -> Option<usize> {
        match self.panel {
            Panel::Roster => Some(0),
            Panel::Dex(_) => Some(1),
            Panel::Settings(_) => Some(2),
            _ => None,
        }
    }

    pub(super) fn active_header_icon(&self) -> Option<Icon> {
        if !self.has_workspace() {
            return None;
        }
        match self.panel {
            Panel::Studio => Some(Icon::Tools),
            Panel::Preferences(_) => Some(Icon::Settings),
            _ => self.active_tab().map(|n| TABS[n].0),
        }
    }

    pub(super) fn workspace_tools(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let enabled = self.can_navigate();
        let locked = |id: ElementId, icon: Icon, name: String| {
            row()
                .id(id)
                .size(px(32.))
                .flex_none()
                .justify_center()
                .cursor_not_allowed()
                .child(icon.view(Icon::TOOL, t.disabled))
                .hint(t, name)
        };
        let mut tabs = row()
            .id("workspace-tabs")
            .gap_1()
            .flex_none()
            .role(Role::TabList)
            .aria_label(tr("パルと世界"));
        for n in TAB_ORDER {
            let (icon, label) = TABS[n];
            let id = ("workspace-tab", n);
            let current = self.active_tab() == Some(n);
            let guide = n == 1 && self.standard_top() && !self.filter.naming;
            let world = n == 2 && !self.top_bar().edit;
            let text = format!("{}  (Ctrl+{})", trn(label), n + 1);
            let button = if enabled && !world {
                self.header_tool(id, icon, text, t.fg, cx, move |e, cx| e.tab(n, cx))
                    .aria_keyshortcuts(format!("Control+{}", n + 1))
            } else if guide {
                // Existing detail forms allow a temporary, read-only guide.
                self.header_tool(
                    id,
                    icon,
                    "ゲーム図鑑　パル・アイテム・スキル・全データ表（Ctrl+G）",
                    t.fg,
                    cx,
                    |e, cx| e.open_dex(cx),
                )
                .aria_keyshortcuts("Control+G")
            } else {
                locked(id.into(), icon, trn(label)).when(current, |d| d.bg(rgb(t.soft)))
            };
            tabs = tabs.child(
                button
                    .role(Role::Tab)
                    .aria_selected(current)
                    .rounded(px(6.)),
            );
        }
        let commands = if enabled {
            self.header_tool(
                "commands",
                Icon::Tools,
                format!("{}  (Ctrl+K)", trn("コマンド")),
                t.fg,
                cx,
                |e, cx| e.open_studio(cx),
            )
            .popup_trigger(PopupKind::Commands)
            .aria_keyshortcuts("Control+K")
        } else {
            locked("commands".into(), Icon::Tools, trn("コマンド"))
        };
        let prefs = if enabled || self.standard_top() {
            self.preference_button(cx)
        } else {
            locked(
                "preferences".into(),
                Icon::Settings,
                trn("エディタ設定（Ctrl+,）"),
            )
        };
        let app = header_group("editor-actions", "エディタ")
            .child(commands)
            .child(
                prefs.when(matches!(self.panel, Panel::Preferences(_)), |d| {
                    d.bg(rgb(t.soft))
                }),
            );
        row()
            .id("workspace-tools")
            .flex_none()
            .gap_1()
            .child(if self.can_add_pal() {
                self.header_tool(
                    "create",
                    Icon::NewPal,
                    "個体を生成（Ctrl+N）",
                    t.fg,
                    cx,
                    Self::add_pal,
                )
                .aria_keyshortcuts("Control+N")
            } else {
                locked("create".into(), Icon::NewPal, trn("個体を生成（Ctrl+N）"))
            })
            .child(tabs)
            .child(t.divider())
            .child(app)
    }

    pub(super) fn can_add_pal(&self) -> bool {
        self.top_bar().edit
            && self.pending_console().is_none()
            && !self.filter.naming
            && (self.standard_top() || matches!(self.panel, Panel::Dex(_) | Panel::Settings(_)))
    }

    pub(super) fn add_pal(&mut self, cx: &mut Context<Self>) {
        if !self.busy && self.can_add_pal() {
            self.enter_file_page(cx);
            self.open_create(cx);
        }
    }

    // Review, backups and creation temporarily replace a tab. Only return to that
    // tab if its session is still valid after an undo or restore.
    pub(super) fn enter_file_page(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab().filter(|&n| n != 0) {
            self.tab(0, cx);
            self.studio.file_origin = Some(tab);
        } else if self.file_origin().is_none() {
            self.studio.file_origin = None;
        }
    }

    pub(super) fn file_origin(&self) -> Option<usize> {
        self.studio.file_origin.filter(|&tab| {
            matches!(
                self.panel,
                Panel::Summary | Panel::Backups(_) | Panel::Create(_)
            ) && self.studio.tabs[tab].is_some()
                && self.studio.parked.as_ref().is_some_and(|v| v.matches(self))
        })
    }

    pub(super) fn return_from_file_page(&mut self) -> bool {
        if let Some(tab) = self.file_origin()
            && let Some((panel, query)) = self.studio.tabs[tab].take()
        {
            self.studio.file_origin = None;
            self.panel = panel;
            self.filter.clear();
            self.filter.text = query;
            self.warning = false;
            self.notice.clear();
            return true;
        }
        false
    }

    fn tab(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.busy
            || !self.has_workspace()
            || !self.can_navigate()
            || n >= TABS.len()
            || (n == 2 && !self.top_bar().edit)
        {
            return;
        }
        self.studio.file_origin = None;
        let current = self.active_tab().unwrap_or(0);
        if self
            .studio
            .parked
            .as_ref()
            .is_some_and(|v| !v.matches(self))
        {
            self.studio_invalidate()
        }
        if current != 0 && current == n {
            return;
        }
        if current != 0 {
            if let (Some(s), Some(g)) = (&self.data, &self.game) {
                self.studio.parked = Some(Parked {
                    world: Arc::downgrade(&s.world),
                    game: Arc::downgrade(g),
                    player: s.player,
                    mode: self.mode,
                    edits: s.edits.clone(),
                    language: self.language.clone(),
                });
            }
            if let Panel::Dex(page) = &mut self.panel {
                page.detach_origin();
            }
            self.studio.tabs[current] = Some((
                std::mem::replace(&mut self.panel, Panel::Roster),
                self.filter.text.clone(),
            ));
        }
        self.filter.clear();
        self.studio.pages.clear();
        if let Some((page, text)) = self.studio.tabs[n].take() {
            self.panel = page;
            self.filter.text = text
        } else {
            match n {
                1 => self.open_dex_at(None, cx),
                2 => self.open_settings(cx),
                _ => self.panel = Panel::Roster,
            }
        }
    }
    pub(crate) fn open_studio(&mut self, _: &mut Context<Self>) {
        if self.busy || !self.has_workspace() || self.filter.naming || !self.workspace_page() {
            return;
        }
        if self.pending_console().is_some() {
            self.warn("検査して反映".into());
            return;
        }
        if self.popup.open() {
            return;
        }
        let s = self.data.as_ref().unwrap();
        let mut items = vec![
            line(
                Icon::Proof,
                "セーブ診断",
                &self.studio.previous,
                Cmd::Health,
            ),
            line(Icon::Archive, "差分と復元", "ZIP", Cmd::Compare(false)),
            line(
                Icon::Import,
                "別ワールドから取り込む",
                "Level.sav",
                Cmd::Compare(true),
            ),
            line(
                Icon::Batch,
                "一括編集",
                s.selected_ids().len().to_string(),
                Cmd::Batch,
            ),
            line(
                Icon::Filter,
                "スマートボックス",
                self.studio.workspace.boxes.len().to_string(),
                Cmd::Boxes,
            ),
            line(
                Icon::Progress,
                "進捗",
                trn("プレイヤー・世界"),
                Cmd::Progress,
            ),
            line(Icon::CampWork, "拠点配置", trn("作業適性"), Cmd::Camps),
            line(
                Icon::Pin,
                "ピン留め",
                self.studio.workspace.pins.len().to_string(),
                Cmd::Pins,
            ),
        ];
        if self.top_bar().edit {
            let label = if self.mode == Mode::Cheat {
                "全個体を回復（HP・満腹度・SAN）"
            } else {
                "全個体を回復（満腹度・SAN）"
            };
            items.push(line(Icon::Heal, label, "", Cmd::HealAll));
        }
        if let Some(i) = s.selection() {
            items.extend([
                line(Icon::Proof, "判定を見る", s.labels[i].clone(), Cmd::Proof).pal(i),
                line(Icon::Egg, "配合", s.labels[i].clone(), Cmd::Parents).pal(i),
                line(
                    Icon::Pin,
                    "ピン留め",
                    format!(
                        "{} {}",
                        if self.studio.workspace.pins.contains(&s.pal().selection_id()) {
                            "−"
                        } else {
                            "+"
                        },
                        s.labels[i]
                    ),
                    Cmd::Pin(i),
                )
                .pal(i),
            ])
        }
        items.extend(TAB_ORDER.into_iter().map(|n| {
            let (icon, label) = TABS[n];
            line(icon, label, format!("Ctrl+{}", n + 1), Cmd::Tab(n))
        }));
        items.extend([
            line(
                Icon::Move,
                "建築移設",
                trn("設計図"),
                Cmd::Jump("structures/move/".into()),
            ),
            line(
                Icon::WorldMap,
                "マップ",
                "",
                Cmd::Jump("exploration/local/mask/".into()),
            ),
            line(
                Icon::Reset,
                &self.timeline.next_label(false),
                format!("Ctrl+Z · {}", self.timeline.available(false)),
                Cmd::Undo(false),
            ),
            line(
                Icon::Reset,
                &self.timeline.next_label(true),
                format!("Ctrl+Y · {}", self.timeline.available(true)),
                Cmd::Undo(true),
            ),
            line(Icon::SaveAs, "下書きを保存", "", Cmd::WriteDraft),
            line(Icon::Folder, "下書きを開く", "", Cmd::Drafts),
            line(
                Icon::Density,
                "表示密度",
                ["S", "M", "L"][(self.studio.workspace.density % 3) as usize],
                Cmd::Density,
            ),
        ]);
        let bar = self.top_bar();
        let pending = self.pending_console().is_some();
        for action in FileAction::listed(&bar) {
            if action.enabled(&bar, pending) {
                let (label, icon, keys) = action.label(pending);
                items.push(line(icon, label, keys, Cmd::File(action)));
            }
        }
        items.retain(|i| !matches!(i.action,Cmd::Undo(redo) if self.timeline.available(redo)==0));
        if s.world.global_only() {
            items.retain(|i| {
                !matches!(
                    i.action,
                    Cmd::Compare(_) | Cmd::Tab(2) | Cmd::Progress | Cmd::Camps | Cmd::Jump(_)
                )
            })
        }
        self.context_commands(s, &mut items);
        self.studio.palette = Some(Sheet::new("コマンド", items));
        self.reset_command_cursor();
        self.open_popup(PopupKind::Commands);
    }
    pub(crate) fn reset_command_cursor(&mut self) {
        self.studio.command_cursor = 0;
        self.studio.command_scroll.set_offset(point(px(0.), px(0.)));
    }
    pub(super) fn clear_commands(&mut self) {
        self.studio.palette = None;
    }

    fn pick_command(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if !self.popup.is(PopupKind::Commands) || self.busy || self.popup.input.composing() {
            return;
        }
        self.close_popup();
        if self.pending_console().is_some() {
            self.warn("検査して反映".into());
            return;
        }
        // Only park the editor tab once a command needs the roster. The
        // palette itself never replaces a page or alters the active query.
        if !matches!(cmd, Cmd::Tab(_) | Cmd::File(_) | Cmd::Pin(_) | Cmd::Density) {
            if matches!(self.panel, Panel::Dex(_) | Panel::Settings(_)) {
                self.tab(0, cx);
            }
            if !matches!(self.panel, Panel::Studio) {
                self.studio.pages.clear();
            }
        }
        self.execute_studio(cmd, cx);
    }

    pub(super) fn command_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(sheet) = self.studio.palette.as_ref() else {
            return false;
        };
        let shown = sheet.view(&self.popup.input.text);
        let pos = self.studio.command_cursor;
        let next = match key {
            "down" => pos + 1,
            "up" => pos.saturating_sub(1),
            "pagedown" => pos + 8,
            "pageup" => pos.saturating_sub(8),
            "enter" => {
                if let Some(&n) = shown.get(pos) {
                    self.pick_command(sheet.items[n].action.clone(), cx);
                }
                return true;
            }
            _ => return false,
        }
        .min(shown.len().saturating_sub(1));
        self.studio.command_cursor = next;
        self.studio.command_scroll.scroll_to_item(next);
        true
    }

    pub(super) fn command_list(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some(sheet) = self.studio.palette.as_ref() else {
            return col();
        };
        let shown = sheet.view(&self.popup.input.text);
        let search = row()
            .gap_2()
            .flex_none()
            .child(self.popup.input.view(w, t, false, "検索", cx))
            .child(t.badge(format!("{} 件", shown.len()), t.dim));
        let mut list = col()
            .id("commands-list")
            .overflow_y_scroll()
            .follow(&self.studio.command_scroll)
            .min_h_0()
            .flex_1()
            .gap_1()
            .role(Role::List)
            .aria_label(tr("コマンド"));
        for (pos, &n) in shown.iter().enumerate() {
            let item = &sheet.items[n];
            let action = item.action.clone();
            let selected = pos == self.studio.command_cursor;
            let full = format!("{}  {}", item.name, item.detail);
            let entry = act(("command", n), cx, move |e, cx| {
                e.pick_command(action.clone(), cx)
            })
            .aria_label(tr(full.clone()))
            .aria_selected(selected)
            .w_full()
            .gap_2()
            .px_2()
            .h(px(38.))
            .when(selected, |d| d.bg(rgb(t.soft)))
            .hover(move |d| d.bg(rgb(t.hover)))
            .child(item.icon.view(16., t.dim))
            .child(txt(item.name.clone(), 14., t.fg).min_w_0().truncate())
            .child(gap())
            .child(
                txt(item.detail.clone(), 12., t.dim)
                    .min_w_0()
                    .max_w(px(190.))
                    .truncate(),
            )
            .hint(t, full);
            list = list.child(entry);
        }
        if shown.is_empty() {
            list = list.child(note("該当なし", t.dim).p_3());
        }
        col().flex_1().min_h_0().gap_2().child(search).child(list)
    }
    fn collect_sheet(&mut self, which: Collection) {
        let s = self.data.as_ref().unwrap();
        let g = self.game.clone().unwrap();
        let w = s.world.clone();
        let edits = s.edits.clone();
        let sc = scope(self, s);
        let ids = ops::collection(&g, &w, &edits, &sc, which);
        let mut items = vec![];
        if !ids.is_empty()
            && !matches!(
                which,
                Collection::Duplicates | Collection::Donors | Collection::Protected
            )
        {
            items.push(line(
                Icon::SelectMany,
                "複数選択",
                ids.len().to_string(),
                Cmd::Mark(Arc::new(ids.iter().map(|t| t.0).collect())),
            ))
        }
        for (i, peer) in ids {
            let mut info = summary(s, i);
            if let Some(j) = peer {
                info.push_str(&format!("  ≤  {}", summary(s, j)))
            }
            items.push(pal_line(s, i, info, Cmd::Pal(i)))
        }
        self.push_sheet(Sheet::new(which.label(), items))
    }
    fn batch_commit(&mut self, kind: BatchOp, edits: &Changes) {
        let s = self.data.as_mut().unwrap();
        let g = self.game.as_ref().unwrap();
        for (&i, v) in edits {
            if !s.world.may_edit(s.player, &s.world.pals[i])
                || self
                    .labels
                    .labels(&s.world.pals[i])
                    .is_some_and(|l| l.protected)
                || g.validate_change(&s.world, i, v, self.mode).is_err()
            {
                self.warn("要確認".into());
                return;
            }
        }
        self.timeline
            .named_fields(s, edits.keys().copied(), Some(action_label(kind).0));
        for (&i, v) in edits {
            if *v == s.world.pals[i].stats && i < s.world.original_count() {
                s.edits.remove(&i);
            } else {
                s.edits.insert(i, v.clone());
            }
            let issues = g.audit(&s.world.pals[i], v).issues;
            if issues.is_empty() {
                s.issues.remove(&i);
            } else {
                s.issues.insert(i, issues);
            }
        }
        s.summary_validation.get_mut().clear();
        s.generation = Arc::new(());
        let current = s.selection();
        self.panel = Panel::Roster;
        self.filter.clear();
        self.expire_tabs();
        self.resume_roster(current);
        self.notice = pal_edit::i18n::format("{0}体に反映・未保存", &[&edits.len().to_string()])
    }

    fn health_sheet(&mut self, cx: &mut Context<Self>) {
        let s = self.data.as_ref().unwrap();
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let player = s.player;
        let mode = self.mode;
        self.run(
            cx,
            "セーブ診断",
            move || {
                let mut health = ops::Health::scan(&g, &w, &edits);
                health.inspect_domains(&w, &g, player, mode);
                Ok(Arc::new(health))
            },
            |e, h| {
                let s = e.data.as_ref().unwrap();
                let g = e.game.as_ref().unwrap();
                let mut items = vec![
                    line(Icon::Export, "匿名レポート", "JSON", Cmd::Export(h.clone())),
                    line(
                        Icon::Version,
                        "バージョン",
                        format!(
                            "{} / {} · {}  ·  {} {}",
                            g.assets.version(),
                            SUPPORTED_GAME,
                            h.revision,
                            if h.compatible { "✓" } else { "?" },
                            if h.modded { "MOD" } else { "" }
                        ),
                        Cmd::None,
                    ),
                    line(
                        Icon::Folder,
                        "ファイル",
                        format!(
                            "{}  ·  {} {}  ·  {} {}",
                            h.files,
                            trn("プレイヤー"),
                            h.players,
                            trn("パル"),
                            h.pals
                        ),
                        Cmd::None,
                    ),
                ];
                for (name, n) in [
                    ("保管データ", h.unreadable),
                    ("参照切れ", h.disconnected),
                    ("未割り当て", h.unassigned),
                    ("個体ID", h.repeated_ids),
                    ("スロット", h.repeated_slots),
                    ("容量", h.outside),
                    ("所有者", h.unknown_owners),
                    ("不明", h.missing_assets),
                ] {
                    items.push(line(
                        if n == 0 { Icon::Check } else { Icon::List },
                        name,
                        n.to_string(),
                        Cmd::None,
                    ))
                }
                items.push(line(
                    Icon::Folder,
                    "MOD",
                    format!(
                        "PAK {} · ? {} · {} +{} · ↔ {}",
                        h.extra_paks, h.unparsed, h.base_tables, h.additions, h.overrides
                    ),
                    Cmd::None,
                ));
                for (overlap, k) in &h.tables {
                    items.push(line(
                        Icon::List,
                        k,
                        if *overlap { "MOD ↔" } else { "MOD +" },
                        Cmd::None,
                    ));
                }
                for (key, name, writable, total) in &h.domains {
                    items.push(line(
                        if *writable == 0 {
                            Icon::LockClosed
                        } else {
                            Icon::Check
                        },
                        name,
                        format!("{} {writable} / {total}", trn("編集")),
                        Cmd::Jump(format!("{key}/")),
                    ))
                }
                use ops::Verdict::*;
                for (v, n) in [Normal, Conditional, Unknown, Extended, External, Invalid]
                    .into_iter()
                    .zip(h.verdicts)
                {
                    items.push(line(Icon::List, v.label(), n.to_string(), Cmd::None))
                }
                for (&i, flags) in &h.flags {
                    items.push(pal_line(
                        s,
                        i,
                        flags.iter().map(|s| trn(s)).collect::<Vec<_>>().join(" · "),
                        Cmd::Pal(i),
                    ))
                }
                e.push_sheet(Sheet::new("セーブ診断", items))
            },
        )
    }
    fn read_other(&mut self, path: PathBuf, import: bool, source: usize, cx: &mut Context<Self>) {
        self.compare_source(path, import, source, false, cx)
    }
    fn compare_source(
        &mut self,
        path: PathBuf,
        import: bool,
        source: usize,
        draft: bool,
        cx: &mut Context<Self>,
    ) {
        let s = self.data.as_ref().unwrap();
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let sc = scope(self, s);
        self.run(
            cx,
            "比較",
            move || {
                let tmp = tempfile::tempdir()?;
                let (entry, global) = if import || draft {
                    (path.clone(), GlobalSource::Nearby)
                } else {
                    let archive = pal_edit::save::backup::inspect(&path)?;
                    let (entry, _) = archive.recover(tmp.path())?;
                    let global = archive.source_for(&entry)?;
                    (entry, global)
                };
                let other = World::open_with_source(&entry, global)?;
                if import && source == usize::MAX && other.players.len() > 1 {
                    return Ok(Sheet::new(
                        "プレイヤー",
                        other
                            .players
                            .iter()
                            .enumerate()
                            .map(|(i, n)| {
                                line(Icon::Account, n, "", Cmd::Read(path.clone(), true, i))
                            })
                            .collect(),
                    ));
                }
                let index = if draft && other.global_only() {
                    0
                } else if import {
                    if source == usize::MAX { 0 } else { source }
                } else {
                    (0..other.players.len())
                        .find(|&n| {
                            w.player_identity(sc.player).is_some()
                                && other.player_identity(n) == w.player_identity(sc.player)
                        })
                        .context("所有者")?
                };
                let mut items = vec![];
                let differences = if draft {
                    ops::compare_draft(&g, &w, &edits, &sc, &other, index)?
                } else {
                    ops::compare(&g, &w, &edits, &sc, &other, index, import)?
                };
                for d in differences {
                    let tag = trn(d.group);
                    let ro = draft || matches!(d.action, Restore::ReadOnly);
                    let action = if ro {
                        Cmd::None
                    } else {
                        Cmd::Preview(Arc::new(d.action), d.name.clone(), d.detail.clone())
                    };
                    items.push(Item {
                        icon: if ro { Icon::LockClosed } else { Icon::Import },
                        name: format!("{tag} · {}", d.name),
                        detail: d.detail,
                        action,
                        pal: d.focus,
                    });
                }
                items.sort_by_key(|r| matches!(r.action, Cmd::None));
                Ok(Sheet::new(
                    if draft {
                        "下書きと比較"
                    } else if import {
                        "別ワールドから取り込む"
                    } else {
                        "差分と復元"
                    },
                    items,
                ))
            },
            Self::push_sheet,
        )
    }
    fn structural(
        &mut self,
        title: &'static str,
        cx: &mut Context<Self>,
        op: impl FnOnce(&Game, &World, &Changes, &Scope) -> Result<(World, Option<usize>)>
        + Send
        + 'static,
    ) {
        let s = self.data.as_ref().unwrap();
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let sc = scope(self, s);
        let dir = s.dir.clone();
        self.run(
            cx,
            title,
            move || {
                let (next, focus) = op(&g, &w, &edits, &sc)?;
                Ok((Session::from_world(Some(&g), &dir, next, false)?, focus))
            },
            move |e, (s, f)| {
                e.complete_action(s, f, JournalEntry::from(trn(title)), false);
                e.expire_tabs()
            },
        )
    }
    fn base_sheet(&mut self, camp: usize, work: usize, cx: &mut Context<Self>) {
        let s = self.data.as_ref().unwrap();
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let sc = scope(self, s);
        let dex = self.ready_dex();
        self.run(
            cx,
            "拠点配置",
            move || ops::staff(&g, &w, &edits, &sc, camp, work, dex.as_deref()),
            move |e, plan| {
                let mut items = vec![line(
                    Icon::StatWork,
                    "作業指数",
                    format!(
                        "{:.2} → {:.2}   ·   {} {} → {}",
                        plan.before,
                        plan.after,
                        trn("食事量"),
                        plan.food[0],
                        plan.food[1]
                    ),
                    Cmd::None,
                )];
                if !plan.assigned.is_empty() {
                    items.push(line(
                        Icon::Move,
                        "移動",
                        format!(
                            "{} #{} · +{} / {}",
                            trn("拠点"),
                            camp,
                            plan.assigned.len(),
                            plan.free
                        ),
                        Cmd::Move(camp, Arc::new(plan.assigned.clone())),
                    ))
                }
                let s = e.data.as_ref().unwrap();
                for m in plan.members {
                    let info = format!(
                        "{}  {} Lv.{}  ×{:.2}   {}  {}  {}",
                        if m.incumbent {
                            "✓"
                        } else if plan.assigned.contains(&m.index) {
                            "+"
                        } else {
                            "·"
                        },
                        trn(WORK_LABELS[work]),
                        m.level,
                        m.rate,
                        if m.night { "☾" } else { "" },
                        trn("食事量"),
                        m.food.map_or("?".into(), |n| n.to_string())
                    );
                    items.push(pal_line(s, m.index, info, Cmd::Pal(m.index)))
                }
                e.push_sheet(Sheet::new(WORK_LABELS[work], items))
            },
        )
    }
    fn progress_sheet(&mut self, cx: &mut Context<Self>) {
        let s = self.data.as_ref().unwrap();
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let mode = self.mode;
        let player = s.player;
        self.run(
            cx,
            "進捗",
            move || {
                Ok(ops::progress(
                    &w.materialize(&g, mode, &edits)?
                        .settings(player, &g, mode)?,
                ))
            },
            |e, rows| {
                let items = rows
                    .into_iter()
                    .map(|p| {
                        let name = progress_title(&p);
                        let detail = p.value.clone();
                        let action = if p.remaining.is_empty() {
                            Cmd::Jump(p.prefix.clone())
                        } else {
                            Cmd::Missing(Arc::new(p))
                        };

                        line(Icon::List, &name, detail, action)
                    })
                    .collect();
                e.push_sheet(Sheet::new("進捗", items))
            },
        )
    }
    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let s = self.data.as_ref().unwrap();
        let Some(dir) = draft_dir(s) else { return };
        if !s.dirty() || s.needs_cheat && self.mode != Mode::Cheat {
            self.warn("要確認".into());
            return;
        }
        let (g, w, edits) = (self.game.clone().unwrap(), s.world.clone(), s.edits.clone());
        let mode = self.mode;
        self.run(
            cx,
            "下書きを保存",
            move || {
                fs::create_dir_all(&dir)?;
                let dest = dir.join(format!(
                    "{}-{:08x}",
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
                    rand::random::<u32>()
                ));
                g.export_draft(&w, &dest, &edits, mode)?;
                let mut paths = vec![];
                drafts(&dest, 1, &mut paths);
                ensure!(paths.len() == 1, "Level.sav");
                let checked = World::open_with_source(&paths[0], GlobalSource::Nearby)?;
                ensure!(
                    checked.stores().iter().all(|s| s.problem.is_none()),
                    "保管データ"
                );
                Ok(())
            },
            |e, _| e.notice = trn("下書きを保存"),
        )
    }
    fn execute_studio(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if self.busy || self.game.is_none() || self.data.is_none() {
            return;
        }
        let s = self.data.as_ref().unwrap();
        match cmd {
            Cmd::None => {}
            Cmd::Scope => self.selection_breakdown(),
            Cmd::Readjust => self.readjust_copies(),
            Cmd::Range(loc) => self.scope_details(loc),
            Cmd::Issues => self.issue_sheet(),
            Cmd::Related => self.impact_sheet(),
            Cmd::Alerts => self.alerts_sheet(),
            Cmd::Transfer(i, mask) => self.transfer_sheet(i, mask),
            Cmd::Back => self.previous_roster(),
            Cmd::DraftDiff(path) => self.compare_source(path, false, usize::MAX, true, cx),
            Cmd::Tab(n) => self.tab(n, cx),
            Cmd::Health => self.health_sheet(cx),
            Cmd::Export(h) => {
                if let Some(file) = FileDialog::new()
                    .set_file_name("pal-edit-report.json")
                    .add_filter("JSON", &["json"])
                    .save_file()
                {
                    match h.export(&file) {
                        Err(err) => self.warn(err.to_string()),
                        Ok(_) => self.notice = trn("保存しました"),
                    }
                }
            }
            Cmd::Compare(import) => {
                let dialog = FileDialog::new();
                if let Some(path) = if import {
                    dialog.add_filter("Level.sav", &["sav"])
                } else {
                    dialog.add_filter("ZIP", &["zip"])
                }
                .pick_file()
                {
                    self.read_other(path, import, usize::MAX, cx)
                }
            }
            Cmd::Read(path, import, n) => self.read_other(path, import, n, cx),
            Cmd::Preview(r, name, detail) => {
                let title = match r.as_ref() {
                    Restore::Build(..) => "新規生成",
                    Restore::Stats(..) => "個体編集",
                    _ => "変更",
                };
                self.push_sheet(Sheet::new(
                    title,
                    vec![
                        line(Icon::List, &name, detail, Cmd::None),
                        line(Icon::Check, "検査して反映", trn(title), Cmd::Restore(r)),
                    ],
                ))
            }
            Cmd::Restore(r) => {
                self.structural("取り込み", cx, move |g, w, v, sc| r.apply(g, w, v, sc))
            }
            Cmd::HealAll => self.restore(None, cx),
            Cmd::Batch => {
                use BatchOp::*;
                let items = [
                    Iv, Add, Replace, Remove, Forget, Work, Name, Repair, Experience, Rank,
                ]
                .into_iter()
                .map(|op| {
                    let (label, hint) = action_label(op);
                    line(
                        Icon::Adjust,
                        label,
                        hint,
                        if hint.is_empty() || op == Work {
                            Cmd::Evaluate(op)
                        } else {
                            Cmd::Ask(op)
                        },
                    )
                })
                .collect();
                self.push_sheet(Sheet::new("一括編集", items))
            }
            Cmd::Ask(k) => {
                let (name, hint) = action_label(k);
                self.push_sheet(
                    Sheet::new(
                        name,
                        vec![line(Icon::List, "プレビュー", hint, Cmd::Evaluate(k))],
                    )
                    .input(Cmd::Evaluate(k), hint),
                )
            }
            Cmd::Evaluate(k) => self.batch_sheet(k),
            Cmd::Boxes => {
                let mut items = vec![line(
                    Icon::Plus,
                    "検索条件を保存",
                    &self.roster_filter.text,
                    Cmd::SaveBox,
                )];
                for k in self.studio.workspace.boxes.keys() {
                    items.push(line(Icon::Filter, k, "", Cmd::ApplyBox(k.clone())));
                    items.push(line(Icon::Trash, "削除", k, Cmd::DropBox(k.clone())))
                }
                items.extend(
                    ops::BOXES
                        .iter()
                        .map(|&c| line(Icon::Filter, c.label(), "", Cmd::Collect(c))),
                );
                self.push_sheet(Sheet::new("スマートボックス", items))
            }
            Cmd::Collect(c) => self.collect_sheet(c),
            Cmd::SaveBox => self.push_sheet(
                Sheet::new(
                    "検索条件を保存",
                    vec![line(
                        Icon::Check,
                        "保存",
                        &self.roster_filter.text,
                        Cmd::Remember,
                    )],
                )
                .input(Cmd::Remember, ""),
            ),
            Cmd::Remember => {
                let k = self.filter.text.trim().to_owned();
                if k.is_empty() || k.len() > 120 || self.studio.workspace.boxes.len() >= 100 {
                    return;
                }
                let ws = &mut self.studio.workspace;
                ws.layouts.insert(k.clone(), (ws.single_page, ws.density));
                ws.boxes
                    .insert(k, s.grid.snapshot(&self.roster_filter.text));
                self.remember_view();
                self.studio_back();
                self.studio_back();
                self.execute_studio(Cmd::Boxes, cx)
            }
            Cmd::ApplyBox(k) => {
                if let Some((grid, q)) = self
                    .studio
                    .workspace
                    .boxes
                    .get(&k)
                    .cloned()
                    .and_then(Grid::restore)
                {
                    self.bookmark();
                    if let Some(&(single, density)) = self.studio.workspace.layouts.get(&k) {
                        self.studio.workspace.single_page = single;
                        self.studio.workspace.density = density.min(2);
                    }
                    self.data.as_mut().unwrap().grid = grid;
                    self.roster_filter.clear();
                    self.roster_filter.text = q;
                    self.filter.clear();
                    self.panel = Panel::Roster;
                    self.studio.pages.clear();
                    self.resume_roster(None)
                }
            }
            Cmd::DropBox(k) => {
                self.studio.workspace.layouts.remove(&k);
                self.studio.workspace.boxes.remove(&k);
                self.remember_view();
                self.studio_back();
                self.execute_studio(Cmd::Boxes, cx)
            }
            Cmd::Pal(i) => {
                self.bookmark();
                self.panel = Panel::Roster;
                self.filter.clear();
                self.reveal(i)
            }
            Cmd::Mark(ids) => {
                let s = self.data.as_mut().unwrap();
                s.marked = ids.iter().copied().collect();
                s.multi = true;
                s.marked_page = 0;
                self.panel = Panel::Roster;
                self.filter.clear();
            }
            Cmd::Proof => {
                if let Some(i) = s.selection() {
                    self.select(i);
                    self.open_proof();
                }
            }
            Cmd::Parents => {
                if let Some(i) = s.selection() {
                    let id = s.world.pals[i].id.clone();
                    self.panel = Panel::Roster;
                    self.filter.clear();
                    self.open_parents(id, cx)
                }
            }
            Cmd::Pins => {
                let items = s
                    .world
                    .pals
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        self.studio.workspace.pins.contains(&p.selection_id()) && s.visible(p)
                    })
                    .map(|(i, _)| pal_line(s, i, summary(s, i), Cmd::Pal(i)))
                    .collect();
                self.push_sheet(Sheet::new("ピン留め", items))
            }
            Cmd::Pin(i) => {
                let id = s.world.pals[i].selection_id();
                let pins = &mut self.studio.workspace.pins;
                if !pins.remove(&id) {
                    pins.insert(id);
                }
                self.remember_view();
                self.open_studio(cx)
            }
            Cmd::Progress => self.progress_sheet(cx),
            Cmd::Missing(p) => {
                let mut items = vec![line(
                    Icon::Progress,
                    &progress_title(&p),
                    &p.value,
                    Cmd::Jump(p.prefix.clone()),
                )];
                items.extend(
                    p.remaining
                        .iter()
                        .map(|(n, k)| line(Icon::ChevronRight, n, "", Cmd::Jump(k.clone()))),
                );
                self.push_sheet(Sheet::new(&progress_title(&p), items))
            }
            Cmd::Jump(key) => {
                self.studio.tabs[2] = None;
                self.studio.jump = Some(key);
                self.tab(2, cx)
            }
            Cmd::Camps => self.push_sheet(Sheet::new(
                "拠点配置",
                s.camps
                    .iter()
                    .map(|&camp| line(Icon::Camp, "拠点", format!("#{camp}"), Cmd::Jobs(camp)))
                    .collect(),
            )),
            Cmd::Jobs(camp) => self.push_sheet(Sheet::new(
                "作業適性",
                WORK_LABELS
                    .iter()
                    .enumerate()
                    .map(|(n, k)| line(Icon::StatWork, k, format!("#{camp}"), Cmd::Plan(camp, n)))
                    .collect(),
            )),
            Cmd::Plan(camp, k) => self.base_sheet(camp, k, cx),
            Cmd::Move(camp, ids) => self.structural("拠点配置", cx, move |g, w, v, sc| {
                ensure!(ids.iter().all(|&i| sc.free(w, i)), "保護");
                w.transfer(
                    g,
                    sc.mode,
                    v,
                    transfer::Order {
                        player: sc.player,
                        selected: (*ids).clone(),
                        operation: transfer::Operation::Move,
                        destination: Location::Camp(camp),
                        first: 0,
                    },
                )
            }),
            Cmd::Undo(redo) => self.time_step(redo),
            Cmd::Density => {
                self.studio.workspace.density = (self.studio.workspace.density + 1) % 3;
                self.remember_view();
                self.open_studio(cx)
            }
            Cmd::WriteDraft => self.keep_draft(cx),
            Cmd::Drafts => {
                if let Some(dir) = draft_dir(s) {
                    let mut paths = vec![];
                    drafts(&dir, 0, &mut paths);
                    paths.sort();
                    paths.reverse();
                    self.push_sheet(Sheet::new(
                        "下書きを開く",
                        paths
                            .into_iter()
                            .flat_map(|p| {
                                let name = p
                                    .strip_prefix(&dir)
                                    .ok()
                                    .and_then(|v| v.iter().next())
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned();
                                [
                                    line(
                                        Icon::Folder,
                                        &name,
                                        trn("コピー"),
                                        Cmd::Resume(p.clone()),
                                    ),
                                    line(Icon::List, "下書きと比較", name, Cmd::DraftDiff(p)),
                                ]
                            })
                            .collect(),
                    ))
                }
            }
            Cmd::Resume(path) => {
                if self.discard_ok() {
                    self.remember_view();
                    self.load_source(path, GlobalSource::Nearby, cx)
                }
            }
            Cmd::File(action) => self.run_file(action, cx),
        }
    }

    pub(super) fn studio_keys(
        &mut self,
        k: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.game.is_none() || self.data.is_none() || self.filter.naming {
            return false;
        }
        let key = k.keystroke.key.as_str();
        let m = k.keystroke.modifiers;
        if m.control && m.number_of_modifiers() == 1 {
            if key == "k" {
                self.open_studio(cx);
                return true;
            }
            if key == "," && self.can_navigate() {
                self.open_preferences();
                return true;
            }
            if self.workspace_page()
                && let Some(n) = match key {
                    "1" => Some(0),
                    "2" | "g" => Some(1),
                    "3" => Some(2),
                    _ => None,
                }
            {
                self.tab(n, cx);
                return true;
            }
        }
        if !matches!(self.panel, Panel::Studio) || m != Modifiers::default() {
            return false;
        }
        if key == "escape" {
            if self.studio.pages.last().is_some_and(|p| p.batch.is_some())
                && !self.filter.text.is_empty()
            {
                self.filter.clear();
                self.studio.cursor = 0;
            } else {
                self.studio_back();
            }
            return true;
        }
        let Some(sheet) = self.studio.pages.last() else {
            return false;
        };
        let shown = sheet.view(&self.filter.text);
        let pos = self.cursor(&shown);
        let num = self.page_size();
        self.studio.query = self.filter.text.clone();
        match key {
            "down" | "pagedown" => {
                self.studio.cursor =
                    (pos + if key == "down" { 1 } else { num }).min(shown.len().saturating_sub(1))
            }
            "up" | "pageup" => {
                self.studio.cursor = pos.saturating_sub(if key == "up" { 1 } else { num })
            }
            "enter" if self.filter.focus.is_focused(window) => {
                if let Some(batch) = &sheet.batch {
                    if !shown.is_empty()
                        && let Some(target) = batch.selected_focus.borrow().as_ref()
                    {
                        window.focus(target, cx);
                    }
                    return true;
                }
                if let Some(cmd) = sheet
                    .input
                    .clone()
                    .or_else(|| shown.get(pos).map(|&i| sheet.items[i].action.clone()))
                {
                    self.execute_studio(cmd, cx)
                }
            }
            _ => return false,
        }
        true
    }
    fn cursor(&self, shown: &[usize]) -> usize {
        if self.studio.query == self.filter.text {
            self.studio.cursor.min(shown.len().saturating_sub(1))
        } else {
            0
        }
    }
    fn page_size(&self) -> usize {
        [12, 10, 8][self.studio.workspace.density as usize % 3]
    }
    pub(super) fn studio_body(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let Some(page) = self.studio.pages.last() else {
            return col();
        };
        let shown = page.view(&self.filter.text);
        let per = self.page_size();
        let page_count = shown.len().div_ceil(per).max(1);
        let pos = self.cursor(&shown);
        let current = pos / per;
        let mut list = col()
            .flex_1()
            .min_h_0()
            .id("studio-list")
            .scroll_y((current, shown.len(), self.studio.pages.len()))
            .gap_1()
            .role(Role::List)
            .aria_label(tr(page.title.clone()));
        let header = row()
            .gap_2()
            .flex_none()
            .child(
                t.tool("work-prev", Icon::ArrowLeft, "戻る", t.fg, cx, |e, _| {
                    e.studio_back()
                }),
            )
            .child(
                bold(page.title.clone(), 16., t.fg)
                    .max_w(px(245.))
                    .truncate(),
            )
            .child(txt(
                page.batch
                    .as_ref()
                    .map_or_else(|| shown.len().to_string(), |b| b.count(shown.len())),
                12.,
                t.dim,
            ))
            .child(gap());
        let header = if let Some(batch) = &page.batch {
            header.child(batch.controls(t, &shown, cx))
        } else {
            header
        };
        let mut pager = row().gap_2().flex_none().child(gap());
        for (n, icon, delta, label) in [
            (0, Icon::ChevronLeft, -1, "前へ"),
            (1, Icon::ChevronRight, 1, "次へ"),
        ] {
            if n == 1 {
                pager = pager.child(txt(format!("{} / {page_count}", current + 1), 12., t.dim))
            }
            pager = pager.child(t.tool(
                ("sheet-page", n as usize),
                icon,
                label,
                t.dim,
                cx,
                move |e, _| {
                    e.studio.query = e.filter.text.clone();
                    e.studio.cursor = roster_ui::step_page(current, page_count, delta) * per;
                },
            ))
        }
        let search = self.filter.view(
            window,
            t,
            false,
            if page.input.is_some() {
                "入力"
            } else {
                "検索"
            },
            cx,
        );
        let h = [34., 40., 48.][self.studio.workspace.density as usize % 3];
        for (slot, &n) in shown.iter().enumerate().skip(current * per).take(per) {
            let item = &page.items[n];
            let action = item.action.clone();
            let on = slot == pos;
            let active = !matches!(action, Cmd::None);
            let caption = page
                .batch
                .as_ref()
                .and_then(|b| b.caption(self.data.as_ref().unwrap(), n));
            let full = format!("{}   {}", item.name, item.detail);
            let mut parts = row()
                .w_full()
                .gap_3()
                .px_3()
                .h(px(h))
                .rounded(px(6.))
                .when(on, |d| d.bg(rgb(t.soft)));
            if let Some(i) = item.pal {
                parts = parts.child(self.icon(self.data.as_ref().unwrap(), i, 28.))
            } else {
                parts = parts.child(item.icon.view(16., t.dim))
            }
            parts = parts
                .child(
                    txt(item.name.clone(), 14., t.fg)
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                )
                .child(
                    txt(caption.map_or_else(|| item.detail.clone(), trn), 13., t.dim)
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                );
            if active {
                parts = parts.child(Icon::ChevronRight.view(14., t.dim))
            }
            let row_id = if page.batch.is_some() {
                "batch-detail"
            } else {
                "studio-item"
            };
            let row = act((row_id, n), cx, move |e, cx| {
                e.studio.cursor = slot;
                e.studio.query = e.filter.text.clone();
                e.execute_studio(action.clone(), cx)
            })
            .w_full()
            .when(!active && page.batch.is_none(), |d| d.cursor_default())
            .when(page.batch.is_some(), |d| d.aria_selected(on))
            .aria_label(tr(full.clone()))
            .hover(move |d| d.bg(rgb(t.hover)))
            .child(parts)
            .hint(t, full);
            if on && let Some(batch) = &page.batch {
                batch.selected_focus.replace(keys_ui::last_built());
            }
            list = list.child(row)
        }
        if shown.is_empty() {
            list = list.child(txt("該当なし", 14., t.dim).p_3());
            if page.batch.is_some() && !page.items.is_empty() {
                list = list.child(row().px_3().child(t.button(
                    "batch-clear",
                    "検索・絞り込みを解除",
                    t.fg,
                    cx,
                    |e, _| e.clear_batch_filter(),
                )));
            }
        }
        let mut side = col()
            .w(px(270.))
            .flex_none()
            .min_h_0()
            .gap_3()
            .p_4()
            .bg(rgb(t.surface))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(t.line));
        let mut content = col()
            .id("inspection")
            .scroll_y((pos, shown.len()))
            .gap_3()
            .flex_1()
            .min_h_0();
        if let Some(&index) = shown.get(pos) {
            let it = &page.items[index];
            if let Some(i) = it.pal {
                let s = self.data.as_ref().unwrap();
                if let Some(batch) = page.batch.as_ref() {
                    content = content.child(bold(it.name.clone(), 14., t.fg).whitespace_normal());
                    if let Some(label) = batch.caption(s, index) {
                        content = content.child(bold(label, 13., t.fg).whitespace_normal());
                    }
                    content = content.child(txt(it.detail.clone(), 13., t.dim).whitespace_normal());
                }
                content = content
                    .child(self.icon(s, i, 72.))
                    .child(txt(summary(s, i), 12., t.dim).whitespace_normal());
                if let Some(g) = &self.game {
                    let v = ops::verdict(g, &s.world, i, s.stats(i));
                    let st = s.stats(i);
                    content = content.child(
                        row()
                            .gap_2()
                            .child(
                                bold(s.labels[i].clone(), 14., t.fg)
                                    .min_w_0()
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(txt(v.label(), 12., t.dim)),
                    );
                    for (passive, ids) in [(true, &st.passives), (false, &st.equipped)] {
                        if !ids.is_empty() {
                            content = content.child(
                                txt(
                                    ids.iter()
                                        .map(|v| g.name(v, passive))
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                    13.,
                                    t.dim,
                                )
                                .whitespace_normal(),
                            )
                        }
                    }
                }
            }
            if page.batch.is_none() {
                content = content
                    .child(bold(it.name.clone(), 15., t.fg).whitespace_normal())
                    .child(txt(it.detail.clone(), 13., t.dim).whitespace_normal())
            }
        }
        let s = self.data.as_ref().unwrap();
        for (i, _) in s
            .world
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| s.visible(p) && self.studio.workspace.pins.contains(&p.selection_id()))
            .take(if page.batch.is_some() { 0 } else { 5 })
        {
            content = content.child(
                act(("studio-pin", i), cx, move |e, cx| {
                    e.execute_studio(Cmd::Pal(i), cx)
                })
                .gap_2()
                .aria_label(tr(s.labels[i].clone()))
                .child(self.icon(s, i, 32.))
                .child(
                    txt(s.labels[i].clone(), 13., t.fg)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                ),
            )
        }
        side = side.child(content);
        if let Some(batch) = &page.batch {
            side = side.child(batch.action(t, &shown, cx));
        }
        row()
            .w_full()
            .flex_1()
            .min_h_0()
            .p_4()
            .gap_3()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.surface))
                    .p_4()
                    .gap_3()
                    .child(header)
                    .child(
                        row()
                            .w_full()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(search))
                            .when(!page.hint.is_empty(), |d| {
                                d.child(txt(page.hint.clone(), 13., t.dim))
                            }),
                    )
                    .when_some(page.batch.as_ref(), |d, b| d.child(b.filters(t, cx)))
                    .child(list)
                    .child(pager),
            )
            .when(
                page.batch.is_some() || f32::from(window.viewport_size().width) > 980.,
                |d| d.child(side.h_full()),
            )
    }
}
fn progress_title(p: &ops::Progress) -> String {
    let tag = match p
        .prefix
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
    {
        "PalCaptureCount" => "捕獲数",
        "PaldeckUnlockFlag" => "図鑑解放",
        "NormalBossDefeatFlag" => "ボス討伐",
        "TowerBossDefeatFlag" => "塔ボス討伐",
        "SpecificBossDefeatFlag" => "特殊ボス撃破",
        "RaidBossDefeatCount" => "レイド勝利数",
        "RelicPossessNumMap" => "所持レリック",
        "NoteObtainForInstanceFlag" => "手記取得",
        "ItemPickupObtainForInstanceFlag" => "拾得記録",
        "FastTravelPointUnlockFlag" => "ファストトラベル",
        "UnlockedWorldMapFlags" => "地図解放",
        id if p.prefix.contains("/mask/") => id,
        _ => "",
    };
    format!("{}  {}", trn(&p.section), trn(tag))
}
