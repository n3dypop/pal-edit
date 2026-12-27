//! Which form of a Pal an egg hatches, and by which route, by the rules
//! the game's executable applies (see [`super::facts`] for the version
//! they were read from and where each one is).
//!
//! - Ordinary breeding hatches the child its recipe names. At
//!   `Combi_BossPalRate` the child becomes the boss form of its tribe
//!   instead (`FindRarePalNameByNomalName`).
//! - A mutation always hatches the boss form of the species nearest its
//!   target rank (the same lookup), or the species itself when its tribe
//!   has no boss form.
//! - A special mutation in the 古代文明の配合器 hatches the boss form of a
//!   drawn species: the row itself when it is one, else `BOSS_` and its ID
//!   (`FindBossPalNameByCharacterID`), else the tribe's boss form.
use super::{Value, field, low, mutation::Mutation, text};
use std::collections::HashMap;

/// One character row, as far as the boss lookups read it.
#[derive(Clone, Debug)]
pub struct Form {
    /// Lowercase ID.
    pub id: String,
    tribe: String,
    boss: bool,
    /// Tower and raid bosses and predators, which no egg hatches.
    apart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Route {
    /// An ordinary breeding child.
    Breeding,
    /// The boss form an ordinary child becomes at `Combi_BossPalRate`.
    BossBirth,
    /// The boss form a mutation hatches.
    Mutation,
    /// The boss form a special mutation hatches.
    SpecialMutation,
}

impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Self::Breeding => "配合",
            Self::BossBirth => "配合でアルファパルになる",
            Self::Mutation => "突然変異",
            Self::SpecialMutation => "古代文明の配合器の特別な突然変異",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Hatch {
    forms: Vec<Form>,
    index: HashMap<String, usize>,
    /// Hatched form, lowercase, to its routes and the species that lead
    /// there (lowercase), in route order.
    routes: HashMap<String, Vec<(Route, String)>>,
    /// The chance an ordinary child hatches as its boss form.
    pub boss_rate: f64,
}

impl Hatch {
    /// The character rows, in the table's order, which settles which boss
    /// form of a tribe the game finds first.
    pub fn forms(rows: &[(String, Value)]) -> Vec<Form> {
        rows.iter()
            .map(|(id, r)| {
                let on = |f: &str| field(r, f) == &Value::Bool(true);
                Form {
                    id: low(id),
                    tribe: text(r, "Tribe").unwrap_or_default().to_owned(),
                    boss: on("IsBoss"),
                    apart: on("IsTowerBoss")
                        || on("IsRaidBoss")
                        || text(r, "BattleBGM") == Some("Predator"),
                }
            })
            .collect()
    }

    /// `bred`: the ordinary breeding children, lowercase. `boss_rate`:
    /// `Combi_BossPalRate`.
    pub fn build<'a>(
        forms: Vec<Form>,
        bred: impl Iterator<Item = &'a str>,
        mutation: &Mutation,
        boss_rate: f64,
    ) -> Self {
        Self::with_bonus(forms, bred, mutation, boss_rate, 0.)
    }

