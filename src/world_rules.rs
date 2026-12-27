//! Portable offline WorldOption settings. No connection or identity fields.
use crate::{
    gate::{SUPPORTED_GAME, accepts},
    save::settings::{Changes, Control, Setting},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const PREFIX: &str = "exploration/options/";
const MAX_BYTES: u64 = 65536;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    version: u8,
    game: String,
    settings: Vec<(String, String)>,
}

// Only values exposed by the offline provider in the currently opened
// world can be named in a preset, in either mode.
fn catalog(fields: &[Setting]) -> BTreeMap<&str, &Setting> {
    fields
        .iter()
        .filter_map(|f| {
            let key = f.key.strip_prefix(PREFIX)?;
            (f.section == "ワールド"
                && !key.contains('/')
                && matches!(
                    f.control,
                    Control::Number { .. } | Control::Choice(_) | Control::Toggle
                ))
            .then_some((key, f))
        })
        .collect()
}
fn check(field: &Setting, value: &str) -> Result<()> {
    field.check(value)?;
    if field.half_hours() {
        ensure!(
            value
                .parse::<f32>()
                .ok()
                .is_some_and(|v| v.to_string() == value),
            "孵化時間の数値表記が不正です"
        );
    } else if matches!(field.control, Control::Number { .. }) {
        let v = value.parse::<i64>()?;
        ensure!(v.to_string() == value, "数値表記が不正です");
        if matches!(
            field.key.strip_prefix(PREFIX),
            Some("BaseCampWorkerMaxNum" | "BaseCampMaxNumInGuild")
        ) {
            ensure!(
                v >= field.value.parse::<i64>()?,
                "登録済みの拠点・作業枠を保護するため上限を下げられません"
            );
        }
    }
    Ok(())
}

pub fn save(
    path: &Path,
    fields: &[Setting],
    pending: &Changes,
    preview: impl Fn(&Changes) -> Result<Changes>,
) -> Result<usize> {
    let applied = preview(pending)?;
    let mut settings = vec![];
    for (key, f) in catalog(fields) {
        let value = applied
            .get(&f.key)
            .context("反映後のワールド設定を確認できません")?;
        if check(f, value).is_err() && !pending.contains_key(&f.key) {
            continue;
        }
        check(f, value)?;
        settings.push((key.to_owned(), value.clone()));
    }
    let n = settings.len();
    ensure!(n > 0, "書き出せるワールド設定がありません");
    let buf = serde_json::to_vec_pretty(&Rules {
        version: 1,
        game: SUPPORTED_GAME.to_string(),
        settings,
    })?;
    ensure!(buf.len() as u64 <= MAX_BYTES, "設定ファイルが大きすぎます");
    crate::write_json(path, &buf)?;
    Ok(n)
}

pub fn plan(
    path: &Path,
    fields: &[Setting],
    pending: &Changes,
    preview: impl Fn(&Changes) -> Result<Changes>,
) -> Result<Changes> {
    Ok(plan_with_notices(path, fields, pending, preview)?.0)
}

pub fn plan_with_notices(
    path: &Path,
    fields: &[Setting],
    pending: &Changes,
    preview: impl Fn(&Changes) -> Result<Changes>,
) -> Result<(Changes, Vec<String>)> {
    let mut skipped = Vec::new();
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "設定ファイルを選択してください");
    let mut buf = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= MAX_BYTES, "設定ファイルが大きすぎます");
    let rules: Rules = serde_json::from_slice(&buf).map_err(|e| {
        anyhow::anyhow!(
            "ワールド設定の形式が不正です　{} 行目・{} 列目",
            e.line(),
            e.column()
        )
    })?;
    ensure!(
        rules.version == 1 && accepts(&rules.game),
        "ワールド設定の形式・対応ゲーム版を確認してください"
    );
    let known = catalog(fields);
    let mut seen = BTreeSet::new();
    let mut requested = Changes::new();
    for (id, value) in rules.settings {
        let field = known
            .get(id.as_str())
            .context("このワールドにない項目や対応外の項目があります")?;
        ensure!(seen.insert(id.clone()), "設定項目が重複しています");
        if matches!(
            id.as_str(),
            "BaseCampWorkerMaxNum" | "BaseCampMaxNumInGuild"
        ) && let Ok(n) = value.parse::<i64>()
            && n >= 1
            && n.to_string() == value
            && n < field.value.parse::<i64>()?
        {
            skipped.push(format!(
                "{}　{} → {}　登録済みの拠点・作業枠を保護するため上限を下げられません",
                field.name, field.value, n
            ));
            continue;
        }
        check(field, &value)?;
        requested.insert(field.key.clone(), value);
    }
    Ok((reconcile(&known, pending, requested, preview)?, skipped))
}

