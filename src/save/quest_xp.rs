//! Fixed quest rewards. The stock game uses level-normalized party XP.
//! Only the current party participates. Party levels are compared to the
//! player's level before the reward, even if that player levels up.
use super::{
    Location, Pal, Stats, World, edit, exploration::reward_xp, files, gvas::Fields, inventory,
    player::tables, roster, settings::Updates,
};
use crate::gate::Game;
use crate::gate::limits;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::Path};

const CAP: u8 = limits::LEVEL;

fn player_fields(d: &[u8], save: &roster::Parsed, profile: &roster::Profile) -> Result<Fields> {
    let (n, mut entries) = save.characters.map(d)?;
    for _ in 0..n {
        let key = entries.fields()?;
        let value = entries.fields()?;
        if key.guid(d, "InstanceId")? == profile.instance {
            let f = value
                .raw(d)?
                .fields()?
                .get(
                    "SaveParameter",
                    "StructProperty:PalIndividualCharacterSaveParameter",
                )?
                .fields(d)?;
            ensure!(
                f.flag("IsPlayer")? && key.guid(d, "PlayerUId")? == profile.user,
                "報酬対象のプレイヤーが一致しません"
            );
            return Ok(f);
        }
    }
    anyhow::bail!("クエスト報酬のプレイヤーがいません")
}

// GetFoodStatusRate checks both effect slots for Exp_Increase (8).
fn food(g: &Game, d: &[u8], f: &Fields) -> Result<f32> {
    let Some(timer) = f.optional("Tiemr_FoodWithStatusEffect", "IntProperty")? else {
        return Ok(1.0);
    };
    if i32::from_le_bytes(timer.value(d)?) <= 0 {
        return Ok(1.0);
    }
    let id = f.get("FoodWithStatusEffect", "NameProperty")?.text(d)?;
    let foods = super::food_buffs::foods(g)?;
    let found = foods.iter().find(|x| x.id == id).map(|x| {
        x.effects
            .iter()
            .filter(|e| e.kind == 8)
            .map(|e| e.value)
            .sum::<i32>()
    });
    if let Some(bonus) = found {
        ensure!((0..=200).contains(&bonus), "食事の経験値倍率が範囲外です");
    }
    let found = found.map(|bonus| (100 + bonus) as f32 * 0.01);
    found.with_context(|| format!("食事効果 {id} の経験値倍率を確認できません"))
}

struct Curve {
    thresholds: Vec<i64>,
    rates: Vec<(i32, i32)>,
}

impl Curve {
    fn load(game: &Game) -> Result<Self> {
        let (_, data) = game.assets.game_settings()?;
        // BP_PalGameSetting's OtomoExp_LevelDifferenceMap, followed by
        // CaptureExpBonusMaxCount. HigherPlayerLevel keeps its native 10%.
        ensure!(
            data.len() == 24_680
                && data[1265..1273] == [0, 0, 0, 0, 6, 0, 0, 0]
                && data[1321..1325] == [5, 0, 0, 0],
            "手持ちパルのレベル差補正を確認できません"
        );
        let rates = data[1273..1321]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|pair| {
                let diff = i32::from_le_bytes(pair[..4].try_into()?);
                let rate = i32::from_le_bytes(pair[4..].try_into()?);
                ensure!(
                    (1..80).contains(&diff) && (100..=1000).contains(&rate),
                    "手持ち経験値の補正が範囲外です"
                );
                Ok((diff, rate))
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            rates.windows(2).all(|w| w[0].0 < w[1].0),
            "手持ち経験値の補正が不正です"
        );
        Ok(Self {
            thresholds: tables::experience(game)?,
            rates,
        })
    }

    fn multiplier(&self, actor: u8, pal: u8) -> f64 {
        let difference = i32::from(actor) - i32::from(pal);
        let percent = if difference < 0 {
            10
        } else {
            self.rates
                .iter()
                .rev()
                .find(|(d, _)| *d <= difference)
                .map_or(100, |(_, v)| *v)
        };
        f64::from(percent as f32 * 0.01)
    }

    fn grow(&self, g: &Game, pal: &Pal, actor: u8, base: i64, multiplier: f32) -> Result<Stats> {
        let mut stats = pal.stats.clone();
        let initial = stats.level.unwrap_or(1);
        let mut level = initial;
        let mut exp = stats.exp.unwrap_or(0);
        // For a crossed level, only the distance to its threshold is added.
        // The engine re-evaluates the same base amount at the next level.
        while level < CAP {
            let next = level + 1;
            let end = g.learn.exp[&next];
            let pal_step = end - g.learn.exp[&level];
            let human_step = self.thresholds[next as usize] - self.thresholds[level as usize];
            let factor = self.multiplier(actor, level) * (pal_step as f64 / human_step as f64);
            let share = factor * (base as f64 * f64::from(multiplier));
            let added = ((share + 0.5).floor() as i64).max(1);
            if added < end - exp {
                exp += added;
                break;
            }
            exp = end;
            level = next;
        }
        stats.exp = Some(exp);
        stats.level = Some(level);
        g.learn_up(pal, &mut stats, initial, level);
        g.validate_growth(pal, &stats)?;
        Ok(stats)
    }
}

fn valid_experience(level: u8, exp: i64, threshold: impl Fn(u8) -> Option<i64>) -> bool {
    (1..=CAP).contains(&level)
        && threshold(level).is_some_and(|start| exp >= start)
        && (level == CAP || threshold(level + 1).is_some_and(|next| exp < next))
}

