//! The guild lab as the game's research menu draws it: a tab for each kind
//! of work, a row for each research level, and chains of topics joined by
//! lines to the topic each requires. Edits are only staged here.
use super::*;
use pal_edit::save::atlas::lab::{Research, UNLOCK_ART};
use std::collections::HashSet;

pub(super) const TAB: &str = "研究";
const ACTIVE: &str = "exploration/level/lab/active";
/// The level column, the lanes' gap, a topic's box and the gaps between
/// topics of one level and between levels. The lines are drawn from the
/// same figures.
const LABEL_W: f32 = 48.;
const LANE_GAP: f32 = 12.;
const NODE_H: f32 = 56.;
const STACK_GAP: f32 = 8.;
const BAND_GAP: f32 = 20.;
const LINE: f32 = 2.;

/// A topic's place in its tab's tree.
struct Place {
    /// Index into the atlas's research list.
    topic: usize,
    field: usize,
    lane: usize,
    band: usize,
    slot: usize,
}

/// A tab's tree: where each topic sits and how many topics deep each level
/// is.
struct Tree {
    places: Vec<Place>,
    lanes: usize,
    depth: Vec<usize>,
}

impl Tree {
    fn band_top(&self, band: usize) -> f32 {
        BAND_GAP
            + self.depth[..band]
                .iter()
                .map(|&n| band_height(n) + BAND_GAP)
                .sum::<f32>()
    }
    fn top(&self, p: &Place) -> f32 {
        self.band_top(p.band) + p.slot as f32 * (NODE_H + STACK_GAP)
    }
    fn height(&self) -> f32 {
        self.band_top(self.depth.len())
    }
}

fn band_height(n: usize) -> f32 {
    let n = n.max(1) as f32;
    n * NODE_H + (n - 1.) * STACK_GAP
}

