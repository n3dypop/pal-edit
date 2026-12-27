//! The editor's own words in the chosen language.
//!
//! The source text is Japanese. A catalog maps each phrase, or each template
//! with `{0}`, `{1}`… where the editor puts values, to its translation. Text
//! is translated where it is drawn, so the Japanese source keeps working as
//! keys and in comparisons. A phrase a language's catalog lacks is taken
//! from the English one.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

/// Every language Palworld offers besides Japanese, English first.
static FILES: [(&str, &str); 16] = [
    ("en", include_str!("i18n/en.tsv")),
    ("de", include_str!("i18n/de.tsv")),
    ("es", include_str!("i18n/es.tsv")),
    ("es-MX", include_str!("i18n/es-MX.tsv")),
    ("fr", include_str!("i18n/fr.tsv")),
    ("it", include_str!("i18n/it.tsv")),
    ("ko", include_str!("i18n/ko.tsv")),
    ("pl", include_str!("i18n/pl.tsv")),
    ("pt-BR", include_str!("i18n/pt-BR.tsv")),
    ("ru", include_str!("i18n/ru.tsv")),
    ("th", include_str!("i18n/th.tsv")),
    ("tr", include_str!("i18n/tr.tsv")),
    ("vi", include_str!("i18n/vi.tsv")),
    ("id", include_str!("i18n/id.tsv")),
    ("zh-Hans", include_str!("i18n/zh-Hans.tsv")),
    ("zh-Hant", include_str!("i18n/zh-Hant.tsv")),
];

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The catalog in use, an index into `FILES`.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
/// Bumped on every language change, so cached translations are dropped.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Sets the editor's language ("ja" or another code). Called with the game
/// text language, which is the same setting.
pub fn set(code: &str) {
    let on = code != "ja";
    let index = FILES.iter().position(|(c, _)| *c == code).unwrap_or(0);
    let was = (
        ACTIVE.swap(on, Ordering::Relaxed),
        CURRENT.swap(index, Ordering::Relaxed),
    );
    if was != (on, index) {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Names the player wrote (nicknames, player and world names): shown as
/// written even when one reads like a phrase of the editor's.
static KEPT: RwLock<Option<HashSet<String>>> = RwLock::new(None);

/// Sets the names to show as written, replacing the earlier set.
pub fn keep(names: impl IntoIterator<Item = String>) {
    let set: HashSet<String> = names.into_iter().filter(|n| !n.is_empty()).collect();
    *KEPT.write().unwrap_or_else(|e| e.into_inner()) = Some(set);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Adds one name to show as written, such as a nickname just typed.
pub fn keep_one(name: &str) {
    if name.is_empty() || kept(name) {
        return;
    }
    KEPT.write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(name.to_owned());
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn kept(s: &str) -> bool {
    KEPT.read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|k| k.contains(s))
}

/// Whether text is translated at all (the language is not Japanese).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

struct Template {
    /// Literal pieces around the holes: one more than there are holes.
    parts: Vec<String>,
    /// The translation, with `{n}` for the nth hole.
    to: &'static str,
    /// The longest literal piece, checked first.
    longest: usize,
}

struct Catalog {
    list_separator: &'static str,
    exact: HashMap<String, &'static str>,
    formats: HashMap<String, &'static str>,
    templates: Vec<Template>,
    // Every matching template must contain its chosen literal character.
    // This keeps indexing large inventories proportional to the candidates.
    anchors: HashMap<char, Vec<usize>>,
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// Splits `a{0}b{1}c` into its literal pieces; `None` when the holes are
/// not `{0}`, `{1}`… in order.
fn pieces(key: &str) -> Option<Vec<String>> {
    let mut parts = vec![String::new()];
    let mut rest = key;
    let mut n = 0;
    while let Some(at) = rest.find('{') {
        let close = rest[at..].find('}')? + at;
        if rest[at + 1..close] != n.to_string() {
            return None;
        }
        parts.last_mut()?.push_str(&rest[..at]);
        parts.push(String::new());
        rest = &rest[close + 1..];
        n += 1;
    }
    parts.last_mut()?.push_str(rest);
    (n > 0).then_some(parts)
}

fn catalog(index: usize) -> &'static Catalog {
    static CATALOGS: [OnceLock<Catalog>; 16] = [const { OnceLock::new() }; 16];
    CATALOGS[index].get_or_init(|| {
        let mut exact = HashMap::new();
        let mut formats = HashMap::new();
        let mut templates = vec![];
        for line in FILES[index].1.lines() {
            let mut f = line.splitn(3, '\t');
            let (Some(kind), Some(key), Some(to)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let key = unescape(key);
            // `to` stays escaped until it is used; most entries never are.
            let to: &'static str = to;
            if kind == "t" {
                formats.insert(key.clone(), to);
                let Some(parts) = pieces(&key) else { continue };
                // A template must say something besides its holes.
                if parts.iter().any(|p| p.chars().any(japanese)) {
                    let longest = (0..parts.len())
                        .max_by_key(|&i| parts[i].len())
                        .unwrap_or(0);
                    if let Some(bare) = key.strip_prefix('　').and_then(pieces)
                        && bare.iter().any(|p| p.chars().any(japanese))
                    {
                        let longest = (0..bare.len()).max_by_key(|&i| bare[i].len()).unwrap_or(0);
                        templates.push(Template {
                            parts: bare,
                            to: to.trim_start(),
                            longest,
                        });
                    }
                    templates.push(Template { parts, to, longest });
                }
            } else {
                exact.insert(key, to);
            }
        }
        // A suffix written with its leading full-width space ("　変更予定")
        // also stands alone, as a label split at that space finds it.
        let bare: Vec<(String, &'static str)> = exact
            .iter()
            .filter_map(|(k, to)| {
                let k = k.strip_prefix('　')?;
                (!k.is_empty() && !exact.contains_key(k)).then(|| (k.to_owned(), *to))
            })
            .collect();
        for (k, to) in bare {
            exact.insert(k, to.trim_start());
        }
        // The most specific template wins.
        templates
            .sort_by_key(|t| std::cmp::Reverse(t.parts.iter().map(String::len).sum::<usize>()));
        let mut freq = HashMap::new();
        for template in &templates {
            for ch in template
                .parts
                .iter()
                .flat_map(|p| p.chars())
                .filter(|&ch| japanese(ch))
            {
                *freq.entry(ch).or_insert(0usize) += 1;
            }
        }
        let mut anchors = HashMap::<char, Vec<usize>>::new();
        for (i, template) in templates.iter().enumerate() {
            if let Some(anchor) = template
                .parts
                .iter()
                .flat_map(|p| p.chars())
                .filter(|&ch| japanese(ch))
                .min_by_key(|ch| freq[ch])
            {
                anchors.entry(anchor).or_default().push(i);
            }
        }
        Catalog {
            list_separator: match FILES[index].0 {
                "zh-Hans" | "zh-Hant" => "、",
                _ => ", ",
            },
            exact,
            formats,
            templates,
            anchors,
        }
    })
}

fn japanese(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}')
}

/// The holes of `s` under template `t`, if it fits.
fn holes<'a>(t: &Template, s: &'a str) -> Option<Vec<&'a str>> {
    if !s.contains(t.parts[t.longest].as_str()) {
        return None;
    }
    let first = &t.parts[0];
    let last = &t.parts[t.parts.len() - 1];
    let body = s.strip_prefix(first.as_str())?;
    let body = body.strip_suffix(last.as_str())?;
    let mut out = vec![];
    let mut rest = body;
    for p in &t.parts[1..t.parts.len() - 1] {
        // A hole holds at least one character.
        let skip = rest.chars().next()?.len_utf8();
        let at = rest[skip..].find(p.as_str())? + skip;
        out.push(&rest[..at]);
        rest = &rest[at + p.len()..];
    }
    if rest.is_empty() {
        return None;
    }
    out.push(rest);
    Some(out)
}

fn fill(to: &str, values: &[impl AsRef<str>]) -> String {
    let to = unescape(to);
    let mut out = String::with_capacity(to.len() + 16);
    let mut rest = to.as_str();
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match tail
            .find('}')
            .and_then(|c| tail[1..c].parse::<usize>().ok().map(|n| (c, n)))
        {
            Some((c, n)) if n < values.len() => {
                out.push_str(values[n].as_ref());
                rest = &tail[c + 1..];
            }
            _ => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `s` from the current catalog, else from the English one.
fn lookup(s: &str, depth: u8) -> Option<String> {
    let index = CURRENT.load(Ordering::Relaxed);
    let found = lookup_in(catalog(index), s, depth);
    if found.is_none() && index != 0 {
        return lookup_in(catalog(0), s, depth);
    }
    found
}

fn boundary(s: &str) -> bool {
    s.contains(['\n', '　', '・', '、', '（', '）', '〔', '〕'])
        || s.contains(" / ")
        || s.contains(" ／ ")
        || s.contains(" · ")
        || s.contains(": ")
}

// An existing phrase can itself contain a separator. Match it before
// decomposing a longer label, without consuming the neighbouring fields.
fn phrase(c: &Catalog, s: &str, depth: u8) -> Option<String> {
    if let Some(to) = c.exact.get(s).or_else(|| catalog(0).exact.get(s)) {
        return Some(unescape(to));
    }
    if depth == 0 {
        return None;
    }
    let mut chars: Vec<_> = s.chars().filter(|&v| japanese(v)).collect();
    chars.sort_unstable();
    chars.dedup();
    let mut candidates: Vec<_> = chars
        .into_iter()
        .filter_map(|ch| c.anchors.get(&ch))
        .flatten()
        .copied()
        .collect();
    candidates.sort_unstable();
    for i in candidates {
        let t = &c.templates[i];
        let Some(found) = holes(t, s) else { continue };
        if found.iter().any(|v| boundary(v) && !kept(v)) {
            continue;
        }
        let possessive = t.parts.len() == 3
            && t.parts[1] == "の"
            && t.parts[0].is_empty()
            && t.parts[2].is_empty();
        let mut values = Vec::with_capacity(found.len());
        for (slot, v) in found.into_iter().enumerate() {
            let mut translated = part(c, v, depth - 1);
            // A Simplified Chinese element label is also a match for
            // the Japanese "{0}属性" template. Its translated first
            // argument already contains the suffix supplied by the template.
            if slot == 0
                && t.parts[0].is_empty()
                && t.parts[1] == "属性"
                && c.exact.get("属性") == Some(&"属性")
                && let Some(base) = translated.as_deref().and_then(|s| s.strip_suffix("属性"))
            {
                translated = Some(base.to_owned());
            }
            if possessive && translated.is_none() {
                break;
            }
            values.push(translated.unwrap_or_else(|| v.to_owned()));
        }
        if values.len() + 1 == t.parts.len() {
            return Some(fill(t.to, &values));
        }
    }
    None
}

// A player-entered field may occur inside a caption. A standalone UI
// command is looked up directly, even if a Pal has the very same name.
fn part(c: &Catalog, s: &str, depth: u8) -> Option<String> {
    if !s.chars().any(japanese) || kept(s) {
        return None;
    }
    lookup_in(c, s, depth)
}

fn lookup_in(c: &Catalog, s: &str, depth: u8) -> Option<String> {
    if let Some(t) = phrase(c, s, depth) {
        return Some(t);
    }
    if depth == 0 {
        return None;
    }
    let trimmed = s.trim_matches(' ');
    if trimmed.len() != s.len() && !trimmed.is_empty() {
        return part(c, trimmed, depth - 1).map(|t| s.replacen(trimmed, &t, 1));
    }
    for (sep, to) in [
        ("\n", "\n"),
        ("　", "  "),
        (": ", ": "),
        (" ／ ", " / "),
        (" · ", " · "),
        (" / ", " / "),
        (" ・ ", " · "),
        ("・", " · "),
        ("、", c.list_separator),
    ] {
        if !s.contains(sep) {
            continue;
        }
        if (s.starts_with('〔') && s.ends_with('〕')) || (s.starts_with('（') && s.ends_with('）'))
        {
            break;
        }
        let mut any = false;
        let mut rest = s;
        let mut result = String::new();
        loop {
            // Preserve complete reasons following a name and neighbouring
            // fields belonging to the same template. Bound the look-ahead.
            let mut ends = rest
                .match_indices(sep)
                .map(|(i, _)| i)
                .chain(std::iter::once(rest.len()))
                .take(4)
                .collect::<Vec<_>>();
            let mut end = ends[0];
            let mut text = None;
            if !kept(&rest[..end]) {
                while let Some(i) = ends.pop() {
                    let piece = &rest[..i];
                    if kept(piece) {
                        end = i;
                        break;
                    }
                    if i == s.len() || !piece.chars().any(japanese) {
                        continue;
                    }
                    text = if end == i {
                        part(c, piece, depth - 1)
                    } else {
                        phrase(c, piece, depth - 1)
                    };
                    if text.is_some() {
                        end = i;
                        break;
                    }
                }
            }
            any |= text.is_some();
            result.push_str(text.as_deref().unwrap_or(&rest[..end]));
            if end == rest.len() {
                break;
            }
            result.push_str(to);
            rest = &rest[end + sep.len()..];
        }
        return any.then_some(result);
    }
    for (open, close, left, right) in [('（', '）', " (", ")"), ('〔', '〕', " [", "]")] {
        if let Some((head, tail)) = s.split_once(open)
            && let Some((inner, after)) = tail.rsplit_once(close)
        {
            let parts = [head, inner, after].map(|p| part(c, p, depth - 1));
            if parts.iter().any(Option::is_some) {
                return Some(format!(
                    "{}{}{}{}{}",
                    parts[0].as_deref().unwrap_or(head),
                    if head.is_empty() { left.trim() } else { left },
                    parts[1].as_deref().unwrap_or(inner),
                    right,
                    parts[2].as_deref().unwrap_or(after)
                ));
            }
        }
    }
    if s.contains(' ') {
        let mut any = false;
        let parts = s
            .split(' ')
            .map(|p| {
                if let Some(t) = part(c, p, depth - 1) {
                    any = true;
                    t
                } else {
                    p.to_owned()
                }
            })
            .collect::<Vec<_>>();
        if any {
            return Some(parts.join(" "));
        }
    }
    None
}

thread_local! {
    static CACHE: RefCell<(u32, HashMap<String, Option<String>>)> = RefCell::new((0, HashMap::new()));
}

/// `s` in the editor's language, or `None` when it stays as written: the
/// language is Japanese, the text has no Japanese, or no entry fits.
pub fn tr(s: &str) -> Option<String> {
    if !active() || !s.chars().any(japanese) {
        return None;
    }
    let generation = GENERATION.load(Ordering::Relaxed);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != generation || cache.1.len() > 40_000 {
            cache.0 = generation;
            cache.1.clear();
        }
        if let Some(hit) = cache.1.get(s) {
            return hit.clone();
        }
        let found = lookup(s, 6);
        cache.1.insert(s.to_owned(), found.clone());
        found
    })
}

/// Render a known template without parsing already formatted text.
/// Values are opaque: pass localized captions and unmodified user names.
pub fn format(key: &str, values: &[&str]) -> String {
    let translated = active().then(|| catalog(CURRENT.load(Ordering::Relaxed)));
    render(translated, key, values)
}

fn render(c: Option<&Catalog>, key: &str, values: &[&str]) -> String {
    let pattern = c.and_then(|c| c.formats.get(key).or_else(|| catalog(0).formats.get(key)));
    fill(pattern.copied().unwrap_or(key), values)
}

/// A field for which the game only ships a Japanese description.
/// Never apply this check to names or other text from a save.
pub(crate) fn untranslated_description(s: &str) -> bool {
    active()
        && s.chars()
            .any(|ch| matches!(ch, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}'))
}

/// `s` in the editor's language.
pub fn text(s: &str) -> String {
    tr(s).unwrap_or_else(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_save_stay_as_written() {
        keep(["たからもの".to_owned(), String::new()]);
        assert!(kept("たからもの"));
        assert!(!kept(""));
        keep_one("ゾーイ");
        assert!(kept("ゾーイ") && kept("たからもの"));
        // A kept name is never looked up in a catalog.
        assert!(part(catalog(0), "ゾーイ", 3).is_none());
        keep_one("削除");
        keep_one("技の実の削除");
        assert_eq!(lookup_in(catalog(0), "削除", 6).as_deref(), Some("Delete"));
        assert_eq!(
            lookup_in(catalog(0), "拠点 1　技の実の削除", 6).as_deref(),
            Some("Base 1  技の実の削除")
        );
    }

    #[test]
    fn formatted_values_do_not_break_localization() {
        let name = "Implant: A / B・C　{1}";
        let key = "{0}　未所持　クリックで追加";
        assert_eq!(
            render(None, key, &[name]),
            format!("{name}　未所持　クリックで追加")
        );
        for (i, (code, _)) in FILES.iter().enumerate() {
            let label = render(Some(catalog(i)), key, &[name]);
            assert!(
                label.contains(name) && !label.contains("クリック"),
                "{code} {label}"
            );
        }
    }

    #[test]
    fn messages_do_not_capture_other_fields() {
        let en = catalog(0);
        for (s, expected) in [
            ("Lv.1 で習得 ／ 技の実", "Learned at Lv.1 / Skill Fruits"),
            (
                "ワールド設定を読み込めません: ERROR",
                "Cannot load the world settings: ERROR",
            ),
            ("復活ペナルティ（%）", "Respawn penalty (%)"),
            (
                "X　通常取得不可　孵化した仲間用ゼロヴァース専用です。抽選・手術台・配合からは取得できません",
                "X  Not normally obtainable  Exclusive to the hatched companion Astralym. Cannot be obtained from draws, the Pal Surgery Table or breeding",
            ),
        ] {
            assert_eq!(lookup_in(en, s, 6).as_deref(), Some(expected), "{s}");
        }
        assert!(lookup_in(en, "未知の言葉", 6).is_none());
        for (lang, source) in FILES {
            for line in source.lines().filter(|l| l.starts_with("x\t")) {
                assert!(!line.contains("{}"), "{lang}: {line}");
            }
        }
    }

    #[test]
    fn storage_confirmations_keep_the_notice_and_slot_count_separate() {
        for (i, (lang, _)) in FILES.iter().enumerate() {
            let c = catalog(i);
            let warning = "ギルドで共有する収納先です。";
            let notice = lookup_in(c, warning, 6).expect("guild storage");
            for n in [0, 1, 17] {
                let ask =
                    format!("品目の置換または数量の減少がある枠は {n} 枠です。反映しますか？");
                let local = lookup_in(c, &format!("Bag\n{ask}"), 6).unwrap();
                let shared = lookup_in(c, &format!("Bag\n{warning}\n{ask}"), 6).unwrap();
                assert_eq!(local.lines().count(), 2, "{lang} {local}");
                assert_eq!(shared.lines().count(), 3, "{lang} {shared}");
                assert_eq!(shared.lines().nth(1), Some(notice.as_str()), "{lang}");
                assert_eq!(local.lines().last(), shared.lines().last(), "{lang}");
                assert!(
                    local.contains(&n.to_string())
                        && !local.contains("品目")
                        && !local.contains('{'),
                    "{lang} {local}"
                );
            }
        }
    }
    #[test]
    fn settings_errors_and_action_states_are_distinct() {
        for (i, (code, _)) in FILES.iter().enumerate() {
            let c = catalog(i);
            for text in [
                "設定ファイルの項目が不正です",
                "ウィンドウの設定が不正です",
                "別のウィンドウでゲームデータを更新中です",
                "適用中",
            ] {
                assert!(
                    c.exact.get(text).is_some_and(|v| !v.is_empty()),
                    "{code} {text}"
                );
            }
            assert_ne!(c.exact["保護"], c.exact["保護中"], "{code}");
        }
    }

    #[test]
    fn all_locales_cover_the_same_phrases_and_templates() {
        let keys = |tsv: &'static str| {
            tsv.lines()
                .map(|line| line.rsplit_once('\t').unwrap().0)
                .collect::<HashSet<_>>()
        };
        let expected = keys(FILES[0].1);
        for (code, tsv) in FILES {
            let actual = keys(tsv);
            assert_eq!(
                actual.symmetric_difference(&expected).next(),
                None,
                "{code}"
            );
            for line in tsv.lines() {
                let (key, value) = line.rsplit_once('\t').unwrap();
                assert!(!value.trim().is_empty(), "{code} {key}");
                assert!(
                    !value
                        .chars()
                        .any(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ')),
                    "{code} {key}"
                );
            }
        }
    }

    #[test]
    fn equipment_slots_and_dismantling_without_extra_notes() {
        for (i, (code, _)) in FILES.iter().enumerate() {
            let c = catalog(i);
            let slot = lookup_in(c, "防具・装飾品 01", 6).unwrap();
            assert_eq!(slot, format!("{} 01", c.exact["防具・装飾品"]), "{code}");
            let note = lookup_in(
                c,
                "X -123　Y 10　Z 42　素材の返却なし。反映後は設備番号が変わります。",
                6,
            )
            .unwrap();
            assert!(
                note.contains("-123") && note.contains("42") && !note.contains("反映後"),
                "{code} {note}"
            );
            assert!(c.exact["変更時は数量 1・耐久最大"].contains('1'), "{code}");
        }
    }

    #[test]
    fn localized_element_names_keep_one_suffix() {
        for (i, (code, _)) in FILES.iter().enumerate() {
            if !code.starts_with("zh-") {
                continue;
            }
            let c = catalog(i);
            for elem in ["水", "草", "地", "雷"] {
                let name = c.exact[elem];
                let heading = render(Some(c), "{0}の技", &[name]);
                for input in [name, &heading, c.exact["属性の相性"]] {
                    let shown = lookup_in(c, input, 6).unwrap_or_else(|| input.to_string());
                    assert_eq!(shown, input, "{code} {input}");
                    assert!(!shown.contains("属性属性") && !shown.contains("屬性屬性"));
                }
            }
        }
    }

    #[test]
    fn every_translation_preserves_its_arguments() {
        let arguments = |s: &str| {
            let mut out: Vec<_> = s
                .split('{')
                .skip(1)
                .filter_map(|v| v.split_once('}')?.0.parse::<usize>().ok())
                .collect();
            out.sort_unstable();
            out
        };
        for (code, tsv) in FILES {
            let mut seen = std::collections::HashSet::new();
            for line in tsv.lines() {
                let mut fields = line.split('\t');
                let kind = fields.next().unwrap();
                let key = fields.next().unwrap();
                let value = fields.next().unwrap();
                assert!(
                    fields.next().is_none() && matches!(kind, "t" | "x"),
                    "{code} {line}"
                );
                assert!(seen.insert((kind, key)), "duplicate in {code}: {key}");
                if kind == "t" {
                    assert_eq!(arguments(key), arguments(value), "{code} {key}");
                }
            }
            let c = catalog(FILES.iter().position(|f| f.0 == code).unwrap());
            for original in [
                "Extended mode で上書き保存します。ゲームでの動作は保証できません。続けますか？",
                "Extended mode で書き出します。ゲームでの動作は保証できません。続けますか？",
            ] {
                assert!(
                    c.exact
                        .get(original)
                        .is_some_and(|s| s.contains("Extended mode")),
                    "{code} {original}"
                );
            }
        }
    }

    #[test]
    fn templates_fill_their_holes() {
        let t = Template {
            parts: vec!["".into(), "　".into(), " 件".into()],
            to: "{0}  {1} results",
            longest: 2,
        };
        let found = holes(&t, "パル　12 件").unwrap();
        assert_eq!(found, ["パル", "12"]);
        let values: Vec<String> = found.into_iter().map(str::to_owned).collect();
        assert_eq!(fill(t.to, &values), "パル  12 results");
        assert!(holes(&t, "　12 件").is_none());
        assert_eq!(
            pieces("{0} と{1}"),
            Some(vec!["".into(), " と".into(), "".into()])
        );
        assert_eq!(pieces("{1} と{0}"), None);
        assert_eq!(pieces("対象"), None);
        assert!(pieces("対象{0}").is_some());
        assert!(pieces("対象{0}{1}").is_some());
        assert!(pieces("対象{0}{2}").is_none());
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test]
    fn workspace_labels_are_localized_and_fit_the_short_header() {
        let keys = [
            "コマンド",
            "セーブ診断",
            "差分と復元",
            "別ワールドから取り込む",
            "一括編集",
            "スマートボックス",
            "進捗",
            "拠点配置",
            "ピン留め",
            "図鑑",
            "設計図",
            "元に戻す",
            "やり直す",
            "下書きを保存",
            "下書きを開く",
            "表示密度",
            "検索条件を保存",
            "検索",
            "入力",
            "保存",
            "保存しました",
            "前へ",
            "次へ",
            "比較",
            "プレビュー",
            "コピー",
            "取り込み",
            "匿名レポート",
            "バージョン",
            "ゲームとサーバーを終了してください",
            "パッシブ追加",
            "パッシブ削除",
            "パッシブ置換",
            "技を忘れる",
            "一括解消",
            "整理候補",
            "配合候補",
            "両親の個体値",
            "継承元",
            "育成済み",
            "正規",
            "条件付き",
            "拡張",
            "不整合",
            "新規生成",
            "現在のみ",
            "ワールド設定",
            "スロット",
            "個体ID",
            "容量",
            "所有者",
            "未割り当て",
            "参照切れ",
            "保管データ",
            "封印",
            "作業指数",
            "準備完了",
            "処理中…",
            "警告",
            "選択数",
            "対応するPalworld",
        ];
        for (n, (code, _)) in FILES.iter().enumerate() {
            let strings = &catalog(n).exact;
            for k in keys {
                let t = strings
                    .get(k)
                    .copied()
                    .unwrap_or_else(|| panic!("{code} {k}"));
                assert!(
                    !t.trim().is_empty() && !t.contains(['\r', '\n', '\t']),
                    "{code} {k}"
                );
                assert!(!t.chars().any(|v| matches!(v, 'ぁ'..='ヺ')), "{code} {t}");
                // Catch obviously over-long headers before a rendered check. Count
                // full-width ideographs as two units, not as three UTF-8 bytes.
                if matches!(
                    k,
                    "コマンド"
                        | "セーブ診断"
                        | "拠点配置"
                        | "進捗"
                        | "一括編集"
                        | "表示密度"
                        | "下書きを開く"
                ) {
                    assert!(
                        t.chars()
                            .map(|c| if matches!(c,'一'..='龥'|'가'..='힣') {
                                2
                            } else {
                                1
                            })
                            .sum::<usize>()
                            <= 30,
                        "{code} {t}"
                    );
                }
            }
        }
    }
}
