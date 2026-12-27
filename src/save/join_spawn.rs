//! Insert fresh level-one quest rewards through the same roster / box /
//! guild writer as ordinary moves. No player-trained save row is cloned.
use super::*;
use rand::Rng;
use std::time::{SystemTime, UNIX_EPOCH};

fn list(values: &[String]) -> Vec<u8> {
    let mut payload = (values.len() as u32).to_le_bytes().to_vec();
    for value in values {
        payload.extend(text_value(value));
    }
    payload
}

fn empty_points(key: &str, extra: bool) -> Vec<u8> {
    let mut data = vec![];
    let mut count = 0u32;
    for label in [
        "最大HP",
        "最大SP",
        "攻撃力",
        "所持重量",
        "捕獲率",
        "作業速度",
    ] {
        if extra && label == "捕獲率" {
            continue;
        }
        data.extend(tag_bytes("StatusName", "NameProperty", &text_value(label)));
        data.extend(tag_bytes("StatusPoint", "IntProperty", &[0; 4]));
        data.extend(END);
        count += 1;
    }
    let mut array = count.to_le_bytes().to_vec();
    array.extend(tag_bytes(key, "StructProperty:PalGotStatusPoint", &data));
    tag_bytes(key, ARRAY, &array)
}

fn spawn_params(pal: &Pal, owner: Guid, container: Guid, ticks: u64, hp: i64) -> Vec<u8> {
    let mut data = tag_bytes("CharacterID", "NameProperty", &text_value(&pal.id));
    if let Some(id) = &pal.npc {
        data.extend(tag_bytes("UniqueNPCID", "NameProperty", &text_value(id)));
    }
    let s = &pal.stats;
    if let Some(level) = s.level {
        data.extend(tag_bytes("Level", "ByteProperty:None", &[level]));
    }
    if let Some(exp) = s.exp {
        data.extend(tag_bytes("Exp", "Int64Property", &exp.to_le_bytes()));
    }
    if !s.training.gender.is_empty() {
        data.extend(tag_bytes(
            "Gender",
            training::GENDER,
            &text_value(&s.training.gender),
        ));
    }
    data.extend(tag_bytes(
        "EquipWaza",
        "ArrayProperty:EnumProperty",
        &list(&pal.stats.equipped),
    ));
    if !s.learned.is_empty() {
        data.extend(tag_bytes(
            "MasteredWaza",
            "ArrayProperty:EnumProperty",
            &list(&s.learned),
        ));
    }
    let mut health = tag_bytes("Value", "Int64Property", &hp.to_le_bytes());
    health.extend(END);
    data.extend(tag_bytes("Hp", "StructProperty:FixedPoint64", &health));
    for (name, iv) in IV.into_iter().zip(pal.stats.iv) {
        if let Some(iv) = iv {
            data.extend(tag_bytes(name, "ByteProperty:None", &[iv]));
        }
    }
    if !pal.stats.passives.is_empty() {
        data.extend(tag_bytes(
            "PassiveSkillList",
            "ArrayProperty:NameProperty",
            &list(&pal.stats.passives),
        ));
    }
    if !matches!(pal.location, Location::Camp(_)) {
        data.extend(tag_bytes(
            "OwnedTime",
            "StructProperty:DateTime",
            &ticks.to_le_bytes(),
        ));
        data.extend(tag_bytes("OwnerPlayerUId", GUID, &owner));
    }
    let mut previous = 1u32.to_le_bytes().to_vec();
    previous.extend(tag_bytes("OldOwnerPlayerUIds", GUID, &owner));
    data.extend(tag_bytes("OldOwnerPlayerUIds", ARRAY, &previous));
    data.extend(tag_bytes(
        "SlotId",
        "StructProperty:PalCharacterSlotId",
        &slot_fields(
            container,
            if archive(pal.location) {
                u32::MAX
            } else {
                pal.slot - 1
            },
        ),
    ));
    data.extend(empty_points("GotStatusPointList", false));
    data.extend(empty_points("GotExStatusPointList", true));
    data.extend(tag_bytes("LastNickNameModifierPlayerUid", GUID, &owner));
    data.extend(END);
    tag_bytes("SaveParameter", PARAM, &data)
}

