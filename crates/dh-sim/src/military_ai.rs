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
    // An unordered x87 compare sets C3 as for equal: NaN counts as 0.
    if attack == 0.0 || attack.is_nan() {
        return 0.0;
    }
    if defence == 0.0 || defence.is_nan() {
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

fn crate_atoi(v: &dh_text::Value) -> i32 {
    v.as_scalar()
        .map_or(0, |s| dh_data::events::atoi(s.as_str()) as i32)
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
///    with `T` began → yes (every entry for `T` is tried).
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
    // Every entry for `T` is tried (a repeated tag: the largest counts).
    if let Some(start) = enemy.war_start {
        let days = days_between(start, today);
        if front
            .enemy_handicap
            .all(&tag)
            .any(|v| days < i64::from(crate_atoi(v)))
        {
            return true;
        }
    }
    false
}

/// Misc `ai[12..15]` (`misc.txt` section `ai`; globals `0x8775E4..0x8775F0`):
/// the offensive-supply limits of the front AI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffensiveSupplyMisc {
    /// `ai[12]`: keep supplies above this × the critical level (1.0).
    pub supplies_reserve: f32,
    /// `ai[13]`: the same for oil (1.0).
    pub oil_reserve: f32,
    /// `ai[14]`: skip a stack whose ESE is above this (0.8).
    pub max_ese: f32,
    /// `ai[15]` × 100 (the loader scales it): skip a stack whose average
    /// ORG or STR loss, in % of the maximum, is above this (0.2 → 20).
    pub max_damage_percent: f32,
}

impl Default for OffensiveSupplyMisc {
    fn default() -> Self {
        OffensiveSupplyMisc {
            supplies_reserve: 1.0,
            oil_reserve: 1.0,
            max_ese: 0.8,
            max_damage_percent: 20.0,
        }
    }
}

/// The supplies and oil the front AI may spend on offensive supply
/// (`0x689840`, before its loop), or `None` when it spends nothing.
///
/// Before the warm-up (`[0xDC1500]`, ai-production.md §0.2): supplies
/// must exceed 5000 and oil 10 000, and the budget is what lies above.
/// After it: `stock − critical · ai[12/13]` (`critical` = country
/// `+0x3BD0`, ❓ what it is); supplies must stay above 0, a negative oil
/// budget becomes 0.
pub fn offensive_supply_budget(
    supplies: f32,
    oil: f32,
    warmed_up: bool,
    critical: f32,
    misc: &OffensiveSupplyMisc,
) -> Option<(f32, f32)> {
    if !warmed_up {
        if supplies <= 5000.0 || oil <= 10_000.0 {
            return None;
        }
        return Some((supplies - 5000.0, oil - 10_000.0));
    }
    let s = f64::from(supplies) - f64::from(critical) * f64::from(misc.supplies_reserve);
    if s <= 0.0 {
        return None;
    }
    let o = f64::from(oil) - f64::from(critical) * f64::from(misc.oil_reserve);
    Some((s as f32, if o < 0.0 { 0.0 } else { o as f32 }))
}

/// One division's part of an offensive-supply cost: its daily
/// consumption (supplies `0x4FD570(0)`, or oil as below) and its ESE
/// (`0x4FD120(1)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DivisionUse {
    pub daily: f32,
    pub ese: f32,
}

/// `0x4A44C0` / `0x4A4540`: the cost of offensive supply for a set of
/// divisions — `2 · days · Σ daily / ESE`, the sum kept in `f32`, `days`
/// the misc «Days in offensive supply» (`[0xD7CE84]`, vanilla 30).
///
/// For supplies `daily` is `0x4FD570(0)` (logistics.md A2.2, outside
/// combat); for oil it is `f32(STR/maxSTR · fuelconsumption · maxSTR ·
/// 0.01)`, i.e. the division's fuel use at its current strength.
pub fn offensive_supply_cost(divisions: &[DivisionUse], days: f32) -> f64 {
    let mut sum = 0.0f32;
    for d in divisions {
        sum = (f64::from(d.daily) / f64::from(d.ese) + f64::from(sum)) as f32;
    }
    f64::from(days) * f64::from(sum) * 2.0
}

/// The oil `daily` of [`DivisionUse`] (`0x4A4579..0x4A459B`).
pub fn division_oil_daily(strength: f32, max_strength: f32, fuel_consumption: f32) -> f32 {
    let share = f64::from(strength) / f64::from(max_strength);
    let f = f64::from(fuel_consumption) * f64::from(max_strength) * f64::from(0.01f32);
    (share * f) as f32
}

