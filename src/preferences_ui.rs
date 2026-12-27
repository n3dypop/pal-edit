use super::*;

pub(crate) struct PreferencesPage {
    pub(crate) previous: Panel,
    draft: Preferences,
    steam: Option<PathBuf>,
    current_game: Option<PathBuf>,
    current_save: Option<PathBuf>,
    inventory: std::cell::RefCell<Option<FileInventory>>,
    relative_error: bool,
    game_picked: bool,
    startup_picked: bool,
    /// Where the editor keeps its own files, as chosen now and as opened.
    data: pal_edit::home::Choice,
    data_before: pal_edit::home::Choice,
    /// The tab shown, and the kind of preset on the presets tab.
    tab: PrefTab,
    pub(crate) preset_kind: skill_preset_ui::PresetKind,
}

#[derive(Default)]
struct FileInventory {
    players: Option<PathBuf>,
    global: Option<PathBuf>,
    counts: [usize; 2],
    files: std::collections::HashSet<PathBuf>,
}
impl FileInventory {
    fn refresh(
        players: Option<PathBuf>,
        global: Option<PathBuf>,
        paths: impl Iterator<Item = PathBuf>,
    ) -> Self {
        let mut counts = [0; 2];
        if let Some(list) = players.as_ref().and_then(|dir| std::fs::read_dir(dir).ok()) {
            for entry in list.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".sav") && entry.file_type().is_ok_and(|ty| ty.is_file()) {
                    counts[usize::from(name.ends_with("_dps.sav"))] += 1;
                }
            }
        }
        let files = paths.filter(|p| p.is_file()).collect();
        Self {
            players,
            global,
            counts,
            files,
        }
    }
}

/// The settings page's tabs.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum PrefTab {
    #[default]
    General,
    Game,
    Presets,
    Files,
}
impl PrefTab {
    const ALL: [PrefTab; 4] = [Self::General, Self::Game, Self::Presets, Self::Files];
    fn label(self) -> &'static str {
        match self {
            Self::General => "全般",
            Self::Game => "ゲームデータ",
            Self::Presets => "プリセット",
            Self::Files => "ファイル",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocationField {
    Game,
    Saves,
    Startup,
    Backups,
}
impl LocationField {
    fn value(self, p: &mut Locations) -> &mut Option<PathBuf> {
        match self {
            Self::Game => &mut p.game,
            Self::Saves => &mut p.saves,
            Self::Startup => &mut p.startup,
            Self::Backups => &mut p.backups,
        }
    }
}
fn install_root(path: &Path) -> PathBuf {
    if let Some(root) = path.ancestors().nth(4)
        && root.join("Pal/Content/Paks/Pal-Windows.pak") == path
    {
        return root.to_owned();
    }
    path.parent().unwrap_or(path).to_owned()
}

impl PreferencesPage {
    fn display_path(&self, f: LocationField) -> Option<PathBuf> {
        let p = &self.draft.paths;
        match f {
            LocationField::Game => p.game.clone().or_else(|| self.steam.clone()),
            LocationField::Saves => p.save_dir(),
            LocationField::Startup => p.startup.clone(),
            LocationField::Backups => p.backup_dir().ok(),
        }
    }
    fn choose(&mut self, f: LocationField) {
        let dir = self.display_path(f).or_else(|| self.draft.paths.save_dir());
        let folder = dir
            .as_deref()
            .and_then(|d| d.ancestors().find(|p| p.is_dir()));
        let chosen = if f == LocationField::Startup {
            select_save(folder)
        } else {
            let title = match f {
                LocationField::Game => "ゲーム本体の Palworld フォルダ",
                LocationField::Saves => "セーブを開くときの初期フォルダ",
                _ => "ZIP バックアップの保存先",
            };
            let mut dialog = FileDialog::new().set_title(pal_edit::i18n::text(title));
            if let Some(d) = folder {
                dialog = dialog.set_directory(d);
            }
            dialog.pick_folder()
        };
        if let Some(p) = chosen {
            self.game_picked |= f == LocationField::Game;
            self.startup_picked |= f == LocationField::Startup;
            *f.value(&mut self.draft.paths) = Some(p);
        }
    }
}

impl PreferencesPage {
    /// Picks the global pal box used for every world.
    fn choose_global(&mut self) {
        let mut dialog = FileDialog::new()
            .set_title(pal_edit::i18n::text("グローバルパルボックス"))
            .add_filter(pal_edit::i18n::text("セーブデータ"), &["sav"])
            .set_file_name("GlobalPalStorage.sav");
        if let Some(d) = self
            .draft
            .paths
            .global
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .or_else(|| self.draft.paths.save_dir())
            .filter(|d| d.is_dir())
        {
            dialog = dialog.set_directory(d);
        }
        if let Some(path) = dialog.pick_file() {
            self.draft.paths.global = Some(path);
        }
    }
    fn choose_data(&mut self) {
        let mut dialog =
            FileDialog::new().set_title(pal_edit::i18n::text("エディタのデータの保存先"));
        if let Some(d) = self.data.resolve().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(d);
        }
        if let Some(dir) = dialog.pick_folder() {
            let keep_relative = self.data.relative();
            self.data.path = Some(if keep_relative {
                pal_edit::home::relative_to_exe(&dir).unwrap_or(dir)
            } else {
                dir
            });
        }
    }
    /// Writes the chosen folder relative to the executable's folder, or
    /// back as a full path. False when it is on another drive.
    fn toggle_relative(&mut self) -> bool {
        let Some(path) = self.data.path.clone() else {
            return false;
        };
        if path.is_relative() {
            self.data.path = self.data.resolve().map(|p| pal_edit::home::normal_path(&p));
            return true;
        }
        match pal_edit::home::relative_to_exe(&path) {
            Some(r) => {
                self.data.path = Some(r);
                true
            }
            None => false,
        }
    }
}

impl Editor {
    pub(super) fn preferences(&self) -> Preferences {
        Preferences {
            paths: self.paths.clone(),
            mode: self.mode,
            theme: self.theme,
            motion: self.motion,
            text_size: self.text_size,
            language: self.language.clone(),
            window: self.window_place,
        }
    }
    pub(crate) fn open_preferences(&mut self) {
        let previous = std::mem::replace(&mut self.panel, Panel::Roster);
        self.panel = Panel::Preferences(Box::new(PreferencesPage {
            previous,
            draft: self.preferences(),
            steam: preferences::detect(),
            game_picked: false,
            inventory: Default::default(),
            relative_error: false,
            startup_picked: false,
            data: pal_edit::home::choice(),
            data_before: pal_edit::home::choice(),
            tab: PrefTab::default(),
            preset_kind: Default::default(),
            current_game: self.game.as_ref().map(|g| install_root(g.assets.path())),
            current_save: self.data.as_ref().map(|s| {
                if s.dir.is_dir() {
                    s.dir.join("Level.sav")
                } else {
                    s.dir.clone()
                }
            }),
        }));
        self.warning = false;
        self.notice = "この PC の設定です。セーブデータには書き込みません".into();
        if let Err(err) = Preferences::load() {
            self.warn(format!(
                "設定を読み込めません。保存すると設定を作り直します　{err}"
            ));
        }
    }
    /// Preview a draft without changing what is persisted on close or cancel.
    pub(super) fn preview_text_size(&self) -> TextSize {
        match &self.panel {
            Panel::Preferences(p) => p.draft.text_size,
            _ => self.text_size,
        }
    }

