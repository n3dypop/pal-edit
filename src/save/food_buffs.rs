//! The one food effect a player or a pal carries: the dish or potion last
//! eaten for its effect (FoodWithStatusEffect) and the seconds it has left
//! (Tiemr_FoodWithStatusEffect, spelled so in the game). It is the only
//! timed boost the save keeps. The boost gun's effect, the element boosts of
//! partner skills and the like live only while the game runs and are not
//! written to the save, so they cannot be read or changed here.
//!
//! The effects of each food come from the game's DT_StatusEffectFood.
use super::{
    edit::{Patches, text_value},
    gvas::Fields,
    player::tables::Table,
    settings::Control,
};
use crate::gate::Game;
use anyhow::{Result, ensure};

pub(super) const SECTION: &str = "バフ";
pub(super) const NAME: &str = "FoodWithStatusEffect";
pub(super) const TIMER: &str = "Tiemr_FoodWithStatusEffect";
pub(super) const NONE: &str = "-";
/// The longest an effect may be set to: a day.
pub(super) const LONGEST: i64 = 86_400;
const NAME_TY: &str = "NameProperty";
const INT: &str = "IntProperty";

/// One effect of a food: its kind (EPalFoodStatusEffectType) and amount.
#[derive(Clone, Copy)]
pub(super) struct Effect {
    pub kind: u8,
    pub value: i32,
}

pub(super) struct Food {
    pub id: String,
    pub seconds: i64,
    pub effects: Vec<Effect>,
}

/// The game's foods, in table order. A few rows have no effect.
pub(super) fn foods(g: &Game) -> Result<Vec<Food>> {
    let mut table = Table::open(
        g,
        "DT_StatusEffectFood",
        "PalStatusEffectFoodDataRow",
        false,
    )?;
    let mut out = vec![];
    for _ in 0..table.count {
        let id = table.name()?;
        ensure!(table.take(2)? == [128, 15], "食事効果の形式が異なります");
        let mask = table.byte()?;
        let mut values = [0i32; 7];
        for (i, value) in values.iter_mut().enumerate() {
            if mask & (1 << i) == 0 {
                *value = match i {
                    1 | 4 => i32::from(table.byte()?),
                    _ => i32::from_le_bytes(table.take(4)?.try_into()?),
                };
            }
        }
        let effects = [1, 4]
            .into_iter()
            .filter(|&i| values[i] > 0)
            .map(|i| Effect {
                kind: values[i] as u8,
                value: values[i + 1],
            })
            .collect::<Vec<_>>();
        out.push(Food {
            id,
            seconds: i64::from(values[0]),
            effects,
        });
    }
    table.end()?;
    Ok(out)
}

/// What an effect does, in the game's words where it has them.
pub(super) fn describe(e: Effect) -> String {
    let v = i64::from(e.value);
    let signed = |v: i64| {
        if v >= 0 {
            format!("+{v}")
        } else {
            v.to_string()
        }
    };
    match e.kind {
        1 => format!("攻撃力 {}%", signed(v)),
        2 => format!("防御力 {}%", signed(v)),
        3 => format!("満腹度の減少 {}%", signed(-v)),
        4 => format!("SANの減少 {}%", signed(-v)),
        5 => format!("作業速度 {}%", signed(v)),
        6 => format!("HP 継続回復 {v}"),
        7 => format!("最大 SP {}", signed(v)),
        8 => format!("獲得経験値 {}%", signed(v)),
        9 => "のけぞり無効".into(),
        10 => "吹き飛び無効".into(),
        11 => format!("爆発耐性 {}%", signed(v)),
        12 => "のけぞり・吹き飛び無効".into(),
        13 => "満腹度が減らない".into(),
        k => format!("効果 {k}　{}", signed(v)),
    }
}

/// The name shown for a food, then what it does and for how long.
pub(super) fn label(g: &Game, f: &Food) -> String {
    let name = g.assets.item(&f.id).unwrap_or_else(|| f.id.clone());
    let what = f
        .effects
        .iter()
        .map(|&e| describe(e))
        .collect::<Vec<_>>()
        .join("・");
    format!("{name}　{what}　{}", duration(f.seconds))
}

