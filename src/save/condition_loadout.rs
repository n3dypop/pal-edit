//! Host-side Otomo presets. Resolve every live slot by its instance key;
//! never use a preset's cached appearance or stats as a source of truth.
use super::*;

const LIST: &str = "Local_OtomoLoadoutSaveData";
const GROUP: &str = "StructProperty:PalOtomoLoadoutData";
const ROW: &str = "StructProperty:PalOtomoLoadoutElementData";
const HANDLE: &str = "StructProperty:PalInstanceID";
const GUID: &str = "StructProperty:Guid";
const MAX_SETS: usize = 30; // MaxOtomoLoadoutCount.
const LEN: usize = 5;
type Slots = [Option<usize>; LEN];

struct Card<'a> {
    raw: &'a [u8],
    title: String,
    slots: Slots,
    valid: bool,
}

struct Registry<'a> {
    source: &'a Parsed,
    uid: Guid,
    by_id: HashMap<Guid, usize>,
    party: Slots,
    can_save: bool,
}

impl<'a> Registry<'a> {
    fn new(
        form: &Form<'_>,
        source: &'a Parsed,
        player: usize,
        uid: Guid,
        level: &[u8],
    ) -> Result<Self> {
        let mut by_id = HashMap::new();
        let mut party = [None; LEN];
        let mut good = true;
        for (i, pal) in source.pals.iter().enumerate() {
            if pal.player != Some(player)
                || !matches!(pal.location, Location::Party | Location::Box)
            {
                continue;
            }
            let allowed = form.eligible(pal)
                && source.layouts[i].fields.guid(level, "OwnerPlayerUId")? == uid;
            if pal.location == Location::Party {
                let j = pal
                    .slot
                    .checked_sub(1)
                    .map(|j| j as usize)
                    .context("手持ちの番号が不明です")?;
                ensure!(
                    j < LEN && party[j].replace(i).is_none(),
                    "手持ちの枠に重複または範囲外があります"
                );
                good &= allowed;
            }
            if allowed {
                ensure!(
                    by_id.insert(pal.instance, i).is_none(),
                    "候補の個体IDが重複しています"
                );
            }
        }
        let can_save = good && party.iter().any(Option::is_some);
        Ok(Self {
            source,
            uid,
            by_id,
            party,
            can_save,
        })
    }

    fn read<'d>(&self, d: &'d [u8], outer: Option<&Tag>) -> Result<Vec<Card<'d>>> {
        let Some(tag) = outer else { return Ok(vec![]) };
        let (count, mut rows) = tag.reader(d).struct_array(LIST, GROUP)?;
        ensure!(count <= MAX_SETS, "手持ちプリセットの件数が想定外です");
        let mut result = Vec::with_capacity(count);
        for _ in 0..count {
            let start = rows.offset();
            let card = rows.fields()?;
            let title = card
                .optional("PresetName", "StrProperty")?
                .map(|t| t.text(d))
                .transpose()?
                .unwrap_or_default();
            let (n, mut items) = card
                .get("LoadoutPals", ARRAY)?
                .reader(d)
                .struct_array("LoadoutPals", ROW)?;
            ensure!(n <= LEN, "手持ちプリセットの枠数が想定外です");
            let mut valid = n == LEN
                && card.map.len() == 2
                && card.map.contains_key("PresetName")
                && title.encode_utf16().count() <= 24
                && !title.contains(['<', '>'])
                && !title.chars().any(char::is_control);
            let mut slots = [None; LEN];
            let mut unique = HashSet::new();
            for item in &mut slots[..n] {
                let slot = items.fields()?;
                valid &= slot.map.keys().all(|k| {
                    matches!(k.as_str(), "PalInstanceID" | "SaveParameter" | "ValidState")
                });
                if !slot.flag("ValidState")? {
                    continue;
                }
                let pair = slot.get("PalInstanceID", HANDLE)?.fields(d)?;
                let instance = pair.guid(d, "InstanceId")?;
                let Some(&i) = self.by_id.get(&instance) else {
                    valid = false;
                    continue;
                };
                let cache = slot.get("SaveParameter", PARAM)?.fields(d)?;
                valid &= unique.insert(instance)
                    && pair.guid(d, "PlayerUId")? == self.source.layouts[i].uid
                    && cache.guid(d, "OwnerPlayerUId")? == self.uid
                    && cache.get("CharacterID", "NameProperty")?.text(d)? == self.source.pals[i].id;
                *item = Some(i);
            }
            items.done()?;
            result.push(Card {
                raw: &d[start..rows.offset()],
                title,
                slots,
                valid,
            });
        }
        rows.done()?;
        Ok(result)
    }

    fn encode(&self, level: &[u8], slots: Slots, title: &str) -> Vec<u8> {
        let name = if title.is_empty() {
            vec![0; 4]
        } else {
            text(title)
        };
        let mut card = tag_bytes("PresetName", "StrProperty", &name);
        let mut items = vec![];
        for idx in slots {
            let (user, instance) = idx
                .map(|i| (self.source.layouts[i].uid, self.source.pals[i].instance))
                .unwrap_or(([0; 16], [0; 16]));
            let mut handle = tag_bytes("PlayerUId", GUID, &user);
            handle.extend(tag_bytes("InstanceId", GUID, &instance));
            handle.extend(tag_bytes("DebugName", "StrProperty", &[0; 4]));
            handle.extend(text("None"));
            items.extend(tag_bytes("PalInstanceID", HANDLE, &handle));
            if let Some(i) = idx {
                items.extend(tag_bytes(
                    "SaveParameter",
                    PARAM,
                    &level[self.source.layouts[i].parameter.body.clone()],
                ));
                items.extend(tag_bytes("ValidState", FLAG, &[]));
            } else {
                items.extend(tag_bytes("SaveParameter", PARAM, &text("None")));
                let mut off = tag_bytes("ValidState", FLAG, &[]);
                let flag = off.len() - 2;
                off[flag] = 0;
                items.extend(off);
            }
            items.extend(text("None"));
        }
        let mut array = (LEN as u32).to_le_bytes().to_vec();
        array.extend(tag_bytes("LoadoutPals", ROW, &items));
        card.extend(tag_bytes("LoadoutPals", ARRAY, &array));
        card.extend(text("None"));
        card
    }
}