fn party(
    save: &roster::Parsed,
    actor: usize,
    profile: &roster::Profile,
    g: &Game,
) -> Result<Vec<usize>> {
    let id = profile.party;
    let capacity = save
        .routes
        .caps
        .get(&id)
        .context("手持ちコンテナを照合できません")?;
    let mut active = vec![];
    let mut matched = 0;
    for (i, pal) in save.pals.iter().enumerate() {
        if pal.location != Location::Party || pal.player != Some(actor) {
            continue;
        }
        matched += 1;
        ensure!(
            pal.editable
                && (1..=*capacity).contains(&pal.slot)
                && save.routes.slots.get(&(id, pal.slot - 1)) == Some(&pal.instance),
            "手持ちパルの所有者か位置に矛盾があります"
        );
        let lv = pal.stats.level.unwrap_or(1);
        let exp = pal.stats.exp.unwrap_or(0);
        ensure!(
            valid_experience(lv, exp, |n| g.learn.exp.get(&n).copied()),
            "手持ち {} のレベルと経験値が一致しません。手持ちから外して受け取ってください",
            pal.slot
        );
        if lv < CAP {
            active.push(i);
        }
    }
    ensure!(
        matched
            == save
                .routes
                .slots
                .keys()
                .filter(|(container, _)| *container == id)
                .count(),
        "未解決の手持ちスロットがあるため経験値を配分できません"
    );
    Ok(active)
}

pub(super) fn grant(
    w: &World,
    actor: usize,
    g: &Game,
    base: i64,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(
        (1..=i64::from(i32::MAX)).contains(&base),
        "クエストの報酬経験値が範囲外です"
    );
    let profile = w.profiles.get(actor).context("報酬対象が不明です")?;
    let path = Path::new(files::LEVEL);
    let d = w.setting_read(updates, path)?;
    let mut save = roster::parse(&d, &w.profiles, true)?;
    ensure!(
        save.writable && g.learn.exp.contains_key(&CAP),
        "手持ちの経験値表かセーブ形式が未対応です"
    );
    let fields = player_fields(&d, &save, profile)?;
    let level = fields
        .optional("Level", "ByteProperty:None")?
        .map(|t| t.value::<1>(&d))
        .transpose()?
        .unwrap_or([1])[0];
    let player_rate = if level < CAP {
        food(g, &d, &fields)?
    } else {
        1.0
    };
    let active = party(&save, actor, profile, g)?;
    // An invalid bonus rank or point allocation can still reject the
    // player award after the party has been computed. Publish both together.
    let mut pending = updates.clone();
    if !active.is_empty() {
        // These effects require a live passive component. The save does not
        // identify which effects were active at the moment of the reward.
        for pal in save
            .pals
            .iter()
            .filter(|p| p.player == Some(actor) && p.location == Location::Party)
        {
            let species = pal.id.to_ascii_lowercase();
            ensure!(
                !matches!(species.as_str(), "mysterymask" | "boss_mysterymask")
                    && !pal
                        .stats
                        .passives
                        .iter()
                        .any(|p| p.to_ascii_lowercase().starts_with("palexp_increase")),
                "手持ち {} の経験値パッシブが発動中か確認できません。ゲーム内で受け取ってください",
                pal.slot
            );
        }
        let equipment = inventory::equipped_accessories(w, actor, updates, &d)?;
        ensure!(
            !equipment
                .iter()
                .any(|id| id.to_ascii_lowercase().starts_with("otomo_palexp_increase")),
            "手持ち経験値の装飾品が有効か確認できません。装飾品を外すかゲーム内で受け取ってください"
        );
        let curve = Curve::load(g)?;
        let rate = reward_xp::rate(w, updates)?;
        let mut edits = BTreeMap::new();
        for i in active {
            let pal = &save.pals[i];
            let multiplier = food(g, &d, &save.layouts[i].fields)? * rate;
            let next = curve
                .grow(g, pal, level, base, multiplier)
                .with_context(|| format!("手持ち {} の成長を検証できません", pal.slot))?;
            edits.insert(i, next);
        }
        let mut patch =
            edit::modifications(&d, &save.pals, &save.layouts, &edits, &Default::default())?;
        patch.resize(&save.characters, patch.delta)?;
        patch.resize(&save.world, patch.delta)?;
        let after = patch.finish(&d)?;
        for (i, stats) in edits {
            save.pals[i].stats = stats;
        }
        let verified = roster::parse(&after, &w.profiles, true)?;
        ensure!(
            verified.pals == save.pals
                && save.routes.same_members(&verified.routes)
                && save.locker == verified.locker,
            "手持ち経験値の再検査に失敗しました"
        );
        w.setting_write(&mut pending, path, &after)?;
    }
    let before = reward_xp::award_player(w, actor, g, [base], player_rate, &mut pending)?;
    ensure!(
        before == i64::from(level),
        "経験値付与前のプレイヤーレベルが一致しません"
    );
    *updates = pending;
    Ok(())
}

#[cfg(test)]
#[test]
fn experience_above_the_cap_is_valid_only_at_the_cap() {
    let valid = |level, xp| valid_experience(level, xp, |n| Some(i64::from(n) * 100));
    assert!(valid(CAP, i64::MAX));
    assert!(valid(CAP, 8000));
    assert!(!valid(CAP, 7999));
    assert!(valid(79, 7999));
    assert!(!valid(79, 8000));
    assert!(!valid(0, 0));
    assert!(!valid(81, 8100));
    assert!(!valid_experience(79, 7999, |n| (n == 79).then_some(7900)));
}