pub(super) fn duration(seconds: i64) -> String {
    match seconds {
        s if s >= 3600 && s % 3600 == 0 => format!("{} 時間", s / 3600),
        s if s >= 60 && s % 60 == 0 => format!("{} 分", s / 60),
        s if s >= 60 => format!("{} 分 {} 秒", s / 60, s % 60),
        s => format!("{s} 秒"),
    }
}

/// The foods and their choices for a character's food effect: none, then
/// every food.
pub(super) struct Menu {
    pub foods: Vec<Food>,
    choices: std::sync::Arc<Vec<(String, String)>>,
}
impl Menu {
    pub(super) fn load(g: &Game) -> Result<Self> {
        let mut foods = foods(g)?;
        foods.retain(|f| f.seconds > 0 && !f.effects.is_empty());
        let choices = std::iter::once((NONE.to_string(), "なし（効果を終了）".to_string()))
            .chain(foods.iter().map(|f| (f.id.clone(), label(g, f))))
            .collect::<Vec<_>>()
            .into();
        Ok(Self { foods, choices })
    }
    /// Every food in cheat mode; otherwise only ending the current one.
    pub(super) fn control(&self, cheat: bool, current: &str) -> Control {
        if cheat {
            return Control::Choice(self.choices.clone());
        }
        Control::Choice(
            self.choices
                .iter()
                .filter(|(id, _)| id == NONE || id == current)
                .cloned()
                .collect::<Vec<_>>()
                .into(),
        )
    }
    /// The usual length of a food's effect.
    pub(super) fn seconds(&self, id: &str) -> i64 {
        self.foods
            .iter()
            .find(|f| f.id == id)
            .map_or(600, |f| f.seconds)
    }
}

/// Whether a character has ever eaten for an effect.
pub(super) fn eaten(f: &Fields) -> Result<bool> {
    Ok(f.optional(NAME, NAME_TY)?.is_some())
}

/// The effect a character carries now: its food (if any time is left) and
/// the seconds left.
pub(super) fn current(d: &[u8], f: &Fields) -> Result<(String, i64)> {
    let seconds = match f.optional(TIMER, INT)? {
        Some(t) => i64::from(i32::from_le_bytes(t.value(d)?)),
        None => 0,
    };
    let food = match f.optional(NAME, NAME_TY)? {
        Some(t) if seconds > 0 => {
            let id = t.text(d)?;
            if id.is_empty() || id.eq_ignore_ascii_case("None") {
                NONE.into()
            } else {
                id
            }
        }
        _ => NONE.into(),
    };
    Ok((food, seconds.max(0)))
}

/// An orphan timer is opaque save data. Only a change to the effect or
/// its duration may alter it. A positive duration always requires a dish.
pub(super) fn time_without_food(chosen: &str, request: Option<&String>) -> Result<()> {
    ensure!(
        chosen != NONE || request.is_none_or(|v| v.parse::<i64>() == Ok(0)),
        "先に料理を選んでください"
    );
    Ok(())
}

/// Writes a character's effect. Ending one leaves its food and sets no time
/// left, as the game does when it wears off.
pub(super) fn write(
    p: &mut Patches,
    f: &Fields,
    food: &str,
    seconds: i64,
    put: impl Fn(&mut Patches, &str, &str, Vec<u8>) -> Result<()>,
) -> Result<()> {
    let seconds = if food == NONE { 0 } else { seconds };
    if food != NONE {
        put(p, NAME, NAME_TY, text_value(food))?;
    }
    if seconds > 0 || f.optional(TIMER, INT)?.is_some() {
        put(
            p,
            TIMER,
            INT,
            i32::try_from(seconds)?.to_le_bytes().to_vec(),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duration_requires_a_food_and_minimum_effect_is_safe() {
        let seconds = "100".to_owned();
        assert!(time_without_food(NONE, None).is_ok());
        assert!(time_without_food(NONE, Some(&seconds)).is_err());
        assert!(time_without_food("Meal", Some(&seconds)).is_ok());
        assert!(time_without_food(NONE, Some(&"0".into())).is_ok());
        assert!(
            describe(Effect {
                kind: 3,
                value: i32::MIN
            })
            .contains("+2147483648")
        );
    }
}