fn reconcile(
    known: &BTreeMap<&str, &Setting>,
    pending: &Changes,
    mut requested: Changes,
    preview: impl Fn(&Changes) -> Result<Changes>,
) -> Result<Changes> {
    let difficulty = format!("{PREFIX}Difficulty");
    let mut merged = pending.clone();
    if let Some(choice) = requested.get(&difficulty) {
        ensure!(
            pending.get(&difficulty).is_none_or(|p| p == choice),
            "変更予定の「{}」と競合しています",
            known["Difficulty"].name
        );
        if *choice != known["Difficulty"].value {
            merged.insert(difficulty.clone(), choice.clone());
        }
    }
    let projected = preview(&merged)?;
    for (key, value) in &requested {
        if projected.get(key) == Some(value) {
            continue;
        }
        let field = known[&key[PREFIX.len()..]];
        ensure!(
            !pending.contains_key(key),
            "変更予定の「{}」と競合しています",
            field.name
        );
        merged.insert(key.clone(), value.clone());
    }
    // An older file may pair the preset name with hand-edited values.
    // Preserve those values and verify the resulting Custom ruleset.
    let actual = preview(&merged)?;
    if requested.contains_key(&difficulty) && actual.get(&difficulty).is_some_and(|d| d == "Custom")
    {
        requested.insert(difficulty.clone(), "Custom".to_owned());
    }
    for (key, value) in requested
        .iter()
        .chain(pending.iter().filter(|(k, _)| k.starts_with(PREFIX)))
    {
        ensure!(
            actual.get(key) == Some(value),
            "「{}」の反映後の値が一致しません",
            key
        );
    }
    let planned = merged
        .into_iter()
        .filter(|(key, _)| !pending.contains_key(key))
        .collect();
    Ok(planned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_applies_preset_before_comparing_values() {
        let field = |name: &str, value: &str| Setting {
            category: None,
            section: "ワールド".into(),
            key: format!("{PREFIX}{name}"),
            value: value.into(),
            name: name.into(),
            detail: String::new(),
            control: Control::Toggle,
        };
        let fields = [field("Difficulty", "Custom"), field("ExpRate", "1000")];
        let known = catalog(&fields);
        let difficulty = fields[0].key.clone();
        let rate = fields[1].key.clone();
        let rules = |d: &str, r: &str| {
            Changes::from([(difficulty.clone(), d.into()), (rate.clone(), r.into())])
        };
        let preview = |input: &Changes| {
            if let Some(r) = input.get(&rate) {
                Ok(rules("Custom", r))
            } else if input.contains_key(&difficulty) {
                Ok(rules("Hard", "80"))
            } else {
                Ok(rules("Custom", "1000"))
            }
        };
        let empty = Changes::new();
        let plan = reconcile(&known, &empty, rules("Hard", "80"), preview).unwrap();
        assert_eq!(plan, Changes::from([(difficulty.clone(), "Hard".into())]));
        let old = rules("Hard", "1000");
        let plan = reconcile(&known, &empty, old.clone(), preview).unwrap();
        assert_eq!(preview(&plan).unwrap(), rules("Custom", "1000"));
        assert!(reconcile(&known, &empty, old, |_| Ok(rules("Hard", "80"))).is_err());
        let pending = Changes::from([(rate.clone(), "150".to_owned())]);
        assert!(reconcile(&known, &pending, rules("Hard", "80"), preview).is_err());
    }
}
