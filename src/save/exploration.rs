//! Save-local progress and offline settings. Address properties by their
//! typed paths, never by offsets supplied from the UI. Unknown rows survive.
use super::{
    World,
    edit::Patches,
    gvas::{self, Fields, Tag},
    inventory::{self, Exchange},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    path::PathBuf,
};

#[path = "display.rs"]
mod display;
#[path = "exploration_guild.rs"]
mod guild;
pub use guild::camp_workers;
#[path = "exploration_index.rs"]
mod index;
#[path = "exploration_options.rs"]
mod options;
#[path = "exploration_pins.rs"]
mod pins;
#[path = "exploration_records.rs"]
mod records;
pub(super) fn mission_titles(g: &Game) -> BTreeMap<String, String> {
    records::labels(g, "DT_CharacterTeamMissionText", 10).unwrap_or_default()
}
#[path = "reward.rs"]
mod reward;
#[path = "reward_xp.rs"]
pub(super) mod reward_xp;

const MAP: &str = "マップ";
const LOCAL: &str = "ローカル";
const WORLD: &str = "ワールド";
const STATS: &str = "記録";
const ACH: &str = "実績";
const COUNT: i64 = 1_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Local,
    Player,
    Meta,
    Options,
    Level,
}

impl Source {
    fn schema(self) -> (&'static str, &'static str, u32) {
        match self {
            Self::Local => ("local", "/Script/Pal.PalLocalWorldSaveGame", 100),
            Self::Player => ("record", "/Script/Pal.PalWorldPlayerSaveGame", 100),
            Self::Meta => ("meta", "/Script/Pal.PalWorldBaseInfoSaveGame", 100),
            Self::Options => ("options", "/Script/Pal.PalWorldOptionSaveGame", 101),
            Self::Level => ("level", "/Script/Pal.PalWorldSaveGame", 100),
        }
    }
}

fn sources(w: &World, player: usize) -> Result<Vec<(Source, PathBuf)>> {
    let user = w
        .files
        .as_ref()
        .and_then(|f| f.players().nth(player))
        .context("プレイヤーの保存先が不明です")?;
    let mut paths = vec![
        (Source::Local, "LocalData.sav".into()),
        (Source::Player, user.to_owned()),
        (Source::Meta, "LevelMeta.sav".into()),
        (Source::Options, "WorldOption.sav".into()),
        (Source::Level, "Level.sav".into()),
    ];
    if let Some(files) = w.files.as_ref() {
        paths.retain(|(source, p)| {
            files.contains(p) && (*source != Source::Local || w.is_host(player))
        });
    }
    Ok(paths)
}

pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let mut out = vec![];
    if !w.is_host(player)
        && w.files
            .as_ref()
            .is_some_and(|f| f.contains(std::path::Path::new("LocalData.sav")))
    {
        out.push(Setting {
            category: None,
            key: "host_notice".into(),
            section: LOCAL.into(),
            name: "LocalData.sav".into(),
            value: "ホストの端末の記録".into(),
            detail: "マップとローカルの端末記録はホストを選ぶと編集できます。".into(),
            control: Control::ReadOnly,
        });
    }
    let empty = Updates::new();
    for (source, path) in sources(w, player)? {
        let result = w.setting_read(&empty, &path).and_then(|d| {
            parse(&d, source, g, mode, &Changes::new(), w, player).map(|doc| doc.entries)
        });
        match result {
            Ok(items) => out.extend(items),
            Err(err) => out.push(Setting {
                category: None,
                key: format!("{}/error", source.schema().0),
                section: "読み込みエラー".into(),
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                value: "".into(),
                detail: format!("{err:#}"),
                control: Control::ReadOnly,
            }),
        }
    }
    Ok(out)
}

