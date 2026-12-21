//! Create a new character from a validated game row, without a donor.
//! Quest rewards use the same writer but their own transaction and gates.
use super::*;
use rand::Rng;

pub struct Generate {
    pub player: usize,
    pub id: String,
    pub npc: Option<String>,
    pub level: u8,
    pub count: usize,
    pub destination: Location,
    /// One-based. Zero chooses the first available slot.
    pub first: u32,
}

fn gender(percent: i32, draw: i32) -> String {
    match percent {
        -1 => "",
        n if draw < n => MALE,
        _ => FEMALE,
    }
    .to_owned()
}

impl Game {
    /// A reproducible preview. Instance ID, IVs and gender are drawn only
    /// when applying the request. No dialogue or encounter flags are earned.
    pub fn generation_preview(
        &self,
        id: &str,
        npc: Option<&str>,
        level: u8,
        mode: Mode,
    ) -> Result<Pal> {
        ensure!(
            (1..=80).contains(&level),
            "レベルは 1〜80 を指定してください"
        );
        let row = self
            .assets
            .characters()
            .iter()
            .find(|c| c.id == id && c.npc.as_deref() == npc)
            .context("本体の種別と固有NPCの組み合わせを確認できません")?;
        let key = id.to_ascii_lowercase();
        let growth = self
            .learn
            .growth
            .get(&key)
            .context("種別の基礎データがありません")?;
        ensure!(
            growth.base_hp.is_some()
                && growth.capturable
                && self.learn.is_human(id) == row.human
                && !key.contains("test")
                && !key.contains("dummy"),
            "捕獲可能な個体の基礎データを確認できません"
        );
        ensure!(
            !matches!(
                key.as_str(),
                "grassboss"
                    | "forestboss"
                    | "desertboss"
                    | "electricboss"
                    | "snowboss"
                    | "sakurajimaboss"
                    | "vikingboss"
                    | "sorajimaboss"
            ) && !key.starts_with("gym_"),
            "本人と相棒は「NPC加入」でペアとして受け取ってください"
        );
        ensure!(!key.contains("quest"), "会話専用の依頼個体は生成できません");
        if mode == Mode::Normal {
            // Any way the game itself gives this character, however rare:
            // an egg, a spawner, fishing, a cage, an incident, a raid, a
            // visitor, a person on the map, a shop or a recruiter. Ways
            // that end in a capture need a capture rate above 0.
            let acquire = self.acquisition();
            if key == "worldtreedragon" || acquire.ways(id, npc).is_empty() {
                ensure!(
                    npc.is_none() || acquire.ways(id, None).is_empty(),
                    "この固有NPCが通常のプレイで登場する経路を確認できないため、生成は Extended mode 専用です"
                );
                ensure!(
                    acquire.catchable(id),
                    "捕獲できない個体（捕獲不可または捕獲率 0）のため、生成は Extended mode 専用です"
                );
                let alpha = self.hatch.special_form(id);
                let routes = self.hatch.routes(&alpha);
                if !row.human && alpha != key && !routes.is_empty() {
                    let mut ways: Vec<&str> = routes.iter().map(|r| r.0.label()).collect();
                    ways.dedup();
                    anyhow::bail!(
                        "この種族がタマゴから生まれるのはボス個体だけです（{}）。ボスでない個体は入手経路を確認できないため、生成は Extended mode 専用です",
                        ways.join("・")
                    );
                }
                anyhow::bail!(
                    "孵化・捕獲・救出・購入のどの経路でも入手を確認できないため、生成は Extended mode 専用です"
                );
            }
        }
        ensure!(
            !matches!(key.as_str(), "boss_kingwhale" | "boss_kingwhale_2"),
            "捕獲時に置換されるため、グランジーラの仲間版を選択してください"
        );
        if key == "boss_kingwhale_otomo" {
            ensure!(
                level >= 70,
                "グランジーラの仲間版は通常戦のLv.70 以上が必要です"
            );
        }
        let passives = if row.human {
            self.learn
                .human_passives(id)
                .context("人間の初期パッシブを確認できません")?
        } else {
            self.learn.fixed.get(&key).cloned().unwrap_or_default()
        };
        let exp = *self
            .learn
            .exp
            .get(&level)
            .context("レベルの累計経験値がありません")?;
        let mut pal = Pal {
            id: id.into(),
            rare: false,
            on_expedition: false,
            imported: false,
            npc: npc.map(str::to_owned),
            skin: None,
            location: Location::Box,
            slot: 1,
            player: None,
            editable: true,
            vitals: Default::default(),
            instance: ZERO,
            stats: Stats {
                training: Training {
                    nickname: String::new(),
                    gender: gender(growth.male_percent, 49),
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
                iv: [Some(0); 3],
                level: (level > 1).then_some(level),
                exp: (level > 1).then_some(exp),
                passives,
                learned: vec![],
                equipped: vec![],
            },
        };
        let mut learned = vec![];
        let native = self.native(&pal);
        let generic = row.human && native.is_empty();
        if generic {
            for action in ["EPalWazaID::Human_Punch", "EPalWazaID::Weapon_Use"] {
                if self.learn.human_source(id, level, action, false).is_ok() {
                    learned.push(action.to_owned());
                }
            }
        } else {
            for (lv, action) in native {
                if *lv <= level && !learned.contains(action) {
                    learned.push(action.clone());
                }
            }
        }
        ensure!(
            !learned.is_empty()
                && learned.len() <= 4096
                && learned.iter().all(|id| self.learn.actions.contains(id)),
            "このレベルで使用できる初期技を確認できません"
        );
        let n = if generic { 1 } else { 3 };
        pal.stats.equipped = learned[learned.len().saturating_sub(n)..].to_vec();
        // The hard encounter replaces the boss with its companion after
        // capture. Additional mastered skills do not replace equipped moves.
        if key == "boss_kingwhale_otomo" && level == 80 {
            ensure!(
                self.learn.high_level == Some(level) && self.learn.high_moves.len() == 7,
                "グランジーラ【覇】の捕獲レベル・ハイ技の追加条件が不明です"
            );
            for action in &self.learn.high_moves {
                if !learned.contains(action) {
                    learned.push(action.clone());
                }
            }
        }
        pal.stats.learned = learned;
        let s = &pal.stats;
        ensure!(
            s.passives.len() <= 4
                && s.passives.iter().collect::<HashSet<_>>().len() == s.passives.len()
                && s.passives.iter().all(|id| self.learn.passives.contains(id)),
            "初期パッシブを確認できません"
        );
        let report = self.validate(&pal, s, mode)?;
        ensure!(
            report.issues.is_empty()
                || (mode == Mode::Cheat && cheat_only(&pal) && report.issues.len() == 1),
            "生成時の習得条件を確認できません　{}",
            report.issues.join(" ／ ")
        );
        Ok(pal)
    }
}

impl World {
    pub fn generate(
        &self,
        g: &Game,
        mode: Mode,
        edits: &BTreeMap<usize, Stats>,
        request: Generate,
    ) -> Result<(Self, Option<usize>)> {
        self.generate_with_preset(g, mode, edits, request, None)
    }
    pub fn generate_with_preset(
        &self,
        g: &Game,
        mode: Mode,
        edits: &BTreeMap<usize, Stats>,
        request: Generate,
        template: Option<&crate::preset::Preset>,
    ) -> Result<(Self, Option<usize>)> {
        ensure!(
            self.index.writable && !self.global_only() && request.player < self.profiles.len(),
            "生成先のプレイヤーがいるワールドを開いてください"
        );
        ensure!(
            (1..=30).contains(&request.count),
            "生成数は 1〜30 体を指定してください"
        );
        if !edits.is_empty() || !self.copies.is_empty() {
            return self.materialize(g, mode, edits)?.generate_with_preset(
                g,
                mode,
                &BTreeMap::new(),
                request,
                template,
            );
        }
        let Generate {
            player,
            id,
            npc,
            level,
            count,
            destination,
            first,
        } = request;
        let preview = g.generation_preview(&id, npc.as_deref(), level, mode)?;
        let trained = template
            .map(|t| {
                ensure!(
                    t.species == id && t.level == level && npc.is_none(),
                    "テンプレートと生成条件が一致しません"
                );
                t.generation_preview(g, mode)
            })
            .transpose()?;
        let trained_hp = trained.as_ref().and_then(|p| g.estimated_hp(p));
        let growth = g
            .growth(&preview)
            .context("生成個体の基礎データがありません")?;
        let base = i64::from(growth.base_hp.context("基礎HPが不明です")?);
        let target = self
            .targets(g, player)
            .into_iter()
            .find(|t| t.location == destination)
            .context("生成先の空き枠・所有者を確認できません")?;
        ensure!(
            first == 0 || target.free.contains(&first),
            "指定した先頭枠は使用中または範囲外です"
        );
        let slots = target
            .free
            .into_iter()
            .filter(|slot| *slot >= first)
            .take(count)
            .collect::<Vec<_>>();
        ensure!(slots.len() == count, "指定位置以降の空き枠が不足しています");
        let mut rng = rand::rng();
        let mut rows = Vec::with_capacity(count);
        for slot in slots {
            let mut pal = preview.clone();
            pal.location = destination;
            pal.player = world_owner(destination, player);
            pal.slot = slot;
            pal.instance = rng.random();
            let iv: [u8; 3] = std::array::from_fn(|_| rng.random_range(0..=100));
            pal.stats.iv = iv.map(Some);
            pal.stats.training.gender = gender(growth.male_percent, rng.random_range(0..100));
            ensure!(
                g.can_be(&pal, &pal.stats.training.gender),
                "種別の性別条件が一致しません"
            );
            // Estimated HP for a fresh individual without rank or souls.
            let lv = i64::from(level);
            let hp = (500 + 5 * lv + base * lv * (1000 + 3 * i64::from(iv[0])) / 2000) * 1000;
            rows.push((pal, trained_hp.unwrap_or(hp)));
        }
        let Some(trained) = trained else {
            return self.insert_new(player, destination, rows);
        };
        // Only save after the same writer used by individual edits has
        // reconciled the new slots, including the archive representations.
        let ids = rows
            .iter()
            .map(|(p, _)| p.instance)
            .collect::<std::collections::HashSet<_>>();
        let (fresh, _) = self.insert_new(player, destination, rows)?;
        let mut pending = BTreeMap::new();
        let mut first_slot = u32::MAX;
        for (i, p) in fresh
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| ids.contains(&p.instance))
        {
            ensure!(
                p.location == destination && p.id == id,
                "生成した個体の参照が一致しません"
            );
            pending.insert(i, trained.stats.clone());
            first_slot = first_slot.min(p.slot);
        }
        ensure!(pending.len() == count, "生成した個体を照合できません");
        let updated = fresh.materialize(g, mode, &pending)?;
        let mut focus = None;
        let mut verified = 0;
        for (i, p) in updated
            .pals
            .iter()
            .enumerate()
            .filter(|(_, p)| ids.contains(&p.instance))
        {
            ensure!(
                p.stats == trained.stats && p.location == destination && p.id == id,
                "テンプレートと再読込結果が一致しません"
            );
            verified += 1;
            if p.slot == first_slot {
                focus = Some(i);
            }
        }
        ensure!(
            verified == count && focus.is_some(),
            "生成した個体がありません"
        );
        Ok((updated, focus))
    }
}
