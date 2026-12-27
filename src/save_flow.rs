//! File writes, receipts and recovery after a successful write.
use super::*;

#[derive(Default)]
pub(super) struct Feedback {
    pub(super) phase: Option<Arc<std::sync::Mutex<pal_edit::gate::SavePhase>>>,
    pub(super) receipt: Option<String>,
    pub(super) recovery: Option<Recovery>,
    pub(super) preparing: bool,
    pub(super) preset: Option<String>,
}

pub(super) struct Recovery {
    pub(super) focus: Option<(pal_edit::save::PalKey, u32)>,
    pub(super) path: PathBuf,
    pub(super) source: GlobalSource,
    pub(super) archive: PathBuf,
    pub(super) message: String,
}

impl Editor {
    /// The commit already succeeded. Retire stale indices and undo frames
    /// before offering a read-only retry or inspection of the exact ZIP.
    fn reopen_failed(&mut self, recovery: Recovery) {
        self.expire_tabs();
        self.settings_cache = None;
        self.data = None;
        self.timeline = Default::default();
        self.panel = Panel::Roster;
        self.report = Report::default();
        self.preset_view = None;
        self.resolve = None;
        self.roster_filter.clear();
        self.filter.clear();
        self.warn(recovery.message.clone());
        self.feedback.recovery = Some(recovery);
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.data else { return };
        if s.edits.is_empty() && !s.world.pending() {
            return;
        }
        if let Err(err) = s.check_mode(self.mode) {
            self.warn(err.to_string());
            return;
        }
        if self.mode == Mode::Cheat
            && !confirm(
                "Extended mode で上書き保存します。ゲームでの動作は保証できません。続けますか？",
            )
        {
            return;
        }
        let mut message = String::from(
            "開いているセーブに上書き保存します。保存前のファイルは自動で ZIP にバックアップします。\nゲームを起動している場合は、先にタイトル画面へ戻るか終了してください。続けますか？",
        );
        if let Some(path) = s.world.global_path()
            && (s
                .edits
                .keys()
                .any(|&i| s.world.pals[i].location == Location::Global)
                || s.world
                    .pending_files()
                    .any(|p| p == Path::new("GlobalPalStorage.sav")))
        {
            if matches!(s.world.global_source(), GlobalSource::Specified(_)) {
                message.push_str(&format!(
                    "\nワールドとは別の場所に指定したグローバルパルボックスを上書きします。\n{}",
                    path.display()
                ));
            } else {
                message.push_str(&format!(
                    "\nグローバルパルボックスの上書き先　{}",
                    path.display()
                ));
            }
        }
        if !confirm(&message) {
            return;
        }
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let grid = s.grid.clone();
        let query = self.roster_filter.text.clone();
        let selected = s
            .selection()
            .map(|i| &world.pals[i])
            .map(|p| (world.pal_key(p), p.slot));
        let player = s.player;
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let backup_dir = self.paths.backup_dir();
        let view = self.player_view();
        use pal_edit::gate::SavePhase;
        let phase = Arc::new(std::sync::Mutex::new(SavePhase::Check));
        self.feedback.phase = Some(phase.clone());
        self.run(
            cx,
            "保存前のファイルを ZIP にバックアップし、検査後に上書き保存しています…",
            move || {
                let sizes = |files: &[std::path::PathBuf]| -> Vec<u64> {
                    files
                        .iter()
                        .map(|f| std::fs::metadata(f).map_or(0, |m| m.len()))
                        .collect()
                };
                let before = world.file_sizes();
                let (archive, files) =
                    g.save_with_progress(&world, &edits, mode, &backup_dir?,|step| *phase.lock().unwrap()=step)?;
                *phase.lock().unwrap()=SavePhase::Reload;
                let grown = grown(&files, &before, &sizes(&files));
                // The saved files are read again, so what is shown is what
                // the game will load.
                let reopen = Session::read(Some(&g), &dir, world.global_source())
                    .map(|next| {
                        let page = view.map(|view| view.reload(&next, &g, player, mode));
                        (next,page)
                    }).map_err(|err| Recovery {
                        focus:selected,path:dir,source:world.global_source(),archive:archive.path().to_owned(),
                        message:format!("{}\n{err:#}",pal_edit::i18n::text(&format!(
                            "上書き保存しましたが、開き直せませんでした。バックアップ　{}",archive.path().display())))
                    });
                Ok((archive, files, reopen, grown))
            },
            move |this, (archive, files, reopen, grown)| {
                let (mut next,page)=match reopen{
                    Ok(loaded)=>loaded,
                    Err(recovery)=>return this.reopen_failed(recovery),
                };
                let focus = selected.and_then(|(key,slot)| next.world.focus_after_save(key,slot));
                next.player = player;
                next.grid = grid.clone();
                next.selection_active = focus.is_some();
                if let Some(i) = focus { next.selected = i; }
                let guide = if matches!(this.panel, Panel::Dex(_))
                    && let Panel::Dex(page) = std::mem::replace(&mut this.panel, Panel::Roster) {
                    Some((page, std::mem::take(&mut this.filter.text)))
                } else {
                    None
                };
                this.accept_world(next);
                if let Some(s) = &mut this.data {s.grid=grid;}
                this.roster_filter.text=query;
                this.resume_roster(focus);
                if let Some((page, query)) = guide {
                    this.resume_dex(page, query);
                }
                this.notice = format!(
                    "{} ファイルを上書き保存しました\n保存前のバックアップ（{} ファイル）　{}{grown}",
                    files.len(),
                    archive.files().len(),
                    archive.path().display()
                );
                this.feedback.receipt=Some(this.notice.clone());
                // A failure to rebuild the view must not obscure the save receipt.
                match page {
                    Some(Ok(page)) => this.resume_player(page),
                    Some(Err(err)) => {
                        this.warning = true;
                        this.notice.push_str(&format!("\n{err:#}"));
                    }
                    None => {}
                }
                if let Some(marker) = archive.retained_marker {
                    this.warning = true;
                    this.notice.push_str(&format!("\n保存は完了しました。保存済みの印を削除できませんでした　{}", marker.display()));
                }
                if !this.warning {
                    this.effects.show(ui::Cue::Saved,this.animate);
                }
            },
        );
    }