    pub(crate) fn close_preferences(&mut self) {
        if self.preset_rename.take().is_some() {
            self.filter.clear();
        }
        if let Panel::Preferences(p) = std::mem::replace(&mut self.panel, Panel::Roster) {
            self.panel = p.previous;
        }
        self.notice = "設定を閉じました".into();
        self.warning = false;
    }
    fn can_use_normal(&self) -> Result<()> {
        let Some(s) = &self.data else { return Ok(()) };
        s.check_standard(self.game.as_deref())
    }
    pub(super) fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        let Panel::Preferences(p) = &self.panel else {
            return;
        };
        let next = p.draft.clone();
        let old = self.preferences();
        let relabel = next.language != old.language && self.game.is_some();
        let requested_game = if relabel && !p.game_picked && next.paths.game == old.paths.game {
            self.game.as_ref().map(|g| g.assets.path().to_owned())
        } else {
            p.display_path(LocationField::Game)
        };
        let change_game = relabel
            || (p.game_picked || next.paths.game != old.paths.game)
                && match (requested_game.as_deref(), &self.game) {
                    (Some(path), Some(g)) => pak(path) != g.assets.path(),
                    (None, None) => false,
                    _ => true,
                };
        let requested = if p.startup_picked || next.paths.startup != old.paths.startup {
            next.paths.startup.clone()
        } else {
            None
        };
        let reload_save = requested.is_some() && requested != p.current_save;
        // Another global pal box opens the world again with it.
        let change_global = next.paths.global != old.paths.global && self.data.is_some();
        let reload = change_game || reload_save || change_global;
        if reload && !self.discard_ok() {
            return;
        }
        if change_game
            && let Some(dir) = &requested_game
            && !crate::accept_version(dir)
        {
            return;
        }
        if old.mode != next.mode {
            if next.mode == Mode::Cheat
                && !confirm(
                    "Extended mode を有効にして保存しますか？\n特殊個体の生成などを有効にします。追加する技とパッシブの習得条件は引き続き検査します。次回の起動時も有効です。\nゲームでの動作は保証できません。オフラインのコピーで使用してください。",
                )
            {
                return;
            }
            if next.mode == Mode::Normal
                && !reload
                && let Err(e) = self.can_use_normal()
            {
                self.warn(e.to_string());
                return;
            }
        }
        let data_choice = (p.data != p.data_before).then(|| p.data.clone());
        let data_restore = p.data_before.clone();
        if data_choice.is_some() {
            self.remember_view();
        }
        let original_language = old.language.clone();
        let current_game = self.game.clone();
        let current_world = self.data.as_ref().map(|s| s.world.clone());
        let source = if reload_save {
            requested
        } else if change_game || change_global {
            self.data
                .as_ref()
                .map(|s| s.dir.clone())
                .or_else(|| next.paths.startup.clone())
        } else {
            None
        };
        let global = source
            .as_deref()
            .map(|path| {
                if !change_global
                    && !reload_save
                    && let Some(w) = &current_world
                {
                    return w.global_source();
                }
                Session::choose_global(path, next.paths.global.clone())
            })
            .unwrap_or_default();
        self.run(
            cx,
            "参照先と編集モードを確認しています…",
            move || {
                let mut report = None;
                // What needs no new folder is checked before the switch, and
                // a later refusal puts the old folder back, so a failed save
                // never leaves the editor half moved.
                next.paths.check_changes(&old.paths)?;
                if let Some(path) = &source
                    && next.paths.startup.as_ref() == Some(path)
                {
                    preferences::validate_save(path)?;
                }
                let moved = data_choice
                    .as_ref()
                    .map(pal_edit::home::choose)
                    .transpose()
                    .context("エディタのデータの保存先を変更できません")?;
                let global_before = pal_edit::save::global_file();
                pal_edit::save::set_global_file(next.paths.global.clone());
                let undo = |err: anyhow::Error| {
                    if moved.is_some() {
                        let _ = pal_edit::home::choose(&data_restore);
                    }
                    pal_edit::assets::set_language(&original_language);
                    pal_edit::save::set_global_file(global_before.clone());
                    err
                };
                let rest = || -> Result<_> {
                // A destination with unreadable protection data is unsafe
                // to enter. Keep the old profile active on failure.
                let labels = moved.as_ref().map(|_| pal_edit::labels::Book::load()).transpose()?;
                let game = if change_game {
                    let dir = requested_game.context(
                        "Steam からゲーム本体を検出できません。フォルダを指定してください",
                    )?;
                    pal_edit::assets::set_language(&next.language);
                    let g = read_game(&dir)?;
                    report = Some(pal_edit::prepare::run(&g, &|_, _, _| {}));
                    Some(g)
                } else {
                    current_game
                };
                let data = source
                    .as_deref()
                    .map(|p| Session::read(game.as_deref(), p, global))
                    .transpose()?;
                if let Some(dir) = &next.paths.backups
                    && (next.paths.backups != old.paths.backups || reload)
                    && let Some(w) = data.as_ref().map(|s| &s.world).or(current_world.as_ref())
                {
                    w.check_backup_parent(dir)?;
                }
                next.save().context("エディタの設定を保存できません")?;
                Ok((game, data, labels))
                };
                let (game, data, labels) = rest().map_err(undo)?;
                Ok((next, game, data, report, moved, labels))
            },
            move |e, (p, g, data, report, moved, labels)| {
                e.settings_error=None;
                e.close_preferences();
                e.paths = p.paths;
                if e.mode != p.mode {
                    e.mode_pulse = Some(std::time::Instant::now());
                }
                e.mode = p.mode;
                e.theme = p.theme;
                e.motion = p.motion;
                e.text_size = p.text_size;
                e.language = p.language.clone();
                // Without a game to read again, the editor's own words still
                // follow the new language.
                if !change_game {
                    pal_edit::assets::set_language(&p.language);
                }
                e.refresh_theme = true;
                if change_game {
                    e.prepared = None;
                    e.forget_guide();
                    e.atlas = None;
                    e.skill_images = SkillImages::load(g.as_deref());
                    e.game = g;
                }
                e.notice = if p.mode == Mode::Cheat {
                    "設定を保存しました。Extended mode は次回の起動時も有効です"
                } else {
                    "設定を保存しました"
                }
                .into();
                if let Some(labels)=labels{
                    e.labels=labels;
                    e.labels_error=None;
                    e.preset_store.get_mut().take();
                    e.preset_view=None;
                    e.feedback.preset=None;
                    e.settings_cache=None;
                    e.panel=Panel::Roster;
                    e.filter.clear();
                    // Clear the old writer before accept_world saves a
                    // view. Never write profile A's pins into profile B.
                    e.studio=Default::default();
                    if data.is_none(){e.restore_view();}
                }
                if let Some(data) = data {
                    e.accept_world(data);
                } else if old.mode != p.mode && !matches!(e.panel, Panel::Training(_)) {
                    e.panel = Panel::Roster;
                    e.filter.clear();
                }
                if let Some(dir) = moved {
                    e.notice = format!(
                        "設定を保存しました。エディタのデータの保存先は {} です。絵とゲームのデータは次にゲーム本体を読み込むときにそこへ作ります",
                        dir.display()
                    );
                }
                if let Some(r) = report {
                    if let Some(s) = r.summary() {
                        e.warn(format!("{s}\n{}", pal_edit::i18n::text(&e.notice)));
                    }
                    e.prepared = Some(r);
                }
            },
        );
    }