/// The number a topic's ID carries after its work's name (`Mining4_2`
/// is 4): topics of one number form one chain of the tree.
fn chain(key: &str) -> u32 {
    key.rsplit('/')
        .next()
        .unwrap_or("")
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .split('_')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

impl Console {
    pub(crate) fn lab_on(&self) -> bool {
        !self.picking
            && !self.view.list
            && self.tabs[self.tab].0 == TAB
            && !self.view.art.data.research.is_empty()
    }
    /// The lab's topics this save holds, with their setting.
    fn lab_topics(&self) -> Vec<(usize, usize)> {
        self.view
            .art
            .data
            .research
            .iter()
            .enumerate()
            .filter_map(|(r, t)| Some((r, *self.view.keys.get(&t.key)?)))
            .collect()
    }
    pub(super) fn lab_count(&self, matching: &[usize]) -> usize {
        self.lab_topics()
            .iter()
            .filter(|(_, i)| matching.contains(i))
            .count()
    }
    fn progress(&self, i: usize) -> i64 {
        self.value(i).parse().unwrap_or(0)
    }
    /// The research the game is running, which locks the lab's progress.
    fn lab_running(&self) -> Option<String> {
        let &i = self.view.keys.get(ACTIVE)?;
        let v = self.value(i);
        (v != "なし" && !v.is_empty()).then(|| v.to_owned())
    }
    fn topic_of(&self, i: usize) -> Option<&Research> {
        let key = &self.fields[i].key;
        self.view.art.data.research.iter().find(|r| &r.key == key)
    }
    /// Whether a topic's required topic is done, counting staged edits.
    fn lab_open(&self, r: &Research) -> bool {
        r.previous
            .as_ref()
            .and_then(|p| self.view.keys.get(p))
            .is_none_or(|&j| self.progress(j) >= 100)
    }
    /// The topics of one work, placed: a topic continues the lane of the
    /// one it requires when it carries that topic's number (a topic that
    /// opens technology carries the number of the chain it sits in);
    /// others start lanes of their own, ordered by number.
    fn lab_tree(&self, work: usize) -> Tree {
        let research = &self.view.art.data.research;
        let topics: Vec<(usize, usize)> = self
            .lab_topics()
            .into_iter()
            .filter(|(r, _)| research[*r].work == work)
            .collect();
        let at: HashMap<&str, usize> = topics
            .iter()
            .enumerate()
            .map(|(n, (r, _))| (research[*r].key.as_str(), n))
            .collect();
        let parent: Vec<Option<usize>> = topics
            .iter()
            .map(|(r, _)| {
                research[*r]
                    .previous
                    .as_deref()
                    .and_then(|p| at.get(p).copied())
            })
            .collect();
        let mut children = vec![vec![]; topics.len()];
        for (n, p) in parent.iter().enumerate() {
            if let Some(p) = p {
                children[*p].push(n);
            }
        }
        let mut number = vec![0; topics.len()];
        let mut lane = vec![usize::MAX; topics.len()];
        let mut lanes: Vec<u32> = vec![];
        let mut order = vec![];
        let mut stack: Vec<(usize, usize)> = vec![];
        for root in (0..topics.len()).filter(|&n| parent[n].is_none()).rev() {
            number[root] = chain(&research[topics[root].0].key);
            stack.push((root, usize::MAX));
        }
        while let Some((n, l)) = stack.pop() {
            if lane[n] != usize::MAX {
                continue;
            }
            let l = if l == usize::MAX {
                lanes.push(number[n]);
                lanes.len() - 1
            } else {
                l
            };
            lane[n] = l;
            order.push(n);
            let mut next = None;
            for &k in &children[n] {
                let r = &research[topics[k].0];
                number[k] = if r.opens { number[n] } else { chain(&r.key) };
                if next.is_none() && number[k] == number[n] {
                    next = Some(k);
                }
            }
            // The lane's own continuation is taken next; the others wait.
            for &k in children[n].iter().rev() {
                if Some(k) != next {
                    stack.push((k, usize::MAX));
                }
            }
            if let Some(k) = next {
                stack.push((k, l));
            }
        }
        let mut rank: Vec<usize> = (0..lanes.len()).collect();
        rank.sort_by_key(|&l| (lanes[l], l));
        let mut column = vec![0; lanes.len()];
        for (c, &l) in rank.iter().enumerate() {
            column[l] = c;
        }
        let bands = topics
            .iter()
            .map(|(r, _)| research[*r].level as usize)
            .max()
            .unwrap_or(1);
        let mut filled: HashMap<(usize, usize), usize> = HashMap::new();
        let mut places = vec![];
        for n in order {
            let (r, i) = topics[n];
            let band = research[r].level as usize - 1;
            let l = column[lane[n]];
            let slot = filled.entry((band, l)).or_default();
            places.push(Place {
                topic: r,
                field: i,
                lane: l,
                band,
                slot: *slot,
            });
            *slot += 1;
        }
        let mut depth = vec![1; bands];
        for (&(b, _), &n) in &filled {
            depth[b] = depth[b].max(n);
        }
        Tree {
            places,
            lanes: lanes.len().max(1),
            depth,
        }
    }
    /// The work of the selected topic, else the first.
    fn lab_work(&self, works: &[usize]) -> usize {
        self.active
            .and_then(|i| self.topic_of(i))
            .map(|r| r.work)
            .filter(|w| works.contains(w))
            .or(works.first().copied())
            .unwrap_or(0)
    }
}

/// Stages every listed topic as finished.
fn finish(e: &mut Editor, fields: &[usize]) {
    let Panel::Settings(c) = &mut e.panel else {
        return;
    };
    let mut n = 0;
    for &i in fields {
        let f = &c.fields[i];
        if !matches!(f.control, Control::Number { .. }) || c.value(i) == "100" {
            continue;
        }
        if f.value == "100" {
            c.changes.remove(&f.key);
        } else {
            c.changes.insert(f.key.clone(), "100".into());
        }
        n += 1;
    }
    c.refresh();
    e.warning = false;
    e.notice = format!("{n} 件を変更予定に追加しました。変更予定から内容を確認できます");
}

impl Editor {
    /// A topic's picture on the game's dark research plate: its effect,
    /// the technology it opens, or the work it speeds up.
    fn topic_art(&self, c: &Console, r: &Research, size: f32, lit: bool) -> Div {
        let inner = size * 0.72;
        let art = r
            .art
            .and_then(|p| self.game_ui(p))
            .or_else(|| r.unlocks.iter().find_map(|k| c.view.art.icon(k).cloned()))
            .or_else(|| r.opens.then(|| self.game_ui(UNLOCK_ART)).flatten());
        let pic = match art {
            Some(p) => div().size(px(inner)).child(
                gpui::img(fitted(&p, inner))
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            None => self
                .pal_glyph(PalIcon::Work(r.work), inner)
                .unwrap_or_else(|| div().size(px(inner))),
        };
        row()
            .flex_none()
            .justify_center()
            .size(px(size))
            .rounded_full()
            .border_1()
            .border_color(rgb(if lit { 0x6f8aa0 } else { 0x3a4652 }))
            .bg(rgb(0x1e2730))
            .child(pic.opacity(if lit { 1. } else { 0.45 }))
    }

    pub(super) fn research_tree(
        &self,
        c: &Console,
        matching: &[usize],
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.colors;
        let research = &c.view.art.data.research;
        let topics = c.lab_topics();
        let mut works: Vec<usize> = vec![];
        for (r, _) in &topics {
            if !works.contains(&research[*r].work) {
                works.push(research[*r].work);
            }
        }
        if works.is_empty() {
            return col().gap_2().child(note(
                "研究の記録がありません。ギルドの研究所で研究を始めると表示されます。",
                t.dim,
            ));
        }
        let work = c.lab_work(&works);
        let running = c.lab_running();
        let done_of = |w: Option<usize>| {
            let list: Vec<usize> = topics
                .iter()
                .filter(|(r, _)| w.is_none_or(|w| research[*r].work == w))
                .map(|(_, i)| *i)
                .collect();
            let done = list.iter().filter(|&&i| c.progress(i) >= 100).count();
            (done, list)
        };
        // Tabs: the kinds of work, with how far each is researched.
        let mut tabs = row()
            .id("lab-works")
            .flex_none()
            .gap_1()
            .flex_wrap()
            .role(Role::TabList)
            .aria_label(tr("研究の分野"));
        for &w in &works {
            let on = w == work;
            let (done, list) = done_of(Some(w));
            let first = topics
                .iter()
                .find(|(r, _)| research[*r].work == w)
                .map(|(_, i)| *i);
            let name = pal_edit::gate::WORK_LABELS.get(w).copied().unwrap_or("");
            tabs = tabs.child(
                act(("lab-work", w), cx, move |e, _| {
                    if let Some(i) = first {
                        e.select_field(i);
                    }
                })
                .role(Role::Tab)
                .aria_selected(on)
                .aria_label(tr(format!("{name}　{done} / {}", list.len())))
                .h(px(32.))
                .px_2()
                .gap_1()
                .border_1()
                .border_color(rgb(if on { t.fg } else { t.line }))
                .bg(rgb(if on { t.soft } else { t.surface }))
                .hover(move |d| d.bg(rgb(t.hover)))
                .when_some(self.pal_glyph(PalIcon::Work(w), 18.), |d, g| d.child(g))
                .child(txt(name, 12., t.fg))
                .child(mono(
                    format!("{done}/{}", list.len()),
                    10.,
                    if done == list.len() { t.success } else { t.dim },
                )),
            );
        }
        let (done, list) = done_of(Some(work));
        let (all_done, all) = done_of(None);
        let mut tools = row()
            .flex_none()
            .gap_2()
            .child(mono(format!("{done} / {}", list.len()), 12., t.fg))
            .child(txt(format!("全体 {all_done} / {}", all.len()), 12., t.dim))
            .child(gap());
        if let Some(title) = &running {
            tools = tools.child(row().gap_1().child(symbol(WARN, 13., t.down)).child(txt(
                format!("研究中：{title}"),
                12.,
                t.down,
            )));
        } else {
            if done < list.len() {
                let list = list.clone();
                tools = tools.child(t.button(
                    "lab-finish-work",
                    "この分野をすべて完了",
                    t.fg,
                    cx,
                    move |e, _| finish(e, &list),
                ));
            }
            if all_done < all.len() {
                tools = tools.child(t.button(
                    "lab-finish-all",
                    "すべての研究を完了",
                    t.fg,
                    cx,
                    move |e, _| finish(e, &all),
                ));
            }
        }
        // The tree: lines behind, then a row for each research level.
        let tree = c.lab_tree(work);
        let mut edges = vec![];
        for p in &tree.places {
            let r = &research[p.topic];
            let Some(from) = r
                .previous
                .as_ref()
                .and_then(|k| tree.places.iter().find(|q| &research[q.topic].key == k))
            else {
                continue;
            };
            let top = tree.top(from);
            edges.push((
                from.lane,
                top,
                top + NODE_H,
                p.lane,
                tree.top(p),
                tree.band_top(p.band) - BAND_GAP / 2.,
                c.progress(from.field) >= 100,
            ));
        }
        let lanes = tree.lanes;
        let (lit, dull) = (t.success, t.border_hover);
        let lines = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let w = f32::from(b.size.width);
                let lane_w = ((w - LABEL_W - LANE_GAP * lanes as f32) / lanes as f32).max(1.);
                let x =
                    |l: usize| LABEL_W + LANE_GAP + l as f32 * (lane_w + LANE_GAP) + lane_w / 2.;
                let o = b.origin;
                let mut bar = |x0: f32, y0: f32, x1: f32, y1: f32, color: u32| {
                    let (x0, x1) = (x0.min(x1) - LINE / 2., x0.max(x1) + LINE / 2.);
                    let (y0, y1) = (y0.min(y1) - LINE / 2., y0.max(y1) + LINE / 2.);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(o.x + px(x0), o.y + px(y0)),
                            size(px(x1 - x0), px(y1 - y0)),
                        ),
                        rgb(color),
                    ));
                };
                for &(a, top, bottom, z, to, run, done) in &edges {
                    let color = if done { lit } else { dull };
                    let (xa, xz) = (x(a), x(z));
                    if a == z {
                        bar(xa, bottom, xa, to, color);
                    } else {
                        if bottom <= run {
                            bar(xa, bottom, xa, run, color);
                        } else {
                            bar(xa, run, xa, top, color);
                        }
                        bar(xa, run, xz, run, color);
                        bar(xz, run, xz, to, color);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let filtered = matching.len() != c.tabs[c.tab].1.len();
        let mut grid = col()
            .relative()
            .flex_none()
            .pt(px(BAND_GAP))
            .pb(px(BAND_GAP))
            .gap(px(BAND_GAP))
            .child(lines);
        for (band, &n) in tree.depth.iter().enumerate() {
            let h = band_height(n);
            let mut line = row().items_start().gap(px(LANE_GAP)).h(px(h)).child(
                col()
                    .w(px(LABEL_W))
                    .h(px(h))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .gap_0p5()
                    .border_r_1()
                    .border_color(rgb(t.line))
                    .when_some(self.pal_glyph(PalIcon::Work(work), 16.), |d, g| d.child(g))
                    .child(mono(format!("Lv {}", band + 1), 11., t.dim)),
            );
            for lane in 0..lanes {
                let mut cell = col().flex_1().min_w_0().h(px(h)).gap(px(STACK_GAP));
                let mut here: Vec<&Place> = tree
                    .places
                    .iter()
                    .filter(|p| p.band == band && p.lane == lane)
                    .collect();
                here.sort_by_key(|p| p.slot);
                for p in here {
                    let i = p.field;
                    let r = &research[p.topic];
                    let pct = c.progress(i);
                    let done = pct >= 100;
                    let open = c.lab_open(r);
                    let on = c.active == Some(i);
                    let name = c.fields[i].name.trim_end_matches("（%）").to_owned();
                    let title = pal_edit::i18n::text(&name);
                    let stem = title
                        .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '０'..='９'));
                    let stage = &title[stem.len()..];
                    let (mark, state, ink) = if done {
                        (CHECK, "完了", t.success)
                    } else if !open {
                        (LOCK, "前提が未完了", t.dim)
                    } else if pct > 0 {
                        (NEXT, "研究途中", t.blue)
                    } else {
                        (NEXT, "研究できる", t.fg)
                    };
                    let hidden = filtered && !matching.contains(&i);
                    cell = cell.child(
                        act(("lab", i), cx, move |e, _| e.select_field(i))
                            .aria_label(tr(format!("{name}　{state}　{pct}%　{}", r.effect)))
                            .aria_selected(on)
                            .relative()
                            .w_full()
                            .h(px(NODE_H))
                            .justify_start()
                            .gap_2()
                            .px_2()
                            .border_1()
                            .border_color(rgb(if on {
                                t.fg
                            } else if done {
                                t.success
                            } else {
                                t.line
                            }))
                            .bg(rgb(if on { t.soft } else { t.surface }))
                            .hover(move |d| d.bg(rgb(t.hover)).border_color(rgb(t.border_hover)))
                            .when(hidden, |d| d.opacity(0.35))
                            .child(self.topic_art(c, r, 38., done || open))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        row()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                txt(
                                                    stem.trim_end().to_owned(),
                                                    12.,
                                                    if open || done { t.fg } else { t.dim },
                                                )
                                                .min_w_0()
                                                .truncate(),
                                            )
                                            .when(!stage.is_empty(), |d| {
                                                d.child(
                                                    mono(stage.to_owned(), 12., t.fg).flex_none(),
                                                )
                                            }),
                                    )
                                    .child(
                                        row()
                                            .gap_1()
                                            .child(symbol(mark, 11., ink))
                                            .child(mono(
                                                format!("Lv.{}　{pct}%", r.level),
                                                10.,
                                                ink,
                                            ))
                                            .when(r.essential, |d| {
                                                d.child(Icon::Star.view(10., t.gold))
                                            }),
                                    ),
                            )
                            .when(pct > 0 && !done, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .bottom_0()
                                        .h(px(3.))
                                        .w(relative(pct as f32 / 100.))
                                        .bg(rgb(t.blue)),
                                )
                            })
                            .when(c.fields[i].value != c.value(i), |d| {
                                d.child(dot(t.blue).absolute().right_1().top_1())
                            }),
                    );
                }
                line = line.child(cell);
            }
            grid = grid.child(line);
        }
        let body = col()
            .id(("lab-tree", work))
            .scroll_y(work)
            .flex_1()
            .min_h_0()
            .child(grid.min_h(px(tree.height())));
        col()
            .gap_2()
            .min_h_0()
            .flex_1()
            .child(tabs)
            .child(tools)
            .child(body)
    }

    /// The selected topic's links: what it requires, what follows it and
    /// what it opens, and a way to finish it with what it requires.
    pub(super) fn research_detail(&self, c: &Console, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.colors;
        let mut out = col().gap_2().flex_none();
        let Some(r) = c.topic_of(i) else {
            return out;
        };
        if !r.effect.is_empty() {
            out = out.child(
                row()
                    .gap_2()
                    .child(self.topic_art(c, r, 30., true))
                    .child(txt(r.effect.clone(), 13., t.fg).flex_1().min_w_0()),
            );
        }
        let mut chain = vec![i];
        let mut seen = HashSet::from([i]);
        let mut at = r;
        while let Some(&j) = at.previous.as_ref().and_then(|p| c.view.keys.get(p)) {
            if !seen.insert(j) {
                break;
            }
            chain.push(j);
            match c.topic_of(j) {
                Some(next) => at = next,
                None => break,
            }
        }
        if let Some(&prev) = chain.get(1) {
            out = out
                .child(txt("前提の研究", 12., t.dim))
                .child(self.item_link(c, prev, cx));
        }
        let next: Vec<usize> = c
            .view
            .art
            .data
            .research
            .iter()
            .filter(|n| n.previous.as_ref() == Some(&r.key))
            .filter_map(|n| c.view.keys.get(&n.key).copied())
            .collect();
        if !next.is_empty() {
            out = out.child(txt("この研究から解放", 12., t.dim));
        }
        for j in next {
            out = out.child(self.item_link(c, j, cx));
        }
        let techs: Vec<usize> = r
            .unlocks
            .iter()
            .filter_map(|k| c.view.keys.get(k).copied())
            .collect();
        if !techs.is_empty() {
            out = out.child(txt("解放するテクノロジー", 12., t.dim));
        }
        for j in techs {
            out = out.child(self.item_link(c, j, cx));
        }
        let todo: Vec<usize> = chain
            .iter()
            .copied()
            .filter(|&j| c.progress(j) < 100)
            .collect();
        if c.lab_running().is_none() && todo.len() > 1 {
            out = out.child(t.button(
                ("lab-finish-chain", i),
                format!("前提の研究も含めて {} 件を完了する", todo.len()),
                t.fg,
                cx,
                move |e, _| finish(e, &todo),
            ));
        }
        out
    }
}