fn generate(g: &Game, id: &str, human: bool, player: usize, slot: u32) -> Result<(Pal, i64)> {
    let key = id.to_ascii_lowercase();
    let growth = g
        .learn
        .growth
        .get(&key)
        .context("加入個体の基礎データがありません")?;
    ensure!(
        growth.male_percent == -1 && g.learn.is_human(id) == human,
        "加入個体の性別・分類が一致しません　{id}"
    );
    let passives = if human {
        g.learn.human_passives(id).context("加入できない人物です")?
    } else {
        g.learn.fixed.get(&key).cloned().unwrap_or_default()
    };
    let equipped = g
        .learn
        .levels
        .get(&key)
        .context("加入個体の習得表がありません")?
        .iter()
        .filter(|(level, _)| *level == 1)
        .map(|(_, s)| s.clone())
        .collect::<Vec<_>>();
    ensure!(
        (1..=3).contains(&equipped.len())
            && passives.len() <= 4
            && equipped.iter().all(|v| g.learn.actions.contains(v))
            && passives.iter().all(|v| g.learn.passives.contains(v)),
        "初期技・固定パッシブを確認できません"
    );
    let iv: [u8; 3] = std::array::from_fn(|_| rand::rng().random_range(0..=100));
    // Level-one, zero souls, no stars. This is an inferred initialization,
    // available only within the explicit cheat-mode claim.
    let base = i64::from(growth.base_hp.context("加入個体の基礎HPを確認できません")?);
    let hp = (505 + base * (1000 + 3 * i64::from(iv[0])) / 2000) * 1000;
    let pal = Pal {
        id: id.into(),
        rare: false,
        on_expedition: false,
        imported: false,
        npc: human.then(|| id.into()),
        skin: None,
        location: Location::Box,
        slot,
        player: Some(player),
        editable: true,
        vitals: Default::default(),
        instance: rand::random(),
        stats: Stats {
            training: Training {
                nickname: String::new(),
                gender: String::new(),
                rank: 1,
                progress: 0,
                souls: [0; 4],
                awakened: false,
                sealed: false,
                work: [0; WORK_COUNT],
                friendship: 0,
                favorite: 0,
                health: 0,
                hunger: 0,
                sick: None,
            },
            iv: iv.map(Some),
            level: None,
            exp: None,
            passives,
            learned: vec![],
            equipped,
        },
    };
    let audit = g.audit(&pal, &pal.stats);
    ensure!(
        audit.issues.is_empty(),
        "加入個体の安全検査に失敗しました　{id}　{}",
        audit.issues.join("・")
    );
    Ok((pal, hp))
}

impl World {
    pub(in crate::save) fn receive_pair(
        &self,
        g: &Game,
        player: usize,
        npc: &str,
        partner: &str,
    ) -> Result<Self> {
        ensure!(
            self.index.writable && self.copies.is_empty(),
            "個体の未反映操作があります"
        );
        let free = self
            .targets(g, player)
            .into_iter()
            .find(|t| t.location == Location::Box)
            .context("ボックスがありません")?
            .free;
        ensure!(free.len() >= 2, "ボックスに空きが 2 枠必要です");
        let pair = vec![
            generate(g, npc, true, player, free[0])?,
            generate(g, partner, false, player, free[1])?,
        ];
        self.insert_new(player, Location::Box, pair).map(|(w, _)| w)
    }

    pub(super) fn insert_new(
        &self,
        player: usize,
        destination: Location,
        rows: Vec<(Pal, i64)>,
    ) -> Result<(Self, Option<usize>)> {
        let owner = self
            .profiles
            .get(player)
            .context("生成先のプレイヤーが不明です")?
            .user;
        ensure!(owner != ZERO, "生成先の所有者IDを確認できません");
        let container = if archive(destination) {
            ZERO
        } else {
            self.container_id(destination, player)?
        };
        let mut plan = Plan {
            player,
            removed: HashSet::new(),
            entries: vec![],
        };
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() / 100;
        let ticks = u64::try_from(621_355_968_000_000_000u128 + elapsed)?;
        let mut used = self.pals.iter().map(|p| p.instance).collect::<HashSet<_>>();
        used.extend(&self.index.active);
        used.extend(self.index.routes.members.keys());
        used.extend(self.index.routes.slots.values());
        if let Some(l) = &self.index.locker {
            used.extend(l.keys());
        }
        for (pal, hp) in rows {
            ensure!(
                pal.location == destination
                    && pal.player == world_owner(destination, player)
                    && pal.slot > 0
                    && pal.instance != ZERO
                    && used.insert(pal.instance),
                "生成先または新規個体の識別子が不正です"
            );
            let param = spawn_params(&pal, owner, container, ticks, hp);
            plan.entries.push(Entry {
                world_row: None,
                source: None,
                key: key_fields(owner, pal.instance),
                uid: owner,
                param,
                pal,
            });
        }
        self.publish(plan)
    }
}