impl World {
    /// Evaluate a proposed offline ruleset through the same serializer and
    /// parser as Apply. Do not stage a world edit just to inspect a preset.
    pub fn preview_rules(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        changes: &Changes,
    ) -> Result<Changes> {
        ensure!(player < self.profiles.len(), "プレイヤーが不明です");
        let input: Changes = changes
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("exploration/")?.to_owned(), v.clone())))
            .collect();
        let data = self.setting_read(&Updates::new(), std::path::Path::new("WorldOption.sav"))?;
        let doc = parse(&data, Source::Options, g, mode, &input, self, player)?;
        let bytes = doc.patch.finish(&data)?;
        let empty = Changes::new();
        let checked = parse(&bytes, Source::Options, g, mode, &empty, self, player)?;
        Ok(checked
            .entries
            .into_iter()
            .map(|f| (format!("exploration/{}", f.key), f.value))
            .collect())
    }
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let mut matched = 0;
    for (source, path) in sources(w, player)? {
        let prefix = format!("{}/", source.schema().0);
        let selected = changes
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .collect::<Vec<_>>();
        if selected.is_empty() {
            continue;
        }
        let d = w.setting_read(updates, &path)?;
        let doc = parse(&d, source, g, mode, changes, w, player)?;
        if !doc.presented.is_empty() {
            display::verify_party(w, player, &doc.presented, updates)?;
        }
        let after = doc.patch.finish(&d)?;
        let empty = Changes::new();
        let checked = parse(&after, source, g, mode, &empty, w, player)?;
        ensure!(
            doc.display_state == checked.display_state,
            "提示依頼の再読み込みで受注・会話・報酬・完了が一致しません"
        );
        let xp = doc.experience;
        if !doc.exchanges.is_empty() {
            xp.verify(&checked.experience)?;
        }
        let values = checked
            .entries
            .iter()
            .map(|s| (&s.key, s))
            .collect::<BTreeMap<_, _>>();
        for (key, value) in selected {
            let old = doc
                .entries
                .iter()
                .find(|s| s.key == *key)
                .context("対象の進捗項目がありません")?;
            let new = values
                .get(key)
                .context("再読み込みで進捗項目が消えました")?;
            if key == "options/Difficulty" {
                ensure!(
                    new.value == doc.difficulty.as_ref().unwrap_or(value).as_str(),
                    "{} の再読み込み結果が一致しません",
                    new.name
                );
            } else if key == "local/pins" {
                ensure!(
                    doc.pins.is_some() && doc.pins == checked.pins,
                    "追加・削除後のピンの再読み込み結果が一致しません"
                );
            } else if let Control::Fog(before) = &old.control {
                let Control::Fog(after) = &new.control else {
                    anyhow::bail!("霧の画像がありません")
                };
                before.verify(value, after)?;
            } else {
                ensure!(
                    new.value == display::result(key, value),
                    "{} の再読み込み結果が一致しません",
                    new.name
                );
            }
            matched += 1;
        }
        if !doc.exchanges.is_empty() {
            inventory::exchange(w, player, g, &doc.exchanges, updates)?;
        }
        w.setting_write(updates, &path, &after)?;
        if !doc.exchanges.is_empty() {
            xp.apply(w, player, g, updates)?;
        }
    }
    ensure!(matched == changes.len(), "存在しない進捗項目です");
    Ok(())
}

struct Document<'a> {
    world: &'a World,
    player: usize,
    pins: Option<Vec<u8>>,
    difficulty: Option<String>,
    presented: Vec<usize>,
    display_state: BTreeMap<char, (usize, bool, i32)>,
    data: &'a [u8],
    source: Source,
    game: &'a Game,
    mode: Mode,
    changes: &'a Changes,
    entries: Vec<Setting>,
    exchanges: Vec<Exchange>,
    experience: reward_xp::Experience,
    patch: Patches,
}