/// One of the front's stacks as offensive-supply selection sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct SupplyCandidate {
    /// `0x523D80`: the stack is in supply.
    pub in_supply: bool,
    /// Its province is in the front's set `+0xC8` (❓ which provinces).
    pub excluded: bool,
    /// `0x4FD100`: one of its divisions already has offensive supply.
    pub already_supplied: bool,
    /// `0x51C2F0`.
    pub ese: f32,
    /// `0x525850` / `0x5258E0`: the average over its divisions of
    /// `100 · (max − current) / max` for ORG and for STR.
    pub org_loss_percent: f32,
    pub str_loss_percent: f32,
    /// [`offensive_supply_cost`] of the stack alone, supplies and oil.
    pub supplies_cost: f64,
    pub oil_cost: f64,
    /// `0x51A210`: the sum of its divisions' STR.
    pub strength: f32,
}

/// `0x689840`: the stacks of a front (in the order of its list `+0xA4`)
/// that get offensive supply, while the budget lasts. Each must be in
/// supply, outside the excluded set, not yet supplied, ESE ≤ `ai[14]`,
/// ORG and STR loss ≤ `ai[15]`; then supplies cost ≤ the supplies left,
/// oil cost ≤ the oil left and oil cost ≤ STR · `max_fuel_offensive`. A
/// stack taken pays from both budgets; one that does not fit is skipped
/// and the next tried.
pub fn select_offensive_supply(
    stacks: &[SupplyCandidate],
    budget: (f32, f32),
    max_fuel_offensive: f32,
    misc: &OffensiveSupplyMisc,
) -> Vec<usize> {
    let (mut supplies, mut oil) = budget;
    let mut out = Vec::new();
    for (i, s) in stacks.iter().enumerate() {
        if !s.in_supply || s.excluded || s.already_supplied {
            continue;
        }
        if s.ese > misc.max_ese
            || s.org_loss_percent > misc.max_damage_percent
            || s.str_loss_percent > misc.max_damage_percent
        {
            continue;
        }
        if s.supplies_cost > f64::from(supplies) || s.oil_cost > f64::from(oil) {
            continue;
        }
        let (sc, oc) = (s.supplies_cost as f32, s.oil_cost as f32);
        if f64::from(s.strength) * f64::from(max_fuel_offensive) < f64::from(oc) {
            continue;
        }
        supplies = (f64::from(supplies) - f64::from(sc)) as f32;
        oil = (f64::from(oil) - f64::from(oc)) as f32;
        out.push(i);
    }
    out
}

/// A stack chosen by [`select_offensive_supply`], as the country's own
/// check (`0x4A45D0`) sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChosenStack {
    /// Its divisions for the supplies and the oil cost.
    pub supplies: Vec<DivisionUse>,
    pub oil: Vec<DivisionUse>,
    /// The per-stack conditions: owned by the country (or 🔎 a stack whose
    /// military it controls), a land stack, in supply, not retreating
    /// (`+0x17B`), no division already offensively supplied.
    pub eligible: bool,
}

/// `0x4A45D0`: the country can pay for the whole list — its cost (the
/// divisions of all stacks summed together) plus 100 within the stock, for
/// supplies and for oil — and every stack is eligible. An empty list passes.
pub fn can_supply_offensively(list: &[ChosenStack], supplies: f32, oil: f32, days: f32) -> bool {
    if list.is_empty() {
        return true;
    }
    let all = |f: fn(&ChosenStack) -> &Vec<DivisionUse>| -> Vec<DivisionUse> {
        list.iter().flat_map(|s| f(s).iter().copied()).collect()
    };
    if offensive_supply_cost(&all(|s| &s.supplies), days) + 100.0 > f64::from(supplies) {
        return false;
    }
    if offensive_supply_cost(&all(|s| &s.oil), days) + 100.0 > f64::from(oil) {
        return false;
    }
    list.iter().all(|s| s.eligible)
}

/// The core's loop after the selection (`0x680FCC..0x681008`): drop stacks
/// from the **front** of the list until [`can_supply_offensively`] passes.
pub fn trim_offensive_supply(list: &mut Vec<ChosenStack>, supplies: f32, oil: f32, days: f32) {
    while !can_supply_offensively(list, supplies, oil, days) {
        list.remove(0);
    }
}

/// What [`use_strategic_redeployment`] knows about a stack and its trip.
#[derive(Debug, Clone, PartialEq)]
pub struct RedeployTrip {
    /// The stack's commanding country (`0x5224F0`) has byte `+0x37A3` set
    /// (❓ what it is).
    pub country_flag: bool,
    /// `0x49F780(C, stack, target)`: redeployment there is possible (🔎).
    pub possible: bool,
    /// `0x5BC404`: the normal move's time in hours.
    pub hours: i32,
    /// `0x44E540(C, stack, target)` (🔎 a distance).
    pub distance: i32,
    /// The stack's divisions (`+0x22`).
    pub divisions: i32,
    /// `0x527370(C+0x4504, 0)`: the country's divisions (🔎).
    pub country_divisions: i32,
    /// The country's list `+0x4518` (🔎 stacks being redeployed).
    pub redeploying: i32,
    /// `0x5253A0(stack)`: passes the cap below anyway (❓).
    pub over_cap_ok: bool,
    /// The divisions' fuel use in combat or moving, `0x4FD380(1)` each.
    pub fuel: Vec<f32>,
    /// `stack+0x22E` `vfunc+8` (❓); without it the fuel counts a quarter.
    pub full_fuel: bool,
}

