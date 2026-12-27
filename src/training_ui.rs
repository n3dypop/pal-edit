//! The central pane edits the same staged Stats as the quick controls.
use super::*;
use pal_edit::assets::PalIcon;

const SOUL_NAMES: [&str; 4] = ["最大HP", "攻撃", "防御", "作業速度"];

pub(super) fn summary(g: &Game, a: &Training, b: &Training) -> Vec<Change> {
    let shown = |c| condition_label(g, c);
    let mut out = vec![];
    let nick = |s: &str| {
        if s.is_empty() {
            "なし".to_owned()
        } else {
            format!("「{s}」")
        }
    };
    if a.nickname != b.nickname {
        out.push(Change::set("名前", nick(&a.nickname), nick(&b.nickname)));
    }
    if a.gender != b.gender {
        out.push(Change::set(
            "性別",
            gender_name(&a.gender),
            gender_name(&b.gender),
        ));
    }
    if a.awakened != b.awakened {
        out.push(Change::note(if b.awakened {
            "覚醒を付与"
        } else {
            "覚醒を解除"
        }));
    }
    if a.sealed != b.sealed {
        out.push(Change::note(if b.sealed {
            "パートナースキルをオフ"
        } else {
            "パートナースキルをオン"
        }));
    }
    if a.rank != b.rank {
        out.push(Change::set(
            "濃縮",
            format!("★{}", a.rank.saturating_sub(1)),
            format!("★{}", b.rank.saturating_sub(1)),
        ));
    }
    if a.progress != b.progress {
        out.push(Change::set("濃縮進捗", a.progress, b.progress));
    }
    if a.friendship != b.friendship {
        out.push(Change::set("信頼度", a.friendship, b.friendship));
    }
    if a.favorite != b.favorite {
        out.push(Change::set("お気に入り", a.favorite, b.favorite));
    }
    for (title, x, y) in [
        (
            "けが",
            shown(Cond::Health(a.health)),
            shown(Cond::Health(b.health)),
        ),
        (
            "空腹",
            shown(Cond::Hunger(a.hunger)),
            shown(Cond::Hunger(b.hunger)),
        ),
        ("病気", shown(Cond::Sick(a.sick)), shown(Cond::Sick(b.sick))),
    ] {
        if x != y {
            out.push(Change::set(title, x, y));
        }
    }
    for (i, name) in SOUL_NAMES.iter().enumerate() {
        if a.souls[i] != b.souls[i] {
            out.push(Change::set(
                format!("ソウル {name}"),
                a.souls[i],
                b.souls[i],
            ));
        }
    }
    for (i, name) in WORK_LABELS.iter().enumerate() {
        if a.work[i] != b.work[i] {
            out.push(Change::set(format!("{name}の追加値"), a.work[i], b.work[i]));
        }
    }
    out
}

/// One condition and its value, for its name and its chip.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cond {
    Health(u8),
    Hunger(u8),
    Sick(Option<u8>),
}

/// The game's key of a condition (COMMON_CONDITION_NAME_{key}), or None
/// when it is the healthy value.
pub(super) fn condition_key(c: Cond) -> Option<&'static str> {
    use pal_edit::save::{HEALTHS, HUNGERS, SICKNESSES};
    match c {
        Cond::Health(0) | Cond::Hunger(0) | Cond::Sick(None) => None,
        Cond::Health(n) => HEALTHS.get(usize::from(n)).copied(),
        Cond::Hunger(n) => HUNGERS.get(usize::from(n)).copied(),
        Cond::Sick(Some(n)) => SICKNESSES.get(usize::from(n)).copied(),
    }
}

pub(super) fn condition_label(g: &Game, c: Cond) -> String {
    condition_key(c)
        .and_then(|k| g.ui_text(&format!("COMMON_CONDITION_NAME_{k}")))
        .map_or_else(|| condition_name(c), str::to_owned)
}