    pub fn with_bonus<'a>(
        forms: Vec<Form>,
        bred: impl Iterator<Item = &'a str>,
        mutation: &Mutation,
        boss_rate: f64,
        max_bonus: f64,
    ) -> Self {
        let index = forms
            .iter()
            .enumerate()
            .map(|(i, f)| (f.id.clone(), i))
            .collect();
        let mut h = Self {
            forms,
            index,
            routes: HashMap::new(),
            boss_rate,
        };
        let add = |h: &mut Self, at: String, route: Route, from: &str| {
            let list = h.routes.entry(at).or_default();
            if !list.iter().any(|(r, f)| *r == route && f == from) {
                list.push((route, from.to_owned()));
            }
        };
        let rules = &mutation.rules;
        let ordinary = rules.chance(0., 0.) < 1.;
        let can_mutate = rules.chance(max_bonus, 0.) > 0.;
        for x in bred.filter(|_| ordinary) {
            let x = low(x);
            let boss = h.rare(&x).filter(|id| *id != x).map(str::to_owned);
            if boss_rate < 1. || boss.is_none() {
                add(&mut h, x.clone(), Route::Breeding, &x);
            }
            if boss_rate > 0.
                && let Some(b) = boss
            {
                add(&mut h, b, Route::BossBirth, &x);
            }
        }
        let reachable = mutation.reachable();
        if can_mutate {
            for (x, _) in &reachable {
                let at = h.mutation_form(x);
                add(&mut h, at, Route::Mutation, x);
            }
        }
        if can_mutate
            && rules.special_rate > 0.
            && reachable.iter().any(|r| r.1 <= rules.special_threshold)
        {
            for (x, _) in mutation.special_draw() {
                let at = h.special_form(x);
                add(&mut h, at, Route::SpecialMutation, x);
            }
        }
        for list in h.routes.values_mut() {
            list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
        h
    }

    fn form(&self, id: &str) -> Option<&Form> {
        self.index.get(&low(id)).map(|&i| &self.forms[i])
    }

    /// The boss form of `id`'s tribe the game finds first: neither a tower
    /// nor a raid boss nor a predator.
    pub fn rare(&self, id: &str) -> Option<&str> {
        let tribe = &self.form(id)?.tribe;
        self.forms
            .iter()
            .find(|f| !f.apart && f.tribe == *tribe && f.boss)
            .map(|f| f.id.as_str())
    }

    /// The form a mutation that lands on `id` hatches.
    pub fn mutation_form(&self, id: &str) -> String {
        self.rare(id).map_or_else(|| low(id), str::to_owned)
    }

    /// The form a special mutation that draws `id` hatches.
    pub fn special_form(&self, id: &str) -> String {
        if self.form(id).is_some_and(|f| f.boss) {
            return low(id);
        }
        let boss = format!("boss_{}", low(id));
        if self.index.contains_key(&boss) {
            return boss;
        }
        self.mutation_form(id)
    }

    /// How an egg can hatch `id` (exactly that form), with the species
    /// that lead there.
    pub fn routes(&self, id: &str) -> &[(Route, String)] {
        self.routes.get(&low(id)).map_or(&[], Vec::as_slice)
    }

    /// Every form an egg can hatch, lowercase.
    pub fn hatched(&self) -> impl Iterator<Item = &str> {
        self.routes
            .iter()
            .filter(|(_, r)| !r.is_empty())
            .map(|(id, _)| id.as_str())
    }

    pub fn can_hatch(&self, id: &str) -> bool {
        !self.routes(id).is_empty()
    }

    /// Whether `id` hatches from a mutation, ordinary or special.
    pub fn mutation_born(&self, id: &str) -> bool {
        self.routes(id)
            .iter()
            .any(|(r, _)| matches!(r, Route::Mutation | Route::SpecialMutation))
    }

    /// Species whose mutation-born boss form exists: carriers of the
    /// passives only a mutation gives.
    pub fn mutation_species(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .routes
            .values()
            .flatten()
            .filter(|(r, _)| matches!(r, Route::Mutation | Route::SpecialMutation))
            .map(|(_, from)| from.as_str())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn form(id: &str, tribe: &str, boss: bool, apart: bool) -> Form {
        Form {
            id: id.into(),
            tribe: tribe.into(),
            boss,
            apart,
        }
    }
    #[test]
    fn boss_rate_endpoints() {
        let mut m = Mutation::default();
        m.rules.rate = 0.;
        for rate in [0., 0.05, 1.] {
            let h = Hatch::build(
                vec![
                    form("a", "a", false, false),
                    form("boss_a", "a", true, false),
                    form("b", "b", true, false),
                ],
                ["a", "b"].into_iter(),
                &m,
                rate,
            );
            assert_eq!(h.can_hatch("a"), rate < 1.);
            assert_eq!(h.can_hatch("boss_a"), rate > 0.);
            assert_eq!(h.routes("b").len(), 1);
        }
    }
    #[test]
    fn boss_forms() {
        let h = Hatch {
            forms: vec![
                form("chickenpal", "ChickenPal", false, false),
                form("predator_chickenpal", "ChickenPal", true, true),
                form("boss_chickenpal", "ChickenPal", true, false),
                form("chickenpal_gold", "ChickenPal", false, false),
                form("boss_chickenpal_gold", "ChickenPal", true, false),
                form("lonely", "Lonely", false, false),
            ],
            ..Default::default()
        };
        let h = Hatch {
            index: h
                .forms
                .iter()
                .enumerate()
                .map(|(i, f)| (f.id.clone(), i))
                .collect(),
            ..h
        };
        // The tribe's first boss form that is not a predator.
        assert_eq!(h.rare("ChickenPal"), Some("boss_chickenpal"));
        assert_eq!(h.rare("chickenpal_gold"), Some("boss_chickenpal"));
        assert_eq!(h.mutation_form("lonely"), "lonely");
        // A special mutation finds the boss row by its ID first.
        assert_eq!(h.special_form("ChickenPal_Gold"), "boss_chickenpal_gold");
        assert_eq!(h.special_form("boss_chickenpal"), "boss_chickenpal");
    }
}