    pub(super) fn preference_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        self.header_tool(
            "preferences",
            Icon::Settings,
            "エディタ設定（Ctrl+,）",
            t.fg,
            cx,
            |e, _| e.open_preferences(),
        )
        .aria_keyshortcuts("Control+,")
    }

    /// A drop-down of the game's languages: a button with the current
    /// one, the list below it while open.
    pub(super) fn language_menu(
        &self,
        id: &'static str,
        current: &str,
        cx: &mut Context<Self>,
        pick: fn(&mut Editor, &'static str, &mut Context<Editor>),
    ) -> Div {
        let t = self.colors;
        let name = pal_edit::assets::LANGUAGES
            .iter()
            .find(|(c, _)| *c == current)
            .map_or("日本語", |(_, n)| *n);
        let open = self.language_open == Some(id);
        let options = std::rc::Rc::new(std::cell::RefCell::new(Vec::<FocusHandle>::new()));
        let enter = options.clone();
        thread_local! {
            static BUTTON: std::cell::Cell<Option<(&'static str,Bounds<Pixels>)>>=const{std::cell::Cell::new(None)};
        }
        let button = act((id, 0usize), cx, move |e, _| {
            e.language_open = if e.language_open == Some(id) {
                None
            } else {
                Some(id)
            };
        })
        .aria_expanded(open)
        .child(
            canvas(move |b, _, _| BUTTON.set(Some((id, b))), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_key_down(cx.listener(move |e, k: &KeyDownEvent, window, cx| {
            if open && matches!(k.keystroke.key.as_str(), "down" | "tab" | "up") {
                let handles = enter.borrow();
                if let Some(h) = if k.keystroke.key == "up" || k.keystroke.modifiers.shift {
                    handles.last()
                } else {
                    handles.first()
                } {
                    window.focus(h, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if k.keystroke.key == "escape" && e.language_open == Some(id) {
                e.language_open = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .h(px(32.))
        .px_2()
        .gap_2()
        .border_1()
        .border_color(rgb(if open { t.fg } else { t.border }))
        .rounded(px(6.))
        .bg(rgb(t.surface));
        let button = if id == "language-first" {
            self.header_icon(button, Icon::Language, t.dim, cx)
        } else {
            button
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(Icon::Language.view(15., t.dim))
        }
        .child(bold(name, 13., t.fg))
        .child(
            if open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            }
            .view(14., t.dim),
        )
        .when(!open, |d| d.hint(t, "言語　ゲームの名前とエディタの表示"))
        .aria_label(tr(format!("言語　{name}")));
        let trigger = keys_ui::last_built();
        let mut shell = div().relative().flex_none().child(button);
        if open {
            let choices = options.clone();
            let mut list = div()
                .id((id, 1usize))
                .role(Role::ListBox)
                .aria_label(tr("言語"))
                .occlude()
                .w(px(220.))
                .max_h(px(360.))
                .scroll_y((id, 1usize))
                .p_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down_out(cx.listener(|e, _, _, cx| {
                    e.language_open = None;
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |e, k: &KeyDownEvent, window, cx| {
                    let handles = choices.borrow();
                    if !handles.is_empty()
                        && let Some(i) = handles.iter().position(|h| h.is_focused(window))
                    {
                        let n = handles.len();
                        let j = match k.keystroke.key.as_str() {
                            "home" => Some(0),
                            "end" => Some(n - 1),
                            "up" => Some(i.saturating_sub(1)),
                            "down" => Some((i + 1).min(n - 1)),
                            "tab" if k.keystroke.modifiers.shift => Some((i + n - 1) % n),
                            "tab" => Some((i + 1) % n),
                            _ => None,
                        };
                        if let Some(j) = j {
                            window.focus(&handles[j], cx);
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                    }
                    if k.keystroke.key == "escape" {
                        if let Some(handle) = &trigger {
                            window.focus(handle, cx);
                        }
                        e.language_open = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }));
            for (i, (code, label)) in pal_edit::assets::LANGUAGES.into_iter().enumerate() {
                let on = code == current;
                list = list.child(
                    act(("language", i), cx, move |e, cx| {
                        e.language_open = None;
                        pick(e, code, cx)
                    })
                    .role(Role::ListBoxOption)
                    .aria_label(tr(format!("言語　{label}")))
                    .aria_selected(on)
                    .h(px(30.))
                    .px_2()
                    .gap_2()
                    .rounded(px(6.))
                    .when(on, |d| d.bg(rgb(t.soft)))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(txt(label, 13., t.fg).flex_1())
                    .child(mono(code, 10.5, t.dim))
                    .when(on, |d| d.child(Icon::Check.view(14., t.fg))),
                );
                if let Some(h) = keys_ui::last_built() {
                    options.borrow_mut().push(h);
                }
            }
            let mut menu = anchored().snap_to_window_with_margin(px(8.));
            if let Some((_, b)) = BUTTON.get().filter(|(key, _)| *key == id) {
                menu = menu
                    .anchor(Anchor::TopRight)
                    .attach(b, Anchor::BottomRight)
                    .offset(point(px(0.), px(4.)));
            }
            shell = shell.child(
                deferred(menu.child(glass::still(
                    t,
                    None,
                    div().relative().child(list).child(keys_ui::popup_bar(t)),
                )))
                .with_priority(3),
            );
        }
        shell
    }

    /// Changes the language at once, from the first screen: saved, and the
    /// game's names read again when the game is open.
    pub(crate) fn switch_language(&mut self, code: &'static str, cx: &mut Context<Self>) {
        if self.language == code {
            return;
        }
        if self.data.is_some() || self.game.is_some() {
            // With a game open, go through the settings so the world is
            // read again with the new names and unsaved edits are asked for.
            self.open_preferences();
            if let Panel::Preferences(p) = &mut self.panel {
                p.draft.language = code.to_owned();
            }
            return self.apply_preferences(cx);
        }
        let mut prefs = self.preferences();
        prefs.language = code.to_owned();
        if let Err(e) = prefs.save() {
            return self.warn(format!("言語の設定を保存できません　{e:#}"));
        }
        self.language = code.to_owned();
        pal_edit::assets::set_language(code);
        if let Some(g) = &self.game {
            let dir = g.assets.path().to_owned();
            self.load_game(dir, cx);
        }
    }

    /// Where the editor keeps its own files: the default under
    /// %LOCALAPPDATA%, another folder, or one relative to the executable.
    fn data_location(&self, p: &PreferencesPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let resolved = p.data.resolve();
        let shown = |d: &Path| {
            d.display()
                .to_string()
                .replace('/', std::path::MAIN_SEPARATOR_STR)
        };
        let value = match (&p.data.path, &resolved) {
            (Some(rel), Some(abs)) if rel.is_relative() => {
                format!("{}（{}）", shown(rel), shown(abs))
            }
            (_, Some(abs)) => shown(abs),
            _ => "未設定".into(),
        };
        let relative = p.data.relative();
        let mut controls = row().gap_2().flex_none();
        if p.data.path.is_some() {
            controls = controls
                .child(
                    t.button(
                        "data-relative",
                        "相対パス",
                        if relative { t.surface } else { t.dim },
                        cx,
                        |e, _| {
                            if let Panel::Preferences(p) = &mut e.panel {
                                p.relative_error = !p.toggle_relative();
                            }
                        },
                    )
                    .checked(Role::Switch, relative)
                    .aria_label(tr(format!(
                        "実行ファイルのフォルダからの相対パスで記録　{}",
                        if relative { "オン" } else { "オフ" }
                    )))
                    .when(relative, |d| d.bg(rgb(t.fg))),
                )
                .child(
                    t.tool(
                        "data-reset",
                        Icon::Reset,
                        "標準に戻す",
                        t.dim,
                        cx,
                        |e, _| {
                            if let Panel::Preferences(p) = &mut e.panel {
                                p.relative_error = false;
                                p.data.path = None;
                            }
                        },
                    )
                    .aria_label(tr(format!("エディタのデータ　標準に戻す　{value}"))),
                );
        }
        controls = controls.child(
            t.tool(
                "data-pick",
                Icon::Folder,
                "フォルダを選択",
                t.fg,
                cx,
                |e, _| {
                    if let Panel::Preferences(p) = &mut e.panel {
                        p.relative_error = false;
                        p.choose_data();
                    }
                },
            )
            .aria_label(tr(format!("エディタのデータ　フォルダを選択　{value}"))),
        );
        col()
            .gap_1()
            .px_4()
            .py_3()
            .flex_none()
            .child(
                row()
                    .gap_2()
                    .child(bold("エディタのデータ", 14., t.fg))
                    .when(p.data.path.is_none(), |d| d.child(t.badge("標準", t.dim)))
                    .child(gap())
                    .child(controls),
            )
            .child(note(value, t.fg).text_size(font_px(13.)))
            .when(p.relative_error,|d|d.child(note("実行ファイルと別のドライブにあるため、相対パスにできません",t.gold)))
            .child(note(
                "設定・タグ・プリセット・標準のバックアップ・パルの絵・ゲームのデータ・記録の保存先です。変えると設定・タグ・プリセットを新しい場所へ写し、絵とゲームのデータはそこで作り直します。相対パスは実行ファイルのフォルダを基準にし、実行ファイルの隣の pal-edit.location に記録します（USB メモリなどで持ち運ぶとき）。",
                t.dim,
            ))
    }

    /// The game data card: the version read, the button that reads it
    /// again, and the game values the editor uses.
    fn game_data_settings(&self, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let facts = self.prepared.as_ref().filter(|r| {
            self.game
                .as_ref()
                .is_some_and(|g| g.assets.version() == r.version)
        });
        let supported = self
            .game
            .as_ref()
            .is_none_or(|g| g.assets.version() == SUPPORTED_GAME);
        col()
            .flex_none()
            .rounded_lg()
            .bg(rgb(if supported { t.surface } else { t.warn_bg }))
            .border_1()
            .border_color(rgb(if supported { t.line } else { t.warn_border }))
            .child(self.game_data_head(cx))
            .when_some(facts, |d, r| {
                d.child(t.line()).child(
                    div()
                        .px_4()
                        .py_3()
                        .child(self.facts_view(&r.version, &r.facts)),
                )
            })
    }

    fn game_data_head(&self, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let version = self.game.as_ref().map(|g| g.assets.version().to_owned());
        let supported = version.as_deref().is_none_or(|v| v == SUPPORTED_GAME);
        let state = match &version {
            Some(v) if v == SUPPORTED_GAME => format!("読み込んだ版 v{v}（対応版）"),
            Some(v) => format!("読み込んだ版 v{v}　対応版は v{SUPPORTED_GAME} です"),
            None => format!("ゲーム本体は未選択です　対応版 v{SUPPORTED_GAME}"),
        };
        row()
            .flex_none()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(bold("ゲームデータ", 14., t.fg))
                    .child(note(
                        "絵・数値・地図をゲーム本体から作り直し、開いているセーブを再度読み込みます。",
                        t.dim,
                    ))
                    .child(note(state, if supported { t.dim } else { t.gold })),
            )
            .child(
                t.button(
                    "reload-game-data",
                    "読み込み直す",
                    t.fg,
                    cx,
                    |e, cx| e.reload_game_data(cx),
                )
                .when(self.busy, |d| d.opacity(0.55)),
            )
    }

    /// Every file the editor reads and writes for the open world, found
    /// from the save's place as the game lays them out; the global pal box
    /// may be chosen elsewhere. A world not open yet is the one set to open
    /// at startup.
    fn target_files(&self, p: &PreferencesPage, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let world = p
            .current_save
            .clone()
            .or_else(|| p.draft.paths.startup.clone())
            .and_then(|f| {
                let name = f.file_name()?.to_string_lossy().to_ascii_lowercase();
                if name == "level.sav" {
                    f.parent().map(Path::to_owned)
                } else if name.ends_with("_dps.sav") || f.parent()?.file_name()? == "Players" {
                    f.parent()?.parent().map(Path::to_owned)
                } else {
                    None
                }
            })
            .or_else(|| {
                self.data
                    .as_ref()
                    .map(|s| s.dir.clone())
                    .filter(|d| d.is_dir())
            });
        let shown = |path: &Path| {
            path.display()
                .to_string()
                .replace('/', std::path::MAIN_SEPARATOR_STR)
        };
        let players = world.as_ref().map(|w| w.join("Players"));
        let global_auto = world
            .as_ref()
            .and_then(|w| w.parent())
            .map(|d| d.join("GlobalPalStorage.sav"));
        let active = self.data.as_ref().filter(|s| {
            p.draft.paths.global == self.paths.global
                && (p.current_save.as_ref() == Some(&s.dir) || world.as_ref() == Some(&s.dir))
        });
        let opened_global = p
            .current_save
            .as_ref()
            .or(p.draft.paths.startup.as_ref())
            .filter(|s| {
                s.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("GlobalPalStorage.sav"))
            });
        let global = if let Some(path) = opened_global {
            Some(path.clone())
        } else if let Some(s) = active {
            s.world
                .global_path()
                .map(Path::to_owned)
                .or_else(|| match s.world.global_source() {
                    GlobalSource::Nearby => global_auto,
                    GlobalSource::Specified(path) => Some(path),
                    GlobalSource::Unresolved(_) => None,
                })
        } else {
            p.draft.paths.global.clone().or(global_auto)
        };
        let specified = active.map_or(p.draft.paths.global.is_some(), |s| {
            s.world.global_only() || matches!(s.world.global_source(), GlobalSource::Specified(_))
        });
        let common = world
            .as_ref()
            .and_then(|w| w.parent()?.parent())
            .map(|d| d.join("UserOption.sav"));
        let at = |name: &str| world.as_ref().map(|w| w.join(name));
        // Title, file, where it is, and what the editor does with it.
        let rows: Vec<(&str, &str, Option<PathBuf>, String)> = vec![
            (
                "ワールド",
                "Level.sav",
                at("Level.sav"),
                "パル・拠点・ギルド・所持品".into(),
            ),
            (
                "ワールド情報",
                "LevelMeta.sav",
                at("LevelMeta.sav"),
                "ワールド名・ホストの記録".into(),
            ),
            (
                "プレイヤーデータ",
                "Players\\*.sav",
                players.clone(),
                String::new(),
            ),
            (
                "パル次元ストレージ",
                "Players\\*_dps.sav",
                players.clone(),
                String::new(),
            ),
            (
                "ホストのデータ",
                "LocalData.sav",
                at("LocalData.sav"),
                "ホストの装備・遠征".into(),
            ),
            (
                "ゲーム内設定",
                "WorldOption.sav",
                at("WorldOption.sav"),
                "ワールドの設定・倍率".into(),
            ),
            (
                "グローバルパルボックス",
                "GlobalPalStorage.sav",
                global.clone(),
                "アカウント共通の保管".into(),
            ),
            (
                "ゲームの共通設定",
                "UserOption.sav",
                common,
                "全ワールド共通の設定".into(),
            ),
        ];
        let mut card = col()
            .flex_none()
            .border_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .rounded_lg()
            .child(
                note(
                    match &world {
                        Some(_) => "開いているセーブ（未読み込みなら起動時に開くセーブ）の位置から、ゲームと同じ並びで自動検出しています。グローバルパルボックスだけは別の場所のファイルを指定できます。",
                        None => "セーブを開くか、起動時に開くセーブを指定すると、その位置から自動検出します。",
                    },
                    t.dim,
                )
                .px_4()
                .py_3(),
            );
        let mut cache = p.inventory.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|c| c.players != players || c.global != global)
        {
            *cache = Some(FileInventory::refresh(
                players,
                global,
                rows.iter().filter_map(|(_, _, path, _)| path.clone()),
            ));
        }
        let info = cache.as_ref().unwrap();
        for (j, (title, file, path, mut what)) in rows.into_iter().enumerate() {
            let group = match file {
                "Players\\*.sav" => {
                    what = format!("プレイヤー {} 人", info.counts[0]);
                    Some(0)
                }
                "Players\\*_dps.sav" => {
                    what = format!("{} 件", info.counts[1]);
                    Some(1)
                }
                _ => None,
            };
            let exists = group.map_or_else(
                || path.as_ref().is_some_and(|path| info.files.contains(path)),
                |i| info.counts[i] > 0,
            );
            let global = file == "GlobalPalStorage.sav";
            let mut controls = row().gap_2().flex_none();
            if global {
                let value = path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "未検出".into());
                if p.draft.paths.global.is_some() {
                    controls = controls.child(
                        t.tool(
                            "prefer-global-reset",
                            Icon::Reset,
                            "自動検出に戻す",
                            t.dim,
                            cx,
                            |e, _| {
                                if let Panel::Preferences(p) = &mut e.panel {
                                    p.draft.paths.global = None;
                                }
                            },
                        )
                        .aria_label(tr(format!(
                            "グローバルパルボックス　自動検出に戻す　{value}"
                        ))),
                    );
                }
                controls = controls.child(
                    t.tool(
                        "prefer-global-pick",
                        Icon::File,
                        "GlobalPalStorage.sav を選択",
                        t.fg,
                        cx,
                        |e, _| {
                            if let Panel::Preferences(p) = &mut e.panel {
                                p.choose_global();
                            }
                        },
                    )
                    .aria_label(tr(format!(
                        "グローバルパルボックス　ファイルを選択　{value}"
                    ))),
                );
            }
            let state = if path.is_none() || (group.is_some() && !exists) {
                "未検出"
            } else if exists {
                "あり"
            } else {
                "なし"
            };
            card = card.child(t.line()).child(
                col()
                    .id(("target-file", j))
                    .gap_1()
                    .px_4()
                    .py_3()
                    .flex_none()
                    .child(
                        row()
                            .gap_2()
                            .child(bold(title, 14., t.fg))
                            .child(mono(file, 11.5, t.dim))
                            .when(global, |d| {
                                d.child(t.badge(if specified { "指定" } else { "自動検出" }, t.dim))
                            })
                            .child(gap())
                            .child(
                                row()
                                    .gap_1()
                                    .child(if exists {
                                        Icon::Check.view(13., t.success)
                                    } else {
                                        Icon::Minus.view(13., t.dim)
                                    })
                                    .child(txt(state, 12., if exists { t.fg } else { t.dim })),
                            )
                            .child(controls),
                    )
                    .child(
                        note(
                            path.as_deref().map_or_else(|| "—".into(), shown),
                            if exists { t.fg } else { t.dim },
                        )
                        .text_size(font_px(13.)),
                    )
                    .child(txt(what, 12., t.dim).truncate()),
            );
        }
        card
    }

    pub(super) fn preference_body(
        &self,
        p: &PreferencesPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        if self.busy {
            use std::sync::atomic::Ordering::Relaxed;
            let progress = &self.art_progress;
            let stage = pal_edit::prepare::Stage::ALL
                .get(progress.stage.load(Relaxed))
                .copied()
                .unwrap_or(pal_edit::prepare::Stage::Art);
            let (done, total) = (progress.done.load(Relaxed), progress.total.load(Relaxed));
            let counts = if total > 0 {
                format!("　{done} / {total}")
            } else {
                String::new()
            };
            window.request_animation_frame();
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(bold(self.notice.clone(), 15., t.fg))
                .when(self.feedback.preparing, |d| {
                    d.child(txt(format!("{}{counts}", tr(stage.label())), 14., t.fg))
                })
                .child(note(
                    "処理が終わるまで設定を変更したり閉じたりできません",
                    t.dim,
                ));
        }
        let mut paths = col()
            .flex_none()
            .border_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.surface))
            .rounded_lg();
        for (j, (field, title, hint, reset)) in [
            (
                LocationField::Game,
                "ゲーム本体",
                "Palworld フォルダを指定します。標準では Steam のライブラリを検索します。",
                "Steam",
            ),
            (
                LocationField::Saves,
                "セーブの初期フォルダ",
                "「セーブを開く」で最初に表示する場所です。",
                "標準",
            ),
            (
                LocationField::Startup,
                "起動時に開くセーブ",
                "ファイルを指定すると、設定の保存時と次回の起動時に開きます。",
                "解除",
            ),
            (
                LocationField::Backups,
                "バックアップ先",
                "自動・手動 ZIP の保存先と履歴です。以前のファイルは移動しません。",
                "標準",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let path = p.display_path(field);
            let current = match field {
                LocationField::Game => p.current_game.clone(),
                LocationField::Startup => p.current_save.clone(),
                LocationField::Saves => p
                    .current_save
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned),
                _ => None,
            };
            let use_label = match field {
                LocationField::Game => "開いているゲームの場所を使う",
                LocationField::Startup => "開いているセーブを使う",
                _ => "開いているセーブの親フォルダを使う",
            };
            let mode = match field {
                LocationField::Game if p.draft.paths.game.is_none() => Some("Steam 自動検出"),
                LocationField::Saves if p.draft.paths.saves.is_none() => Some("標準"),
                LocationField::Backups if p.draft.paths.backups.is_none() => Some("標準"),
                _ => None,
            };
            let value = path
                .as_deref()
                .map(|d| {
                    d.display()
                        .to_string()
                        .replace('/', std::path::MAIN_SEPARATOR_STR)
                })
                .unwrap_or_else(|| match field {
                    LocationField::Game => "Steam に見つかりません".into(),
                    LocationField::Startup => "自動で開かない".into(),
                    _ => "未設定".into(),
                });
            let mut controls = row().gap_2().flex_none();
            if let Some(active) = current.filter(|v| Some(v) != path.as_ref()) {
                controls = controls.child(
                    t.tool(
                        ("prefer-current", j),
                        Icon::Import,
                        use_label,
                        t.dim,
                        cx,
                        move |e, _| {
                            if let Panel::Preferences(p) = &mut e.panel {
                                *field.value(&mut p.draft.paths) = Some(active.clone());
                            }
                        },
                    )
                    .aria_label(tr(format!("{title}　{}　{value}", use_label))),
                );
            }
            if mode.is_none() && path.is_some() {
                controls = controls.child(
                    t.tool(
                        ("prefer-reset", j),
                        Icon::Reset,
                        reset,
                        t.dim,
                        cx,
                        move |e, _| {
                            if let Panel::Preferences(p) = &mut e.panel {
                                *field.value(&mut p.draft.paths) = None;
                            }
                        },
                    )
                    .aria_label(tr(format!("{title}　{}　{value}", reset))),
                );
            }
            controls = controls.child(
                t.tool(
                    ("prefer-pick", j),
                    Icon::Folder,
                    if field == LocationField::Startup {
                        "ファイルを選択"
                    } else {
                        "フォルダを選択"
                    },
                    t.fg,
                    cx,
                    move |e, _| {
                        if let Panel::Preferences(p) = &mut e.panel {
                            p.choose(field);
                        }
                    },
                )
                .aria_label(tr(format!(
                    "{title}　{}　{value}",
                    if field == LocationField::Startup {
                        "ファイルを選択"
                    } else {
                        "フォルダを選択"
                    }
                ))),
            );
            if j > 0 {
                paths = paths.child(t.line());
            }
            paths = paths.child(
                col()
                    .gap_1()
                    .px_4()
                    .py_3()
                    .flex_none()
                    .child(
                        row()
                            .gap_2()
                            .child(bold(title, 14., t.fg))
                            .when_some(mode, |d, m| d.child(t.badge(m, t.dim)))
                            .child(gap())
                            .child(controls),
                    )
                    .child(
                        note(value, if path.is_none() { t.dim } else { t.fg })
                            .text_size(font_px(13.)),
                    )
                    .child(txt(hint, 12., t.dim).truncate()),
            );
        }
        paths = paths.child(t.line()).child(self.data_location(p, cx));
        let mut themes = row()
            .id("preferences_ui-themes")
            .role(Role::RadioGroup)
            .aria_label(tr("外観"))
            .gap_1()
            .flex_none();
        for (i, theme) in [Theme::System, Theme::Light, Theme::Dark]
            .into_iter()
            .enumerate()
        {
            let on = theme == p.draft.theme;
            themes = themes.child(
                t.button(
                    ("preference-theme", i),
                    theme.label(),
                    if on { t.surface } else { t.dim },
                    cx,
                    move |e, _| {
                        if let Panel::Preferences(p) = &mut e.panel {
                            p.draft.theme = theme;
                        }
                    },
                )
                .checked(Role::RadioButton, on)
                .aria_label(tr(format!("外観　{}", theme.label())))
                .when(on, |d| d.bg(rgb(t.fg))),
            );
        }
        let mut sizes = row()
            .id("preferences-text-sizes")
            .role(Role::RadioGroup)
            .aria_label(tr("文字サイズ"))
            .gap_1()
            .flex_none();
        let viewport = window.viewport_size();
        for (i, size) in TextSize::ALL.into_iter().enumerate() {
            let active = size == p.draft.text_size;
            let value = size.percent(viewport.width.into(), viewport.height.into());
            let label = if size == TextSize::Auto {
                format!("{}  {value}%", tr("自動"))
            } else {
                format!("{value}%")
            };
            let ink = if active { t.surface } else { t.dim };
            let button = t
                .button(
                    ("preference-text-size", i),
                    label.clone(),
                    ink,
                    cx,
                    move |e, _| {
                        if let Panel::Preferences(p) = &mut e.panel {
                            p.draft.text_size = size;
                        }
                    },
                )
                .checked(Role::RadioButton, active)
                .when(active, |d| d.bg(rgb(t.fg)))
                .when(size == TextSize::Auto, |d| {
                    d.hint(t, "ウィンドウの大きさに合わせて調整")
                })
                .aria_label(format!("{}  {label}", tr("文字サイズ")));
            sizes = sizes.child(button);
        }
        let mut motions = row()
            .id("preferences_ui-motions")
            .role(Role::RadioGroup)
            .aria_label(tr("動き"))
            .gap_1()
            .flex_none();
        for (i, motion) in [Motion::System, Motion::On, Motion::Off]
            .into_iter()
            .enumerate()
        {
            let on = motion == p.draft.motion;
            motions = motions.child(
                t.button(
                    ("preference-motion", i),
                    motion.label(),
                    if on { t.surface } else { t.dim },
                    cx,
                    move |e, _| {
                        if let Panel::Preferences(p) = &mut e.panel {
                            p.draft.motion = motion;
                        }
                    },
                )
                .checked(Role::RadioButton, on)
                .aria_label(tr(format!("演出の動き　{}", motion.label())))
                .when(on, |d| d.bg(rgb(t.fg))),
            );
        }
        let cheat = p.draft.mode == Mode::Cheat;
        let mode = act("preference-mode", cx, |e, _| {
            if let Panel::Preferences(p) = &mut e.panel {
                p.draft.mode = if p.draft.mode == Mode::Normal {
                    Mode::Cheat
                } else {
                    Mode::Normal
                };
            }
        })
        .checked(Role::Switch, cheat)
        .aria_label(tr("Extended mode を有効にする"))
        .gap_2()
        .h(px(32.))
        .child(bold(
            "Extended mode",
            13.,
            if cheat { t.gold } else { t.dim },
        ))
        .child(
            row()
                .w(px(40.))
                .h(px(23.))
                .rounded_full()
                .px(px(3.))
                .bg(rgb(if cheat { t.gold } else { t.border_hover }))
                .when(cheat, |d| d.justify_end())
                .child(div().rounded_full().bg(rgb(t.surface)).size(px(17.))),
        );
        let description = if cheat {
            "通常の取得条件を一部解除します。次回も有効です。整合性の検査は継続します。"
        } else {
            "技の習得経路や解放条件を検査します。モードは次回の起動時にも引き継ぎます。"
        };
        let behavior = col()
            .flex_none()
            .rounded_lg()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.line))
            .child(
                row()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(symbol(
                        if cheat { ALERT } else { SHIELD },
                        18.,
                        if cheat { t.gold } else { t.fg },
                    ))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(bold(format!("編集モード　{}",mode_name(cheat)), 14., t.fg))
                            .child(note(description, if cheat { t.gold } else { t.dim })),
                    )
                    .child(mode),
            )
            .child(t.line())
            .child(
                row()
                    .px_4()
                    .py_3()
                    .child(bold("外観", 14., t.fg))
                    .child(gap())
                    .child(themes),
            )
            .child(t.line())
            .child(
                row()
                    .px_4()
                    .py_3()
                    .child(bold("文字サイズ", 14., t.fg))
                    .child(gap())
                    .child(sizes),
            )
            .child(t.line())
            .child(
                row()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(bold("演出の動き", 14., t.fg))
                            .child(note(
                                "起動・画面切替・ホバーや、覚醒、レア度、世界樹パッシブの演出を切り替えます。システムは Windows の「アニメーション効果」に従います。",
                                t.dim,
                            )),
                    )
                    .child(motions),
            );
        let language = row()
                    .flex_none()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded_lg()
                    .bg(rgb(t.surface))
                    .border_1()
                    .border_color(rgb(t.line))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(bold("言語", 14., t.fg))
                            .child(note(
                                "エディタの表示と、パル・技・パッシブ・アイテムなどゲームから読む名前の言語です。保存すると本体を読み直します。",
                                t.dim,
                            )),
                    )
                    .child(self.language_menu("language-prefs", &p.draft.language, cx, |e, code, _| {
                        if let Panel::Preferences(p) = &mut e.panel {
                            p.draft.language = code.to_owned();
                        }
                    }));
        // One tab a group: everyday choices, the game's data, the presets
        // (each kind its own page, as more kinds come) and the files.
        let mut tabs = row()
            .id("preferences_ui-tabs")
            .role(Role::TabList)
            .aria_label(tr("エディタ設定"))
            .gap_4()
            .flex_none()
            .border_b_1()
            .border_color(rgb(t.line));
        for (k, tab) in PrefTab::ALL.into_iter().enumerate() {
            let on = tab == p.tab;
            let color = if on { t.fg } else { t.dim };
            tabs = tabs.child(
                act(("preference-tab", k), cx, move |e, _| {
                    if let Panel::Preferences(p) = &mut e.panel {
                        if tab == PrefTab::Files {
                            p.inventory.take();
                        }
                        p.tab = tab;
                    }
                })
                .role(Role::Tab)
                .aria_label(tr(tab.label()))
                .aria_selected(on)
                .h(px(33.))
                .rounded_none()
                .border_b_2()
                .border_color(rgb(if on { color } else { t.base }))
                .focus_visible(keys_ui::underline)
                .relative()
                .group("section-tab")
                .child(t.tab_light(on))
                .child(bold(tab.label(), 14., color)),
            );
        }
        let content = match p.tab {
            PrefTab::General => col().gap_3().child(behavior).child(language),
            PrefTab::Game => col().gap_3().child(self.game_data_settings(cx)),
            PrefTab::Presets => col()
                .gap_3()
                .when(
                    !self.warning && self.feedback.preset.as_ref() == Some(&self.notice),
                    |d| d.child(note(self.notice.clone(), t.dim)),
                )
                .child(self.preset_settings(p.preset_kind, window, cx)),
            PrefTab::Files => col()
                .gap_3()
                .child(bold("ファイルの場所", 15., t.fg))
                .child(paths)
                .child(bold("編集対象のファイル", 15., t.fg).mt_1())
                .child(self.target_files(p, cx)),
        };
        let body = col()
            .w_full()
            .max_w(px(910.))
            .gap_3()
            .flex_none()
            .child(bold("エディタ設定", 22., t.fg))
            .when(self.warning, |d| {
                d.child(
                    note(self.notice.clone(), t.gold)
                        .bg(rgb(t.warn_bg))
                        .p_3()
                        .rounded_md(),
                )
            })
            .child(tabs)
            .child(content.flex_none());
        col().flex_1().min_h_0().child(
            col()
                .id("app-settings")
                .scroll_y("app-settings")
                .min_h_0()
                .flex_1()
                .items_center()
                .p_5()
                .child(body),
        )
    }
}