    /// Ctrl+Shift+S: the edited save as a new folder; the opened files stay.
    pub(super) fn save_as(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.data else { return };
        if s.edits.is_empty() && !s.world.pending() {
            return;
        }
        if let Err(err) = s.check_mode(self.mode) {
            self.warn(err.to_string());
            return;
        }
        if self.mode == Mode::Cheat
            && !confirm(
                "Extended mode で書き出します。ゲームでの動作は保証できません。続けますか？",
            )
        {
            return;
        }
        let account = s
            .edits
            .keys()
            .filter(|&&i| s.world.pals[i].location == Location::Global)
            .count();
        let global_pending = s
            .world
            .pending_files()
            .any(|p| p == Path::new("GlobalPalStorage.sav"));
        let level_pending = s
            .world
            .pending_files()
            .any(|p| p != Path::new("GlobalPalStorage.sav"));
        let has_options = s
            .world
            .pending_files()
            .any(|p| p == Path::new("UserOption.sav"));
        if has_options
            && !confirm(
                "共通設定の UserOption.sav には非公開の接続履歴も含まれます。共有しない場所へ別名保存しますか？",
            )
        {
            return;
        }
        let layout = if has_options {
            "共通設定を含む変更"
        } else if account == 0 && !global_pending {
            "ワールド一式"
        } else if account == s.edits.len() && !level_pending {
            "グローバルのみ"
        } else {
            "グローバルとワールド一式"
        };
        let Some(dir) = FileDialog::new()
            .set_title(pal_edit::i18n::text(
                "新規フォルダを作成する場所を選択（元のワールドの外）",
            ))
            .pick_folder()
        else {
            return;
        };
        let world = s.world.clone();
        let edits = s.edits.clone();
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let backup_dir = self.paths.backup_dir();
        self.run(
            cx,
            "元データを ZIP に退避し、検査後に別名保存しています…",
            move || {
                let dest = dir.join(format!(
                    "PalEdit-{}",
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
                ));
                let archive = g.export_with_backup(&world, &dest, &edits, mode, &backup_dir?)?;
                Ok((dest, archive))
            },
            move |this, (dest, archive)| {
                let s = this.data.as_mut().unwrap();
                s.written = s.edits.clone();
                s.committed = true;
                this.notice = format!(
                    "{layout}を別名保存しました　{}\n自動バックアップ（{} ファイル）　{}",
                    dest.display(),
                    archive.files().len(),
                    archive.path().display()
                );
                this.feedback.receipt=Some(this.notice.clone());
                this.effects.show(ui::Cue::Saved,this.animate);
                if !matches!(this.panel, Panel::Settings(_) | Panel::Dex(_)) {
                    this.panel = Panel::Roster;
                }
                // The opened save keeps its edits; the copy can be opened
                // at once to go on from it instead.
                if let Some(saved) = saved_entry(&dest)
                    && confirm(
                        "別名保存したセーブを開きますか？\n「いいえ」を選ぶと、元のセーブを開いたまま編集を続けます。",
                    )
                {
                    this.pending_copy = Some(saved);
                }
            },
        );
    }
}