pub(super) fn manage(
    form: &mut Form<'_>,
    d: &[u8],
    level: &[u8],
    source: &Parsed,
    player: usize,
    uid: Guid,
) -> Result<Option<Vec<u8>>> {
    let top = gvas::open(d, "/Script/Pal.PalLocalWorldSaveGame")?;
    let root = top.get("SaveData", "StructProperty:PalLocalSaveData")?;
    let fields = root.fields(d)?;
    let outer = fields.optional(LIST, ARRAY)?;
    let reg = Registry::new(form, source, player, uid, level)?;
    let cards = reg.read(d, outer)?;
    let len = cards.len();
    let mut action = None;
    let options = || vec![(EMPTY.into(), "変更なし".into())];
    if len < MAX_SETS {
        let mut opts = options();
        if reg.can_save {
            opts.push(("party".into(), "現在の手持ちを登録".into()))
        }
        opts.push(("empty".into(), "空の 5 枠を追加".into()));
        for (i, card) in cards.iter().enumerate().filter(|(_, c)| c.valid) {
            opts.push((
                format!("copy/{i}"),
                format!("セット {} を複製　{}", i + 1, card.title),
            ));
        }
        action = form
            .add(
                PRESET,
                "preset/manage/add",
                &format!("セットを追加　{len} / {MAX_SETS}"),
                "実際の手持ちは変わりません",
                EMPTY,
                Control::Choice(Arc::new(opts)),
            )?
            .map(|v| (len, v));
    }
    for (i, c) in cards.iter().enumerate() {
        let mut opts = options();
        if c.valid {
            if reg.can_save {
                opts.push(("party".into(), "現在の手持ちで上書き".into()));
            }
            if c.slots.iter().any(Option::is_some) {
                if reg.party != c.slots {
                    opts.push((
                        "deploy".into(),
                        "登録した編成に切替（外れる個体はボックスへ）".into(),
                    ));
                }
                opts.push(("sync".into(), "登録した個体の情報を更新".into()));
            }
            if i > 0 && cards[i - 1].valid {
                opts.push(("up".into(), "前のセットと入れ替え".into()));
            }
            if i + 1 < len && cards[i + 1].valid {
                opts.push(("down".into(), "次のセットと入れ替え".into()));
            }
            opts.push(("delete".into(), "セットを削除（個体は維持）".into()));
        }
        let n = c.slots.iter().flatten().count();
        let (control, detail) = if c.valid {
            (Control::Choice(Arc::new(opts)), "セット操作は 1 件ずつ反映")
        } else {
            (Control::ReadOnly, "登録情報・所有者を照合できません")
        };
        let j = i + 1;
        if let Some(v) = form.add(
            PRESET,
            &format!("preset/manage/{j}"),
            &format!(
                "セット {j}　{}　{n} 体",
                if c.title.is_empty() {
                    "名称未設定"
                } else {
                    &c.title
                }
            ),
            detail,
            EMPTY,
            control,
        )? {
            action = Some((i, v));
        }
    }

    let Some((i, op)) = action else {
        return Ok(None);
    };
    let mut next = cards.iter().map(|c| c.raw.to_vec()).collect::<Vec<_>>();
    if i == len {
        let value = match op.as_str() {
            "party" => reg.encode(level, reg.party, ""),
            "empty" => reg.encode(level, [None; LEN], ""),
            _ => {
                let idx = op
                    .strip_prefix("copy/")
                    .context("複製元を確認できません")?
                    .parse::<usize>()?;
                let src = cards.get(idx).context("複製元が不明です")?;
                reg.encode(level, src.slots, &src.title)
            }
        };
        next.push(value);
    } else {
        let c = &cards[i];
        match op.as_str() {
            "party" => next[i] = reg.encode(level, reg.party, &c.title),
            "sync" => next[i] = reg.encode(level, c.slots, &c.title),
            "up" => next.swap(i, i - 1),
            "down" => next.swap(i, i + 1),
            "delete" => {
                next.remove(i);
            }
            _ => anyhow::bail!("対応していないセット操作です"),
        }
    }
    ensure!(next.len() <= MAX_SETS, "プリセットの上限を超えます");
    let mut patch = Patches::default();
    if let Some(tag) = outer {
        let (_, inner) = tag.reader(d).array_tag(LIST, GROUP)?;
        patch.replace(
            tag.body.start..tag.body.start + 4,
            (next.len() as u32).to_le_bytes().to_vec(),
        );
        replace(&mut patch, &inner, next.concat())?;
        patch.resize(tag, patch.delta)?;
    } else {
        let mut list = (next.len() as u32).to_le_bytes().to_vec();
        list.extend(tag_bytes(LIST, GROUP, &next.concat()));
        patch.replace(
            fields.terminator..fields.terminator,
            tag_bytes(LIST, ARRAY, &list),
        );
    }
    patch.resize(root, patch.delta)?;
    let after = patch.finish(d)?;
    ensure!(after != d, "すでに同じ編成が登録されています");
    let parsed = gvas::open(&after, "/Script/Pal.PalLocalWorldSaveGame")?
        .get("SaveData", "StructProperty:PalLocalSaveData")?
        .fields(&after)?;
    let check = reg.read(&after, parsed.optional(LIST, ARRAY)?)?;
    ensure!(
        check.len() == next.len() && check.iter().zip(&next).all(|(a, b)| a.raw == b),
        "セットの再照合に失敗しました"
    );
    Ok(Some(after))
}

