//! バフ in プレイヤー・世界: the food effect of the player and of each pal
//! that carries one or could be given one, as the game shows effects: the
//! dish, what it does, and a bar of the time left. Each can be ended, given
//! more time or changed to another dish. The boost gun's effect and other
//! boosts are not kept in the save, so they are not listed. Changes wait in
//! 変更予定 for 検査して反映 like any other.
use super::*;

pub(super) const TAB: &str = "バフ";
const FOOD: &str = "/buff/food";
const TIME: &str = "/buff/time";
const NONE: &str = "-";
/// The step for lengthening an effect, in seconds.
const STEP: i64 = 600;

/// One character's food and time fields.
#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) food: usize,
    time: usize,
}

/// The rows of the tab, the player first, from the fields as loaded.
pub(super) fn rows(fields: &[Setting]) -> Vec<Row> {
    let at = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| f.key.ends_with(TIME))
        .map(|(i, f)| (f.key.clone(), i))
        .collect::<HashMap<_, _>>();
    let mut out = fields
        .iter()
        .enumerate()
        .filter_map(|(food, f)| {
            let base = f.key.strip_suffix(FOOD)?;
            Some(Row {
                food,
                time: *at.get(&format!("{base}{TIME}"))?,
            })
        })
        .collect::<Vec<_>>();
    out.sort_by_key(|r| !fields[r.food].key.starts_with("player/"));
    out
}

/// The groups of the tab: who carries the effect.
const GROUPS: [&str; 4] = ["すべて", "プレイヤーと手持ち", "拠点", "ボックス・その他"];

/// The seconds a choice's label names last, as food_buffs writes it.
fn usual(label: &str) -> Option<i64> {
    let last = label.rsplit('　').next()?;
    let mut total = 0;
    let mut words = last.split_whitespace();
    while let (Some(n), Some(unit)) = (words.next(), words.next()) {
        let n: i64 = n.parse().ok()?;
        total += n * match unit {
            "時間" => 3600,
            "分" => 60,
            "秒" => 1,
            _ => return None,
        };
    }
    (total > 0).then_some(total)
}