fn parse<'a>(
    d: &'a [u8],
    source: Source,
    g: &'a Game,
    mode: Mode,
    changes: &'a Changes,
    world: &'a World,
    player: usize,
) -> Result<Document<'a>> {
    let actor = world.profiles[player].user;
    let (_, class, version) = source.schema();
    let top = gvas::open(d, class)?;
    ensure!(
        top.integer(d, "Version")? == version,
        "対象外のバージョンです"
    );
    let mut doc = Document {
        world,
        player,
        pins: None,
        difficulty: None,
        presented: Vec::new(),
        display_state: BTreeMap::new(),
        data: d,
        source,
        game: g,
        mode,
        changes,
        entries: vec![],
        exchanges: vec![],
        experience: reward_xp::Experience::default(),
        patch: Patches::default(),
    };
    match source {
        Source::Player => {
            let save = top.get("SaveData", "StructProperty:PalWorldPlayerSaveData")?;
            let f = save.fields(d)?;
            ensure!(
                f.guid(d, "PlayerUId")? == actor,
                "記録の所有者が一致しません"
            );
            if let Some(record) = f.optional(
                "RecordData",
                "StructProperty:PalLoggedinPlayerSaveDataRecordData",
            )? {
                let fields = record.fields(d)?;
                doc.records(&fields)?;
                let journal_delta = doc.display_requests(&fields, &f)?;
                doc.reward_experience(&fields)?;
                doc.patch.resize(record, doc.patch.delta - journal_delta)?;
                doc.patch.resize(save, doc.patch.delta)?;
            }
        }
        Source::Local => {
            let tag = top.get("SaveData", "StructProperty:PalLocalSaveData")?;
            doc.local(&tag.fields(d)?)?;
            doc.patch.resize(tag, doc.patch.delta)?;
        }
        Source::Options => {
            let outer = top.get("OptionWorldData", "StructProperty:PalOptionWorldSaveData")?;
            let f = outer.fields(d)?;
            let settings = f.get("Settings", "StructProperty:PalOptionWorldSettings")?;
            doc.options(&settings.fields(d)?)?;
            doc.patch.resize(settings, doc.patch.delta)?;
            doc.patch.resize(outer, doc.patch.delta)?;
        }
        Source::Level => {
            let tag = top.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
            let world = tag.fields(d)?;
            if let Some(time) =
                world.optional("GameTimeSaveData", "StructProperty:PalGameTimeSaveData")?
            {
                doc.time(&time.fields(d)?, &world)?;
            }
            // A mismatched optional section should not hide unrelated records.
            let start = doc.entries.len();
            if let Err(err) = doc.guilds(&world, actor) {
                if changes.keys().any(|key| {
                    key.starts_with("level/")
                        && !matches!(key.as_str(), "level/Hour" | "level/Minute")
                }) {
                    return Err(err);
                }
                doc.entries.truncate(start);
                doc.add(
                    "拠点・ギルド",
                    "guild/unavailable",
                    "所属情報の形式を確認できません",
                    format!("{err:#}"),
                    "",
                    Control::ReadOnly,
                )?;
            }
            doc.directory(&world)?;
            doc.patch.resize(tag, doc.patch.delta)?;
        }
        Source::Meta => {
            let meta = top.get("SaveData", "StructProperty:PalWorldBaseInfoSaveData")?;
            let fields = meta.fields(d)?;
            let tag = fields.get("WorldName", "StrProperty")?;
            if let Some(text) = doc.add(
                WORLD,
                "WorldName",
                "ワールド名",
                "ワールド一覧の表示名",
                tag.text(d)?,
                Control::Text(32),
            )? {
                ensure!(!text.trim().is_empty(), "ワールド名は空欄にできません");
                doc.text(tag, &text)?;
            }
            doc.patch.resize(meta, doc.patch.delta)?;
            if let Some(t) = fields.optional("InGameDay", "IntProperty")? {
                doc.add(
                    WORLD,
                    "InGameDay",
                    "経過日数",
                    "日時と連動する記録",
                    i32::from_le_bytes(t.value(d)?),
                    Control::ReadOnly,
                )?;
            }
        }
    }
    Ok(doc)
}