/// `0x6AC080`: does the front AI send a stack to `target` by strategic
/// redeployment rather than marching?
///
/// `force_hours` is misc `ai[25]` («Force strategic redeployment if
/// movement time is longer then X hours», −1 → 10 000 000);
/// `economy` is (`economy[19]`, `economy[17]`).
pub fn use_strategic_redeployment(
    trip: &RedeployTrip,
    max_redeploying: f32,
    strat_redeploy_threshold: i32,
    force_hours: i32,
    economy: (f32, f32),
) -> bool {
    if !trip.country_flag || !trip.possible {
        return false;
    }
    let t = trip.hours;
    if t >= force_hours {
        return true;
    }
    // `_ftol`: truncation.
    let cap =
        (f64::from(max_redeploying) * f64::from(trip.country_divisions)) as i32 - trip.redeploying;
    if t <= (trip.distance * 3 + 3) * 8 {
        return false;
    }
    if trip.divisions > cap && !trip.over_cap_ok {
        return false;
    }
    if t > strat_redeploy_threshold * 24 {
        return true;
    }
    let mut fuel = 0.0f32;
    for &f in &trip.fuel {
        fuel = (f64::from(f) + f64::from(fuel)) as f32;
    }
    let mut f = f64::from(fuel);
    if !trip.full_fuel {
        f *= 0.25;
    }
    let (e19, e17) = economy;
    let march = (f64::from(t) * (f * f64::from(e19))) as f32;
    let march6 = (f64::from(march) * f64::from(1.0f32 / 6.0)) as f32;
    let redeploy = (f64::from(trip.divisions) * f64::from(trip.distance) * f64::from(e17)
        + f64::from(march) * f64::from(1.0f32 / 24.0))
        * f64::from(1.1f32);
    redeploy < f64::from(march6)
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
        assert_eq!(
            attack_odds(&f, f32::NAN, 1.0, &s),
            0.0,
            "x87: unordered = equal"
        );
        assert_eq!(attack_odds(&f, 1.0, f32::NAN, &s), 1_000_000.0);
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
        // A tag written twice: either entry holds the front back.
        let twice = front_with("enemy_handicap = { SOV = 5 SOV = 30 }");
        assert!(passive_against(
            &twice,
            "SOV",
            &e,
            true,
            day(7, 21),
            &mut rng
        ));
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

    #[test]
    fn budget_before_and_after_warm_up() {
        let m = OffensiveSupplyMisc::default();
        assert_eq!(
            offensive_supply_budget(5000.0, 20_000.0, false, 0.0, &m),
            None
        );
        assert_eq!(
            offensive_supply_budget(6000.0, 10_000.0, false, 0.0, &m),
            None
        );
        assert_eq!(
            offensive_supply_budget(6000.0, 12_000.0, false, 9e9, &m),
            Some((1000.0, 2000.0)),
            "the critical level is not used before the warm-up"
        );
        assert_eq!(
            offensive_supply_budget(600.0, 50.0, true, 100.0, &m),
            Some((500.0, 0.0)),
            "negative oil becomes 0"
        );
        assert_eq!(offensive_supply_budget(100.0, 500.0, true, 100.0, &m), None);
    }

    #[test]
    fn cost_is_twice_the_days_of_use_over_ese() {
        let d = [
            DivisionUse {
                daily: 1.0,
                ese: 0.5,
            },
            DivisionUse {
                daily: 3.0,
                ese: 1.0,
            },
        ];
        // 2 · 30 · (2 + 3)
        assert_eq!(offensive_supply_cost(&d, 30.0), 300.0);
        assert_eq!(offensive_supply_cost(&[], 30.0), 0.0);
        // Oil: fuel use 2.0 at 50 of 100 STR → 1.0 a day.
        assert!((division_oil_daily(50.0, 100.0, 2.0) - 1.0).abs() < 1e-6);
    }

    fn candidate(cost: f64) -> SupplyCandidate {
        SupplyCandidate {
            in_supply: true,
            excluded: false,
            already_supplied: false,
            ese: 0.5,
            org_loss_percent: 0.0,
            str_loss_percent: 0.0,
            supplies_cost: cost,
            oil_cost: cost,
            strength: 100.0,
        }
    }

    #[test]
    fn selection_filters_and_spends_the_budget() {
        let m = OffensiveSupplyMisc::default();
        let mut v = vec![candidate(40.0); 8];
        v[0].in_supply = false;
        v[1].excluded = true;
        v[2].already_supplied = true;
        v[3].ese = 0.81;
        v[4].org_loss_percent = 20.5;
        v[5].str_loss_percent = 21.0;
        v[6].supplies_cost = 110.0; // too dear, the next one still fits
        assert_eq!(select_offensive_supply(&v, (100.0, 100.0), 1.0, &m), [7]);
        // 70 fits; then 40 no longer does.
        let (mut a, b) = (candidate(70.0), candidate(40.0));
        a.oil_cost = 0.0;
        assert_eq!(
            select_offensive_supply(&[a, b], (100.0, 100.0), 1.0, &m),
            [0]
        );
        // Exactly at the limits passes.
        let mut w = candidate(50.0);
        (w.ese, w.org_loss_percent) = (0.8, 20.0);
        let two = select_offensive_supply(&[w.clone(), w.clone(), w], (100.0, 100.0), 1.0, &m);
        assert_eq!(two, [0, 1], "the third finds the budget spent");
        // max_fuel_offensive caps oil against STR.
        let c = candidate(50.0);
        assert!(
            select_offensive_supply(std::slice::from_ref(&c), (100.0, 100.0), 0.49, &m).is_empty()
        );
        assert_eq!(select_offensive_supply(&[c], (100.0, 100.0), 0.5, &m), [0]);
    }

    #[test]
    fn the_country_trims_from_the_front() {
        let stack = |daily: f32, eligible| ChosenStack {
            supplies: vec![DivisionUse { daily, ese: 1.0 }],
            oil: vec![],
            eligible,
        };
        // Costs 2·30·daily: 60, 120, 60 → 240 + 100 > 300.
        let mut l = vec![stack(1.0, true), stack(2.0, true), stack(1.0, true)];
        trim_offensive_supply(&mut l, 300.0, 1000.0, 30.0);
        assert_eq!(l.len(), 2, "180 + 100 fits");
        let mut l = vec![stack(1.0, true), stack(1.0, false), stack(1.0, true)];
        trim_offensive_supply(&mut l, 1e6, 1e6, 30.0);
        assert_eq!(l.len(), 1, "until the ineligible one is gone");
        let mut l = vec![stack(10.0, true)];
        trim_offensive_supply(&mut l, 600.0, 1e6, 30.0);
        assert!(l.is_empty());
        assert!(can_supply_offensively(&[], 0.0, 0.0, 30.0));
    }

    fn trip() -> RedeployTrip {
        RedeployTrip {
            country_flag: true,
            possible: true,
            hours: 200,
            distance: 3,
            divisions: 2,
            country_divisions: 100,
            redeploying: 0,
            over_cap_ok: false,
            fuel: vec![1.0, 1.0],
            full_fuel: true,
        }
    }

    #[test]
    fn strategic_redeployment_rules() {
        let go =
            |t: &RedeployTrip| use_strategic_redeployment(t, 0.25, 10, 10_000_000, (1.0, 10.0));
        let t = trip();
        // 200 h > 96 = (3·3+3)·8 and ≤ 240 (10 days); march 200·2 = 400,
        // /6 = 66.7; redeploy (2·3·10 + 400/24)·1.1 = 84.3 → no.
        assert!(!go(&t));
        // Over the threshold of 10 days → yes.
        assert!(go(&RedeployTrip {
            hours: 241,
            ..t.clone()
        }));
        assert!(!go(&RedeployTrip {
            hours: 240,
            ..t.clone()
        }));
        // Too short a trip → no, even past the threshold days.
        assert!(!go(&RedeployTrip {
            hours: 96,
            ..t.clone()
        }));
        // More fuel makes marching dearer: 2·10 = 20/day → march 4000.
        assert!(go(&RedeployTrip {
            fuel: vec![10.0, 10.0],
            ..t.clone()
        }));
        // ... but a quarter of it if the flag is off: 1000/6 = 166.7 vs
        // (60 + 41.7)·1.1 = 111.8 → still yes.
        assert!(go(&RedeployTrip {
            fuel: vec![10.0, 10.0],
            full_fuel: false,
            ..t.clone()
        }));
        // The cap: 0.25 · 100 − 24 = 1 < 2 divisions.
        let capped = RedeployTrip {
            hours: 300,
            redeploying: 24,
            ..t.clone()
        };
        assert!(!go(&capped));
        assert!(go(&RedeployTrip {
            over_cap_ok: true,
            ..capped
        }));
        // misc ai[25]: forced at or beyond it, before any other rule.
        let short = RedeployTrip {
            hours: 10,
            ..t.clone()
        };
        assert!(use_strategic_redeployment(&short, 0.25, 5, 10, (1.0, 10.0)));
        assert!(!go(&RedeployTrip {
            possible: false,
            ..t
        }));
    }
}