/// A condition's words when the game's text is not at hand.
pub(super) fn condition_name(c: Cond) -> String {
    if matches!(
        c,
        Cond::Health(u8::MAX) | Cond::Hunger(u8::MAX) | Cond::Sick(Some(u8::MAX))
    ) {
        return "不明".into();
    }
    match condition_key(c) {
        None => "なし".into(),
        Some("MinorInjury") => "軽傷".into(),
        Some("Severe") => "重傷".into(),
        Some("Dying") => "戦闘不能".into(),
        Some("Hunger") => "空腹".into(),
        Some("Starvation") => "飢餓".into(),
        Some(k) => k.into(),
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Gender(&'static str),
    Wake(bool),
    Seal(bool),
    Star(u8),
    Progress(u16),
    Favorite(u8),
    Trust(i32),
    Soul(usize, u8),
    Work(usize, i32),
    MaxWork,
    ResetWork,
    Cond(Cond),
}

/// What a training button says to a screen reader: the field it sets and
/// the step written out, since "−" or "最大" alone does not say which.
fn speech(edit: Edit, label: &str) -> String {
    let field = match edit {
        Edit::Gender(_) => "性別",
        Edit::Wake(_) => "覚醒",
        Edit::Seal(_) => "パートナースキル",
        Edit::Star(_) => "濃縮ランク",
        Edit::Progress(_) => "次の濃縮",
        Edit::Favorite(_) => "お気に入り",
        Edit::Trust(_) => "信頼度",
        Edit::Soul(i, _) => SOUL_NAMES[i],
        Edit::Work(..) | Edit::MaxWork | Edit::ResetWork => "作業適性",
        Edit::Cond(Cond::Health(_)) => "けが",
        Edit::Cond(Cond::Hunger(_)) => "空腹",
        Edit::Cond(Cond::Sick(_)) => "病気",
    };
    let step = match label {
        "−" => "1 下げる",
        "＋" => "1 上げる",
        "最大" => "最大にする",
        "0" => "0 にする",
        "直前" => "次のランクの直前にする",
        other => other,
    };
    format!("{field}　{step}")
}

impl Editor {
    fn train(&mut self, edit: Edit) {
        let s = self.data.as_ref().unwrap();
        let mut st = s.current().clone();
        let g = self.game.as_ref().unwrap();
        let tr = &mut st.training;
        match edit {
            Edit::Gender(gender) => tr.gender = gender.into(),
            Edit::Wake(value) => tr.awakened = value,
            Edit::Seal(value) => tr.sealed = value,
            Edit::Star(rank) => {
                if rank == tr.rank {
                    return;
                }
                if let Some(spec) = g.growth(s.pal()) {
                    let prev = spec.minimum(tr.rank);
                    let next = spec.minimum(rank);
                    for (i, v) in tr.work.iter_mut().enumerate() {
                        // Reduce only a legal addition made redundant by the new star.
                        if next[i] > prev[i] && prev[i] > 0 && *v <= 10 - i32::from(prev[i]) {
                            *v = (*v).min(10 - i32::from(next[i]));
                        }
                    }
                }
                tr.rank = rank;
                tr.progress = 0;
            }
            Edit::Progress(v) => tr.progress = v,
            Edit::Favorite(v) => tr.favorite = v,
            Edit::Trust(v) => tr.friendship = v,
            Edit::Soul(i, v) => tr.souls[i] = v,
            Edit::Work(i, v) => tr.work[i] = v,
            Edit::MaxWork => {
                let Some(values) = g.max_native_work(s.pal(), tr) else {
                    return;
                };
                tr.work = values;
            }
            Edit::ResetWork => tr.work.fill(0),
            Edit::Cond(Cond::Health(n)) => tr.health = n,
            Edit::Cond(Cond::Hunger(n)) => tr.hunger = n,
            Edit::Cond(Cond::Sick(n)) => tr.sick = n,
        }
        self.change(st)
    }
}

struct Controls<'a> {
    editor: &'a Editor,
    s: &'a Session,
    g: &'a Game,
    t: Palette,
    enabled: bool,
    cheat: bool,
}
impl Controls<'_> {
    fn field(&self, label: &str) -> Div {
        self.field_with_icon(label, None)
    }
    fn options(&self, label: &'static str) -> Stateful<Div> {
        self.field(label)
            .id(label)
            .role(Role::RadioGroup)
            .aria_label(tr(label))
    }

    fn field_with_icon(&self, label: &str, icon: Option<PalIcon>) -> Div {
        row()
            .w_full()
            .flex_none()
            .min_h(px(31.))
            .gap_1()
            .when_some(
                icon.and_then(|key| self.editor.pal_glyph(key, 16.)),
                |d, icon| d.child(icon),
            )
            .child(txt(label.to_owned(), 13., self.t.fg))
            .child(gap())
    }
    fn choice(
        &self,
        id: usize,
        label: impl Into<SharedString>,
        edit: Edit,
        selected: bool,
        allowed: bool,
        cx: &mut Context<Editor>,
    ) -> Stateful<Div> {
        let t = self.t;
        let active = self.enabled && allowed && !selected;
        // The chosen one is marked by its edge and a soft ground, as the
        // sex buttons of 個体生成 are, so coloured marks stay on the same
        // ground in both themes, with nothing painted behind them.
        let color = if selected || active { t.fg } else { t.disabled };
        let label = label.into();
        let glyph = match edit {
            Edit::Gender(MALE) => Some(PalIcon::Male),
            Edit::Gender(FEMALE) => Some(PalIcon::Female),
            Edit::Favorite(n @ 1..=3) => Some(PalIcon::Favorite(n)),
            _ => None,
        }
        .and_then(|key| self.editor.pal_glyph(key, 16.));
        let mut item = row()
            .id(("train", id))
            .flex_none()
            .justify_center()
            .px(px(7.))
            .min_w(px(28.))
            .h(px(26.))
            .rounded_md()
            .bg(rgb(if selected { t.soft } else { t.surface }))
            .border_1()
            .border_color(rgb(if selected { t.fg } else { t.line }))
            .when_some(glyph, |d, icon| d.gap_1().child(icon))
            .when(label.as_ref() == "最大", |d| {
                d.child(Icon::ArrowUp.view(16., color)).hint(t, "最大")
            })
            .aria_label(tr(speech(edit, &label)))
            .when(label.as_ref() != "最大", |d| {
                d.child(txt(label.clone(), 12., color).font_weight(FontWeight::MEDIUM))
            });
        if selected
            && let Some(cue) = match edit {
                Edit::Wake(_) => Some(Cue::Wake),
                Edit::Star(_) => Some(Cue::Rank),
                _ => None,
            }
        {
            let power = self.editor.pulse(cue);
            if power > 0. {
                item = item.shadow(lighting::mono_halo(
                    self.editor.light_ground(),
                    power * 0.24,
                ));
            }
        }
        let mark = keys_ui::focus_mark();
        item = item.press(id, cx);
        if !matches!(edit, Edit::Progress(_) | Edit::Trust(_) | Edit::Soul(..)) {
            item = item.checked(Role::RadioButton, selected);
        }
        if active {
            item = item
                .cursor_pointer()
                .hover(move |d| d.bg(rgb(t.soft)).border_color(rgb(t.border_hover)))
                .on_click(cx.listener(move |e, _, _, cx| {
                    if !e.busy {
                        e.train(edit);
                        cx.notify();
                    }
                }));
        } else if !selected {
            let why = if !self.enabled {
                "閲覧のみ"
            } else {
                match edit {
                    Edit::Gender(_) => "この種族では選べない性別です",
                    Edit::Wake(_) => "この個体は覚醒の条件を満たしていません",
                    Edit::Cond(_) | Edit::Seal(_) => "この個体の状態と編集モードでは変更できません",
                    _ => "これ以上変更できません",
                }
            };
            item = item
                .cursor_not_allowed()
                .hint(t, why)
                .aria_label(tr(speech(edit, &label)))
                .aria_description(tr(why));
            if keys_ui::keyboard_focus_since(mark).is_some() {
                item = item.child(
                    deferred(
                        anchored().snap_to_window_with_margin(px(8.)).child(
                            div()
                                .p_2()
                                .max_w(px(285.))
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(t.border))
                                .bg(rgb(t.surface))
                                .child(note(why, t.fg)),
                        ),
                    )
                    .with_priority(2),
                );
            }
        }
        item
    }

    fn section(&self, title: &str) -> Div {
        self.section_with_icon(title, None)
    }
    fn section_with_icon(&self, title: &str, icon: Option<PalIcon>) -> Div {
        col()
            .flex_none()
            .gap_1()
            .bg(rgb(self.t.surface))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(self.t.line))
            .px_3()
            .py_2()
            .child(
                row()
                    .gap_1()
                    .when_some(
                        icon.and_then(|key| self.editor.pal_glyph(key, 18.)),
                        |d, icon| d.child(icon),
                    )
                    .child(bold(title.to_owned(), 14., self.t.fg)),
            )
            .child(self.t.line())
    }

    fn basic(&self, cx: &mut Context<Editor>) -> Div {
        let t = self.t;
        let a = &self.s.current().training;
        let p = self.s.pal();
        let mut nick = self.field("ニックネーム").child(
            (if a.nickname.is_empty() {
                txt("未設定", 13., t.dim)
            } else {
                verbatim(a.nickname.clone(), 13., t.dim)
            })
            .min_w_0()
            .max_w(px(168.))
            .truncate(),
        );
        if self.enabled {
            nick = nick.child(
                row()
                    .id("nickname")
                    .cursor_pointer()
                    .px_2()
                    .h(px(26.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(t.line))
                    .hover(move |d| d.bg(rgb(t.soft)))
                    .child(Icon::Rename.view(16., t.fg))
                    .hint(t, "ニックネームを変更")
                    .press("nickname", cx)
                    .aria_label(tr("ニックネームを変更"))
                    .popup_trigger(PopupKind::Rename)
                    .on_click(cx.listener(|e, _, _, cx| {
                        e.open_popup(PopupKind::Rename);
                        cx.notify();
                    })),
            );
        }
        let st = self.s.current();
        let mut xp =
            self.field("累積経験値")
                .child(mono(st.exp.unwrap_or(0).to_string(), 13., t.fg));
        if self.enabled {
            xp = xp.child(
                row()
                    .id("edit-experience")
                    .size(px(28.))
                    .justify_center()
                    .cursor_pointer()
                    .rounded_md()
                    .hover(move |d| d.bg(rgb(t.soft)))
                    .child(Icon::PenSquare.view(16., t.fg))
                    .hint(t, "累積経験値を変更")
                    .press("experience", cx)
                    .aria_label(tr("累積経験値を変更"))
                    .popup_trigger(PopupKind::Experience)
                    .on_click(cx.listener(|e, _, _, cx| {
                        e.open_popup(PopupKind::Experience);
                        cx.notify();
                    })),
            );
        }
        let mut gender = self.options("性別");
        for (i, key) in [MALE, FEMALE, ""].into_iter().enumerate() {
            gender = gender.child(self.choice(
                i,
                gender_name(key),
                Edit::Gender(key),
                a.gender == key,
                self.cheat || self.g.can_be(p, key),
                cx,
            ));
        }
        // Conditions, as the status screen tags them. Standard mode gives
        // one or makes it worse than the save holds; one given here can be
        // taken back until the save is written. Easing or curing one the
        // save already holds is Extended mode's.
        let saved = &p.stats.training;
        let cond_name = |c| condition_label(self.g, c);
        let mut injury = self.options("けが");
        if saved.health == u8::MAX {
            injury = injury.child(txt("不明", 13., t.dim));
        }
        let health_max = if saved.health == 3 { 3 } else { 2 };
        for n in 0..=health_max {
            injury = injury.child(self.choice(
                200 + n as usize,
                cond_name(Cond::Health(n)),
                Edit::Cond(Cond::Health(n)),
                a.health == n,
                saved.health < 3 && (self.cheat || n >= saved.health),
                cx,
            ));
        }
        let mut hunger = self.options("空腹");
        if saved.hunger == u8::MAX {
            hunger = hunger.child(txt("不明", 13., t.dim));
        }
        for n in 0..=2u8 {
            hunger = hunger.child(self.choice(
                210 + n as usize,
                cond_name(Cond::Hunger(n)),
                Edit::Cond(Cond::Hunger(n)),
                a.hunger == n,
                saved.hunger != u8::MAX && (self.cheat || n >= saved.hunger),
                cx,
            ));
        }
        let mut sick = row()
            .id("sickness")
            .role(Role::RadioGroup)
            .aria_label(tr("病気"))
            .gap_1()
            .flex_wrap()
            .pb_1();
        if saved.sick == Some(u8::MAX) {
            sick = sick.child(txt("不明", 13., t.dim));
        }
        for (j, n) in std::iter::once(None)
            .chain((0..pal_edit::save::SICKNESSES.len() as u8).map(Some))
            .enumerate()
        {
            sick = sick.child(self.choice(
                220 + j,
                cond_name(Cond::Sick(n)),
                Edit::Cond(Cond::Sick(n)),
                a.sick == n,
                saved.sick != Some(u8::MAX)
                    && (self.cheat || saved.sick.is_none() || n == saved.sick),
                cx,
            ));
        }
        let sick = col().child(self.field("病気")).child(sick);
        let mut favorite = self.options("お気に入り");
        for n in 0..=3u8 {
            favorite = favorite.child(self.choice(
                10 + n as usize,
                if n == 0 {
                    "なし".to_owned()
                } else {
                    n.to_string()
                },
                Edit::Favorite(n),
                a.favorite == n,
                true,
                cx,
            ));
        }
        let elements = self.g.crystals(p);
        let hint = if elements.is_empty() {
            "対応する覚醒晶なし".to_string()
        } else {
            format!("{}の覚醒晶", elements.join("・"))
        };
        let awakening = self
            .options("覚醒")
            .child(txt(hint, 12., t.dim).mr_1())
            .child(self.choice(20, "未覚醒", Edit::Wake(false), !a.awakened, true, cx))
            .child(self.choice(
                21,
                "覚醒",
                Edit::Wake(true),
                a.awakened,
                self.cheat || !elements.is_empty(),
                cx,
            ));
        // Only the species the game lets turn their skill off get the
        // switch; one already off elsewhere still shows it, to turn back on.
        let seal = (self.g.can_seal(p) || a.sealed).then(|| {
            self.options("パートナースキル")
                .child(self.choice(22, "オン", Edit::Seal(false), !a.sealed, true, cx))
                .child(self.choice(
                    23,
                    "オフ",
                    Edit::Seal(true),
                    a.sealed,
                    self.cheat || self.g.can_seal(p),
                    cx,
                ))
        });
        let mut stars = self.options("濃縮ランク");
        for n in 1..=5u8 {
            stars = stars.child(self.choice(
                30 + n as usize,
                format!("★{}", n - 1),
                Edit::Star(n),
                a.rank == n,
                true,
                cx,
            ));
        }
        let cap = a.next_rank();
        let mut progress = self.field("次の濃縮");
        if cap == 0 && a.progress == 0 {
            progress = progress.child(t.badge("最大ランク", t.dim));
        } else if a.progress >= cap {
            progress = progress
                .child(txt(format!("保存値 {} 体・範囲外", a.progress), 12., t.gold).mr_2())
                .child(self.choice(40, "0 に戻す", Edit::Progress(0), false, true, cx));
        } else {
            progress = progress.child(
                self.editor
                    .lit_value(
                        bold(format!("{} / {} 体", a.progress, cap), 13., t.fg),
                        Cue::Rank,
                    )
                    .mr_2(),
            );
            let limit = cap.saturating_sub(1);
            for (id, label, x) in [
                (40, "0", 0),
                (41, "−", a.progress.saturating_sub(1).min(limit)),
                (42, "＋", a.progress.saturating_add(1).min(limit)),
                (43, "直前", limit),
            ] {
                progress = progress.child(self.choice(
                    id,
                    label,
                    Edit::Progress(x),
                    false,
                    x != a.progress,
                    cx,
                ));
            }
        }
        let rank = self.g.trust_rank(a.friendship);
        let mut trust = self
            .field_with_icon("信頼度", Some(PalIcon::Friendship))
            .child(txt(format!("{} pt", a.friendship), 12., t.dim))
            .child(bold(format!("Lv.{rank}"), 13., t.fg).mx_1());
        for (i, label, next) in [(44, "−", rank - 1), (45, "＋", rank + 1), (46, "最大", 10)] {
            let value = self
                .g
                .learn
                .trust
                .get(&next)
                .copied()
                .filter(|_| next >= 0 && next != rank);
            trust = trust.child(self.choice(
                i,
                label,
                Edit::Trust(value.unwrap_or_default()),
                false,
                value.is_some(),
                cx,
            ));
        }
        let mut souls = self.section_with_icon("パルソウル", Some(PalIcon::Soul));
        for (i, &base) in a.souls.iter().enumerate() {
            let n = self
                .editor
                .slider_preview(("soul-slider", i))
                .map_or(base, |v| v as u8);
            let mut line = self
                .field(SOUL_NAMES[i])
                .child(txt(format!("+{}%", u16::from(n) * 3), 12., t.dim))
                .child(
                    self.editor
                        .lit_value(bold(format!("{n} / 20"), 13., t.fg), Cue::Soul(i))
                        .min_w(px(54.))
                        .flex_none()
                        .text_right()
                        .mr_2(),
                );
            let set: slider_ui::SliderSet = std::rc::Rc::new(move |e: &mut Editor, v: i32| {
                e.train(Edit::Soul(i, v.clamp(0, 20) as u8))
            });
            line = line.child(
                self.editor
                    .slider(
                        ("soul-slider", i),
                        format!("{}の強化　現在 {n} / 20", SOUL_NAMES[i]),
                        i32::from(n),
                        0..=20,
                        t.fg,
                        self.enabled,
                        cx,
                        set,
                    )
                    .w(px(150.))
                    .mr_2(),
            );
            for (j, (label, x)) in [
                ("0", 0),
                ("−", n.saturating_sub(1).min(20)),
                ("＋", n.saturating_add(1).min(20)),
                ("最大", 20),
            ]
            .into_iter()
            .enumerate()
            {
                line = line.child(self.choice(
                    50 + 4 * i + j,
                    label,
                    Edit::Soul(i, x),
                    false,
                    x != n,
                    cx,
                ));
            }
            souls = souls.child(line);
        }
        // The game's status screen order: rank and Pal Souls over the
        // level, name and sex; trust heads the other column.
        col()
            .flex_none()
            .gap_2()
            .child(
                self.section("濃縮").child(stars).child(progress).child(note(
                    "ランク変更で進捗は 0 に戻り、作業適性が Lv.10 を超える分だけ追加値を減らします。",
                    t.dim,
                )),
            )
            .child(souls)
            .child(self.section("プロフィール").child(xp).child(nick).child(gender))
            .child(
                self.section("状態")
                    .child(trust)
                    .child(awakening)
                    .when_some(seal, |d, s| d.child(s))
                    .child(favorite)
                    .child(injury)
                    .child(hunger)
                    .child(sick),
            )
    }
    fn work(&self, cx: &mut Context<Editor>) -> Div {
        let a = &self.s.current().training;
        let t = self.t;
        let p = self.s.pal();
        let Some(spec) = self.g.growth(p) else {
            return note("本体から作業適性を取得できません。", t.gold);
        };
        let Some(levels) = self.g.work_levels(p, a.rank, self.editor.mode) else {
            return note("濃縮ランクを確認してから変更してください。", t.gold);
        };
        let mut head = row()
            .h(px(32.))
            .flex_none()
            .gap_1()
            .child(bold("作業レベル", 14., t.fg))
            .child(txt("基礎・濃縮・専門書の合計", 12., t.dim))
            .child(gap());
        if self.enabled {
            let max = self.g.max_native_work(p, a).is_some_and(|v| v != a.work);
            let reset = a.work.iter().any(|&v| v != 0);
            for (id, icon, hint, edit, enabled) in [
                (
                    "work-max",
                    Icon::ArrowUp,
                    "元の適性をすべて最大化",
                    Edit::MaxWork,
                    max,
                ),
                (
                    "work-reset",
                    Icon::Reset,
                    "すべての作業の追加分を解除",
                    Edit::ResetWork,
                    reset,
                ),
            ] {
                if enabled {
                    head = head.child(t.tool(id, icon, hint, t.fg, cx, move |e, _| e.train(edit)));
                } else {
                    head = head.child(
                        row()
                            .id(id)
                            .size(px(32.))
                            .justify_center()
                            .cursor_not_allowed()
                            .child(icon.view(20., t.disabled))
                            .hint(t, hint),
                    );
                }
            }
        }
        let mut block = col()
            .flex_none()
            .bg(rgb(t.surface))
            .border_1()
            .border_color(rgb(t.line))
            .rounded_lg()
            .px_2()
            .py_1()
            .child(head);
        let mut order = (0..WORK_LABELS.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| spec.base[i] == 0);
        let mut inactive = row().flex_wrap().gap_2();
        let mut inactive_count = 0;
        for i in order {
            let label = WORK_LABELS[i];
            let base = spec.base[i];
            let add = a.work[i];
            let glyph = self.editor.pal_glyph(PalIcon::Work(i), 16.);
            let range = &levels[i];
            let floor = *range.start();
            let total = i32::from(floor).saturating_add(add);
            let has_book = self.g.book(i);
            if base == 0 && add == 0 {
                if !has_book {
                    continue;
                }
                if !self.cheat {
                    inactive = inactive.child(
                        row()
                            .gap_1()
                            .flex_none()
                            .when_some(glyph, |d, icon| d.child(icon.opacity(0.55)))
                            .child(txt(label, 12., t.dim)),
                    );
                    inactive_count += 1;
                    continue;
                }
            }
            let issue = add != 0 && (base == 0 || !has_book || add < 0 || total > 10);
            let hue = if issue {
                t.gold
            } else if total == 0 {
                t.dim
            } else {
                t.fg
            };
            let detail = format!(
                "{label}　基礎 {base}　濃縮 +{}　専門書 {add:+}",
                floor - base
            );
            let mut line = row().h(px(40.)).flex_none().gap_1().child(
                row()
                    .id(("work-label", i))
                    .when_some(self.editor.cue_phase(Cue::Work(i)), |d, p| {
                        d.rounded_md().shadow(lighting::mono_halo(
                            self.editor.light_ground(),
                            0.19 * lighting::flare(p),
                        ))
                    })
                    .role(Role::Group)
                    .aria_label(tr(format!("{detail}　現在 Lv.{total}")))
                    .gap_1()
                    .w(px(116.))
                    .flex_none()
                    .when_some(glyph, |d, icon| d.child(icon))
                    .child(txt(label, 12., hue))
                    .child(gap())
                    .child(bold(
                        if (1..=10).contains(&total) {
                            format!("Lv.{total}")
                        } else if issue {
                            "範囲外".into()
                        } else {
                            "—".into()
                        },
                        12.,
                        hue,
                    ))
                    .hint(t, detail.clone()),
            );
            let mut steps = row().flex_1().min_w_0().gap(px(2.));
            for n in 1..=10u8 {
                let target = i32::from(n);
                let active = self.enabled && range.contains(&n) && target != total;
                let selected = target == total;
                let (fg, bg) = if selected {
                    (t.surface, t.fg)
                } else if n < floor {
                    (t.disabled, t.hover)
                } else if target < total {
                    (t.fg, t.soft)
                } else if active {
                    (t.fg, t.surface)
                } else {
                    (t.disabled, t.surface)
                };
                let mut step = row()
                    .id(("work-level", i * 10 + n as usize))
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .h(px(27.))
                    .rounded(px(5.))
                    .bg(rgb(bg))
                    .border_1()
                    .border_color(rgb(if selected { t.fg } else { t.line }))
                    .child(mono(n.to_string(), 12., fg));
                let v = target - i32::from(floor);
                if active {
                    step = step
                        .cursor_pointer()
                        .hover(move |d| d.bg(rgb(t.soft)).border_color(rgb(t.border_hover)))
                        .hint(t, format!("{label} を Lv.{n} に変更　追加 +{v}"))
                        .press((i, n), cx)
                        .aria_label(tr(format!("{label} を Lv.{n} に変更")))
                        .on_click(cx.listener(move |e, _, _, cx| {
                            if !e.busy {
                                e.train(Edit::Work(i, v));
                                cx.notify();
                            }
                        }));
                } else if selected {
                    step = step.hint(t, detail.clone());
                } else if n < floor {
                    step = step
                        .cursor_not_allowed()
                        .hint(t, format!("基礎と濃縮の合計は Lv.{floor} です"));
                } else if !range.contains(&n) {
                    step = step
                        .cursor_not_allowed()
                        .hint(t, "対応する専門書または元の適性がありません");
                }
                step = step
                    .checked(Role::RadioButton, selected)
                    .aria_label(tr(format!("{label}　Lv.{n}　現在 Lv.{total}")));
                if !active && !selected {
                    step = step.aria_description(tr("変更できません"));
                }
                steps = steps.child(step);
            }
            line = line.child(
                steps
                    .id(("work-levels", i))
                    .role(Role::RadioGroup)
                    .aria_label(tr(label)),
            );
            if self.enabled && add != 0 {
                line = line.child(t.mini(
                    ("work-clear", i),
                    Icon::Reset,
                    format!("{label} の追加分を解除"),
                    t.dim,
                    cx,
                    move |e, _| e.train(Edit::Work(i, 0)),
                ));
            } else {
                line = line.child(
                    row()
                        .size(px(24.))
                        .flex_none()
                        .justify_center()
                        .child(Icon::Reset.view(16., t.disabled)),
                );
            }
            block = block.child(t.line()).child(line);
        }
        if inactive_count > 0 {
            block = block.child(t.line()).child(
                col()
                    .py_2()
                    .gap_1()
                    .child(txt("元の適性なし", 12., t.dim))
                    .child(inactive),
            );
        }
        let help = if self.cheat {
            "元の適性がない作業は個別に追加できます。ゲーム内で有効になる保証はありません。"
        } else {
            "作業名にカーソルを合わせると内訳を表示します。拠点の支援効果は含みません。"
        };
        col()
            .gap_2()
            .flex_none()
            .child(block)
            .child(note(help, t.dim))
    }
}