fn number(min: i64, max: i64) -> Control {
    Control::Number { min, max, step: 1 }
}
fn encoded(value: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if value.is_ascii() {
        out.extend((value.len() as i32 + 1).to_le_bytes());
        out.extend(value.as_bytes());
        out.push(0);
    } else {
        out.extend((-(value.encode_utf16().count() as i32 + 1)).to_le_bytes());
        out.extend(value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    out
}

impl Document<'_> {
    fn gated(&self, restricted: bool, control: Control) -> Control {
        if restricted && self.mode == Mode::Normal {
            Control::ReadOnly
        } else {
            control
        }
    }
    fn add(
        &mut self,
        section: &str,
        id: &str,
        name: impl Into<String>,
        detail: impl Into<String>,
        value: impl ToString,
        control: Control,
    ) -> Result<Option<String>> {
        let key = format!("{}/{}", self.source.schema().0, id);
        let detail = detail.into();
        let field = Setting {
            category: None,
            section: section.into(),
            key,
            name: name.into(),
            detail,
            value: value.to_string(),
            control,
        };
        let next = self.changes.get(&field.key).filter(|v| **v != field.value);
        if let Some(v) = next {
            field.check(v)?;
        }
        self.entries.push(field);
        Ok(next.cloned())
    }
    fn text(&mut self, tag: &Tag, value: &str) -> Result<()> {
        let data = encoded(value);
        self.patch
            .resize(tag, data.len() as isize - tag.body.len() as isize)?;
        self.patch.replace(tag.body.clone(), data);
        Ok(())
    }
    fn flag(
        &mut self,
        f: &Fields,
        section: &str,
        key: &str,
        label: &str,
        gate: bool,
    ) -> Result<()> {
        if let Some(t) = f.optional(key, "BoolProperty")? {
            let info = if gate {
                format!("{key}　Extended mode 専用")
            } else {
                key.to_owned()
            };
            if let Some(v) = self.add(
                section,
                key,
                label,
                info,
                u8::from(t.flag),
                self.gated(gate, Control::Toggle),
            )? {
                ensure!(
                    !gate || self.mode == Mode::Cheat,
                    "{} の変更には Extended mode が必要です",
                    label
                );
                let offset = t.size_offset + 8;
                self.patch.replace(offset..offset + 1, vec![v.parse()?]);
            }
        }
        Ok(())
    }
    fn time(&mut self, f: &Fields, world: &Fields) -> Result<()> {
        if let Some(t) = f.optional("GameDateTimeTicks", "Int64Property")? {
            const MINUTE: i64 = 600_000_000;
            let ticks = i64::from_le_bytes(t.value(self.data)?);
            ensure!(ticks >= 0, "ゲーム内日時が範囲外です");
            let minute = ticks / MINUTE;
            let mut delta = 0;
            for (k, label, cur, max, factor) in [
                ("Hour", "ゲーム内時刻・時", minute / 60 % 24, 23, 60),
                ("Minute", "ゲーム内時刻・分", minute % 60, 59, 1),
            ] {
                if let Some(v) = self.add(
                    WORLD,
                    k,
                    label,
                    "経過日数とダンジョン再出現の残り時間を維持。野外イベントの待ち時間は変わります。Extended mode 専用",
                    cur,
                    self.gated(true, number(0, max)),
                )? {
                    ensure!(
                        self.mode == Mode::Cheat,
                        "時刻の変更には Extended mode が必要です"
                    );
                    delta += (v.parse::<i64>()? - cur) * factor * MINUTE;
                }
            }
            if delta != 0 {
                let value = ticks
                    .checked_add(delta)
                    .context("時刻の上限を超えました")?
                    .max(1);
                super::events::shift_dungeon_clocks(
                    self.data,
                    world,
                    ticks,
                    value,
                    &mut self.patch,
                )?;
                self.patch
                    .replace(t.body.clone(), value.to_le_bytes().to_vec());
            }
        }
        Ok(())
    }

    fn local(&mut self, f: &Fields) -> Result<()> {
        let d = self.data;
        if let Some(map) = f.optional(
            "WorldMapUISaveDataMap",
            "MapProperty:NameProperty:StructProperty",
        )? {
            let (count, mut r) = map.map(d)?;
            let mut seen = HashSet::new();
            for _ in 0..count {
                let name = r.string()?;
                ensure!(seen.insert(name.to_lowercase()), "マップの重複です");
                let fields = r.fields()?;
                let (label, side) = match name.as_str() {
                    "MainMap" => ("メインマップ", 1024),
                    "Tree" => ("世界樹", 512),
                    _ => continue,
                };
                let mask = fields.get("MaskTextureData", "ArrayProperty:ByteProperty")?;
                let mut raw = mask.raw(d)?;
                let offset = raw.offset();
                let bytes = raw.take(side * side * 4)?;
                raw.done()?;
                let mask = std::sync::Arc::new(super::atlas::fog::Mask::read(side, bytes)?);
                let detail = format!(
                    "霧のない範囲 {:.1}%　地図の表示のみ。移動先や達成記録は維持",
                    mask.percent()
                );
                if let Some(value) = self.add(
                    MAP,
                    &format!("mask/{name}"),
                    format!("{label}の霧"),
                    detail,
                    mask.state(),
                    Control::Fog(mask.clone()),
                )? {
                    self.patch
                        .replace(offset..offset + bytes.len(), mask.render(&value)?);
                }
            }
            r.done()?;
        }
        for (k, name) in [
            ("Local_ShowSkyIslandCloudOnWorldMapUI", "空島の雲を表示"),
            ("Local_bCheckedGameClearRecord", "クリア記録を確認済み"),
            ("Local_IsBuildMenuChecked", "建築メニュー確認済み"),
            (
                "bUnlockedBlueprintCategoryInBuildMenu",
                "建築メニューの設計図タブ",
            ),
        ] {
            self.flag(
                f,
                if k.contains("Cloud") { MAP } else { LOCAL },
                k,
                name,
                false,
            )?;
        }
        for (k, name) in [
            ("Local_PlayTime", "プレイ時間・内部値"),
            ("Local_DoctorLastSurgiDay", "最終手術日"),
        ] {
            if let Some(t) = f.optional(k, "IntProperty")? {
                let val = i32::from_le_bytes(t.value(d)?);
                if let Some(v) = self.add(
                    LOCAL,
                    k,
                    name,
                    format!("{k}　Extended mode 専用"),
                    val,
                    self.gated(true, number(0, i32::MAX as i64)),
                )? {
                    ensure!(
                        self.mode == Mode::Cheat,
                        "時間の変更には Extended mode が必要です"
                    );
                    self.patch
                        .replace(t.body.clone(), v.parse::<i32>()?.to_le_bytes().to_vec());
                }
            }
        }
        self.pins(f)?;
        if let Some(list) =
            f.optional("Local_CustomMarkerSaveData", "ArrayProperty:StructProperty")?
        {
            let (count, mut r) = list.reader(d).struct_array(
                "Local_CustomMarkerSaveData",
                "StructProperty:PalCustomMarkerSaveData",
            )?;
            for i in 1..=count {
                let marker = r.fields()?;
                if let Some(t) = marker.optional("IconType", "IntProperty")? {
                    let val = i32::from_le_bytes(t.value(d)?);
                    if let Some(v) = self.add(
                        MAP,
                        &format!("marker/{i}/type"),
                        format!("ピン {i}・種類"),
                        "アイコン番号",
                        val,
                        number(0, i64::from(super::atlas::pins::KINDS) - 1),
                    )? {
                        self.patch
                            .replace(t.body.clone(), v.parse::<i32>()?.to_le_bytes().to_vec());
                    }
                }
                if let Some(t) = marker.optional("IconLocation", "StructProperty:Vector")? {
                    let coordinates = t.value::<24>(d)?;
                    for (j, axis) in ["X", "Y"].into_iter().enumerate() {
                        let v = f64::from_le_bytes(coordinates[8 * j..8 * j + 8].try_into()?);
                        if !v.is_finite() {
                            continue;
                        }
                        if let Some(s) = self.add(
                            MAP,
                            &format!("marker/{i}/{axis}"),
                            format!("ピン {i}・{axis}"),
                            "ワールド座標（cm）",
                            v.round() as i64,
                            number(-2_000_000, 2_000_000),
                        )? {
                            let offset = t.body.start + j * 8;
                            self.patch.replace(
                                offset..offset + 8,
                                s.parse::<f64>()?.to_le_bytes().to_vec(),
                            );
                        }
                    }
                }
            }
            r.done()?;
        }
        if let Some(list) = f.optional(
            "Local_TutorialTriggerSaveData",
            "ArrayProperty:StructProperty",
        )? {
            let (count, mut r) = list.reader(d).struct_array(
                "Local_TutorialTriggerSaveData",
                "StructProperty:PalTutorialTriggerSaveData",
            )?;
            // The game's own tip text, without its key pictures, names each.
            let tips: std::collections::HashMap<String, String> = self
                .game
                .assets
                .data_table("DT_TutorialMessage_Text")
                .map(|t| {
                    t.rows
                        .iter()
                        .filter_map(|(k, v)| {
                            Some((
                                k.to_ascii_lowercase(),
                                v.get("TextData")?.text()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let objects = self
                .game
                .assets
                .texts("DT_MapObjectNameText")
                .unwrap_or_default();
            let ui = self
                .game
                .assets
                .texts("DT_UI_Common_Text")
                .unwrap_or_default();
            // A trigger row names the tip it shows.
            let triggers: std::collections::HashMap<String, String> = self
                .game
                .assets
                .data_table("DT_TutorialTriggerCondtion")
                .map(|t| {
                    t.rows
                        .iter()
                        .filter_map(|(k, v)| {
                            Some((
                                k.to_ascii_lowercase(),
                                v.get("MsgId")?.text()?.to_ascii_lowercase(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            for i in 1..=count {
                let entry = r.fields()?;
                if let Some(t) = entry.optional("Checked", "BoolProperty")? {
                    let topic = entry.get("TutorialMsg", "NameProperty")?.text(d)?;
                    let low = topic.to_ascii_lowercase();
                    let name = tips
                        .get(&low)
                        .or_else(|| tips.get(triggers.get(&low)?))
                        .map(|t| {
                            plain_tip(t, |tag, key| {
                                let id = key.to_ascii_lowercase();
                                match tag {
                                    "itemName" => self.game.assets.item(key),
                                    "MapObjectName" => {
                                        objects.get(&format!("mapobject_name_{id}")).cloned()
                                    }
                                    "uiCommon" => ui.get(&id).cloned(),
                                    "keyGuideIcon" => Some(format!(
                                        "[{}]",
                                        crate::i18n::text(match key {
                                            "OpenConstructionMenu" => "建築",
                                            "ThrowObject" => "スフィア投げ",
                                            "Interact_1" => "調べる",
                                            "Jump" => "ジャンプ",
                                            "OpenCharacterMenu" => "インベントリ",
                                            "ThrowPal" => "パル召喚",
                                            "Reload" => "リロード",
                                            "ChangeWeaponNext_GamePad" => "武器切替",
                                            _ => "操作",
                                        })
                                    )),
                                    _ => None,
                                }
                            })
                        })
                        .filter(|t| !t.is_empty())
                        .map_or_else(
                            || format!("チュートリアル {i}"),
                            |t| format!("チュートリアル　{t}"),
                        );
                    if let Some(v) = self.add(
                        LOCAL,
                        &format!("tutorial/{i}"),
                        name,
                        topic,
                        u8::from(t.flag),
                        Control::Toggle,
                    )? {
                        let off = t.size_offset + 8;
                        self.patch.replace(off..off + 1, vec![v.parse()?]);
                    }
                }
            }
            r.done()?;
        }
        let bosses = self.game.assets.boss_species().unwrap_or_default();
        let points = self
            .game
            .assets
            .texts("DT_MapRespawnPointInfoText")
            .unwrap_or_default();
        for (k, title, ty) in [
            ("Local_ActivateOtomoCount", "手持ちから召喚", Kind::EnumInt),
            ("Local_PalEncountFlag", "遭遇", Kind::EnumBool),
            ("Local_NoteCheckedFlag", "手記を確認", Kind::Flag),
            ("Local_ShowedCutsceneFlag", "ムービー再生", Kind::Flag),
            ("Local_HiddenLocationFlagMap", "場所を非表示", Kind::Flag),
            ("Local_WarpPointUnlockFlag", "ワープポイント", Kind::Flag),
            ("Local_NewUnlockedBuilds", "新しい建築", Kind::Int),
            ("Local_NewUnlockedTechs", "テクノロジーの新着", Kind::Flag),
        ] {
            let section = if k.contains("Location") || k.contains("Warp") {
                MAP
            } else {
                LOCAL
            };
            for (seq, entry) in rows(d, f, k, ty)?.into_iter().enumerate() {
                let label = if ty.is_enum() {
                    self.game
                        .assets
                        .character(entry.id.trim_start_matches("EPalTribeID::"), None)
                } else if k == "Local_HiddenLocationFlagMap" || k == "Local_WarpPointUnlockFlag" {
                    let key = entry.id.to_ascii_lowercase();
                    points
                        .get(&key)
                        .cloned()
                        .or_else(|| {
                            bosses
                                .get(&key)
                                .and_then(|id| self.game.assets.character(id, None))
                        })
                        .or_else(|| Some(format!("地点 {}", seq + 1)))
                } else {
                    None
                }
                .unwrap_or_else(|| entry.id.clone());
                let control = if ty.is_bool() {
                    Control::Toggle
                } else {
                    number(
                        0,
                        if k == "Local_NewUnlockedBuilds" {
                            1
                        } else {
                            COUNT.max(i64::from(entry.value))
                        },
                    )
                };
                if let Some(val) = self.add(
                    section,
                    &format!("{k}/{}", entry.id),
                    format!("{title}・{label}"),
                    entry.id.clone(),
                    entry.value,
                    control,
                )? {
                    self.patch.replace(entry.span, bytes(ty, val.parse()?));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Int,
    EnumInt,
    Flag,
    EnumBool,
}
impl Kind {
    fn is_bool(self) -> bool {
        matches!(self, Self::Flag | Self::EnumBool)
    }
    fn is_enum(self) -> bool {
        matches!(self, Self::EnumInt | Self::EnumBool)
    }
    fn tag(self) -> &'static str {
        match self {
            Self::Int => "MapProperty:NameProperty:IntProperty",
            Self::EnumInt => "MapProperty:EnumProperty:IntProperty",
            Self::Flag => "MapProperty:NameProperty:BoolProperty",
            Self::EnumBool => "MapProperty:EnumProperty:BoolProperty",
        }
    }
}

pub(super) struct Entry {
    pub(super) id: String,
    pub(super) value: i32,
    pub(super) span: Range<usize>,
}
pub(super) fn rows(d: &[u8], fields: &Fields, key: &str, kind: Kind) -> Result<Vec<Entry>> {
    let Some(tag) = fields.optional(key, kind.tag())? else {
        return Ok(vec![]);
    };
    let (count, mut r) = tag.map(d)?;
    let mut entries = Vec::with_capacity(count);
    let mut seen = HashSet::new();
    for _ in 0..count {
        let id = r.string()?;
        ensure!(
            !id.is_empty() && seen.insert(id.to_lowercase()),
            "{} のキーが空または重複しています",
            key
        );
        let offset = r.offset();
        let value = if kind.is_bool() {
            let bit = r.take(1)?[0];
            ensure!(bit <= 1, "{} のフラグ値が不正です", key);
            bit as i32
        } else {
            i32::from_le_bytes(r.take(4)?.try_into()?)
        };
        entries.push(Entry {
            id,
            value,
            span: offset..r.offset(),
        });
    }
    r.done()?;
    Ok(entries)
}
fn bytes(ty: Kind, value: i32) -> Vec<u8> {
    if ty.is_bool() {
        vec![value as u8]
    } else {
        value.to_le_bytes().to_vec()
    }
}

/// A tutorial tip's first line with its inline tags taken out; a key
/// picture reads as 「キー」.
fn plain_tip(text: &str, resolve: impl Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((prefix, tail)) = rest.split_once('<') {
        out.push_str(prefix);
        let Some((tag, next)) = tail.split_once('>') else {
            rest = tail;
            break;
        };
        rest = next;
        if let Some((kind, params)) = tag.split_once(" id=")
            && let Some(id) = params.split('|').nth(1)
        {
            out.push_str(&resolve(kind, id).unwrap_or_else(|| id.to_owned()));
        }
    }
    out.push_str(rest);
    out.replace('|', "")
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn tutorial_preserves_tag_contents_and_following_lines() {
    assert_eq!(
        plain_tip(
            "<itemName id=|a|/> and <uiCommon id=|b|/>\r\nmore",
            |_, id| Some(id.to_uppercase())
        ),
        "A and B more"
    );
}
