use super::*;
use pal_edit::save::backup::{self, Archive};

#[derive(Default)]
pub(crate) struct Backups {
    recent: Vec<PathBuf>,
    checked: Option<Archive>,
    restored: Option<PathBuf>,
}

fn recent(dir: PathBuf) -> Result<Vec<PathBuf>> {
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("PalEdit-") && s.ends_with(".zip"))
        {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths.truncate(50);
    Ok(paths)
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}

impl Editor {
    pub(super) fn open_backups(&mut self, cx: &mut Context<Self>) {
        self.filter.clear();
        self.panel = Panel::Backups(Box::default());
        let dir = self.paths.backup_dir();
        self.run(
            cx,
            "バックアップの一覧を取得しています…",
            move || recent(dir?),
            |e, paths| {
                if let Panel::Backups(b) = &mut e.panel {
                    b.recent = paths;
                }
                e.notice = "ZIP を選ぶと、内容を検査して復元対象を表示します".into();
            },
        );
    }
    fn show_archive(&mut self, report: Archive) {
        if let Panel::Backups(b) = &mut self.panel {
            b.restored = None;
            b.checked = Some(report);
        }
    }
    fn make_backup(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.data.as_ref() else { return };
        let w = s.world.clone();
        let dir = self.paths.backup_dir();
        self.run(
            cx,
            "編集前のセーブを圧縮し、各ファイルを照合しています…",
            move || w.backup(&dir?),
            |e, report| {
                e.notice = format!(
                    "元のセーブをバックアップしました　{}",
                    report.path().display()
                );
                if let Panel::Backups(b) = &mut e.panel {
                    b.recent.insert(0, report.path().to_owned());
                    b.recent.truncate(50);
                }
                e.show_archive(report);
            },
        );
    }
    fn check_archive(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Panel::Backups(b) = &mut self.panel {
            b.restored = None;
            b.checked = None;
        }
        self.run(
            cx,
            "ZIP の構成と SHA-256 を照合しています…",
            move || backup::inspect(&path),
            |e, report| {
                e.notice = format!(
                    "{} ファイルの照合が完了しました　{}",
                    report.files().len(),
                    report.path().display()
                );
                e.show_archive(report);
            },
        );
    }
    fn restore_to(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let Panel::Backups(b) = &mut self.panel else {
            return;
        };
        let Some(report) = b.checked.clone() else {
            return;
        };
        b.restored = None;
        let world = self.data.as_ref().map(|s| s.world.clone());
        self.run(
            cx,
            "新規フォルダに展開し、ファイルとセーブの内容を再検査しています…",
            move || {
                if let Some(w) = world {
                    w.check_backup_parent(&dir)?;
                }
                report.restore(&dir)
            },
            |e, path| {
                e.notice = format!("復元したコピーを検査しました　{}", path.display());
                if let Panel::Backups(b) = &mut e.panel {
                    b.restored = Some(path);
                }
            },
        );
    }

