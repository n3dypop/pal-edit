use super::{pak::Pak, reader::Reader};
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

const PACKAGE_TAG: &[u8] = &[0xc1, 0x83, 0x2a, 0x9e];
const COMPOSITE_HEADER: &[u8] = &[
    0, 2, 1, 3, 1, 0, 0, 0, 0xfd, 0xff, 0xff, 0xff, 0xf9, 0xff, 0xff, 0xff, 0, 0, 0, 0,
];
/// The header of a `_Common` text table, which holds the translated text.
const TEXT_HEADER: &[u8] = &[0, 3, 0xfb, 0xff, 0xff, 0xff, 0, 0, 0, 0];

pub(super) struct Table {
    pub names: Vec<String>,
    pub data: Vec<u8>,
}

impl Table {
    pub fn load(pak: &Pak, stem: &str) -> Result<Self> {
        let path = pak.table_path(stem)?;
        Self::package(pak, path)
    }

    pub fn package(pak: &Pak, path: &str) -> Result<Self> {
        let package = pak.load(&format!("{path}.uasset"))?;
        let mut r = Reader::new(&package);
        r.expect(PACKAGE_TAG)?;
        r.pos = 32;
        r.string()?; // Package name
        r.take(4)?;
        let count = r.u32()?;
        ensure!(count <= 100_000, "FName の数が多すぎます");
        r.pos = r.u32()? as usize;
        let mut names = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let name = r.string()?;
            ensure!(name.len() <= 4096, "FName が長すぎます");
            names.push(name);
            r.take(4)?; // Case-preserving and lowercase hashes
        }
        let data = pak.load(&format!("{path}.uexp"))?;
        ensure!(data.ends_with(PACKAGE_TAG), "{path} の終端が不正です");
        Ok(Self { names, data })
    }

    pub fn rows(&self) -> Result<(u32, Reader<'_>)> {
        let mut r = Reader::new(&self.data[..self.data.len() - PACKAGE_TAG.len()]);
        r.expect(COMPOSITE_HEADER)?;
        let count = r.u32()?;
        ensure!(count <= 10_000, "テーブルの行数が多すぎます");
        Ok((count, r))
    }

    pub fn check_end(&self, r: &Reader) -> Result<()> {
        ensure!(
            r.pos + PACKAGE_TAG.len() == self.data.len(),
            "テーブルの末尾が一致しません"
        );
        Ok(())
    }

    pub(super) fn require_type(&self, kind: &str) -> Result<()> {
        ensure!(
            self.names.iter().any(|s| s == kind),
            "テーブルの行型が一致しません"
        );
        Ok(())
    }
}

type Labels = HashMap<String, String>;

pub(super) fn labels(pak: &Pak, stem: &str) -> Result<Labels> {
    let t = Table::load(pak, stem)?;
    t.require_type("PalLocalizedTextData")?;
    let (count, r) = t.rows()?;
    let mut result = text_rows(&t, stem, count, r, false)?;
    // In another language the game swaps in its translated `_Common`
    // table; a text it does not translate keeps the original.
    let namespace = format!("{stem}_Common");
    if let Some(path) = pak.l10n_path(&namespace)
        && let Ok(t) = Table::package(pak, path)
    {
        let body = &t.data[..t.data.len() - PACKAGE_TAG.len()];
        let mut r = Reader::new(body);
        if r.expect(TEXT_HEADER).is_ok()
            && let Ok(count) = r.u32()
            && count <= 10_000
        {
            // A text the game has not translated yet reads `zh-Hans Text`
            // and the like: the original stays in its place.
            match text_rows(&t, stem, count, r, true) {
                Ok(translated) => {
                    result.extend(translated.into_iter().filter(|(_, v)| !placeholder(v)))
                }
                Err(e) => eprintln!("{stem}: invalid translated text table: {e}"),
            }
        }
    }
    Ok(result)
}

/// The stand-in the game's translated tables keep for a text no one has
/// translated: a culture code and `Text`.
pub(crate) fn placeholder(v: &str) -> bool {
    let Some((code, word)) = v.trim().rsplit_once([' ', '_']) else {
        return false;
    };
    if !word.eq_ignore_ascii_case("text") {
        return false;
    }
    // Besides shipped cultures, two labels occur in the source text.
    let code = code.replace('_', "-");
    ["ex", "en-hant"]
        .into_iter()
        .chain(super::LANGUAGES.iter().map(|(c, _)| *c))
        .any(|c| c.eq_ignore_ascii_case(&code))
}