fn clock(seconds: i64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

impl Console {
    pub(super) fn buff_on(&self) -> bool {
        !self.picking && !self.view.list && self.tabs[self.tab].0 == TAB
    }
    fn label_of(&self, i: usize) -> String {
        let f = &self.fields[i];
        let v = self.value(i);
        match &f.control {
            Control::Choice(opts) => opts
                .iter()
                .find(|(k, _)| k == v)
                .map_or_else(|| v.to_owned(), |(_, l)| l.clone()),
            _ => v.to_owned(),
        }
    }
}

impl Editor {
    /// A food picked for a character starts for its usual time.
    pub(super) fn food_picked(&mut self, i: usize) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let Some(row) = c.buffs.iter().find(|r| r.food == i).copied() else {
            return;
        };
        let v = c.value(i).to_owned();
        let seconds = if v == NONE {
            Some(0)
        } else if v != c.fields[i].value {
            usual(&c.label_of(i))
        } else {
            None
        };
        if let Some(s) = seconds {
            self.setting_value(row.time, s.to_string());
        }
    }

    fn end_buff(&mut self, row: Row) {
        self.setting_value(row.food, NONE.into());
        self.setting_value(row.time, "0".into());
    }

    fn lengthen_buff(&mut self, row: Row, by: i64) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let Control::Number { max, .. } = c.fields[row.time].control else {
            return;
        };
        if c.value(row.food) == NONE {
            return self
                .warn("料理の効果がないため延長できません。先に料理を選んでください".into());
        }
        let now = c.value(row.time).parse::<i64>().unwrap_or_default();
        if now + by > max {
            return self.warn("食事効果の延長は Extended mode 専用です（上限 1 日）".into());
        }
        self.setting_value(row.time, (now + by).to_string());
    }

    /// A row's group (1 player and party, 2 camp, 3 the rest) and, in a
    /// camp, its number; and the Pal it belongs to.
    fn buff_place(&self, c: &Console, r: Row) -> (usize, usize, Option<usize>) {
        let key = &c.fields[r.food].key;
        if key.starts_with("player/") {
            return (1, 0, None);
        }
        let Some(s) = self.data.as_ref() else {
            return (3, 0, None);
        };
        let pal = key
            .strip_prefix("condition/")
            .and_then(|k| k.split('/').next())
            .and_then(|id| s.world.pals.iter().position(|p| p.setting_id() == id));
        match pal.map(|j| s.world.pals[j].location) {
            Some(Location::Party) => (1, 1, pal),
            Some(Location::Camp(n)) => (2, n, pal),
            _ => (3, 0, pal),
        }
    }

    fn every_buff(&mut self, by: Option<i64>) {
        let Panel::Settings(c) = &self.panel else {
            return;
        };
        let group = c.buff_group;
        let rows = c
            .buffs
            .iter()
            .copied()
            .filter(|r| c.value(r.food) != NONE)
            .filter(|&r| group == 0 || self.buff_place(c, r).0 == group)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return self.warn("効果が続いている対象はありません".into());
        }
        for row in &rows {
            match by {
                Some(by) => self.lengthen_buff(*row, by),
                None => self.end_buff(*row),
            }
            if self.warning {
                return;
            }
        }
        self.notice = format!("{} 件を変更予定に入れました", rows.len());
    }

    pub(super) fn buff_page(&self, c: &Console, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let s = self.data.as_ref().unwrap();
        let cheat = self.mode == Mode::Cheat;
        let mut lines = c
            .buffs
            .iter()
            .map(|&r| (self.buff_place(c, r), r))
            .collect::<Vec<_>>();
        lines.sort_by_key(|((g, n, _), _)| (*g, *n));
        let mut counts = [lines.len(), 0, 0, 0];
        for ((g, _, _), _) in &lines {
            counts[*g] += 1;
        }
        let group = c.buff_group;
        let active = lines
            .iter()
            .filter(|((g, _, _), r)| (group == 0 || *g == group) && c.value(r.food) != NONE)
            .count();
        let mut tabs = row()
            .id("buff-groups")
            .gap_1()
            .flex_wrap()
            .role(Role::TabList)
            .aria_label(tr("効果の対象"));
        for (i, name) in GROUPS.into_iter().enumerate() {
            let on = i == group;
            tabs = tabs.child(
                t.button(
                    ("buff-group", i),
                    format!("{name}　{}", counts[i]),
                    if on { t.surface } else { t.fg },
                    cx,
                    move |e, _| {
                        if let Panel::Settings(c) = &mut e.panel {
                            c.buff_group = i;
                        }
                    },
                )
                .role(Role::Tab)
                .aria_selected(on)
                .when(on, |d| d.bg(rgb(t.fg)).border_color(rgb(t.fg))),
            );
        }
        let mut page = col().gap_2().pb_4().child(tabs).child(
            row()
                .gap_2()
                .flex_wrap()
                .child(note(
                    format!(
                        "効果中 {active} 件　・　料理と薬の効果だけがセーブに残ります。ブーストガンなどの効果はゲーム中だけのもので、ここには出ません。"
                    ),
                    t.dim,
                ))
                .child(gap())
                .when(cheat, |d| {
                    d.child(t.button("buff-all-more", "すべて +10 分", t.fg, cx, |e, _| {
                        e.every_buff(Some(STEP))
                    }))
                })
                .child(t.button("buff-all-end", "すべて終了", t.fg, cx, |e, _| {
                    e.every_buff(None)
                })),
        );
        let mut heading = None;
        for &((g, n, pal), line) in &lines {
            if group != 0 && g != group {
                continue;
            }
            let title = match g {
                1 => "プレイヤーと手持ち".to_string(),
                2 => format!("拠点 {n}"),
                _ => "ボックス・その他".to_string(),
            };
            if heading.as_ref() != Some(&title) {
                page = page.child(
                    row()
                        .gap_2()
                        .pt_2()
                        .child(bold(title.clone(), 13., t.fg))
                        .child(div().flex_1().h(px(1.)).bg(rgb(t.line))),
                );
                heading = Some(title);
            }
            let food = &c.fields[line.food];
            let player = food.key.starts_with("player/");
            let who = if player {
                s.world.players[s.player].clone()
            } else {
                food.name
                    .strip_suffix("　食事効果")
                    .unwrap_or(&food.name)
                    .to_owned()
            };
            let id = c.value(line.food).to_owned();
            let on = id != NONE;
            let left = c.value(line.time).parse::<i64>().unwrap_or_default();
            let full = usual(&c.label_of(line.food))
                .unwrap_or(600)
                .max(left)
                .max(1);
            let changed = c.changed(line.food) || c.changed(line.time);
            let picked = c.active == Some(line.food) || c.active == Some(line.time);
            let label = c.label_of(line.food);
            let mut parts = label.split('　');
            let dish = parts.next().unwrap_or_default().to_owned();
            let what = parts.next().unwrap_or_default().to_owned();
            let face = if player {
                row()
                    .size(px(40.))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(t.ring))
                    .bg(rgb(t.avatar))
                    .child(Icon::Account.view(20., t.fg))
            } else if let Some(j) = pal {
                self.icon(s, j, 40.)
            } else {
                div().size(px(40.)).flex_none()
            };
            // The dish's own art, frameless inside the row's card.
            let dish_tile = div()
                .flex_none()
                .size(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .when_some(c.items.get(&id).filter(|_| on), |d, pic| {
                    d.child(
                        img(fitted(pic, 36.))
                            .size(px(36.))
                            .object_fit(ObjectFit::Contain),
                    )
                });
            let ink = if changed { t.blue } else { t.fg };
            let share = if on {
                (left as f32 / full as f32).clamp(0., 1.)
            } else {
                0.
            };
            let more_ok = matches!(c.fields[line.time].control,
                Control::Number { max, .. } if left + STEP <= max)
                && on;
            page = page.child(
                row()
                    .gap_2()
                    .pr_2()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(if picked { t.fg } else { t.line }))
                    .bg(rgb(t.surface))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .child(
                        act(("buff-row", line.food), cx, move |e, _| {
                            e.pick_field(line.food)
                        })
                        // What the dish does shows on hover, as a skill's
                        // effect does; the row keeps the dish and time.
                        .when(on && !what.is_empty(), |d| d.hint(t, what.clone()))
                        .aria_label(tr(if on {
                            format!("{who}　{dish}　{what}　残り {}", clock(left))
                        } else {
                            format!("{who}　効果なし")
                        }))
                        .aria_selected(picked)
                        .gap_3()
                        .px_3()
                        .py_2()
                        .flex_1()
                        .min_w_0()
                        .rounded(px(10.))
                        .child(face)
                        .child(
                            col()
                                .w(px(190.))
                                .flex_none()
                                .min_w_0()
                                .child(bold(who.clone(), 13., t.fg).truncate()),
                        )
                        .child(dish_tile)
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            bold(
                                                if on { dish } else { "効果なし".into() },
                                                13.,
                                                if on { ink } else { t.dim },
                                            )
                                            .truncate(),
                                        )
                                        .child(gap())
                                        .when(on, |d| d.child(mono(clock(left), 12., ink))),
                                )
                                .when(on, |d| {
                                    d.child(
                                        div().h(px(5.)).rounded_full().bg(rgb(t.line)).child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .bg(rgb(ink))
                                                .w(relative(share)),
                                        ),
                                    )
                                }),
                        ),
                    )
                    .child(
                        row()
                            .gap_1()
                            .flex_none()
                            .child(t.tool(
                                ("buff-pick", line.food),
                                Icon::List,
                                format!("{who}の料理を選ぶ"),
                                t.fg,
                                cx,
                                move |e, _| e.setting_choice(line.food),
                            ))
                            .child(t.tool(
                                ("buff-more", line.food),
                                Icon::Plus,
                                format!("{who}の効果を 10 分延ばす"),
                                if more_ok { t.fg } else { t.disabled },
                                cx,
                                move |e, _| e.lengthen_buff(line, STEP),
                            ))
                            .child(t.tool(
                                ("buff-end", line.food),
                                Icon::Close,
                                format!("{who}の効果を終了"),
                                if on { t.fg } else { t.disabled },
                                cx,
                                move |e, _| e.end_buff(line),
                            )),
                    ),
            );
        }
        col()
            .id("buff-page")
            .flex_1()
            .min_h_0()
            .scroll_y("buff-page")
            .child(page)
    }
}
