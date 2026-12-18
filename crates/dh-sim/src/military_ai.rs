//! The front AI (`docs/spec/military-ai.md`): each front object's
//! scheduled method (`0x680EB0`) and what it calls. Built bottom-up: so far
//! the attack-odds estimate every decision compares with the `front { … }`
//! odds, and the check that holds a front back from an enemy.

use crate::rng::Rng;
use dh_data::front::FrontAi;
use dh_data::weather::Weather;
use dh_data::GameDate;

/// What the odds estimate reads from the province fought over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OddsSite {
    /// Terrain code (`P+0x254`: 0 Plains, 1 Forest, 2 Mountain, 3 Desert,
    /// 4 Marsh, 5 Hills, 6 Jungle, 7 Urban).
    pub terrain: u8,
    pub weather: Weather,
    /// The province's region (`P+0x482`) counts exactly one (its
    /// `+0x28` container's `vfunc+4` returns 1). Only then are the
    /// `owned` / `occupied` weights applied.
    pub lone_region: bool,
    /// The province's controller exists and its capital's region is the
    /// province's region (`0x44E190`): `owned`, otherwise `occupied`.
    pub controller_capital_region: bool,
}

/// `0x688F10`: the front AI's odds of an attack — attack strength over
/// defence, both as the caller sums them, weighted by the front block.
///
/// * attack 0 → 0; defence 0 → 1 000 000;
/// * defence × `owned` or × `occupied` (only in a lone region, see
///   [`OddsSite`]);
/// * attack × the terrain weight (`forest_attack`, `mountain_attack`,
///   `swamp_attack` for Marsh, `hill_attack`, `jungle_attack`,
///   `urban_attack`; none on Plains and Desert) × the weather weight
///   (`frozen_attack`, `snow_attack` for snowing, `storm_attack`,
///   `blizzard_attack`, `muddy_attack`; none for clear and rain).
///
/// The engine keeps the products on the x87 stack and returns the quotient
/// there, so it is computed in `f64` here.
pub fn attack_odds(front: &FrontAi, attack: f32, defence: f32, site: &OddsSite) -> f64 {
    if attack == 0.0 {
        return 0.0;
    }
    if defence == 0.0 {
        return 1_000_000.0;
    }
    let w = &front.weights;
    let mut d = f64::from(defence);
    if site.lone_region {
        d *= f64::from(if site.controller_capital_region {
            w.owned
        } else {
            w.occupied
        });
    }
    let terrain = match site.terrain {
        1 => Some(w.forest_attack),
        2 => Some(w.mountain_attack),
        4 => Some(w.swamp_attack),
        5 => Some(w.hill_attack),
        6 => Some(w.jungle_attack),
        7 => Some(w.urban_attack),
        _ => None,
    };
    let mut a = f64::from(attack);
    if let Some(t) = terrain {
        a *= f64::from(t);
    }
    let weather = match site.weather {
        Weather::Frozen => Some(w.frozen_attack),
        Weather::Snowing => Some(w.snow_attack),
        Weather::Storm => Some(w.storm_attack),
        Weather::Blizzard => Some(w.blizzard_attack),
        Weather::Muddy => Some(w.muddy_attack),
        Weather::Clear | Weather::Raining => None,
    };
    if let Some(x) = weather {
        a *= f64::from(x);
    }
    a / d
}

/// What [`passive_against`] needs to know about the enemy `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnemyFacts {
    /// `0x4A0A40(C, T)`: `C` is at war with `T`, controls `T`'s capital,
    /// and the provinces `T` still controls sum to less than 1 in their
    /// field `+0x19E` (❓ what that field is).
    pub beaten: bool,
    /// `T` is a human player's (`0xDC0F94[T] ≠ 0`).
    pub human: bool,
    /// `0x6A8420(T)`: the first country `k` with `T+0x34AC[k] ≠ 0` is 0 or a
    /// human player's.
    pub led_by_human: bool,
    /// The start of the first war in which `C` and `T` are on opposite
    /// sides (`0x585FD0`), if any.
    pub war_start: Option<GameDate>,
}

