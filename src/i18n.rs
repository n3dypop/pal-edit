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
    exact: HashMap<String, &'static str>,
    templates: Vec<Template>,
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
    Some(parts)
}

fn catalog(index: usize) -> &'static Catalog {
    static CATALOGS: [OnceLock<Catalog>; 16] = [const { OnceLock::new() }; 16];
    CATALOGS[index].get_or_init(|| {
        let mut exact = HashMap::new();
        let mut templates = vec![];
        for line in FILES[index].1.lines() {
            let mut f = line.splitn(3, '\t');
            let (Some(kind), Some(key), Some(to)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let key = unescape(key);
            // `to` stays escaped until it is used; most entries never are.
            let to: &'static str = to;
            if kind == "t"
                && let Some(parts) = pieces(&key)
            {
                // A template must say something besides its holes.
                if parts.iter().any(|p| p.chars().any(japanese)) {
                    let longest = (0..parts.len())
                        .max_by_key(|&i| parts[i].len())
                        .unwrap_or(0);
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
        Catalog { exact, templates }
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

fn fill(to: &str, values: &[String]) -> String {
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
                out.push_str(&values[n]);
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

fn lookup_in(c: &'static Catalog, s: &str, depth: u8) -> Option<String> {
    if kept(s) {
        return None;
    }
    if let Some(to) = c.exact.get(s) {
        return Some(unescape(to));
    }
    if depth == 0 {
        return None;
    }
    // Lines translate one by one unless a template spans them: a hole of a
    // one-line template must not swallow the line break and what follows.
    let lines = s.contains('\n');
    for t in &c.templates {
        if lines && !t.parts.iter().any(|p| p.contains('\n')) {
            continue;
        }
        if let Some(found) = holes(t, s) {
            let values: Vec<String> = found
                .into_iter()
                .map(|v| {
                    if v.chars().any(japanese) {
                        lookup_in(c, v, depth - 1)
                            .or_else(|| lookup(v, depth - 1))
                            .unwrap_or_else(|| v.to_owned())
                    } else {
                        v.to_owned()
                    }
                })
                .collect();
            return Some(fill(t.to, &values));
        }
    }
    // A label joined from parts (`拠点 1　チェスト`, `手持ちパル / 1`)
    // translates part by part.
    if lines {
        let mut any = false;
        let parts: Vec<String> = s
            .split('\n')
            .map(
                |p| match lookup_in(c, p, depth).or_else(|| lookup(p, depth)) {
                    Some(t) => {
                        any = true;
                        t
                    }
                    None => p.to_owned(),
                },
            )
            .collect();
        return any.then(|| parts.join("\n"));
    }
    for (sep, to) in [("　", "  "), (" / ", " / "), ("・", " · "), (" ", " ")] {
        if !s.contains(sep) {
            continue;
        }
        let mut any = false;
        let parts: Vec<String> = s
            .split(sep)
            .map(
                |p| match lookup_in(c, p, depth - 1).or_else(|| lookup(p, depth - 1)) {
                    Some(t) => {
                        any = true;
                        t
                    }
                    None => p.to_owned(),
                },
            )
            .collect();
        if any {
            return Some(parts.join(to));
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
        let found = lookup(s, 3);
        cache.1.insert(s.to_owned(), found.clone());
        found
    })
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
        assert!(lookup_in(catalog(0), "ゾーイ", 3).is_none());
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
    }
}