fn text_rows(
    t: &Table,
    stem: &str,
    count: u32,
    mut r: Reader<'_>,
    localized: bool,
) -> Result<Labels> {
    let namespace = format!("{stem}_Common");
    let mut result = Labels::new();
    for _ in 0..count {
        let key = r.name(&t.names)?;
        r.expect(&[0, 3, 0, 0, 0, 0])?;
        match r.take(1)?[0] {
            0 => (),
            // History None encodes no namespace or key. The following
            // boolean says whether a culture-invariant string is present.
            255 if localized => {
                if r.u32()? != 0 {
                    r.string()?;
                }
                eprintln!("{stem}: no localized text for {key}");
                continue;
            }
            _ => anyhow::bail!("{stem} のテキスト参照が一致しません"),
        }
        let ns = r.string()?;
        let id = r.string()?;
        let value = r.string()?;
        if ns != namespace
            || !id.eq_ignore_ascii_case(&format!("{key}_TextData"))
            || value.len() > 4096
        {
            ensure!(localized, "{stem} のテキスト参照が一致しません");
            eprintln!(
                "{stem}: skipped localized row {key} (namespace={ns}, id={id}, bytes={})",
                value.len()
            );
            continue;
        }
        if localized && result.contains_key(&key.to_ascii_lowercase()) {
            eprintln!("{stem}: skipped duplicate localized row {key}");
            continue;
        }
        if !matches!(value.trim(), "" | "-") {
            ensure!(
                result.insert(key.to_ascii_lowercase(), value).is_none(),
                "{stem} のキーが重複しています"
            );
        }
    }
    t.check_end(&r)?;
    Ok(result)
}

struct Row {
    id: String,
    human_class: Option<String>,
    name_key: Option<String>,
    npc_character_id: Option<String>,
}

#[derive(Clone, Copy)]
enum Schema {
    Monster,
    Human,
    Item,
    UniqueNpc,
}

/// Only the leading fields are needed. Recognize the single-fragment
/// unversioned header (zero skip, zero mask, final fragment) of these tables.
/// Refuse ambiguous matches instead of accepting partial results.
fn parameters(pak: &Pak, schema: Schema) -> Result<Vec<Row>> {
    let (stem, kind, prefix, fields, span) = match schema {
        Schema::Monster => (
            "DT_PalMonsterParameter",
            "PalCharacterParameterDatabaseRow",
            "pal_name_",
            91,
            180..=300,
        ),
        Schema::Human => (
            "DT_PalHumanParameter",
            "PalCharacterParameterDatabaseRow",
            "name_",
            91,
            180..=300,
        ),
        Schema::Item => (
            "DT_ItemDataTable",
            "PalStaticItemDataStruct",
            "item_name_",
            53,
            40..=160,
        ),
        Schema::UniqueNpc => ("DT_UniqueNPC", "PalUniqueNPCDatabaseRow", "", 13, 36..=56),
    };
    let t = Table::load(pak, stem)?;
    t.require_type(kind)?;
    let (count, r) = t.rows()?;
    let marker = [0x80, 1 + 2 * fields];
    let body = &t.data[r.pos..t.data.len() - PACKAGE_TAG.len()];
    let starts: Vec<_> = body
        .windows(2)
        .enumerate()
        .skip(8)
        .filter(|(_, bytes)| *bytes == marker)
        .map(|(i, _)| i - 8)
        .take(count as usize + 1)
        .collect();
    ensure!(
        starts.len() == count as usize && starts.first() == Some(&0),
        "{stem} の行境界が一意に決まりません"
    );
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::with_capacity(starts.len());
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(body.len());
        ensure!(span.contains(&(end - start)), "{stem} の行長が未対応です");
        let mut r = Reader::new(&body[start..end]);
        let id = r.name(&t.names)?;
        ensure!(
            seen.insert(id.to_ascii_lowercase()),
            "{stem} の ID が重複しています"
        );
        r.expect(&marker)?;
        let mut human_class = None;
        let (npc_character_id, name_key) = if matches!(schema, Schema::UniqueNpc) {
            let mask = r.take(2)?;
            ensure!(mask[0] & 3 == 0, "{stem} に名前参照がありません");
            (Some(r.name(&t.names)?), Some(r.name(&t.names)?))
        } else {
            let mask = r.take(if fields == 91 { 12 } else { 8 })?;
            ensure!(
                if fields == 91 {
                    mask[11] & 0xf8 == 0
                } else {
                    mask[7] == 0 && mask[6] & 0xe0 == 0
                },
                "{stem} のフィールドマスクが不正です"
            );
            let key = if mask[0] & 1 == 0 {
                let name = r.name(&t.names)?;
                ensure!(
                    name.to_ascii_lowercase().starts_with(prefix),
                    "{stem} の名前キーが不正です"
                );
                Some(name)
            } else {
                None
            };
            if matches!(schema, Schema::Human) && mask[0] & 0x30 == 0x10 {
                // The remaining optional text fields precede Tribe and BPClass.
                r.take(8 * (1..=3).filter(|i| mask[0] & (1 << i) == 0).count() + 2)?;
                human_class = Some(r.name(&t.names)?.to_ascii_lowercase());
            }
            (None, key)
        };
        result.push(Row {
            id,
            human_class,
            name_key,
            npc_character_id,
        });
    }
    Ok(result)
}

