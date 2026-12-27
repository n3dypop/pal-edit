use super::*;
use pal_edit::save::backup::{self, Archive};

#[derive(Default)]
pub(crate) struct Backups {
    recent: Vec<PathBuf>,
    checked: Option<Archive>,
    identity: Option<String>,
    restored: Option<(PathBuf, GlobalSource)>,
    storage_warning: Option<String>,
}

// The writer stamps every entry with the same local time. Read only the
// beginning of each file for sorting. Full verification runs on selection.
fn recorded_time(path: &std::path::Path, named: bool) -> Option<u32> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 40];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"PK\x03\x04" || (!named && &header[30..] != b"SaveGames/") {
        return None;
    }
    let time = u16::from_le_bytes([header[10], header[11]]);
    let date = u16::from_le_bytes([header[12], header[13]]);
    zip::DateTime::try_from_msdos(date, time).ok()?;
    Some((u32::from(date) << 16) | u32::from(time))
}

fn recent(dir: PathBuf) -> Result<Vec<PathBuf>> {
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
        {
            let named = entry.file_name().to_string_lossy().starts_with("PalEdit-");
            let recorded = recorded_time(&path, named);
            if named || recorded.is_some() {
                paths.push((recorded, path));
            }
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths.truncate(50);
    Ok(paths.into_iter().map(|(_, path)| path).collect())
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
            move || {
                let report = w.backup(&dir?)?;
                let warning = w.stores().iter().find_map(|s| s.problem.clone());
                Ok((report, warning))
            },
            |e, (report, warning)| {
                e.notice = format!(
                    "元のセーブをバックアップしました　{}",
                    report.path().display()
                );
                if let Panel::Backups(b) = &mut e.panel {
                    b.identity = None;
                    b.storage_warning = warning;
                    b.recent.insert(0, report.path().to_owned());
                    b.recent.truncate(50);
                }
                e.show_archive(report);
            },
        );
    }
    pub(super) fn check_archive(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Panel::Backups(b) = &mut self.panel {
            b.restored = None;
            b.checked = None;
            b.identity = None;
            b.storage_warning = None;
        }
        self.run(
            cx,
            "ZIP の構成と SHA-256 を照合しています…",
            move || {
                let report = backup::inspect(&path)?;
                let mut warning = None;
                let identity = (|| -> Result<String> {
                    let tmp = tempfile::tempdir()?;
                    let (entry, issues) = report.recover(tmp.path())?;
                    warning = issues;
                    let other = World::open_with_source(&entry, report.source_for(&entry)?)?;
                    Ok(format!(
                        "{}  ·  {}",
                        other.title.as_deref().unwrap_or("—"),
                        other.players.join(" / ")
                    ))
                })()
                .ok();
                Ok((report, identity, warning))
            },
            |e, (report, identity, warning)| {
                if let Panel::Backups(b) = &mut e.panel {
                    b.storage_warning = warning;
                    b.identity = Some(identity.unwrap_or_else(|| pal_edit::i18n::text("要確認")));
                }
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
        let mut target = dir.display().to_string();
        if b.storage_warning.is_some() {
            target.push_str(&format!(
                "\n{}",
                tr("読み込めない保管ファイルは原本のまま復元します")
            ));
        }
        if let Some(ext) = report.external_global() {
            target.push_str(&format!("\n{}", ext.display()));
        }
        if !confirm(&format!(
            "{}\n{}\n→ {}",
            tr("バックアップと復元"),
            report.path().display(),
            target
        )) {
            return;
        }
        b.restored = None;
        let world = self.data.as_ref().map(|s| s.world.clone());
        self.run(
            cx,
            "新規フォルダに展開し、ファイルとセーブの内容を再検査しています…",
            move || {
                if let Some(w) = world {
                    w.check_backup_parent(&dir)?;
                }
                let (path, warning) = report.recover(&dir)?;
                let source = report.source_for(&path)?;
                Ok((path, source, warning))
            },
            |e, (path, source, warning)| {
                e.notice = format!("復元したコピーを検査しました　{}", path.display());
                e.effects.show(Cue::Saved, e.animate);
                if let Panel::Backups(b) = &mut e.panel {
                    b.restored = Some((path.clone(), source));
                }
                if let Some(problem) = warning {
                    e.warn(format!(
                        "{}　{}\n{problem}",
                        tr("読み込めない保管ファイルは原本のまま復元します"),
                        path.display()
                    ));
                }
            },
        );
    }

    fn choose_backup(&mut self, cx: &mut Context<Self>) {
        let mut dlg =
            FileDialog::new().add_filter(pal_edit::i18n::text("Pal Edit バックアップ"), &["zip"]);
        if let Ok(path) = self.paths.backup_dir()
            && path.is_dir()
        {
            dlg = dlg.set_directory(path);
        }
        if let Some(path) = dlg.pick_file() {
            self.check_archive(path, cx);
        }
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
                        .flex_wrap()
                        .gap_1()
                        .flex_none()
                        .child(t.badge("保存の前に自動作成", t.success))
                        .child(mono(
                            format!("1 回に {} ファイル", s.world.backup_count()),
                            12.,
                            t.dim,
                        )),
                )
                .child(note("読み込み時のデータを保存します。", t.dim))
                .child(t.button(
                    "make-backup",
                    "今すぐバックアップ",
                    t.fg,
                    cx,
                    |e, cx| e.make_backup(cx),
                ));
            if s.world.stores().iter().any(|s| s.problem.is_some())
                || s.world.backup_includes_unreadable_global()
            {
                left = left.child(note(
                    "読み込めない保管ファイルは原本のまま復元します",
                    t.gold,
                ));
            }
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
                        Self::choose_backup,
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
            if let Some(identity) = b.identity.as_ref() {
                let current = self
                    .data
                    .as_ref()
                    .map(|s| {
                        format!(
                            "{}  ·  {}",
                            s.world.title.as_deref().unwrap_or("—"),
                            s.world.players.join(" / ")
                        )
                    })
                    .unwrap_or_default();
                let time = recorded_time(a.path(), true)
                    .map(|v| {
                        format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}",
                            1980 + (v >> 25),
                            (v >> 21) & 15,
                            (v >> 16) & 31,
                            (v >> 11) & 31,
                            (v >> 5) & 63
                        )
                    })
                    .unwrap_or_else(|| "—".into());
                contents = contents.child(
                    col()
                        .p_3()
                        .flex_none()
                        .gap_1()
                        .child(note(format!("ZIP  ·  {time}  ·  {identity}"), t.fg))
                        .child(note(
                            format!("{}  ·  {current}", tr("プレイヤー・世界")),
                            t.dim,
                        )),
                );
            }
            if let Some(problem) = &b.storage_warning {
                contents = contents
                    .child(note("読み込めない保管ファイルは原本のまま復元します", t.gold).p_2())
                    .child(note(problem.clone(), t.dim).px_2());
            }
            if let Some(ext) = a.external_global() {
                contents = contents.child(
                    note(
                        format!(
                            "{}　{}",
                            tr("別の保存先のグローバルパルボックス"),
                            ext.display()
                        ),
                        t.gold,
                    )
                    .p_2(),
                );
            }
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
            if let Some((path, source)) = &b.restored {
                let path = path.clone();
                let source = source.clone();
                actions = actions.child(t.button(
                    "open-restored",
                    "復元したコピーを開く",
                    t.fg,
                    cx,
                    move |e, cx| {
                        if e.discard_ok() {
                            e.load_source(path.clone(), source.clone(), cx);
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
                .child(note("Pal Edit のバックアップから復元できます。", t.dim))
                .child(t.primary("browse-backup", "ZIP を選ぶ", cx, Self::choose_backup));
        }
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(left.child(rows))
            .child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::recent;
    #[test]
    fn history_uses_recorded_time_before_filename() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        for n in 0..51 {
            let file = std::fs::File::create(temp.path().join(format!("copy-{:02}.ZIP", 50 - n)))?;
            let mut writer = zip::ZipWriter::new(file);
            let time = zip::DateTime::from_date_and_time(2025, 12, 25, 15, n, 0)?;
            writer.start_file(
                "SaveGames/Account/World/Level.sav",
                zip::write::SimpleFileOptions::default().last_modified_time(time),
            )?;
            writer.finish()?;
        }
        std::fs::write(temp.path().join("PalEdit-unknown.zip"), b"short")?;
        let found = recent(temp.path().to_owned())?;
        assert_eq!(found.len(), 50);
        for (n, path) in found.iter().enumerate() {
            assert!(path.ends_with(format!("copy-{n:02}.ZIP")));
        }
        Ok(())
    }
}