impl Editor {
    pub(super) fn training_input(
        &self,
        kind: PopupKind,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let input = &self.popup.input;
        let name = kind == PopupKind::Rename;
        let mut pane = col().gap_2().child(
            row()
                .gap_2()
                .flex_none()
                .child(input.view(
                    w,
                    t,
                    true,
                    if name {
                        "ニックネームを入力"
                    } else {
                        "累積経験値"
                    },
                    cx,
                ))
                .when(name, |d| {
                    d.child(
                        t.tool("clear-name", Icon::Reset, "クリア", t.dim, cx, |e, _| {
                            e.popup.input.clear();
                            e.popup.input.naming = true;
                        }),
                    )
                }),
        );
        if name {
            let name = input.text.trim();
            let n = name.encode_utf16().count();
            let error = Training::validate_nickname(name).err();
            let invalid = error.is_some();
            pane = pane
                .child(if let Some(err) = error {
                    note(err.to_string(), t.gold)
                } else {
                    note("空欄で適用すると、種族名の表示に戻ります。", t.dim)
                })
                .child(
                    row()
                        .gap_2()
                        .child(txt(
                            format!("{n} / {MAX_NAME}"),
                            12.,
                            if invalid { t.gold } else { t.dim },
                        ))
                        .child(gap())
                        .when(!invalid, |d| {
                            d.child(t.primary("ok-name", "適用", cx, |e, _| e.rename()))
                        }),
                );
        } else {
            let s = self.data.as_ref().unwrap();
            let g = self.game.as_ref().unwrap();
            let old = s.current();
            let lv = old.level.unwrap_or(1);
            let mut steps = row().gap_2().flex_wrap().py_2();
            for (i, (label, level, offset)) in [
                ("現在Lv.の下限", lv, 0),
                ("次のLv.直前", lv.saturating_add(1), 1),
                ("最大", g.pal_level_limit(), 0),
            ]
            .into_iter()
            .enumerate()
            {
                if level <= g.pal_level_limit()
                    && let Some(n) = g.learn.exp.get(&level).and_then(|n| n.checked_sub(offset))
                {
                    steps = steps.child(t.button(("xp-step", i), label, t.fg, cx, move |e, _| {
                        e.popup.input.clear();
                        e.popup.input.naming = true;
                        e.popup.input.text = n.to_string()
                    }));
                }
            }
            pane = pane.child(steps);
            match self.experience_input() {
                Ok(next) => {
                    let moves = next
                        .learned
                        .iter()
                        .filter(|id| !old.learned.contains(*id))
                        .cloned()
                        .collect::<Vec<_>>();
                    pane = pane.child(self.change_view(
                        &Change::set("Lv.", lv, next.level.unwrap_or(1)),
                        0,
                        true,
                    ));
                    if !moves.is_empty() {
                        pane = pane
                            .child(note("新規習得", t.success))
                            .child(self.skill_list(&moves, false));
                    }
                    pane = pane.child(row().mt_2().child(gap()).child(t.primary(
                        "apply-xp",
                        "適用",
                        cx,
                        |e, _| e.rename(),
                    )));
                }
                Err(e) => pane = pane.child(note(e.to_string(), t.gold)),
            }
        }
        col().min_h_0().flex_1().child(
            col()
                .id("training-input")
                .min_h_0()
                .flex_1()
                .scroll_y(("training-input", kind))
                .child(pane),
        )
    }
    pub(super) fn training_view(&self, s: &Session, page: Page, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let g = self.game.as_ref().unwrap();
        let p = s.pal();
        let enabled = s.world.may_edit(s.player, p) && (self.mode == Mode::Cheat || !cheat_only(p));
        let controls = Controls {
            editor: self,
            s,
            t,
            g,
            enabled,
            cheat: self.mode == Mode::Cheat,
        };
        let mut head = row()
            .flex_none()
            .gap_2()
            .child(bold("個体編集", 17., t.fg))
            .child(
                txt(s.labels[s.selected].clone(), 13., t.dim)
                    .min_w_0()
                    .truncate(),
            )
            .child(gap());
        if !enabled {
            head = head.child(t.badge("閲覧のみ", t.dim));
        }
        let mut frame = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px_4()
            .py_4()
            .gap_3()
            .child(head.child(t.back(cx)));
        let mut tabs = row()
            .id("training_ui-tabs")
            .role(Role::TabList)
            .aria_label(tr("育成"))
            .gap_4()
            .flex_none()
            .border_b_1()
            .border_color(rgb(t.line));
        for (key, label, target) in [
            ("basics", "基本・強化", Page::Basic),
            ("work", "作業適性", Page::Work),
        ] {
            let color = if target == page { t.fg } else { t.dim };
            tabs = tabs.child(
                act(key, cx, move |e, _| e.panel = Panel::Training(target))
                    .role(Role::Tab)
                    .aria_label(tr(label))
                    .aria_selected(target == page)
                    .h(px(33.))
                    .rounded_none()
                    .border_b_2()
                    .border_color(rgb(if target == page { color } else { t.base }))
                    .focus_visible(keys_ui::underline)
                    .child(bold(label, 14., color)),
            );
        }
        frame = frame.child(tabs);
        let content = if page == Page::Work {
            controls.work(cx)
        } else {
            controls.basic(cx)
        };
        frame.child(
            col()
                .id((
                    if page == Page::Work {
                        "training-work"
                    } else {
                        "training-basic"
                    },
                    s.selected,
                ))
                .flex_1()
                .min_h_0()
                .scroll_y((page == Page::Work, s.selected))
                .pb_4()
                .child(content),
        )
    }
}
