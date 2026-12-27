//! The chance one ordinary breeding passes on what a player wants, by the
//! game's draw (`Combi_PassiveInheritNum`, `Combi_PassiveRandomAddNum` and
//! the active skill pick; see `dex::facts`).
use std::collections::BTreeSet;

/// Chances in 0..=1 for one egg from an ordinary cake.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Odds {
    /// Every wanted passive is among the inherited ones.
    pub passives: Option<f64>,
    /// The child carries the wanted passives and nothing else.
    pub exact: Option<f64>,
    /// The wanted active skill is the one inherited. `Some(0)` when more
    /// than one is wanted: an ordinary cake passes on one.
    pub active: Option<f64>,
}

pub(crate) fn valid_weights(weights: &[f64]) -> bool {
    let total: f64 = weights.iter().sum();
    total.is_finite() && total > 0. && weights.iter().all(|&w| w >= 0.)
}

fn choose(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.;
    }
    (0..k).fold(1., |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

/// `inherit[i]` is the weight of passing on i + 1 passives; `add[i]` the
/// weight of i random extra ones when fewer than four came down.
pub fn odds(
    passives: [&[String]; 2],
    equipped: [&[String]; 2],
    want_passives: &[String],
    want_actives: &[String],
    blocked: &BTreeSet<String>,
    inherit: &[f64],
    add: &[f64],
) -> Odds {
    let mut out = Odds::default();
    let union: BTreeSet<&str> = passives
        .iter()
        .flat_map(|l| l.iter())
        .map(String::as_str)
        .collect();
    if !want_passives.is_empty() && valid_weights(inherit) && valid_weights(add) {
        let u = union.len();
        let t = want_passives.len();
        let carried = want_passives.iter().all(|w| union.contains(w.as_str()));
        let total: f64 = inherit.iter().sum();
        let no_extra = add.first().copied().unwrap_or(0.) / add.iter().sum::<f64>();
        let (mut all, mut exact) = (0., 0.);
        if carried && total > 0. {
            for (i, w) in inherit.iter().enumerate() {
                let p = w / total;
                let k = (i + 1).min(u);
                if k < t {
                    continue;
                }
                all += p * choose(u - t, k - t) / choose(u, k);
                if k == t {
                    let extra = if t < 4 { no_extra } else { 1. };
                    exact += p / choose(u, t) * extra;
                }
            }
        }
        out.passives = Some(all);
        out.exact = Some(exact);
    }
    if !want_actives.is_empty() {
        let pool: BTreeSet<&str> = equipped
            .iter()
            .flat_map(|l| l.iter())
            .map(String::as_str)
            .filter(|w| !blocked.contains(*w))
            .collect();
        out.active = Some(
            if want_actives.len() == 1 && pool.contains(want_actives[0].as_str()) {
                1. / pool.len() as f64
            } else {
                0.
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn one_wanted_of_one() {
        let a = s(&["A"]);
        let none: Vec<String> = vec![];
        let o = odds(
            [&a, &none],
            [&none, &none],
            &s(&["A"]),
            &[],
            &BTreeSet::new(),
            &[4., 3., 2., 1.],
            &[4., 3., 2., 1.],
        );
        assert!((o.passives.unwrap() - 1.).abs() < 1e-9);
        assert!((o.exact.unwrap() - 0.4).abs() < 1e-9);
    }

    #[test]
    fn missing_blocked_and_large_parent_pools() {
        let blocked = BTreeSet::from(["X".into()]);
        let empty = s(&[]);
        let a = s(&["A", "B", "C", "D"]);
        let b = s(&["D", "E", "X"]);
        let p = odds(
            [&empty, &empty],
            [&empty, &empty],
            &a,
            &s(&["X"]),
            &blocked,
            &[1.],
            &[1.],
        );
        assert_eq!(
            (p.passives, p.exact, p.active),
            (Some(0.), Some(0.), Some(0.))
        );
        let p = odds(
            [&a, &b],
            [&a, &b],
            &a,
            &s(&["X"]),
            &blocked,
            &[0., 0., 0., 1.],
            &[1.],
        );
        assert_eq!(
            (p.passives, p.exact, p.active),
            (Some(1. / 15.), Some(1. / 15.), Some(0.))
        );
        let p = odds([&a, &b], [&a, &b], &[], &s(&["E"]), &blocked, &[1.], &[]);
        assert_eq!(p.active, Some(0.2));
    }

    #[test]
    fn missing_draw_does_not_hide_valid_active_odds() {
        let a = s(&["A"]);
        for bad in [&[][..], &[0.], &[-1., 2.], &[f64::INFINITY], &[f64::NAN]] {
            for (i, r) in [(bad, &[1.][..]), (&[1.][..], bad)] {
                let o = odds([&a, &[]], [&a, &[]], &a, &a, &BTreeSet::new(), i, r);
                assert_eq!((o.passives, o.exact, o.active), (None, None, Some(1.)));
            }
        }
    }

    #[test]
    fn two_of_four() {
        let a = s(&["A", "B"]);
        let b = s(&["C", "D"]);
        let o = odds(
            [&a, &b],
            [&a, &b],
            &s(&["A", "B"]),
            &s(&["C"]),
            &BTreeSet::new(),
            &[4., 3., 2., 1.],
            &[4., 3., 2., 1.],
        );
        // k=2: 0.3/6, k=3: 0.2*2/4, k=4: 0.1.
        let want = 0.3 / 6. + 0.2 * 0.5 + 0.1;
        assert!((o.passives.unwrap() - want).abs() < 1e-9);
        assert!((o.exact.unwrap() - 0.3 / 6. * 0.4).abs() < 1e-9);
        assert!((o.active.unwrap() - 0.25).abs() < 1e-9);
    }
}