pub(super) struct Names {
    pub(super) catalog: Vec<super::Character>,
    pub(super) human_classes: Labels,
    characters: Labels,
    species: Labels,
    pub(super) unique: HashMap<String, (String, String)>,
    skills: Labels,
    descriptions: Labels,
    items: Labels,
}

impl Names {
    pub fn load(pak: &Pak) -> Result<Self> {
        let mut catalog = Vec::new();
        let mut identities = HashMap::<String, Vec<(String, String)>>::new();
        let mut human_classes = Labels::new();
        let mut characters = Labels::new();
        let mut species = Labels::new();
        let mut unique = HashMap::new();
        let mut items = Labels::new();
        let titles = labels(pak, "DT_UniqueNPCText")?;
        for row in parameters(pak, Schema::UniqueNpc)? {
            let key = row
                .name_key
                .context("固有 NPC の名前キーがありません")?
                .to_ascii_lowercase();
            if let Some(text) = titles.get(&key) {
                let cid = row
                    .npc_character_id
                    .context("固有 NPC のキャラクター ID がありません")?;
                identities
                    .entry(cid.to_ascii_lowercase())
                    .or_default()
                    .push((row.id.clone(), text.clone()));
                unique.insert(
                    row.id.to_ascii_lowercase(),
                    (cid.to_ascii_lowercase(), text.clone()),
                );
            }
        }
        for (schema, stem, prefix) in [
            (Schema::Monster, "DT_PalNameText", "PAL_NAME_"),
            (Schema::Human, "DT_HumanNameText", "NAME_"),
            (Schema::Item, "DT_ItemNameText", "ITEM_NAME_"),
        ] {
            let text = labels(pak, stem)?;
            for row in parameters(pak, schema)? {
                let id = row.id.to_ascii_lowercase();
                let key = row
                    .name_key
                    .unwrap_or_else(|| format!("{prefix}{}", row.id));
                let value = text.get(&key.to_ascii_lowercase());
                match schema {
                    Schema::Monster => {
                        species.insert(id.clone(), key[prefix.len()..].to_owned());
                        if let Some(value) = value {
                            catalog.push(super::Character {
                                id: row.id,
                                npc: None,
                                name: value.clone(),
                                human: false,
                            });
                            characters.insert(id, value.clone());
                        }
                    }
                    Schema::Human => {
                        if let Some(bp) = row.human_class {
                            human_classes.insert(id.clone(), bp);
                        }
                        ensure!(
                            !species.contains_key(&id),
                            "パルと人間の ID が重複しています"
                        );
                        let fallback = unique
                            .get(&id)
                            .filter(|(cid, _)| cid == &id)
                            .map(|(_, value)| value);
                        if let Some(value) = value.or(fallback) {
                            catalog.push(super::Character {
                                id: row.id.clone(),
                                npc: None,
                                name: value.clone(),
                                human: true,
                            });
                            characters.insert(id, value.clone());
                        }
                        if let Some(tags) = identities.remove(&row.id.to_ascii_lowercase()) {
                            catalog.extend(tags.into_iter().map(|(npc, name)| super::Character {
                                id: row.id.clone(),
                                npc: Some(npc),
                                name,
                                human: true,
                            }));
                        }
                    }
                    Schema::Item => {
                        if let Some(value) = value {
                            items.insert(id, value.clone());
                        }
                    }
                    Schema::UniqueNpc => unreachable!(),
                }
            }
        }
        Ok(Self {
            catalog,
            human_classes,
            characters,
            species,
            unique,
            skills: labels(pak, "DT_SkillNameText")?,
            descriptions: labels(pak, "DT_SkillDescText").unwrap_or_default(),
            items,
        })
    }

    pub fn character(&self, id: &str, npc: Option<&str>) -> Option<String> {
        let id = id.to_ascii_lowercase();
        if let Some((cid, text)) = npc.and_then(|n| self.unique.get(&n.to_ascii_lowercase()))
            && *cid == id
        {
            return Some(text.clone());
        }
        self.characters.get(&id).cloned()
    }

    pub fn species_id(&self, id: &str) -> Option<String> {
        self.species.get(&id.to_ascii_lowercase()).cloned()
    }

    pub fn skill(&self, key: &str) -> Option<String> {
        self.skills.get(&key.to_ascii_lowercase()).cloned()
    }