    pub(super) fn backup_panel(&self, b: &Backups, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut left = col()
            .w(px(367.))
            .h_full()
            .flex_none()
            .p_5()
            .gap_3()
            .bg(rgb(t.surface))
            .border_r_1()
            .border_color(rgb(t.line))
            .child(bold("バックアップ", 19., t.fg));
        if let Some(s) = &self.data {
            left = left
                .child(
                    row()
                        .justify_between()
                        .child(t.badge("保存の前に自動作成", t.success))
                        .child(mono(
                            format!("{} ファイル", s.world.backup_count()),
                            12.,
                            t.dim,
                        )),
                )
                .child(note("読込時のデータを保存します。", t.dim))
                .child(t.button(
                    "make-backup",
                    "今すぐバックアップ",
                    t.fg,
                    cx,
                    |e, cx| e.make_backup(cx),
                ));
            if s.world.backup_has_options() {
                left = left.child(note(
                    "共通設定に接続履歴が含まれます。ZIP は共有しないでください。",
                    t.gold,
                ));
            }
            left = left.child(t.line());
        }
        left = left
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(bold("最近のバックアップ", 14., t.fg))
                    .child(t.tool(
                        "choose-zip",
                        Icon::Folder,
                        "ZIP を選ぶ",
                        t.fg,
                        cx,
                        |e, cx| {
                            let mut dlg = FileDialog::new().add_filter(
                                pal_edit::i18n::text("Pal Edit バックアップ"),
                                &["zip"],
                            );
                            if let Ok(path) = e.paths.backup_dir()
                                && path.is_dir()
                            {
                                dlg = dlg.set_directory(path);
                            }
                            if let Some(path) = dlg.pick_file() {
                                e.check_archive(path, cx);
                            }
                        },
                    )),
            )
            .child(note(
                self.paths.backup_dir().map_or_else(
                    |_| "保存先が見つかりません".into(),
                    |dir| dir.display().to_string(),
                ),
                t.dim,
            ));
        let mut rows = col()
            .flex_1()
            .min_h_0()
            .id("backup-files")
            .gap_1()
            .scroll_y("backup-files");
        if b.recent.is_empty() {
            rows = rows.child(note("このフォルダにバックアップはありません。", t.dim));
        }
        for (i, path) in b.recent.iter().enumerate() {
            let path = path.clone();
            let selected = b.checked.as_ref().is_some_and(|a| a.path() == path);
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            rows = rows.child(
                act(("backup", i), cx, move |e, cx| {
                    e.check_archive(path.clone(), cx)
                })
                .aria_label(tr(format!("{name}　内容を確認")))
                .aria_selected(selected)
                .px_2()
                .h(px(38.))
                .gap_1()
                .bg(rgb(if selected { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .child(
                    mono(name, 11., if selected { t.blue } else { t.fg })
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(symbol(NEXT, 13., t.dim)),
            );
        }
        let mut right = col().h_full().flex_1().min_w_0().p_6().gap_3();
        if let Some(a) = &b.checked {
            right = right
                .child(
                    row()
                        .justify_between()
                        .flex_none()
                        .gap_3()
                        .child(
                            bold(
                                a.path()
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                16.,
                                t.fg,
                            )
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                        )
                        .child(t.badge("SHA-256 照合済み", t.success)),
                )
                .child(txt(
                    format!(
                        "{} ファイル　　ZIP {}　　展開後 {}",
                        a.files().len(),
                        size_text(a.compressed),
                        size_text(a.bytes)
                    ),
                    13.,
                    t.dim,
                ));
            if let Some(relative) = a.entry().parent() {
                right = right
                    .child(mono(relative.to_string_lossy().into_owned(), 11., t.dim).truncate());
            }
            let mut contents = col()
                .id("backup-contents")
                .scroll_y("backup-contents")
                .flex_1()
                .min_h_0()
                .rounded_md()
                .border_1()
                .border_color(rgb(t.line))
                .bg(rgb(t.surface));
            for (name, size) in a.files() {
                let label = Path::new(name)
                    .strip_prefix(a.entry().parent().unwrap_or(Path::new("")))
                    .unwrap_or(Path::new(name))
                    .to_string_lossy()
                    .into_owned();
                contents = contents.child(
                    row()
                        .flex_none()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(t.line))
                        .child(mono(label, 11., t.fg).flex_1().min_w_0().truncate())
                        .child(mono(size_text(*size), 11., t.dim).flex_none()),
                );
            }
            right = right.child(contents).child(note(
                "新しいフォルダに復元します。元のセーブは保持されます。",
                t.dim,
            ));
            let mut actions = row().flex_none().gap_2().child(gap());
            if let Some(path) = &b.restored {
                let path = path.clone();
                actions = actions.child(t.button(
                    "open-restored",
                    "復元したコピーを開く",
                    t.fg,
                    cx,
                    move |e, cx| {
                        if e.discard_ok() {
                            e.load_world(path.clone(), cx);
                        }
                    },
                ));
            }
            right = right.child(actions.child(t.primary(
                "restore-zip",
                "新規フォルダに復元",
                cx,
                |e, cx| {
                    if let Some(dir) = FileDialog::new()
                        .set_title(pal_edit::i18n::text("新しい復元フォルダを作る場所を選択"))
                        .pick_folder()
                    {
                        e.restore_to(dir, cx);
                    }
                },
            )));
        } else {
            right = right
                .items_center()
                .justify_center()
                .child(symbol(SHIELD, 35., t.dim))
                .child(bold("復元する ZIP を選択", 18., t.fg))
                .child(note("Pal Edit のバックアップから復元できます。", t.dim));
        }
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(left.child(rows))
            .child(right)
    }
}
