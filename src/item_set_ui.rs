//! Inspect one container at a time. An inventory preview is independent of
//! pending manual edits and can be dismissed without changing the session.
use super::*;
use pal_edit::save::ItemSetPlan;

pub(super) struct Preview {
    plan: ItemSetPlan,
    page: usize,
}

impl Preview {
    fn reductions(&self) -> usize {
        self.plan.rows.iter().filter(|r| r.3).count()
    }
}

impl Editor {
    /// Item sets for the selected container, kept in the editor's data
    /// folder as the move and passive sets are: the container's contents
    /// are registered with a click, each set refills or lays itself out by
    /// slot, and sets are named, renamed and deleted in the editor
    /// settings. A set file from an earlier version is taken in once.
    pub(super) fn item_set_controls(
        &self,
        c: &Console,
        f: &Setting,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if c.picking || self.filter.naming {
            return None;
        }
        let key = f.key.strip_prefix("inventory/")?.split_once('/')?.0;
        if !matches!(key, "bag" | "guild" | "food") && !key.starts_with("chest-") {
            return None;
        }
        let t = self.colors;
        let container = f
            .name
            .split_whitespace()
            .take(if key.starts_with("chest-") { 2 } else { 1 })
            .collect::<Vec<_>>()
            .join(" ");
        let mut bar = row()
            .flex_none()
            .gap_1()
            .child(bold(format!("{container}のプリセット"), 13., t.fg).truncate())
            .child(gap());
        for (i, (icon, tip)) in [
            (Icon::Plus, "この収納先の中身をプリセットに登録"),
            (Icon::Import, "以前のセット JSON をプリセットに取り込む"),
        ]
        .into_iter()
        .enumerate()
        {
            let key = key.to_owned();
            bar = bar.child(t.tool(("item-set", i), icon, tip, t.fg, cx, move |e, cx| {
                if i == 0 {
                    e.keep_item_preset(&key, cx);
                } else {
                    e.import_item_preset();
                }
            }));
        }
        let sets = self
            .presets()
            .as_ref()
            .map(|s| s.items.clone())
            .unwrap_or_default();
        let mut list = col().flex_none().gap_1();
        for (n, set) in sets.iter().enumerate() {
            let name = skill_preset_ui::label(set, n);
            let mut tools = row().flex_none().gap_1();
            for (k, (icon, tip)) in [
                (Icon::Download, "不足分を補充"),
                (Icon::ArrowLeftArrowRight, "番号どおりに配置"),
                (Icon::Trash, "削除"),
            ]
            .into_iter()
            .enumerate()
            {
                let key = key.to_owned();
                let stacks = set.stacks.clone();
                tools = tools.child(t.tool(
                    ("item-preset", n * 4 + k),
                    icon,
                    format!("{name}　{tip}"),
                    if k == 2 { t.dim } else { t.fg },
                    cx,
                    move |e, cx| match k {
                        2 => e.drop_preset(skill_preset_ui::Group::Items, n),
                        _ => e.load_item_set(key.clone(), stacks.clone(), k == 1, cx),
                    },
                ));
            }
            list = list.child(
                row()
                    .id(("item-preset-row", n))
                    .gap_2()
                    .py(px(6.))
                    // A row of the section, divided by a rule rather than
                    // framed as a card in the card.
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(bold(name, 12., t.fg).truncate())
                            .child(self.item_chips(&set.stacks, &c.items)),
                    )
                    .child(tools),
            );
        }
        if sets.is_empty() {
            list = list.child(note(
                "登録したプリセットはありません。＋でこの収納先の中身を登録します。",
                t.dim,
            ));
        }
        Some(col().flex_none().gap_1().child(t.line()).child(bar).child(list)
            .child(t.help("item-set-help","所持品プリセットの使い方","選択中の収納先にある一般品をプリセットに登録します。補充は品目ごとの不足分だけを足します。番号どおりに配置すると指定枠の中身を置き換えます。装備・タマゴ・保護中の品は対象外です。名前の変更はエディタ設定で行えます。",cx)))
    }

    /// Registers the container's ordinary stacks as a new set.
    fn keep_item_preset(&mut self, key: &str, cx: &mut Context<Self>) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        if !c.changes.is_empty() {
            return self.warn(
                "プリセットは反映済みの中身から登録します。変更予定を先に反映するか取り消してください"
                    .into(),
            );
        }
        let w = c.source.clone();
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let player = self.data.as_ref().unwrap().player;
        let key = key.to_owned();
        self.run(
            cx,
            "プリセットに含められる品を照合しています…",
            move || w.item_set_stacks(player, &g, mode, &key),
            |e, (stacks, omitted)| e.add_item_preset(stacks, omitted),
        );
    }

    fn add_item_preset(&mut self, stacks: Vec<pal_edit::save::ItemStack>, omitted: usize) {
        let n = stacks.len();
        let mut known = false;
        self.edit_presets(|store| {
            if store.items.iter().any(|s| s.stacks == stacks) {
                known = true;
                return;
            }
            store.items.push(skill_preset_ui::Set {
                stacks,
                game: pal_edit::gate::SUPPORTED_GAME.into(),
                ..Default::default()
            });
        });
        if self.warning {
            return;
        }
        self.notice = if known {
            "同じ内容のプリセットが登録済みです".into()
        } else {
            format!("所持品プリセットを登録しました　{n} 枠　・　対象外 {omitted} 枠")
        };
    }

    /// Takes in a set file from an earlier version as a new preset.
    fn import_item_preset(&mut self) {
        let Some(path) = FileDialog::new()
            .add_filter(pal_edit::i18n::text("Pal Edit 所持品セット"), &["json"])
            .pick_file()
        else {
            return;
        };
        match pal_edit::save::read_item_stacks(&path) {
            Ok(stacks) => self.add_item_preset(stacks, 0),
            Err(e) => self.warn(format!("セットを読み込めません　{e:#}")),
        }
    }

    pub(super) fn load_item_set(
        &mut self,
        key: String,
        stacks: Vec<pal_edit::save::ItemStack>,
        positioned: bool,
        cx: &mut Context<Self>,
    ) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        if self.filter.naming || c.picking {
            return;
        }
        if !c.changes.is_empty() {
            return self.warn(
                "プリセットは単独で扱います。変更予定を先に反映するか取り消してください".into(),
            );
        }
        let w = c.source.clone();
        let g = self.game.clone().unwrap();
        let mode = self.mode;
        let player = self.data.as_ref().unwrap().player;
        self.run(
            cx,
            "品目・上限・収納条件・変更後の参照を照合しています…",
            move || w.preview_item_stacks(player, &g, mode, &key, &stacks, positioned),
            |e, plan| {
                let Panel::Settings(c) = &mut e.panel else {
                    return;
                };
                let Some(plan) = plan else {
                    e.notice = "既にセットの内容を満たしています。変更はありません".into();
                    e.warning = false;
                    return;
                };
                e.notice = "セットの差分を確認してから反映してください".into();
                c.changes = plan.changes.clone();
                c.item_preview = Some(Preview { plan, page: 0 });
            },
        );
    }
    pub(super) fn cancel_item_set(&mut self) -> bool {
        if let Panel::Settings(c) = &mut self.panel
            && c.item_preview.take().is_some()
        {
            c.changes.clear();
            self.notice = "セットの反映を取り消しました".into();
            self.warning = false;
            return true;
        }
        false
    }
    pub(super) fn accept_item_set(&mut self, cx: &mut Context<Self>) {
        let Panel::Settings(c) = &mut self.panel else {
            return;
        };
        let Some(preview) = &c.item_preview else {
            return;
        };
        let lost = preview.reductions();
        if (lost > 0 || preview.plan.shared)
            && !confirm(&format!(
                "{}\n{}品目の置換・数量減少が {} 枠あります。反映しますか？",
                preview.plan.title,
                if preview.plan.shared {
                    "ギルドで共有する収納先です。\n"
                } else {
                    ""
                },
                lost
            ))
        {
            return;
        }
        let plan = c.item_preview.take().unwrap().plan;
        c.changes.clear();
        let s = self.data.as_ref().unwrap();
        let dir = s.dir.clone();
        let focus = (!s.world.pals.is_empty()).then_some(s.selected);
        let g = self.game.clone().unwrap();
        self.run(
            cx,
            "検査済みのセットを反映しています…",
            move || {
                let entry = JournalEntry {
                    title: plan.title.clone(),
                    details: plan
                        .rows
                        .iter()
                        .map(|(i, old, new, _)| {
                            Detail::new("", format!("{i} 番"), vec![Change::set("", old, new)])
                        })
                        .collect::<Vec<_>>()
                        .into(),
                };
                Ok((
                    Session::from_world(Some(&g), &dir, plan.finish(), false)?,
                    entry,
                ))
            },
            move |e, (next, entry)| e.finish_action(next, focus, entry),
        );
    }
    pub(super) fn item_set_preview(&self, preview: &Preview, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let plan = &preview.plan;
        let reductions = preview.reductions();
        let pages = plan.rows.len().div_ceil(CHUNK);
        let mut heading = row()
            .flex_none()
            .gap_2()
            .child(t.tool(
                "items-cancel",
                Icon::ArrowLeft,
                "セットの確認をやめる",
                t.fg,
                cx,
                |e, _| {
                    e.cancel_item_set();
                },
            ))
            .child(bold(plan.title.clone(), 17., t.fg))
            .when(plan.shared, |d| d.child(t.badge("ギルド共有", t.gold)))
            .child(gap());
        if pages > 1 {
            heading = heading.child(mono(format!("{} / {pages}", preview.page + 1), 12., t.dim));
            for (i, (icon, label)) in [
                (Icon::ChevronLeft, "前のページ"),
                (Icon::ChevronRight, "次のページ"),
            ]
            .into_iter()
            .enumerate()
            {
                heading =
                    heading.child(
                        t.tool(("items-page", i), icon, label, t.fg, cx, move |e, _| {
                            if let Panel::Settings(c) = &mut e.panel
                                && let Some(p) = &mut c.item_preview
                            {
                                // Past either end it comes round.
                                p.page = if i == 0 {
                                    (p.page + pages - 1) % pages
                                } else {
                                    (p.page + 1) % pages
                                };
                            }
                        }),
                    );
            }
        }
        let mut list = col()
            .id(("items-preview", preview.page))
            .flex_1()
            .min_h_0()
            .scroll_y(("items-preview", preview.page));
        for (slot, old, new, loss) in plan.rows.iter().skip(preview.page * CHUNK).take(CHUNK) {
            list = list.child(
                row()
                    .flex_none()
                    .gap_3()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .child(
                        mono(
                            format!("{slot:02}"),
                            13.,
                            if *loss { t.gold } else { t.dim },
                        )
                        .w(px(56.)),
                    )
                    .child(
                        note(old.clone(), if *loss { t.gold } else { t.dim })
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(Icon::ChevronRight.view(16., t.dim))
                    .child(note(new.clone(), t.fg).flex_1().min_w_0()),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .p_5()
            .gap_3()
            .child(heading)
            .child(
                row()
                    .flex_none()
                    .gap_3()
                    .child(txt("枠", 12., t.dim).w(px(56.)))
                    .child(txt("現在", 12., t.dim).flex_1())
                    .child(div().w(px(16.)))
                    .child(txt("反映後", 12., t.dim).flex_1()),
            )
            .child(t.line())
            .child(list)
            .child(t.line())
            .child(
                row()
                    .flex_none()
                    .gap_3()
                    .child(if reductions > 0 {
                        note(format!("品目の置換・数量の減少　{reductions} 枠"), t.gold)
                    } else {
                        note("他の品と数量は変わりません", t.dim)
                    })
                    .child(gap())
                    .child(t.primary("items-accept", "セットを反映", cx, |e, cx| {
                        e.accept_item_set(cx)
                    })),
            )
    }
}