pub(crate) fn deploy(w: &World, g: &Game, player: usize, mode: Mode, n: usize) -> Result<World> {
    ensure!(
        with_local(w, player) && n > 0 && w.copies.is_empty(),
        "ホストのワールドを確認してください"
    );
    let level = w.setting_read(&Updates::new(), Path::new(files::LEVEL))?;
    let parsed = parse(w, &level)?;
    ensure!(
        w.pals.starts_with(&parsed.pals),
        "手持ち・ボックスの対応が変わりました"
    );
    let local = w.setting_read(&Updates::new(), Path::new("LocalData.sav"))?;
    let fields = gvas::open(&local, "/Script/Pal.PalLocalWorldSaveGame")?
        .get("SaveData", "StructProperty:PalLocalSaveData")?
        .fields(&local)?;
    let menu = super::food_buffs::Menu::load(g)?;
    let form = Form {
        box_cap: super::box_cap(w, player, &parsed),
        mode,
        game: g,
        food: &menu,
        changes: &Changes::new(),
        fields: vec![],
    };
    let reg = Registry::new(&form, &parsed, player, w.profiles[player].user, &level)?;
    let cards = reg.read(&local, fields.optional(LIST, ARRAY)?)?;
    let chosen = cards
        .get(n - 1)
        .filter(|c| c.valid)
        .context("編成の登録を確認できません")?;
    w.deploy_party(g, mode, player, chosen.slots)
}