    pub fn description(&self, id: &str, passive: bool) -> Option<&str> {
        let id = id
            .strip_prefix("EPalWazaID::")
            .unwrap_or(id)
            .to_ascii_lowercase();
        let rows = &self.descriptions;
        if passive {
            rows.get(&format!("passive_{id}_desc"))
                .or_else(|| rows.get(&format!("passive_{id}")))
        } else {
            rows.get(&format!("action_skill_{id}"))
        }
        .map(String::as_str)
    }

    pub fn item(&self, id: &str) -> Option<String> {
        let key = id.to_ascii_lowercase();
        let name = self.items.get(&key)?;
        if crate::i18n::active()
            && let Some(label) = incomplete_item_label(&key, name)
        {
            return Some(crate::i18n::text(label));
        }
        Some(resolve_name(name, |kind, key| match kind {
            "characterName" => self.character(key, None),
            "itemName" => self.items.get(&key.to_ascii_lowercase()).cloned(),
            _ => None,
        }))
    }
}

// Some legacy equipment rows contain a language stub inside a name,
// an untranslated Japanese label or an English noun in markup. Do not
// replace valid translated rows, even for the same item in a newer build.
pub(crate) fn incomplete_item_label(id: &str, name: &str) -> Option<&'static str> {
    let label = match id {
        "skillunlock_blackfurdragon" => "シャドーラのショットガン",
        "skillunlock_darkmutant" => "ダクネシスのパワーコンバータ",
        "skillunlock_eleclion" => "リオサージのサドル",
        _ => return None,
    };
    (name == label
        || name.contains("_text")
        || name.contains("_Text")
        || name.contains("{ショットガン}")
        || name.contains("<Power Converter>")
        || name.contains("shot弹枪"))
    .then_some(label)
}

#[test]
fn incomplete_equipment_names_are_scoped_to_specific_game_rows() {
    assert!(incomplete_item_label("skillunlock_darkmutant", "en_text's Power Converter").is_some());
    assert!(
        incomplete_item_label(
            "skillunlock_blackfurdragon",
            "シャドーラ的<>{ショットガン}<>"
        )
        .is_some()
    );
    assert!(
        incomplete_item_label("skillunlock_darkmutant", "Convertisseur de puissance").is_none()
    );
    assert!(incomplete_item_label("other", "en_text's Power Converter").is_none());
}

pub(crate) fn resolve_name(text: &str, lookup: impl Fn(&str, &str) -> Option<String>) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('<') {
        let Some((tag, after)) = tail.split_once('>') else {
            break;
        };
        result.push_str(before);
        if let Some((kind, id)) = tag.split_once(" id=|") {
            let id = id.split('|').next().unwrap_or_default();
            let name = lookup(kind, id);
            result.push_str(name.as_deref().filter(|s| !s.contains('<')).unwrap_or(id));
        }
        rest = after;
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod localized_tests {
    #[test]
    fn item_titles_resolve_character_tags_without_recursing() {
        assert_eq!(
            super::resolve_name("<characterName id=|Bird|/> feather", |_, _| Some(
                "Blue".into()
            )),
            "Blue feather"
        );
        assert_eq!(
            super::resolve_name("<itemName id=|Loop|/>", |_, _| Some(
                "<itemName id=|Loop|/>".into()
            )),
            "Loop"
        );
    }
    #[test]
    fn empty_localized_history_does_not_hide_later_names() {
        use super::*;
        let mut data = vec![0; 8];
        data.extend([0, 3, 0, 0, 0, 0, 255, 0, 0, 0, 0]);
        data.extend(1u32.to_le_bytes());
        data.extend([0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
        for s in ["Names_Common", "second_TextData", "oven"] {
            data.extend(((s.len() + 1) as i32).to_le_bytes());
            data.extend(s.as_bytes());
            data.push(0);
        }
        data.extend(PACKAGE_TAG);
        let t = Table {
            names: vec!["first".into(), "second".into()],
            data,
        };
        let rows = text_rows(&t, "Names", 2, Reader::new(&t.data), true).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["second"], "oven");
        assert!(text_rows(&t, "Names", 2, Reader::new(&t.data), false).is_err());
    }

    #[test]
    fn recognises_game_translation_stubs_only() {
        for s in [
            " zh-hans text",
            "en-hant text",
            "de_Text",
            "pt-BR_Text",
            "ex Text",
            "ko TEXT",
        ] {
            assert!(super::placeholder(s), "{s}");
        }
        for s in [
            "",
            "Text",
            "Quest Text",
            "Ancient Text",
            "Go Text",
            "Change Text",
            "Skill Text",
            "Map_Text",
            "ex Texture",
            "zh--hans Text",
        ] {
            assert!(!super::placeholder(s), "{s}");
        }
    }
}
