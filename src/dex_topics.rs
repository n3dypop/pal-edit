//! The guide's "how the game works" pages: rules read from the game's
//! tables, settings blueprint and executable (see [`super::facts`] for the
//! version each was read from), laid out one topic a page.
use super::{
    Cat, Ctx, Cue, ELEMENTS, Entry, Icon, Line, Point, Section, Tile, Visual, field, fmt_num, line,
    low, num, point, reference, section, sources, text, tile, tile_line,
};
use crate::assets::GameSettings;
use std::collections::{BTreeMap, HashMap};

/// A setting the blueprint may leave unset, with the executable's default.
fn val(s: &GameSettings, field: &str, default: f64) -> f64 {
    s.get(field).unwrap_or(default)
}

/// A list setting's numbers in order, or `default` when it is unset.
fn weights(s: &GameSettings, field: &str, default: &[f64]) -> Vec<f64> {
    let l = s.list(field);
    if l.is_empty() {
        default.to_vec()
    } else {
        l.iter().map(|e| e.1).collect()
    }
}

fn pct(p: f64) -> String {
    super::percent(p * 100.)
}

fn entry(id: &str, name: &str, subtitle: &str, icon: Icon, sections: Vec<Section>) -> Entry {
    let mut search = format!("{name} {id} {subtitle}");
    for s in &sections {
        search.push(' ');
        search.push_str(&s.title);
        for line in &s.lines {
            search.push(' ');
            search.push_str(&line.label);
            search.push(' ');
            search.push_str(&line.value);
        }
    }
    Entry {
        id: id.to_owned(),
        name: name.to_owned(),
        subtitle: subtitle.to_owned(),
        icon,
        search: low(&search),
        sections,
        partner_ranks: vec![],
    }
}

/// A name for a character row: a Pal's name, else the human's own name
/// from the human table.
fn who(cx: &Ctx, id: &str) -> String {
    cx.pal_label(id)
}

/// "DefeatGrassBoss" and the like as a sentence.
fn condition(cx: &Ctx, c: &str) -> String {
    let Some(rest) = c.strip_prefix("Defeat") else {
        return c.to_owned();
    };
    let (boss, hard) = match rest.strip_suffix("Hard") {
        Some(b) => (b, "（ハード）"),
        None => (rest, ""),
    };
    crate::i18n::format(
        "{0}{1}を倒す",
        &[&super::tower_boss(&cx.x, boss), &crate::i18n::text(hard)],
    )
}

// Translate fields while their boundaries are still known. Otherwise
// an adjacent value (e.g. a percentage) becomes part of the lookup key.
fn point_text(p: &Point) -> String {
    if !crate::i18n::active() {
        return format!("{}{}", p.lead, p.strong);
    }
    [&p.lead, &p.strong]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| crate::i18n::text(s))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A line of points: its text for speech and search, the points drawn.
fn points(label: &str, list: Vec<Point>) -> Line {
    let said = list
        .iter()
        .map(point_text)
        .collect::<Vec<_>>()
        .join(if crate::i18n::active() { " · " } else { "。" });
    line(label, said).with(Visual::Points(list))
}

/// A line of effect chips, spoken as one list.
fn effects(label: &str, list: Vec<Point>) -> Line {
    let said = list.iter().map(point_text).collect::<Vec<_>>().join("・");
    line(label, said).with(Visual::Effects(list))
}