/// Days between two dates on 30-day months (`0x689246`): the year, month
/// and day differences, without the hour.
fn days_between(then: GameDate, now: GameDate) -> i64 {
    ((i64::from(now.year) - i64::from(then.year)) * 12 - i64::from(then.month)
        + i64::from(now.month))
        * 30
        - i64::from(then.day)
        + i64::from(now.day)
}

/// `0x6891A0`: does the front hold back from attacking `T` (tag `tag`)?
///
/// 1. `T` beaten and `rules { diplomacy = yes }` → yes.
/// 2. `T` a human player's, or led by one → no.
/// 3. `passivity { TAG = p }` (first entry for `T`): two rolls of
///    `rand() % 100`; either below `p` → yes.
/// 4. `enemy_handicap { TAG = n }`: fewer than `n` days since the war
///    with `T` began → yes.
/// 5. Otherwise no.
pub fn passive_against(
    front: &FrontAi,
    tag: &str,
    enemy: &EnemyFacts,
    diplomacy_rule: bool,
    today: GameDate,
    rng: &mut Rng,
) -> bool {
    if enemy.beaten && diplomacy_rule {
        return true;
    }
    if enemy.human || enemy.led_by_human {
        return false;
    }
    let tag = tag.to_ascii_lowercase();
    if let Some(p) = front.passivity.i32(&tag) {
        let p = i64::from(p);
        if i64::from(rng.rand15() % 100) < p || i64::from(rng.rand15() % 100) < p {
            return true;
        }
    }
    if let (Some(n), Some(start)) = (front.enemy_handicap.i32(&tag), enemy.war_start) {
        if days_between(start, today) < i64::from(n) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(terrain: u8, weather: Weather) -> OddsSite {
        OddsSite {
            terrain,
            weather,
            lone_region: false,
            controller_capital_region: false,
        }
    }

    fn front() -> FrontAi {
        let mut f = FrontAi::default();
        let w = &mut f.weights;
        (w.forest_attack, w.mountain_attack, w.swamp_attack) = (2.0, 3.0, 5.0);
        (w.hill_attack, w.jungle_attack, w.urban_attack) = (7.0, 11.0, 13.0);
        (w.frozen_attack, w.snow_attack, w.storm_attack) = (0.5, 0.25, 0.125);
        (w.blizzard_attack, w.muddy_attack) = (4.0, 8.0);
        (w.owned, w.occupied) = (0.5, 0.25);
        f
    }

    #[test]
    fn zero_sides() {
        let f = front();
        let s = site(0, Weather::Clear);
        assert_eq!(attack_odds(&f, 0.0, 0.0, &s), 0.0, "attack 0 first");
        assert_eq!(attack_odds(&f, 3.0, 0.0, &s), 1_000_000.0);
    }

    #[test]
    fn terrain_weights_by_code() {
        let f = front();
        let odds: Vec<f64> = (0..10)
            .map(|t| attack_odds(&f, 1.0, 1.0, &site(t, Weather::Clear)))
            .collect();
        // Plains, Forest, Mountain, Desert, Marsh, Hills, Jungle, Urban, 8, 9.
        assert_eq!(odds, [1.0, 2.0, 3.0, 1.0, 5.0, 7.0, 11.0, 13.0, 1.0, 1.0]);
    }

    #[test]
    fn weather_weights() {
        let f = front();
        let odds: Vec<f64> = Weather::ALL
            .iter()
            .map(|&w| attack_odds(&f, 1.0, 1.0, &site(0, w)))
            .collect();
        // Clear, Frozen, Raining, Snowing, Storm, Blizzard, Muddy.
        assert_eq!(odds, [1.0, 0.5, 1.0, 0.25, 0.125, 4.0, 8.0]);
        // Both multiply the attack: Forest in a blizzard.
        assert_eq!(attack_odds(&f, 3.0, 2.0, &site(1, Weather::Blizzard)), 12.0);
    }

    #[test]
    fn owned_and_occupied_only_in_a_lone_region() {
        let f = front();
        let mut s = site(0, Weather::Clear);
        assert_eq!(attack_odds(&f, 1.0, 1.0, &s), 1.0);
        s.lone_region = true;
        assert_eq!(attack_odds(&f, 1.0, 1.0, &s), 4.0, "occupied 0.25");
        s.controller_capital_region = true;
        assert_eq!(attack_odds(&f, 1.0, 1.0, &s), 2.0, "owned 0.5");
    }

    #[test]
    fn vanilla_weights() {
        // ai/default.ai: every terrain and weather weight 1.0, owned and
        // occupied 0.7.
        let f = FrontAi::default();
        let mut s = site(2, Weather::Muddy);
        assert_eq!(attack_odds(&f, 13.0, 10.0, &s), 1.3);
        s.lone_region = true;
        let x = attack_odds(&f, 13.0, 10.0, &s);
        assert_eq!(x, 13.0 / (10.0 * f64::from(0.7f32)));
    }

    fn front_with(lists: &str) -> FrontAi {
        let mut f = FrontAi::default();
        f.apply(&dh_text::script::parse_str(lists).root);
        f
    }

    fn enemy() -> EnemyFacts {
        EnemyFacts {
            beaten: false,
            human: false,
            led_by_human: false,
            war_start: Some(GameDate::new(1941, 6, 22)),
        }
    }

    #[test]
    fn a_beaten_enemy_is_left_alone_only_under_the_diplomacy_rule() {
        let f = FrontAi::default();
        let mut rng = Rng::new(1);
        let today = GameDate::new(1941, 7, 1);
        let e = EnemyFacts {
            beaten: true,
            human: true,
            ..enemy()
        };
        assert!(passive_against(&f, "SOV", &e, true, today, &mut rng));
        assert!(!passive_against(&f, "SOV", &e, false, today, &mut rng));
    }

    #[test]
    fn enemy_handicap_counts_days_since_the_war_began() {
        let f = front_with("enemy_handicap = { SOV = 30 }");
        let mut rng = Rng::new(1);
        let e = enemy();
        // 22 June → 21 July: 29 days; 22 July: 30.
        let day = |m, d| GameDate::new(1941, m, d);
        assert!(passive_against(&f, "SOV", &e, true, day(7, 21), &mut rng));
        assert!(!passive_against(&f, "SOV", &e, true, day(7, 22), &mut rng));
        assert!(!passive_against(&f, "ENG", &e, true, day(7, 1), &mut rng));
        let no_war = EnemyFacts {
            war_start: None,
            ..e
        };
        assert!(!passive_against(
            &f,
            "SOV",
            &no_war,
            true,
            day(7, 1),
            &mut rng
        ));
        // A human enemy: never held back from.
        let human = EnemyFacts { human: true, ..e };
        assert!(!passive_against(
            &f,
            "sov",
            &human,
            true,
            day(7, 1),
            &mut rng
        ));
    }

    #[test]
    fn passivity_rolls_twice() {
        let f = front_with("passivity = { SOV = 50 }");
        let today = GameDate::new(1942, 1, 1);
        let e = EnemyFacts {
            war_start: None,
            ..enemy()
        };
        let mut rng = Rng::new(7);
        let n = 20_000;
        let held = (0..n)
            .filter(|_| passive_against(&f, "SOV", &e, true, today, &mut rng))
            .count();
        // 1 − 0.5² = 75 %.
        let share = held as f64 / f64::from(n);
        assert!((share - 0.75).abs() < 0.02, "{share}");
        let always = front_with("passivity = { SOV = 100 }");
        assert!(passive_against(&always, "SOV", &e, true, today, &mut rng));
        let never = front_with("passivity = { SOV = 0 }");
        assert!(!passive_against(&never, "SOV", &e, true, today, &mut rng));
    }

    #[test]
    fn thirty_day_months() {
        let d = |y, m, dd| GameDate::new(y, m, dd);
        assert_eq!(days_between(d(1941, 6, 22), d(1941, 7, 22)), 30);
        assert_eq!(days_between(d(1941, 12, 31), d(1942, 1, 1)), 0);
        assert_eq!(days_between(d(1939, 9, 1), d(1940, 9, 1)), 360);
    }
}