/// A calculation as chips joined by its operators, spoken as one.
fn formula(label: &str, terms: Vec<(&'static str, Point)>) -> Line {
    let said = terms
        .iter()
        .map(|(op, p)| format!("{op} {}", point_text(p)))
        .collect::<Vec<_>>()
        .join(" ");
    line(label, said.trim().to_owned()).with(Visual::Formula(terms))
}

/// Entries with what they do as chips.
fn card(label: &str, tiles: Vec<Tile>, list: Vec<Point>) -> Line {
    let said = list.iter().map(point_text).collect::<Vec<_>>().join("・");
    line(label, said).with(Visual::Card {
        tiles,
        points: list,
    })
}

/// A draw's shares from its weights, the first part named `from`.
fn split(label: &str, l: &[f64], from: usize, things: bool) -> Line {
    let sum: f64 = l.iter().sum::<f64>().max(1e-9);
    let parts: Vec<(String, f64)> = l
        .iter()
        .enumerate()
        .map(|(i, w)| {
            // Whole templates, so each language counts in its own way.
            let name = if things {
                format!("{} 個", i + from)
            } else {
                format!("{} つ", i + from)
            };
            (name, w / sum)
        })
        .collect();
    let said = parts
        .iter()
        .map(|(name, p)| format!("{} {}", crate::i18n::text(name), pct(*p)))
        .collect::<Vec<_>>()
        .join("・");
    line(label, said).with(Visual::Split(parts))
}

/// Elements by the game's names, as marks: `ids` such as "Fire".
fn element_line(cx: &Ctx, label: &str, ids: &[&str], said: &str) -> Line {
    let marks: Vec<(u8, String)> = ids
        .iter()
        .filter_map(|e| Some((super::element_index(e)?, cx.x.element(e))))
        .collect();
    let names = marks
        .iter()
        .map(|(_, n)| n.as_str())
        .collect::<Vec<_>>()
        .join("・");
    line(label, format!("{names}　{said}")).with(Visual::Elements(marks))
}

fn pal_tile(cx: &Ctx, id: &str, badge: Option<String>, rate: Option<f64>) -> Tile {
    let mut t = tile(Cat::Pal, id, cx.pal_label(id), badge);
    t.rate = rate;
    t
}

/// Lines for Pal pages: lowercase Pal ID to (section title, line).
pub(super) type PalLines = HashMap<String, Vec<(&'static str, Line)>>;

pub(super) fn topics(cx: &Ctx, s: &GameSettings) -> (Vec<Entry>, PalLines) {
    let (fishing, fish) = fishing(cx);
    let mut by_pal: PalLines = HashMap::new();
    for (k, v) in fish {
        by_pal
            .entry(k)
            .or_default()
            .extend(v.into_iter().map(|l| ("釣り", l)));
    }
    for (k, l) in egg_lines(cx, s) {
        by_pal.entry(k).or_default().push(("基本情報", l));
    }
    let out = vec![
        capture(cx, s),
        inherit(cx, s),
        hatch(cx, s),
        fishing,
        dungeons(cx),
        base(cx, s),
        expedition(cx),
        raid(cx, s),
        notes(cx),
        upgrade(cx),
        research(cx),
        bosses(cx, s),
        elements(cx, s),
        surgery(cx, s),
        treasure(),
        recruit(cx, s),
        arena(cx, s),
    ];
    (out, by_pal)
}

/// The true chance a throw catches, from the game's base rate `P`, and the
/// figure the reticle shows. `d` is the level margin, `hp` the share left.
pub fn capture_chance(d: f64, hp: f64) -> (f64, f64) {
    let n = if d >= 50. {
        1.
    } else if d <= -50. {
        0.
    } else {
        (d + 50.) / 99.
    };
    let a = 1.3f64.powf(-hp) * n;
    let p = if a >= 0.5 {
        1. - (2. - 2. * a).powi(9) / 2.
    } else {
        256. * a.powi(9)
    };
    adjusted_chance(p, &[], 1., 1.)
}

// CalcCaptureRate applies the summed status and trap bonus to P before
// species and world multipliers. Only the combined result is clamped.
fn adjusted_chance(p: f64, bonuses: &[f32], species: f64, world: f64) -> (f64, f64) {
    let factor = bonuses.iter().copied().sum::<f32>() + 1.;
    let p = (p * f64::from(factor) * species * world).clamp(0., 1.);
    (p.powf(1. / 3.), p.powf(1.25 / 3.))
}

fn capture(cx: &Ctx, s: &GameSettings) -> Entry {
    let per_point = val(s, "AddCaptureLevelPerStatusPoint", 0.5);
    let rare = val(s, "RarePal_CaptureLevelDecrease", 5.);
    let critical = val(s, "CriticalCaptureBonus", 2.);
    let rule = vec![
        formula(
            "捕獲レベルの差",
            vec![
                ("", point(Cue::Aim, "スフィアの", "捕獲レベル")),
                (
                    "＋",
                    point(
                        Cue::Iv,
                        "捕獲率のポイント",
                        format!("×{}", fmt_num(per_point)),
                    ),
                ),
                (
                    "＋",
                    point(Cue::Passive, "パッシブや背後からの補正", "なければ 1"),
                ),
                (
                    "－",
                    point(
                        Cue::Level,
                        "相手のレベル",
                        format!("ラッキー個体は −{}", fmt_num(rare)),
                    ),
                ),
                ("＝", point(Cue::Level, "", "レベル差 d")),
            ],
        ),
        points(
            "基本の値 A",
            vec![
                point(Cue::Level, "d が 50 以上なら", "1"),
                point(Cue::Level, "d が −50 以下なら", "0"),
                point(Cue::Level, "その間は", "(d ＋ 50) ÷ 99"),
                point(Cue::Hp, "これに掛ける", "1.3 の「－残り HP の割合」乗"),
            ],
        ),
        points(
            "基本の確率 P",
            vec![
                point(Cue::Info, "A が 0.5 以上なら", "1 － (2 － 2A) の 9 乗 ÷ 2"),
                point(Cue::Info, "A が 0.5 未満なら", "256 × A の 9 乗"),
                point(
                    Cue::Boost,
                    "補正を反映",
                    "状態異常・種族・ワールド設定の補正",
                ),
            ],
        ),
        points(
            "揺れの判定",
            vec![
                point(
                    Cue::Random,
                    "3 回の揺れは",
                    "P の 0.444 乗・0.333 乗・0.222 乗で判定",
                ),
                point(Cue::Check, "成功するかは", "P の 1/3 乗で決まる"),
                point(Cue::Info, "揺れの回数は", "どこで失敗して見せるかだけ"),
            ],
        ),
        points(
            "照準の数字",
            vec![
                point(Cue::Shown, "照準に出るのは", "P の 0.417 乗"),
                point(
                    Cue::Warn,
                    "本当の成功率（P の 1/3 乗）より",
                    "低く表示される",
                ),
            ],
        ),
        points(
            "クリティカル",
            vec![
                point(
                    Cue::Boost,
                    "スフィアが弱点の部位に当たると",
                    format!("捕獲レベル +{}", fmt_num(critical)),
                )
                .up(),
                point(Cue::Random, "確率では", "起きない"),
            ],
        ),
        points(
            "HP が少ないとき",
            vec![
                point(
                    Cue::Hp,
                    format!(
                        "HP が {} 以下か、確率が高いと",
                        pct(val(s, "IgnoreFirstCaptureFailedHPRate", 0.5))
                    ),
                    "最初の揺れを飛ばす",
                ),
                point(Cue::Info, "結果は", "変わらない"),
            ],
        ),
    ];
    let mut spheres = vec![];
    for (k, lv) in s.list("CaptureSphereLevelMap") {
        let id = if k == "Normal" {
            "PalSphere".to_owned()
        } else {
            format!("PalSphere_{k}")
        };
        if cx.x.item(&id).is_none() {
            continue;
        }
        let name = cx.item_name(&id);
        spheres.push(tile_line(
            name.clone(),
            format!("捕獲レベル {}", fmt_num(*lv)),
            tile(Cat::Item, &id, name, Some(format!("Lv.{}", fmt_num(*lv)))),
        ));
    }
    let mut table = vec![];
    for d in [-30., -20., -10., -5., 0., 5., 10., 15., 20., 30., 40.] {
        let full = capture_chance(d, 1.);
        let half = capture_chance(d, 0.5);
        let low_hp = capture_chance(d, 0.05);
        table.push(
            line(
                format!("レベル差 {}{}", if d > 0. { "＋" } else { "" }, fmt_num(d)),
                format!(
                    "HP 満タン {}・半分 {}・わずか {}（照準の表示 {}・{}・{}）",
                    pct(full.0),
                    pct(half.0),
                    pct(low_hp.0),
                    pct(full.1),
                    pct(half.1),
                    pct(low_hp.1)
                ),
            )
            .with(Visual::Gauges(vec![
                ("HP 満タン".into(), full.0, Some(full.1)),
                ("HP 半分".into(), half.0, Some(half.1)),
                ("HP わずか".into(), low_hp.0, Some(low_hp.1)),
            ])),
        );
    }
    table.push(points(
        "",
        vec![
            point(Cue::Shown, "青い目盛りは", "照準に出る確率"),
            point(
                Cue::Info,
                "状態異常・種族の補正・ワールド設定は",
                "含まない",
            ),
            point(
                Cue::Boost,
                "これらは P に掛かるので",
                "成功率には 1/3 乗で効く",
            ),
        ],
    ));
    let mut status = vec![];
    let mut example = BTreeMap::new();
    for (k, v) in s.list("CaptureRateAddByStatusMap") {
        if k.ends_with("_MAX") {
            continue;
        }
        let name = super::status_name(k);
        if k == "Poison" || k == "Sleep" {
            example.insert(k.as_str(), *v as f32);
        }
        status.push(point(Cue::Boost, name, format!("+{}", fmt_num(*v))).up());
    }
    if let Some(bonus) = s.get("CaptureRateAdd_ByLegHold") {
        status.push(
            point(
                Cue::Boost,
                cx.build_name("Trap_LegHold"),
                format!("+{}", fmt_num(bonus)),
            )
            .up(),
        );
    }
    let mut status = if status.is_empty() {
        vec![]
    } else {
        vec![effects("P × (1 + Σ)", status)]
    };
    if let (Some(poison), Some(sleep)) = (example.get("Poison"), example.get("Sleep")) {
        let (chance, shown) = adjusted_chance(0.5, &[*poison, *sleep], 1., 1.);
        status.push(line(
            format!(
                "{} + {}",
                crate::i18n::text("毒"),
                crate::i18n::text("睡眠")
            ),
            format!(
                "P = 0.5 × (1 + {} + {})   →   {}   ({} {})",
                fmt_num(f64::from(*poison)),
                fmt_num(f64::from(*sleep)),
                super::percent(chance * 100.),
                crate::i18n::text("照準に出る確率"),
                super::percent(shown * 100.)
            ),
        ));
    }
    let sections = [
        section("捕獲の計算", rule),
        section("スフィアの捕獲レベル", spheres),
        section("成功する確率の目安", table),
        section("状態異常の補正", status),
    ];
    entry(
        "capture",
        "捕獲の確率",
        "スフィアのレベル・HP・揺れ・クリティカル",
        Icon::Item("PalSphere".into()),
        sections.into_iter().flatten().collect(),
    )
}

/// What a child takes from its parents, and what each cake changes.
fn inherit(cx: &Ctx, s: &GameSettings) -> Entry {
    let talent = weights(s, "Combi_TalentInheritNum", &[3., 2., 1.]);
    let tsum: f64 = talent.iter().sum::<f64>().max(1e-9);
    let p: Vec<f64> = talent.iter().map(|w| w / tsum).collect();
    let get = |i: usize| p.get(i).copied().unwrap_or(0.);
    // One stat (each a third); HP and one or both others; all three.
    let hp = get(0) / 3. + get(1) + get(2);
    let other = get(0) / 3. + get(1) * 2. / 3. + get(2);
    let all = get(1) / 3. + get(2);
    let bar = |label: &str, v: f64| {
        line(label, pct(v)).with(Visual::Bar {
            value: (v * 1000.).round() / 10.,
            max: 100.,
        })
    };
    let ivs = vec![
        split("受け継ぐ数", &talent, 1, false),
        bar("HP が親から来る", hp),
        bar("攻撃が親から来る", other),
        bar("防御が親から来る", other),
        bar("3 つとも親から来る", all),
        points(
            "決まり",
            vec![
                point(Cue::Parents, "能力ごとに", "父か母を半々で選ぶ"),
                point(Cue::Random, "受け継がない能力は", "0〜100 の乱数"),
                point(
                    Cue::Hp,
                    "2 つの抽選では",
                    "HP を必ず含み、1/3 の確率で 3 つとも受け継ぐ",
                ),
            ],
        ),
    ];
    let draw = |label, field, from| {
        let values = weights(s, field, &[]);
        if crate::gate::odds::valid_weights(&values) {
            split(label, &values, from, true)
        } else {
            points(
                label,
                vec![point(
                    Cue::Info,
                    "算出不能",
                    "配合の抽選設定を確認できません",
                )],
            )
        }
    };
    let passives = vec![
        draw("受け継ぐ数", "Combi_PassiveInheritNum", 1),
        points(
            "選び方",
            vec![
                point(Cue::Parents, "両親のパッシブから", "重ならず同じ確率で選ぶ"),
                point(Cue::Info, "合わせた数が少なければ", "すべて受け継ぐ"),
            ],
        ),
        draw("ランダムに足す数", "Combi_PassiveRandomAddNum", 0),
        points(
            "足し方",
            vec![
                point(
                    Cue::Random,
                    "受け継いだ数が 4 つ未満なら",
                    "野生と同じ抽選で 4 つまで足す",
                ),
                point(
                    Cue::Passive,
                    "狙いどおりにするには",
                    "狙いのパッシブだけを持つ親を使う",
                ),
            ],
        ),
    ];
    let actives = vec![points(
        "決まり",
        vec![
            point(
                Cue::Skill,
                "両親の装備技から",
                "受け継げる技を 1 つだけ選ぶ",
            ),
            point(Cue::Info, "覚えているだけの技は", "選ばれない"),
            point(
                Cue::Egg,
                "子の装備は",
                "受け継いだ技、続けて Lv.1 で覚える技（3 つまで）",
            ),
        ],
    )];
    // Every cake: the plain one, which the breeding farm eats for each
    // egg, then the special ones (DA_BreedingItemEffectData), a section
    // each headed by its name: what it does as chips, the game's
    // description and its recipe.
    let mut cakes: Vec<(String, Vec<Line>)> = vec![];
    let plain = crate::assets::BreedingItem {
        item: "Cake".into(),
        eggs: 1,
        ..Default::default()
    };
    let recipes: Vec<&super::Value> = cx
        .rows("DT_ItemRecipeDataTable")
        .iter()
        .map(|(_, r)| r)
        .collect();
    for b in std::iter::once(&plain).chain(&s.breeding_items) {
        let name = cx.item_name(&b.item);
        let mut fx = vec![];
        if b.item == "Cake" {
            fx.push(point(Cue::Info, "", "通常の配合"));
        }
        if let Some((lo, hi)) = b.talent {
            fx.push(point(Cue::Iv, "受け継ぐ個体値", format!("+{lo}〜{hi}")));
        }
        if b.mutation > 0. {
            fx.push(point(
                Cue::Mutation,
                "突然変異",
                format!("+{}%", fmt_num(b.mutation)),
            ));
        }
        if b.all_actives {
            fx.push(point(Cue::Skill, "両親の装備技", "すべて受け継ぐ"));
        }
        if let Some(n) = b.passives {
            fx.push(point(
                Cue::Passive,
                "パッシブ",
                format!("{n} 個受け継ぐ（足りない分はランダム）"),
            ));
        }
        fx.push(point(Cue::Egg, "タマゴ", format!("{} 個", b.eggs)));
        let mut lines = vec![];
        if b.item == "Cake" {
            lines.push(points(
                "使われ方",
                vec![
                    point(Cue::Egg, "配合牧場は", "タマゴ 1 個ごとにケーキを 1 個使う"),
                    point(
                        Cue::Info,
                        "特別なケーキを置くと",
                        "先に使い、その効果がタマゴに付く",
                    ),
                ],
            ));
        }
        lines.push(effects("効果", fx));
        if let Some(d) =
            cx.x.desc(&format!("ITEM_DESC_{}", b.item))
                .filter(|d| !d.is_empty())
        {
            lines.push(cx.x.ink_line("説明", d));
        }
        for rc in recipes
            .iter()
            .filter(|r| text(r, "Product_Id").is_some_and(|p| p.eq_ignore_ascii_case(&b.item)))
        {
            let mats = cx.materials(rc, 5);
            let count = fmt_num(num(rc, "Product_Count"));
            let work = fmt_num(num(rc, "WorkAmount"));
            lines.push(
                line(
                    "素材",
                    format!("{}（{count} 個・作業量 {work}）", cx.material_text(&mats)),
                )
                .with(Visual::Make {
                    inputs: cx.material_tiles(&mats),
                    output: super::tile(Cat::Item, &b.item, name.clone(), Some(count)),
                    note: Some(format!("作業量 {work}")),
                }),
            );
        }
        cakes.push((name, lines));
    }
    let boss = val(s, "Combi_BossPalRate", 0.05);
    let sections = [
        section("個体値", ivs),
        section("パッシブ", passives),
        section("技", actives),
        section(
            "そのほか",
            vec![points(
                "アルファパル",
                vec![point(
                    Cue::Alpha,
                    "通常の配合でも",
                    format!("{} でアルファパルになる", pct(boss)),
                )],
            )],
        ),
    ];
    let sections = sections
        .into_iter()
        .chain(cakes.into_iter().map(|(name, lines)| section(name, lines)))
        .flatten()
        .collect();
    entry(
        "inherit",
        "配合で受け継ぐもの",
        "個体値・パッシブ・技・ケーキ",
        Icon::Item("Cake".into()),
        sections,
    )
}

/// The incubators: building ID, the work they do per second, and whether
/// the egg's temperature matters (the executable's and blueprints' values).
const INCUBATORS: [(&str, f64, bool); 5] = [
    ("HatchingPalEgg", 1.0, true),
    ("ElectricHatchingPalEgg", 1.5, true),
    ("MultiHatchingPalEgg", 1.0, false),
    ("MultiElectricHatchingPalEgg", 2.0, false),
    ("MultiElectricHatchingPalEggWithBreed", 1200.0, false),
];

/// The egg steps by rarity: highest rarity, egg size, work divider.
fn egg_ranks(s: &GameSettings) -> BTreeMap<usize, (f64, f64, f64)> {
    let mut ranks: BTreeMap<usize, (f64, f64, f64)> = BTreeMap::new();
    for (k, v) in s.list("PalEggRankInfoArray") {
        let Some((i, f)) = k.split_once('.') else {
            continue;
        };
        let Ok(i) = i.parse::<usize>() else { continue };
        let e = ranks.entry(i).or_default();
        match f {
            "PalRarity" => e.0 = *v,
            "EggScale" => e.1 = *v,
            "HatchingSpeedDivisionRate" => e.2 = *v,
            _ => {}
        }
    }
    ranks
}

/// Hours the normal preset gives an egg to hatch.
fn normal_hours(cx: &Ctx) -> f64 {
    cx.rows("DT_OptionWorldPresetTable")
        .iter()
        .find(|(_, r)| text(r, "Diffculty") == Some("Normal"))
        .map_or(1., |(_, r)| num(r, "PalEggDefaultHatchingTime"))
}

/// Each Pal's egg: the work it needs on the normal preset and its size.
fn egg_lines(cx: &Ctx, s: &GameSettings) -> Vec<(String, Line)> {
    let ranks = egg_ranks(s);
    let hours = normal_hours(cx);
    let mut out = vec![];
    for (k, r) in cx.rows("DT_PalMonsterParameter") {
        if field(r, "IsPal") != &crate::assets::datatable::Value::Bool(true) {
            continue;
        }
        let rarity = num(r, "Rarity");
        let Some((step, (_, scale, div))) = ranks
            .values()
            .enumerate()
            .find(|(_, (top, _, _))| rarity <= *top)
        else {
            continue;
        };
        let work = hours * 3600. / div.max(1e-9);
        // The egg it hatches from: its first element's, in the size step
        // of its rarity, drawn at the game's scale for that step.
        let element = text(r, "ElementType1").map_or("Normal", super::bare);
        let egg = format!("PalEgg_{element}_{:02}", step + 1);
        let picture = cx.x.item(&egg).map(|name| {
            let caption = format!("×{}", fmt_num(*scale));
            line("タマゴ", format!("{name}　{caption}")).with(Visual::Sizes(vec![(
                tile(Cat::Item, &egg, name, None),
                *scale as f32,
                caption,
            )]))
        });
        out.push((
            low(k),
            effects(
                "タマゴの孵化",
                vec![
                    point(Cue::Work, "作業量", fmt_num(work.round())),
                    point(
                        Cue::Time,
                        "ノーマルの孵化時間",
                        format!("{} 時間", fmt_num(hours)),
                    ),
                    point(Cue::Egg, "タマゴの大きさ", format!("×{}", fmt_num(*scale))),
                ],
            ),
        ));
        if let Some(l) = picture {
            out.push((low(k), l));
        }
    }
    out
}

fn hatch(cx: &Ctx, s: &GameSettings) -> Entry {
    let ranks = egg_ranks(s);
    let presets: Vec<(String, f64)> = cx
        .rows("DT_OptionWorldPresetTable")
        .iter()
        .map(|(_, r)| {
            let name = match text(r, "Diffculty").unwrap_or("") {
                "Easy" => "カジュアル",
                "Normal" => "ノーマル",
                "Hard" => "ハード",
                "Hardcore" => "ハードコア",
                other => other,
            };
            (name.to_owned(), num(r, "PalEggDefaultHatchingTime"))
        })
        .collect();
    let normal = presets
        .iter()
        .find(|p| p.0 == "ノーマル")
        .map_or(1., |p| p.1);
    let mut work = vec![
        formula(
            "必要な作業量",
            vec![
                ("", point(Cue::Time, "ワールド設定の", "孵化時間（時間）")),
                ("×", point(Cue::Time, "", "3600")),
                ("÷", point(Cue::Egg, "レア度で決まる", "割る数")),
                ("＝", point(Cue::Work, "", "作業量")),
            ],
        ),
        points(
            "",
            vec![point(
                Cue::Time,
                "下の作業量は",
                format!("ノーマルの {} 時間で", fmt_num(normal)),
            )],
        ),
    ];
    let mut prev = 0.;
    for (rarity, scale, div) in ranks.values() {
        let range = if *rarity >= 99. {
            format!("レア度 {} 以上", fmt_num(prev + 1.))
        } else if *rarity == prev + 1. {
            format!("レア度 {}", fmt_num(*rarity))
        } else {
            format!("レア度 {}〜{}", fmt_num(prev + 1.), fmt_num(*rarity))
        };
        prev = *rarity;
        let amount = normal * 3600. / div.max(1e-9);
        work.push(effects(
            &range,
            vec![
                point(Cue::Egg, "割る数", fmt_num(*div)),
                point(Cue::Work, "作業量", fmt_num(amount.round())),
                point(Cue::Info, "タマゴの大きさ", format!("×{}", fmt_num(*scale))),
            ],
        ));
    }
    if !presets.is_empty() {
        work.push(effects(
            "ワールド設定の孵化時間",
            presets
                .iter()
                .map(|(name, h)| point(Cue::Time, name.clone(), format!("{} 時間", fmt_num(*h))))
                .collect(),
        ));
    }
    let mut incubators = vec![];
    for (id, speed, temp) in INCUBATORS {
        let Some(name) = cx.x.map_object(id) else {
            continue;
        };
        let how = if temp {
            point(Cue::Info, "温度で", "速さが変わる")
        } else {
            point(Cue::Boost, "温度によらず", "常に ×2").up()
        };
        incubators.push(card(
            &name,
            vec![tile(Cat::Build, id, name.clone(), None)],
            vec![point(Cue::Work, "毎秒の作業", fmt_num(speed)), how],
        ));
    }
    incubators.push(formula(
        "かかる秒数",
        vec![
            ("", point(Cue::Work, "", "作業量")),
            ("÷", point(Cue::Work, "孵化器の", "作業")),
            ("÷", point(Cue::Info, "温度の", "倍率")),
            ("÷", point(Cue::Boost, "（1 ＋", "パッシブと研究の加算）")),
            ("÷", point(Cue::Work, "作業速度の", "倍率")),
            ("＝", point(Cue::Time, "", "秒数")),
        ],
    ));
    let mut temps = vec![];
    let speeds: Vec<Point> = s
        .list("PalEggHatchingSpeedRateByTemperature")
        .iter()
        .map(|(k, v)| {
            let p = point(Cue::Info, format!("差 {k}"), format!("×{}", fmt_num(*v)));
            if *v > 1. {
                p.up()
            } else if *v < 1. {
                p.down()
            } else {
                p
            }
        })
        .collect();
    if !speeds.is_empty() {
        temps.push(effects("温度の差と速さ", speeds));
    }
    temps.push(element_line(
        cx,
        "暖かめを好むタマゴ（+1）",
        &["Fire", "Earth", "Dragon"],
        "暖かめ（+1）",
    ));
    temps.push(element_line(
        cx,
        "涼しめを好むタマゴ（−1）",
        &["Ice", "Water", "Dark"],
        "涼しめ（−1）",
    ));
    temps.push(points(
        "",
        vec![point(Cue::Info, "ほかの属性のタマゴは", "0（ふつう）")],
    ));
    temps.push(effects(
        "孵化を速める",
        vec![
            point(Cue::Passive, "ベビーシッター", "+30%").up(),
            point(Cue::Skill, "一部のパートナースキル", "+20〜40%").up(),
            point(Cue::Info, "研究", "最大 +60%").up(),
        ],
    ));
    temps.push(points(
        "",
        vec![point(Cue::Cross, "博愛主義者は", "孵化器には効かない")],
    ));
    let mut eggs = vec![];
    for (id, _) in cx.rows("DT_ItemDataTable") {
        if !id.starts_with("PalEgg_") || !id.ends_with("_01") {
            continue;
        }
        if let Some(name) = cx.x.item(id) {
            eggs.push(tile(Cat::Item, id, name, None));
        }
    }
    let mut egg_lines = vec![];
    if !eggs.is_empty() {
        egg_lines.push(
            line(
                "タマゴの種類",
                "属性ごとのタマゴ、世界樹のタマゴ、突然変異のタマゴ（色違い・特別）、世界樹の竜のタマゴ",
            )
            .with(Visual::Set(eggs)),
        );
    }
    // The five sizes, as the game scales the egg (PalEggRankInfoArray).
    let mut sizes = vec![];
    let mut prev = 0.;
    for (step, (rarity, scale, _)) in ranks.values().enumerate() {
        let id = format!("PalEgg_Normal_{:02}", step + 1);
        let range = if *rarity >= 99. {
            format!("レア度 {} 以上", fmt_num(prev + 1.))
        } else if *rarity == prev + 1. {
            format!("レア度 {}", fmt_num(*rarity))
        } else {
            format!("レア度 {}〜{}", fmt_num(prev + 1.), fmt_num(*rarity))
        };
        prev = *rarity;
        if let Some(name) = cx.x.item(&id) {
            sizes.push((
                tile(Cat::Item, &id, name, None),
                *scale as f32,
                format!("×{}　{range}", fmt_num(*scale)),
            ));
        }
    }
    if !sizes.is_empty() {
        let says = sizes
            .iter()
            .map(|(_, _, c)| c.clone())
            .collect::<Vec<_>>()
            .join("・");
        egg_lines.push(line("タマゴの大きさ", says).with(Visual::Sizes(sizes)));
    }
    let sections = [
        section("作業量", work),
        section("孵化器", incubators),
        section("温度と加算", temps),
        section("タマゴ", egg_lines),
    ];
    entry(
        "hatch",
        "タマゴの孵化",
        "必要な作業量・孵化器・温度",
        Icon::Item("PalEgg_Normal_01".into()),
        sections.into_iter().flatten().collect(),
    )
}

/// One row of a fishing spot: Pal, alpha or king, weight, level range,
/// time of day and difficulty.
type Bite = (String, String, f64, f64, f64, Option<String>, f64);

// The draw uses a 15-bit sample and selects the first cumulative
// weight >= sample. Keep the table order until after the draw. Count
// samples rather than rounding ideal shares separately for each row.
fn fishing_draw(rows: &[Bite], time: &str) -> Vec<(usize, f64)> {
    let mut total = 0f32;
    let mut cutoffs = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let weight = row.2 as f32;
        if row.5.as_deref().is_some_and(|t| t != time) || !weight.is_finite() || weight <= 0. {
            continue;
        }
        total += weight;
        cutoffs.push((i, total));
    }
    let mut first = 0;
    const SAMPLES: usize = 1 << 15;
    const SCALE: f32 = 1. / (SAMPLES - 1) as f32;
    cutoffs
        .into_iter()
        .map(|(i, cutoff)| {
            let (mut lo, mut hi) = (first, SAMPLES);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if (mid as f32 * SCALE) * total <= cutoff {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            let probability = (lo - first) as f64 * 100. / SAMPLES as f64;
            first = lo;
            (i, probability)
        })
        .collect()
}

fn fishing(cx: &Ctx) -> (Entry, HashMap<String, Vec<Line>>) {
    let shadows: HashMap<String, (String, String)> = cx
        .rows("DT_PalFishShadowDataTable")
        .iter()
        .filter_map(|(k, r)| {
            let kind = if k.ends_with("_Boss") {
                "アルファパル"
            } else if k.ends_with("_Nushi") {
                "ぬし"
            } else {
                ""
            };
            Some((low(k), (text(r, "PalId")?.to_owned(), kind.to_owned())))
        })
        .collect();
    let mut spots: BTreeMap<String, Vec<Bite>> = BTreeMap::new();
    for (_, r) in cx.rows("DT_PalFishingSpotLotteryDataTable") {
        let (Some(spot), Some(sh)) = (text(r, "LotteryName"), text(r, "FishShadowId")) else {
            continue;
        };
        if !(spot.starts_with("FishingSpot_") || spot.starts_with("FisihingSpot_")) {
            continue;
        }
        // An unresolved shadow still takes part in the draw.
        let (pal, kind) = shadows
            .get(&low(sh))
            .cloned()
            .unwrap_or_else(|| (sh.to_owned(), String::new()));
        spots.entry(spot.to_owned()).or_default().push((
            pal,
            kind,
            num(r, "Weight"),
            num(r, "MinLevel"),
            num(r, "MaxLevel"),
            text(r, "OnlyTime").map(str::to_owned),
            num(r, "Difficulty"),
        ));
    }
    let spot_name = |k: &str| -> String {
        let water = if k.contains("Ocean") {
            "海"
        } else if k.contains("River") {
            "川"
        } else if k.contains("Oilrig") {
            "油田"
        } else if k.contains("Dungeon") {
            "ダンジョン"
        } else {
            "水辺"
        };
        let rare = if k.ends_with("_Rare") {
            crate::i18n::text("・珍しい魚影")
        } else {
            String::new()
        };
        let region = sources::region(k)
            .map(|r| format!("（{r}）"))
            .unwrap_or_default();
        let area = k
            .split('_')
            .nth(1)
            .filter(|n| n.len() == 1)
            .map(|n| format!(" {n}"))
            .unwrap_or_default();
        if crate::i18n::active() {
            format!(
                "{} {}{area}{}{rare}",
                crate::i18n::text(water),
                crate::i18n::text("釣り場"),
                crate::i18n::text(&region)
            )
        } else {
            format!("{water}の釣り場{area}{region}{rare}")
        }
    };
    let mut lines = vec![];
    let mut by_pal: HashMap<String, Vec<Line>> = HashMap::new();
    for (spot, rows) in &spots {
        let restricted = rows.iter().any(|r| r.5.is_some());
        for (time, when) in [("Day", "昼"), ("Night", "夜")] {
            if !restricted && time == "Night" {
                continue;
            }
            let mut group = fishing_draw(rows, time);
            if group.is_empty() {
                continue;
            }
            let mut tiles = Vec::new();
            let label = if restricted {
                format!("{} · {}", spot_name(spot), crate::i18n::text(when))
            } else {
                spot_name(spot)
            };
            group.sort_by_key(|&(i, _)| cx.pal_order(&rows[i].0));
            for (i, p) in group {
                let (pal, kind, _, lo, hi, _, diff) = &rows[i];
                let tag = if kind.is_empty() {
                    String::new()
                } else {
                    format!("{kind}・")
                };
                let lv = format!("{tag}Lv.{}", super::range(*lo, *hi));
                by_pal
                    .entry(low(super::strip_variant(pal)))
                    .or_default()
                    .push(line(
                        &label,
                        format!("{lv}・難しさ {}・{}", fmt_num(*diff), super::percent(p)),
                    ));
                tiles.push(pal_tile(cx, pal, Some(lv), Some(p)));
            }
            lines.push(line(label, "").with(Visual::Set(tiles)));
        }
    }
    let mut bait = vec![];
    for (k, r) in cx.rows("DT_FishingBaitItem") {
        let mut fx = vec![];
        let ratio = |p: Point, v: f64| if v > 1. { p.up() } else { p.down() };
        let rate = num(r, "SearchProbabilityRate");
        if rate != 1. && rate != 0. {
            fx.push(ratio(
                point(Cue::Aim, "魚影が寄る", format!("×{}", fmt_num(rate))),
                rate,
            ));
        }
        let size = num(r, "HitBarSizeRate");
        if size != 1. && size != 0. {
            fx.push(ratio(
                point(Cue::Aim, "当たりの幅", format!("×{}", fmt_num(size))),
                size,
            ));
        }
        for (f, label) in [
            ("EnemyAddDropPercent", "パルのドロップ"),
            ("ItemLotteryAddDropPercent", "釣れるアイテム"),
            ("StartProgressAmountPercent", "始めの進み"),
        ] {
            let v = num(r, f);
            if v != 0. {
                fx.push(point(Cue::Boost, label, format!("+{}%", fmt_num(v))).up());
            }
        }
        if fx.is_empty() {
            fx.push(point(Cue::Info, "", "基本の餌"));
        }
        let name = cx.item_name(k);
        bait.push(card(
            &name,
            vec![tile(Cat::Item, k, name.clone(), None)],
            fx,
        ));
    }
    let sections = [section("釣り場ごとのパル", lines), section("餌", bait)];
    (
        entry(
            "fishing",
            "釣り",
            "釣り場ごとのパル・時間帯・レベル・餌",
            Icon::Item("FishingRod_01_1".into()),
            sections.into_iter().flatten().collect(),
        ),
        by_pal,
    )
}

/// Who spawns, with the lowest and highest level seen.
type Levels = BTreeMap<String, (f64, f64)>;

fn dungeons(cx: &Ctx) -> Entry {
    let levels: HashMap<String, f64> = cx
        .rows("DT_DungeonLevelDataTable")
        .iter()
        .filter_map(|(_, r)| Some((text(r, "SpawnAreaId")?.to_owned(), num(r, "BonusExpRate"))))
        .collect();
    let mut spawners: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (_, r) in cx.rows("DT_DungeonEnemySpawnDataTable") {
        if let (Some(a), Some(n)) = (text(r, "SpawnAreaId"), text(r, "SpawnerName")) {
            spawners.entry(a.to_owned()).or_default().push((
                text(r, "RankType").unwrap_or("Normal").to_owned(),
                n.to_owned(),
            ));
        }
    }
    let mut wild: HashMap<String, Vec<(String, f64, f64)>> = HashMap::new();
    for (_, r) in cx.rows("DT_PalWildSpawner") {
        let Some(n) = text(r, "SpawnerName") else {
            continue;
        };
        for k in 1..=3 {
            let who = text(r, &format!("Pal_{k}")).or_else(|| text(r, &format!("NPC_{k}")));
            if let Some(w) = who {
                wild.entry(low(n)).or_default().push((
                    w.to_owned(),
                    num(r, &format!("LvMin_{k}")),
                    num(r, &format!("LvMax_{k}")),
                ));
            }
        }
    }
    let mut out = vec![];
    for (area, r) in cx.rows("DT_DungeonSpawnAreaDataTable") {
        let Some(name) = text(r, "DungeonNameTextId").and_then(|k| cx.x.get(k)) else {
            continue;
        };
        if area.starts_with("TestDebug") || matches!(name.trim(), "-" | "") {
            continue;
        }
        let mut lines = vec![];
        if let Some(b) = levels.get(area) {
            lines.push(effects(
                "経験値",
                vec![point(Cue::Level, "", format!("×{}", fmt_num(*b))).up()],
            ));
        }
        let mut by_rank: BTreeMap<(u8, &str), Levels> = BTreeMap::new();
        for (rank, sp) in spawners.get(area).into_iter().flatten() {
            let label = match rank.as_str() {
                "Boss" => (4, "アルファパル"),
                "MidBoss" => (3, "中ボス"),
                "FishPal" => (1, "水辺のパル"),
                "NPCHuman" => (2, "人間"),
                _ => (0, "出現するパル"),
            };
            for (w, lo, hi) in wild.get(&low(sp)).into_iter().flatten() {
                let e = by_rank
                    .entry(label)
                    .or_default()
                    .entry(w.clone())
                    .or_insert((f64::MAX, 0.));
                e.0 = e.0.min(*lo);
                e.1 = e.1.max(*hi);
            }
        }
        for ((_, label), list) in by_rank {
            let mut entries: Vec<_> = list.iter().collect();
            entries.sort_by_key(|(id, _)| cx.pal_order(id));
            let tiles = entries
                .into_iter()
                .map(|(w, (lo, hi))| {
                    let badge = Some(format!("Lv.{}〜{}", fmt_num(*lo), fmt_num(*hi)));
                    if cx.x.pal(w).is_some() || cx.x.pal(super::strip_variant(w)).is_some() {
                        pal_tile(cx, w, badge, None)
                    } else {
                        let mut t = tile(Cat::Pal, w, who(cx, w), badge);
                        t.cat = Cat::Other;
                        t
                    }
                })
                .collect::<Vec<_>>();
            lines.push(line(label, "").with(Visual::Set(tiles)));
        }
        let region = sources::region(area)
            .map(|r| format!("　{r}"))
            .unwrap_or_default();
        out.extend(section(
            format!(
                "{}{region}",
                if name.starts_with('？') {
                    "ダンジョン".into()
                } else {
                    cx.x.rich(name)
                }
            ),
            lines,
        ));
    }
    let rules = vec![points(
        "",
        vec![
            point(Cue::Random, "中の宝箱は", "地域ごとの抽選表から出る"),
            point(
                Cue::Info,
                "各アイテムの入手欄に",
                "「ダンジョンの報酬」として出る",
            ),
            point(
                Cue::Place,
                "入口の位置と名前は",
                "地図の「ダンジョン入口」の層にある",
            ),
        ],
    )];
    out.extend(section("ダンジョンについて", rules));
    entry(
        "dungeons",
        "ダンジョン",
        "名前・出現するパル・ボス・経験値",
        Icon::Item("TreasureBoxKey01".into()),
        out,
    )
}

fn base(cx: &Ctx, s: &GameSettings) -> Entry {
    let build_info =
        cx.x.get("BASECAMP_TASK_BUILDOBJECT_NUM_TASK_INFO")
            .unwrap_or("{ObjectName}を建築する。")
            .to_owned();
    let worker_info =
        cx.x.get("BASECAMP_TASK_WORKER_NUM_TASK_INFO")
            .unwrap_or("拠点内に作業パルを出す。")
            .to_owned();
    let mut missions = vec![];
    for (_, r) in cx.rows("DT_BaseCampTask") {
        let level = num(r, "Level");
        let mut parts = vec![];
        let mut chips = vec![];
        let workers = num(r, "WorkerNum");
        if workers > 0. {
            parts.push(format!(
                "{}（{} 体）",
                worker_info.trim_end_matches('。'),
                fmt_num(workers)
            ));
            chips.push(point(
                Cue::Work,
                "拠点の作業パル",
                format!("{} 体", fmt_num(workers)),
            ));
        }
        let mut tiles = vec![];
        for n in 1..=3 {
            let ids: Vec<String> = field(r, &format!("BuildObject{n}"))
                .list()
                .iter()
                .filter_map(|v| v.text().map(str::to_owned))
                .collect();
            if ids.is_empty() {
                continue;
            }
            let count = num(r, &format!("BuildObjectNum{n}"));
            let names: Vec<String> = ids.iter().map(|i| cx.build_name(i)).collect();
            parts.push(format!(
                "{}（{} 個）",
                build_info
                    .replace(
                        "{ObjectName}",
                        &names.join(if crate::i18n::active() {
                            " / "
                        } else {
                            " か "
                        })
                    )
                    .trim_end_matches('。'),
                fmt_num(count)
            ));
            for (i, nm) in ids.iter().zip(names) {
                tiles.push(tile(
                    Cat::Build,
                    i,
                    nm,
                    Some(format!("×{}", fmt_num(count))),
                ));
            }
        }
        if parts.is_empty() && chips.is_empty() && tiles.is_empty() {
            continue;
        }
        missions.push(
            line(
                format!("Lv.{} にするには", fmt_num(level + 1.)),
                parts.join("・"),
            )
            .with(Visual::Card {
                tiles,
                points: chips,
            }),
        );
    }
    let mut modes = vec![];
    for (n, k) in ["Easy", "Normal", "Hard", "VeryHard"]
        .into_iter()
        .enumerate()
    {
        let g = |f: &str| s.at("BaseCampPassiveEffectWorkHardInfoMap", &format!("{k}.{f}"));
        let name =
            cx.x.get(&format!("MONITORING_WORKHARD_LEVEL_{n}"))
                .unwrap_or(k)
                .to_owned();
        // More of a help is blue, more of a cost red.
        let rate = |p: Point, v: f64, good: bool| {
            if v == 1. {
                p
            } else if (v > 1.) == good {
                p.up()
            } else {
                p.down()
            }
        };
        let mut fx = vec![];
        if let Some(w) = g("WorkSpeedRate") {
            fx.push(rate(
                point(Cue::Work, "作業", format!("×{}", fmt_num(w))),
                w,
                true,
            ));
            let m = g("MoveSpeedRate").unwrap_or(1.);
            fx.push(rate(
                point(Cue::Info, "移動", format!("×{}", fmt_num(m))),
                m,
                true,
            ));
            fx.push(point(
                Cue::Sanity,
                "SAN の変化",
                g("AffectSanityRate").map_or("なし".to_owned(), |v| {
                    format!("{:+}", (v * 100.).round() / 100.)
                }),
            ));
            let food = g("DecreaseFullStomachRate").unwrap_or(1.);
            fx.push(rate(
                point(Cue::Food, "空腹の進み", format!("×{}", fmt_num(food))),
                food,
                false,
            ));
        } else {
            fx.push(point(Cue::Info, "", "ゲームの既定"));
        }
        if let Some(v) = s.at("FriendshipPoint_WorkHardRate", k) {
            fx.push(rate(
                point(Cue::Person, "信頼度の上がり方", format!("×{}", fmt_num(v))),
                v,
                true,
            ));
        }
        modes.push(effects(&name, fx));
    }
    modes.push(points(
        "警戒態勢",
        vec![
            point(Cue::Attack, "「外敵を迎撃」は", "襲撃に戦う"),
            point(Cue::Work, "「作業に専念」は", "戦わずに作業を続ける"),
            point(
                Cue::Camp,
                "働き方と警戒態勢は拠点ごとにセーブにあり",
                "プレイヤー・世界の「拠点・ギルド」で変えられる",
            ),
        ],
    ));
    let mut events = vec![];
    for (id, r) in cx.rows("DT_BaseCampWorkerEventDataTable") {
        if field(r, "Invalid") == &crate::assets::datatable::Value::Bool(true) {
            continue;
        }
        let Some(name) =
            cx.x.get(&format!("BASECAMP_EVENT_TYPE_{id}"))
                .or_else(|| text(r, "Debug_DisplayName"))
        else {
            continue;
        };
        events.push(effects(
            name,
            vec![
                point(
                    Cue::Sanity,
                    "SAN が",
                    format!(
                        "{} 以下で起きることがある",
                        fmt_num(num(r, "TriggerSanity"))
                    ),
                )
                .down(),
            ],
        ));
    }
    let mut sick = vec![];
    for (k, r) in cx.rows("DT_BaseCampWorkerSickDataTable") {
        if k.starts_with("None") {
            continue;
        }
        let name =
            cx.x.get(&format!("COMMON_CONDITION_NAME_{k}"))
                .map(str::to_owned)
                .unwrap_or_else(|| k.clone());
        let mut fx = vec![];
        for (f, label, cue, good) in [
            ("WorkSpeed", "作業速度", Cue::Work, true),
            ("MoveSpeed", "移動速度", Cue::Info, true),
            ("SatietyDecrease", "満腹度の減り", Cue::Food, false),
        ] {
            let v = num(r, f);
            if v != 0. {
                let p = point(cue, label, format!("{v:+}%"));
                fx.push(if (v > 0.) == good { p.up() } else { p.down() });
            }
        }
        let rank = num(r, "EffectiveItemRank");
        if rank > 0. {
            fx.push(point(
                Cue::Heal,
                format!("ランク {} 以上の薬で", fmt_num(rank)),
                "治る",
            ));
        }
        let rate = num(r, "RecoveryProbabilityPercentageInPalBox");
        if rate > 0. {
            fx.push(point(
                Cue::Heal,
                "パルボックスで",
                format!("{}% の確率で治る", fmt_num(rate)),
            ));
        }
        sick.push(effects(&name, fx));
    }
    sick.push(effects(
        "空腹",
        vec![
            point(Cue::Work, "作業速度", "−10%").down(),
            point(Cue::Food, "飢餓では", "−20%").down(),
        ],
    ));
    let sections = [
        section("拠点ミッション", missions),
        section("働き方と警戒態勢", modes),
        section("作業イベント", events),
        section("病気", sick),
    ];
    entry(
        "base",
        "拠点",
        "ミッション・働き方・警戒態勢・作業イベント・病気",
        Icon::Build("PalBoxV2".into()),
        sections.into_iter().flatten().collect(),
    )
}

/// Each lottery table's items: item, chance in percent, fewest, most.
fn by_field(cx: &Ctx) -> HashMap<String, Vec<(String, f64, f64, f64)>> {
    let mut out: HashMap<String, Vec<(String, f64, f64, f64)>> = HashMap::new();
    for (item, list) in &cx.lottery {
        for s in list {
            out.entry(s.field.clone()).or_default().push((
                item.clone(),
                s.chance.unwrap_or(0.),
                s.min,
                s.max,
            ));
        }
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    out
}

fn item_tiles(cx: &Ctx, list: &[(String, f64, f64, f64)]) -> Vec<Tile> {
    list.iter()
        .map(|(i, p, lo, hi)| {
            let badge = if lo == hi {
                fmt_num(*lo)
            } else {
                format!("{}〜{}", fmt_num(*lo), fmt_num(*hi))
            };
            // Items are listed by their lowercase ID; the tile links by it.
            let id = cx.items.get(i).cloned().unwrap_or_else(|| i.clone());
            let mut t = tile(Cat::Item, &id, cx.item_name(&id), Some(badge));
            // A reward the blueprint gives no chance for shows none.
            t.rate = (*p > 0.).then_some(*p);
            t
        })
        .collect()
}

fn expedition(cx: &Ctx) -> Entry {
    let loot = by_field(cx);
    let mut out = vec![];
    for (k, r) in cx.rows("DT_CharacterTeamMissionDataTable") {
        let name = text(r, "TitleTextId")
            .and_then(|t| cx.x.get(t))
            .map(str::to_owned)
            .unwrap_or_else(|| k.clone());
        let mut need = vec![
            point(
                Cue::Time,
                "時間",
                format!("{} 分", fmt_num(num(r, "RequiredSeconds") / 60.)),
            ),
            point(
                Cue::Attack,
                "おすすめの強さ",
                fmt_num(num(r, "RecommendedStrength")),
            ),
        ];
        if let Some(e) = text(r, "RequiredElementType") {
            need.push(point(
                Cue::Person,
                format!("{}のパル", cx.x.element(super::bare(e))),
                format!("{} 体", fmt_num(num(r, "RequiredElementNum"))),
            ));
        }
        if let Some(c) = text(r, "ChallengeCondition") {
            need.push(point(Cue::Lock, "挑戦の条件", condition(cx, c)));
        }
        let mut lines = vec![effects("条件", need)];
        if let Some(list) = text(r, "ItemFieldLotteryName").and_then(|f| loot.get(f)) {
            lines.push(line("報酬", "").with(Visual::Set(item_tiles(cx, list))));
        }
        out.extend(section(name, lines));
    }
    out.extend(section(
        "遠征の時間",
        vec![points(
            "",
            vec![
                point(
                    Cue::Attack,
                    "送り出すパルの強さがおすすめを上回るほど",
                    "時間が短くなる",
                )
                .up(),
                point(Cue::Time, "おすすめの 5 倍の強さで", "時間は 1/4").up(),
                point(Cue::Boost, "研究で", "時間と報酬がさらに変わる"),
            ],
        )],
    ));
    entry(
        "expedition",
        "遠征",
        "時間・おすすめの強さ・必要な属性・報酬",
        Icon::Item("Money".into()),
        out,
    )
}

fn raid(cx: &Ctx, s: &GameSettings) -> Entry {
    let rules = vec![
        points(
            "判定",
            vec![
                point(
                    Cue::Random,
                    format!(
                        "{} 分ごとに",
                        fmt_num(val(s, "InvadeJudgmentInterval_Minutes", 10.))
                    ),
                    format!("{} の確率", pct(val(s, "InvadeProbability", 0.8))),
                ),
                point(
                    Cue::Camp,
                    "拠点レベル",
                    format!(
                        "{} 以上",
                        fmt_num(val(s, "InvadeOccurableBaseCampLevel", 8.))
                    ),
                ),
                point(
                    Cue::Person,
                    "プレイヤー",
                    format!(
                        "Lv.{} 以上",
                        fmt_num(val(s, "InvadeOccurablePlayerLevel", 6.))
                    ),
                ),
                point(Cue::Place, "拠点の範囲に", "ギルドのプレイヤーがいるとき"),
            ],
        ),
        points(
            "予告",
            vec![point(
                Cue::Alarm,
                "襲撃の",
                format!(
                    "{} 分前に予告される",
                    fmt_num(val(s, "InvaderDeclarationIntarvalMinutes", 120.))
                ),
            )],
        ),
        points(
            "襲撃グレード",
            vec![
                point(
                    Cue::Work,
                    "拠点の作業パルのレベルの中央値",
                    format!("{:+}（1 未満なら 1）", val(s, "InvadeGradeOffset", 0.)),
                ),
                point(
                    Cue::Person,
                    "作業パルがいなければ",
                    "ギルドのプレイヤーのレベルの中央値",
                ),
            ],
        ),
        formula(
            "敵のレベル",
            vec![
                ("", point(Cue::Level, "襲撃", "グレード")),
                ("＋", point(Cue::Info, "行ごとの", "補正")),
                ("＝", point(Cue::Attack, "", "敵のレベル")),
            ],
        ),
        points(
            "",
            vec![point(
                Cue::Info,
                "表の Lv の範囲は",
                "予告のある襲撃では使われない",
            )],
        ),
        points(
            "次の襲撃まで",
            vec![point(
                Cue::Time,
                "次の襲撃まで",
                format!(
                    "{}〜{} 分の間",
                    fmt_num(val(s, "InvadeCollTime_Min_Minutes", 120.)),
                    fmt_num(val(s, "InvadeCollTime_Max_Minutes", 120.))
                ),
            )],
        ),
    ];
    let rewards: HashMap<String, Vec<(String, f64, f64, f64)>> = cx
        .rows("DT_PalInvaderReward")
        .iter()
        .map(|(k, r)| {
            let list = (1..=10)
                .filter_map(|n| {
                    let rate = num(r, &format!("Rate{n}"));
                    let id = text(r, &format!("ItemId{n}"))?;
                    (rate > 0.).then(|| {
                        (
                            low(id),
                            rate,
                            num(r, &format!("Min{n}")),
                            num(r, &format!("Max{n}")),
                        )
                    })
                })
                .collect();
            (k.clone(), list)
        })
        .collect();
    let mut by_biome: BTreeMap<String, Vec<Line>> = BTreeMap::new();
    for (_, r) in cx.rows("DT_PalInvader") {
        let wave = num(r, "Wave");
        let biome = text(r, "BiomeID").unwrap_or("None").to_owned();
        let mut tiles = vec![];
        for k in ["A", "B", "C", "D", "E"] {
            let Some(c) = text(r, &format!("CharactorID_{k}")).filter(|c| *c != "no") else {
                continue;
            };
            let n = num(r, &format!("Number_{k}"));
            let mut t = tile(Cat::Pal, c, who(cx, c), Some(format!("×{}", fmt_num(n))));
            if cx.x.pal(c).is_none() {
                t.cat = Cat::Other;
            }
            tiles.push(t);
        }
        let grade = format!(
            "グレード {}〜{}",
            fmt_num(num(r, "InvadeGradeMin")),
            fmt_num(num(r, "InvadeGradeMax"))
        );
        let cond = text(r, "ConditionBuildObjectId")
            .map(|b| format!("・{}がある拠点だけ", cx.build_name(b)))
            .unwrap_or_default();
        let offset = num(r, "WaveLevelOffset");
        let heading = crate::i18n::format(
            "{0}・第 {1} 波",
            &[&crate::i18n::text(&grade), &fmt_num(wave)],
        );
        let shift = if offset == 0. {
            String::new()
        } else {
            format!("{offset:+}")
        };
        let value = crate::i18n::format(
            "重み {0}{1}・敵のレベル＝グレード{2}",
            &[
                &fmt_num(num(r, "Weight")),
                &crate::i18n::text(&cond),
                &shift,
            ],
        );
        let mut chips = vec![point(Cue::Random, "重み", fmt_num(num(r, "Weight")))];
        if let Some(b) = text(r, "ConditionBuildObjectId") {
            chips.push(point(
                Cue::Camp,
                "条件",
                format!("{}がある拠点だけ", cx.build_name(b)),
            ));
        }
        chips.push(point(
            Cue::Attack,
            "敵のレベル",
            format!("{}{shift}", crate::i18n::text("グレード")),
        ));
        let list = by_biome.entry(biome).or_default();
        list.push(line(heading, value).with(Visual::Card {
            tiles,
            points: chips,
        }));
        if wave == 1.
            && let Some(rw) = text(r, "GroupName").and_then(|g| rewards.get(g))
        {
            list.push(line(format!("{grade} の報酬"), "").with(Visual::Set(item_tiles(cx, rw))));
        }
    }
    let mut out: Vec<Section> = section("襲撃の決まり", rules).into_iter().collect();
    let order = [
        "Meadow",
        "Forest",
        "Volcano",
        "Desert",
        "IceSnow",
        "Sakurajima",
        "Yamishima",
        "SkyCityCity",
    ];
    let mut by_biome: Vec<(String, Vec<Line>)> = by_biome.into_iter().collect();
    by_biome.sort_by_key(|(b, _)| order.iter().position(|o| o == b).unwrap_or(order.len()));
    for (biome, lines) in by_biome {
        let name = match biome.as_str() {
            "Meadow" => "草原",
            "Forest" => "森",
            "Volcano" => "火山",
            "Desert" => "砂漠",
            "IceSnow" => "雪原",
            "Sakurajima" => "桜島",
            "Yamishima" => "闇の島",
            "SkyCityCity" => "空島",
            "None" => "どこでも",
            other => other,
        };
        out.extend(section(format!("{name}の拠点"), lines));
    }
    entry(
        "raid",
        "拠点の襲撃",
        "起きる条件・グレード・敵・報酬",
        Icon::Item("DogCoin".into()),
        out,
    )
}

fn notes(cx: &Ctx) -> Entry {
    let mut out = vec![];
    for (k, r) in cx.rows("DT_NoteMasterDataTable") {
        let key = text(r, "TextId_Description").unwrap_or(k);
        let Some(body) = cx.x.desc(key) else { continue };
        let body = cx.x.rich(body);
        let (title, rest) = body.split_once('\n').unwrap_or((&body, ""));
        out.extend(section(
            title.trim().to_owned(),
            vec![line("", rest.trim().to_owned())],
        ));
    }
    entry(
        "notes",
        "漂流者の手記",
        "拾った手記の本文",
        Icon::Art("Scroll".into()),
        out,
    )
}

fn upgrade(cx: &Ctx) -> Entry {
    let mut lines = vec![];
    let (mut items, mut money) = (BTreeMap::<String, f64>::new(), 0.);
    for (_, r) in cx.rows("DT_CharacterUpgradeMasterDataTable") {
        let rank = num(r, "Rank");
        let item = text(r, "RequiredStaticItemId").unwrap_or("").to_owned();
        let n = num(r, "RequiredItemNum");
        *items.entry(item.clone()).or_default() += n;
        let reset = num(r, "ResetRequiredMoney");
        money += reset;
        let name = cx.item_name(&item);
        lines.push(card(
            &format!("{} 段目", fmt_num(rank)),
            vec![tile(Cat::Item, &item, name, Some(fmt_num(n)))],
            vec![
                point(
                    Cue::Level,
                    "この素材の累計",
                    format!("{} 個", fmt_num(items[&item])),
                ),
                point(Cue::Money, "やり直し", format!("{} 金貨", fmt_num(reset))),
            ],
        ));
    }
    let total = items
        .iter()
        .map(|(i, n)| format!("{} {} 個", cx.item_name(i), fmt_num(*n)))
        .collect::<Vec<_>>()
        .join("、");
    let tiles = items
        .iter()
        .map(|(i, n)| tile(Cat::Item, i, cx.item_name(i), Some(fmt_num(*n))))
        .collect();
    let sections = [
        section("段階ごとの費用", lines),
        section(
            "合計",
            vec![
                line("最後までの素材", total).with(Visual::Set(tiles)),
                effects(
                    "やり直しの合計",
                    vec![point(Cue::Money, "", format!("{} 金貨", fmt_num(money)))],
                ),
            ],
        ),
    ];
    entry(
        "upgrade",
        "パルの強化",
        "強化の段階ごとの素材と費用",
        Icon::Item("PalUpgradeStone".into()),
        sections.into_iter().flatten().collect(),
    )
}

fn research(cx: &Ctx) -> Entry {
    let mut sums: BTreeMap<String, (f64, usize)> = BTreeMap::new();
    for (_, r) in cx.rows("DT_LabResearchDataTable") {
        let Some(kind) = text(r, "EffectType") else {
            continue;
        };
        let what = match kind {
            "CraftSpeed" => "作業速度",
            "LabResearchSpeed" => "研究の速さ",
            "DefenseRateBaseCampWorker" => "拠点パルの防御",
            "AttackRateBaseCampWorker" => "拠点パルの攻撃",
            "ProductItemConsumeMaterialNumRate" => "素材の消費",
            "ProductExtraItemProbability" => "もう 1 つ作れる確率",
            "PalEggHatchingSpeed" => "孵化の速さ",
            "FarmCropGrowupSpeed" => "作物の育つ速さ",
            "FarmCropHarvestNumRate" => "収穫の数",
            "EnergyStorageRate" => "電力の蓄え",
            "ConsumeEnergyRate" => "電力の消費",
            "ExpeditionTimeCostRate" => "遠征の時間",
            "ExpeditionRewardRate" => "遠征の報酬",
            "OilExtractionSpeedRate" => "原油の採取",
            "ItemCorruptionSpeedRate" => "腐る速さ",
            other => other,
        };
        let option = text(r, "EffectOptionWorkSuitability")
            .map(|w| cx.x.work(super::bare(w)))
            .or_else(|| {
                text(r, "EffectOptionItemType").map(|t| super::item_type_name(t).to_owned())
            });
        let label = match option {
            Some(o) => format!("{what}（{o}）"),
            None => what.to_owned(),
        };
        let e = sums.entry(label).or_default();
        e.0 += num(r, "EffectValue");
        e.1 += 1;
    }
    let lines = sums
        .into_iter()
        .map(|(k, (v, n))| {
            effects(
                &k,
                vec![
                    point(Cue::Boost, "合計", format!("{}%", fmt_num(v))),
                    point(Cue::Info, "研究", format!("{n} 件")),
                ],
            )
        })
        .collect();
    let sections = [
        section("すべて研究したときの効果", lines),
        section(
            "研究について",
            vec![points(
                "",
                vec![
                    point(Cue::Camp, "研究の効果は", "ギルドの全拠点に効く"),
                    point(Cue::Info, "各研究の素材と前提は", "「研究」の項目にある"),
                ],
            )],
        ),
    ];
    entry(
        "research",
        "研究の効果の合計",
        "種類ごとの最大の効果",
        Icon::Art("Lab".into()),
        sections.into_iter().flatten().collect(),
    )
}

/// The species a boss row fights as, named plainly.
fn boss_pal(cx: &Ctx, id: &str) -> String {
    let bare = super::strip_variant(id);
    let bare = bare
        .strip_suffix("_BossRush")
        .or_else(|| bare.strip_suffix("_2"))
        .unwrap_or(bare);
    cx.x.pal(bare).unwrap_or_else(|| cx.pal_label(id))
}

fn difficulty(d: &str) -> &str {
    match d {
        "Normal" => "ノーマル",
        "Hard" => "ハード",
        "Ultra" => "超",
        other => other,
    }
}

fn bosses(cx: &Ctx, s: &GameSettings) -> Entry {
    let title_of = |key: &str| {
        s.bosses
            .iter()
            .find(|b| b.key == key)
            .and_then(|b| b.levels.first())
            .map_or_else(|| key.to_owned(), |l| boss_pal(cx, &l.pal))
    };
    let mut out = vec![];
    for b in &s.bosses {
        let mut lines = vec![];
        for l in &b.levels {
            let name = difficulty(&l.difficulty);
            let opened = l
                .unlocked_by
                .as_ref()
                .map(|(boss, d)| {
                    crate::i18n::format(
                        "・{0}（{1}）を倒すと挑める",
                        &[&title_of(boss), &crate::i18n::text(difficulty(d))],
                    )
                })
                .unwrap_or_default();
            let mut chips = vec![
                point(Cue::Level, boss_pal(cx, &l.pal), format!("Lv.{}", l.level)),
                point(Cue::Time, "制限時間", format!("{} 分", l.time_limit / 60)),
            ];
            if let Some((boss, d)) = &l.unlocked_by {
                chips.push(point(
                    Cue::Lock,
                    format!("{}（{}）を倒すと", title_of(boss), difficulty(d)),
                    "挑める",
                ));
            }
            lines.push(
                line(
                    name,
                    crate::i18n::format(
                        "{0} Lv.{1}・制限時間 {2} 分{3}",
                        &[
                            &boss_pal(cx, &l.pal),
                            &l.level.to_string(),
                            &(l.time_limit / 60).to_string(),
                            &opened,
                        ],
                    ),
                )
                .with(Visual::Card {
                    tiles: vec![pal_tile(cx, &l.pal, Some(format!("Lv.{}", l.level)), None)],
                    points: chips,
                }),
            );
            if !l.rewards.is_empty() {
                let list: Vec<(String, f64, f64, f64)> = l
                    .rewards
                    .iter()
                    .map(|(i, r, a, z)| (low(i), *r, f64::from(*a), f64::from(*z)))
                    .collect();
                lines.push(
                    line(format!("{name}の報酬"), "").with(Visual::Set(item_tiles(cx, &list))),
                );
            }
        }
        if !b.once.is_empty() {
            let list: Vec<(String, f64, f64, f64)> =
                b.once.iter().map(|i| (low(i), 100., 1., 1.)).collect();
            lines.push(line("初回だけの報酬", "").with(Visual::Set(item_tiles(cx, &list))));
        }
        let title = title_of(&b.key);
        out.extend(section(
            format!(
                "{title}{}",
                if b.field {
                    "（フィールドのボス）"
                } else {
                    ""
                }
            ),
            lines,
        ));
    }
    if !s.boss_hp.is_empty() {
        out.extend(section(
            "人数による HP",
            vec![effects(
                "HP の倍率",
                s.boss_hp
                    .iter()
                    .map(|(n, v)| {
                        point(Cue::Person, format!("{n} 人"), format!("×{}", fmt_num(*v)))
                    })
                    .collect(),
            )],
        ));
    }
    entry(
        "bosses",
        "ボス戦",
        "難易度ごとのレベル・報酬・人数による HP",
        Icon::Item("KeySphere_01".into()),
        out,
    )
}

fn elements(cx: &Ctx, s: &GameSettings) -> Entry {
    // The game's own multipliers; when they cannot be read, the values
    // of the supported version, said to be reference values.
    let measured = s.weak.len() == 5;
    let scales = if measured {
        s.weak.clone()
    } else {
        vec![0.5, 0.75, 1., 1.5, 2.]
    };
    let name = |e: u8| cx.x.element(ELEMENTS[usize::from(e)]);
    let mut out = vec![];
    // The chart of the game's Pal screen: the five that chase each other
    // in a ring on the left, the line from fire to neutral on the right,
    // at the places T_UI_ElementMutchup draws them (of 800 by 440).
    const PLACES: [(&str, f32, f32); 9] = [
        ("Electricity", 65., 183.),
        ("Water", 218., 70.),
        ("Fire", 370., 183.),
        ("Leaf", 313., 355.),
        ("Earth", 128., 355.),
        ("Ice", 548., 183.),
        ("Dragon", 725., 183.),
        ("Dark", 725., 355.),
        ("Normal", 548., 355.),
    ];
    let nodes: Vec<(u8, String, [f32; 2])> = PLACES
        .iter()
        .filter_map(|(id, x, y)| {
            let e = ELEMENTS.iter().position(|k| k == id)? as u8;
            Some((e, name(e), [x / 800., y / 440.]))
        })
        .collect();
    let mut edges = vec![];
    for &(a, ..) in &nodes {
        for &(d, ..) in &nodes {
            if reference::matchup(a, &[d], &scales) > 1. {
                edges.push((a, d));
            }
        }
    }
    let told = edges
        .iter()
        .map(|(a, d)| format!("{}は{}によく効く", name(*a), name(*d)))
        .collect::<Vec<_>>()
        .join("　");
    out.extend(section(
        "相性図",
        vec![line("矢印の先によく効く", told).with(Visual::Matchup { nodes, edges })],
    ));
    for a in 1u8..ELEMENTS.len() as u8 {
        let mut strong = vec![];
        let mut weak = vec![];
        for d in 1u8..ELEMENTS.len() as u8 {
            let m = reference::matchup(a, &[d], &scales);
            if m > 1. {
                strong.push((d, name(d)));
            } else if m < 1. {
                weak.push((d, name(d)));
            }
        }
        let mut lines = vec![];
        let text_of =
            |l: &[(u8, String)]| l.iter().map(|e| e.1.clone()).collect::<Vec<_>>().join("・");
        if !strong.is_empty() {
            lines.push(
                line(
                    "よく効く相手",
                    format!("{}（×{}）", text_of(&strong), fmt_num(scales[3])),
                )
                .with(Visual::Elements(strong)),
            );
        }
        if !weak.is_empty() {
            lines.push(
                line(
                    "効きにくい相手",
                    format!("{}（×{}）", text_of(&weak), fmt_num(scales[1])),
                )
                .with(Visual::Elements(weak)),
            );
        }
        if lines.is_empty() {
            lines.push(points(
                "",
                vec![point(Cue::Attack, "どの属性にも", "同じだけ効く")],
            ));
        }
        out.extend(section(crate::i18n::format("{0}の技", &[&name(a)]), lines));
    }
    out.extend(section(
        if measured {
            "相性の倍率"
        } else {
            "相性の倍率（参考値）"
        },
        vec![effects(
            "",
            vec![
                point(Cue::Attack, "よく効く", format!("×{}", fmt_num(scales[3]))).up(),
                point(
                    Cue::Attack,
                    "弱点 2 つで",
                    format!("×{}", fmt_num(scales[4])),
                )
                .up(),
                point(
                    Cue::Defense,
                    "効きにくい",
                    format!("×{}", fmt_num(scales[1])),
                )
                .down(),
                point(
                    Cue::Defense,
                    "耐性 2 つで",
                    format!("×{}", fmt_num(scales[0])),
                )
                .down(),
                point(
                    Cue::Boost,
                    "自分の属性の技は",
                    format!("×{}", fmt_num(val(s, "DamageElementMatchRate", 1.2))),
                )
                .up(),
            ],
        )],
    ));
    entry(
        "elements",
        "属性の相性",
        "よく効く相手・効きにくい相手",
        // Drawn as four of the game's element glyphs (`dex_art`).
        Icon::Art("elements".into()),
        out,
    )
}

fn surgery(cx: &Ctx, s: &GameSettings) -> Entry {
    let mut table = vec![];
    for (_, r) in cx.rows("DT_OperatingTablePassiveSkillDataTable") {
        let Some(p) = text(r, "PassiveSkill") else {
            continue;
        };
        let name = cx.x.passive(p).unwrap_or_else(|| p.to_owned());
        let mut tiles = vec![tile(Cat::Passive, p, name.clone(), None)];
        let mut chips = vec![point(
            Cue::Money,
            "費用",
            format!("{} 金貨", fmt_num(num(r, "Price"))),
        )];
        if let Some(i) = text(r, "RequireItemId") {
            tiles.push(tile(Cat::Item, i, cx.item_name(i), None));
            chips.push(point(Cue::Lock, "", "このアイテムが必要"));
        }
        table.push(card(&name, tiles, chips));
    }
    let doctor = vec![
        points(
            "回数",
            vec![
                point(
                    Cue::Time,
                    "1 日",
                    format!("{} 回まで", fmt_num(val(s, "DoctorMaxSurgiCountInDay", 3.))),
                ),
                point(Cue::Person, "頼めるのは", "手持ちのパルを出しているとき"),
            ],
        ),
        effects(
            "成功 50%",
            vec![
                point(Cue::Passive, "悪いパッシブ", "1 つ外す").up(),
                point(Cue::Passive, "4 つ未満なら良いパッシブ", "1 つ足す").up(),
                point(Cue::Iv, "個体値（HP・攻撃・防御）", "+15（100 まで）").up(),
            ],
        ),
        effects(
            "失敗 50%",
            vec![
                point(Cue::Passive, "良いか普通のパッシブ", "1 つ外す").down(),
                point(Cue::Passive, "悪いパッシブ", "1 つ足す").down(),
                point(Cue::Iv, "個体値", "−30").down(),
            ],
        ),
    ];
    let sections = [
        section("手術台でつけられるパッシブ", table),
        section("ブラウン博士の手術", doctor),
    ];
    entry(
        "surgery",
        "手術",
        "手術台の費用・博士の手術の確率",
        Icon::Build("OperatingTable".into()),
        sections.into_iter().flatten().collect(),
    )
}

fn treasure() -> Entry {
    let lines = vec![
        points(
            "枠ごとの抽選",
            vec![point(
                Cue::Random,
                "宝箱や釣りなどの抽選表は枠に分かれ",
                "枠ごとに別々に抽選する",
            )],
        ),
        formula(
            "出る確率",
            vec![
                ("", point(Cue::Random, "その枠の", "確率")),
                ("×", point(Cue::Info, "そのアイテムの", "重み")),
                ("÷", point(Cue::Info, "枠の重みの", "合計")),
                ("＝", point(Cue::Check, "", "出る確率")),
            ],
        ),
        points(
            "数",
            vec![point(Cue::Info, "数は", "最小〜最大の間で、どれも同じ確率")],
        ),
        points(
            "宝箱の見た目",
            vec![point(
                Cue::Shown,
                "引いたアイテムでいちばん高い等級が",
                "宝箱の等級になる",
            )],
        ),
        points(
            "",
            vec![point(
                Cue::Info,
                "各アイテムの入手欄の確率は",
                "1 回開けて 1 つ以上出る確率",
            )],
        ),
    ];
    entry(
        "treasure",
        "宝箱と抽選",
        "抽選の仕組みと確率の出し方",
        Icon::Item("TreasureBoxKey01".into()),
        section("抽選の仕組み", lines).into_iter().collect(),
    )
}

fn recruit(cx: &Ctx, s: &GameSettings) -> Entry {
    let bad = val(s, "RecruitBadPalProbability", 0.05);
    let counts = weights(s, "PassiveSkillAppendNumWeights", &[10., 76., 10., 3., 1.]);
    let rules = vec![
        points(
            "選び方",
            vec![
                point(Cue::Camp, "拠点レベルに合う表から", "重みでパルを選ぶ"),
                point(Cue::Level, "レベルは", "表の範囲から同じ確率"),
            ],
        ),
        effects(
            "はずれ",
            vec![
                point(Cue::Random, "確率", pct(bad)),
                point(Cue::Level, "レベル", "1").down(),
                point(Cue::Iv, "個体値", "0").down(),
                point(Cue::Passive, "悪いパッシブ", "4 つになるまで").down(),
            ],
        ),
        split("パッシブの数", &counts, 0, true),
        points(
            "ラッキー",
            vec![point(Cue::Cross, "勧誘のパルは", "ラッキー個体にならない")],
        ),
        formula(
            "契約金",
            vec![
                ("", point(Cue::Money, "", "売値")),
                (
                    "×",
                    point(
                        Cue::Info,
                        "",
                        fmt_num(val(s, "RecruitContractFeeMultiplier", 0.1)),
                    ),
                ),
                ("＝", point(Cue::Money, "", "契約金")),
            ],
        ),
    ];
    let mut out: Vec<Section> = section("勧誘の決まり", rules).into_iter().collect();
    let tables = [
        ("DT_PalRecruitMonster_Grass", "草原"),
        ("DT_PalRecruitMonster_Forest_Volcano", "森・火山"),
        ("DT_PalRecruitMonster_Desert_Snow", "砂漠・雪原"),
        ("DT_PalRecruitMonster_Sakurajima", "桜島"),
        ("DT_PalRecruitMonster_DarkIsland", "闇の島"),
        ("DT_PalRecruitMonster_SkyIsland", "空島"),
    ];
    for (stem, name) in tables {
        let rows = cx.rows(stem);
        let total: f64 = rows
            .iter()
            .map(|(_, r)| num(r, "Weight"))
            .sum::<f64>()
            .max(1e-9);
        let mut tiles = rows
            .iter()
            .filter_map(|(_, r)| {
                let id = field(r, "PalName").get("Key").and_then(|v| v.text())?;
                Some(pal_tile(
                    cx,
                    id,
                    Some(format!(
                        "Lv.{}〜{}",
                        fmt_num(num(r, "LevelMin")),
                        fmt_num(num(r, "LevelMax"))
                    )),
                    Some(num(r, "Weight") / total * 100.),
                ))
            })
            .collect::<Vec<_>>();
        tiles.sort_by_cached_key(|t| cx.pal_order(&t.id));
        if !tiles.is_empty() {
            out.extend(section(
                format!("{name}の表"),
                vec![line("", "").with(Visual::Set(tiles))],
            ));
        }
    }
    entry(
        "recruit",
        "パルの勧誘",
        "はずれ個体・パッシブ・地域ごとのパル",
        Icon::Art(crate::assets::RECRUITER_ART.into()),
        out,
    )
}

fn arena(cx: &Ctx, s: &GameSettings) -> Entry {
    let texts: Vec<String> = (1..=7)
        .map(|i| {
            cx.x.get(&format!("ARENA_RANK_{i:02}"))
                .map(str::to_owned)
                .unwrap_or_default()
        })
        .collect();
    let mut ranks = vec![];
    let mut names: HashMap<String, String> = HashMap::new();
    for (i, (k, n)) in s.arena_ranks.iter().enumerate() {
        let name = texts
            .get(i)
            .filter(|t| !t.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                if k == "Legend" {
                    "レジェンド".into()
                } else {
                    k.clone()
                }
            });
        names.insert(k.clone(), name.clone());
        ranks.push(point(Cue::Level, name, format!("{n} pt から")));
    }
    let ranks = vec![points("", ranks)];
    let mut score = vec![
        effects(
            "勝ち",
            vec![
                point(
                    Cue::Person,
                    "プレイヤーに勝つと",
                    format!("+{}", fmt_num(val(s, "Arena_RankPoint_WinToPlayer", 0.))),
                )
                .up(),
                point(
                    Cue::Attack,
                    "NPC に勝つと",
                    format!("+{}", fmt_num(val(s, "Arena_RankPoint_WinToNPC", 0.))),
                )
                .up(),
            ],
        ),
        effects(
            "負け",
            vec![
                point(
                    Cue::Cross,
                    "負けると",
                    fmt_num(val(s, "Arena_RankPoint_Lose", 0.)),
                )
                .down(),
            ],
        ),
    ];
    let diff = s.list("Arena_RankPointDiffRate");
    if !diff.is_empty() {
        score.push(effects(
            "ランク差による倍率",
            diff.iter()
                .map(|(k, v)| point(Cue::Level, k.clone(), format!("×{}", fmt_num(*v))))
                .collect(),
        ));
    } else {
        score.push(line("ランク差", "ランク差による倍率は表から確認できません"));
    }
    let loot: Vec<Line> = cx
        .rows("DT_ArenaSoloRewardTable")
        .iter()
        .flat_map(|(k, r)| {
            ["FirstClearReward", "RepeatClearReward"]
                .into_iter()
                .filter_map(move |f| {
                    let list: Vec<(String, f64, f64, f64)> = field(r, f)
                        .list()
                        .iter()
                        .filter_map(|e| {
                            let id = field(e, "ItemName").get("Key").and_then(|v| v.text())?;
                            Some((low(id), num(e, "Rate"), num(e, "Min"), num(e, "Max")))
                        })
                        .collect();
                    (!list.is_empty()).then(|| (k.clone(), f, list))
                })
        })
        .map(|(k, f, list)| {
            let when = if f == "FirstClearReward" {
                "初めて勝ったとき"
            } else {
                "2 回目から"
            };
            let rank = names.get(&k).cloned().unwrap_or(k);
            line(format!("{rank}　{when}"), "").with(Visual::Set(item_tiles(cx, &list)))
        })
        .collect();
    let sections = [
        section("ランク", ranks),
        section("ポイント", score),
        section("ひとりで挑む試合の報酬", loot),
    ];
    entry(
        "arena",
        "アリーナ",
        "ランクの境目・ポイント・報酬",
        Icon::Art(crate::assets::ARENA_RANK_ART.into()),
        sections.into_iter().flatten().collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::{adjusted_chance, capture_chance};

    #[test]
    fn capture_combines_bonuses_before_the_final_clamp() {
        let (p, shown) = adjusted_chance(0.5, &[0.3, 0.35], 1., 1.);
        assert!((p.powi(3) - 0.825).abs() < 1e-6);
        assert!((shown.powf(3. / 1.25) - 0.825).abs() < 1e-6);
        assert_eq!(adjusted_chance(0.8, &[0.5], 1., 1.), (1., 1.));
        assert!((adjusted_chance(0.8, &[0.5], 0.5, 0.5).0.powi(3) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn fishing_filters_before_drawing_and_keeps_table_order_at_ties() {
        let row = |w, time: Option<&str>| {
            (
                String::new(),
                String::new(),
                w,
                1.,
                2.,
                time.map(str::to_owned),
                1.,
            )
        };
        let rows = [
            row(1., None),
            row(0., None),
            row(1., Some("Day")),
            row(2., Some("Night")),
        ];
        assert_eq!(super::fishing_draw(&rows, "Day"), [(0, 50.), (2, 50.)]);
        let night = super::fishing_draw(&rows, "Night");
        assert_eq!(
            night,
            [(0, 10923. * 100. / 32768.), (3, 21845. * 100. / 32768.)]
        );
        assert!(super::fishing_draw(&rows[1..3], "Night").is_empty());
        let tie = [row(1., None), row(32766., None)];
        assert_eq!(super::fishing_draw(&tie, "Day")[0].1, 200. / 32768.);
    }

    #[test]
    fn capture_is_monotonic() {
        let mut last = 0.;
        for d in -60..=60 {
            let (p, shown) = capture_chance(f64::from(d), 1.);
            assert!(p + 1e-12 >= last);
            assert!(shown <= p + 1e-12);
            last = p;
        }
        assert_eq!(capture_chance(50., 0.).0, 1.);
        assert_eq!(capture_chance(-50., 0.).0, 0.);
    }
}
