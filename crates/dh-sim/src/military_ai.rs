//! The front AI (`docs/spec/military-ai.md`): each front object's
//! scheduled method (`0x680EB0`) and what it calls. Built bottom-up: so far
//! the attack-odds estimate every decision compares with the `front { … }`
//! odds, and the check that holds a front back from an enemy.

use crate::rng::Rng;
use dh_data::front::{Distrib, FrontAi};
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
    /// It rests in the front's reserve (its id is in `Ф+0xC8`, §6).
    pub in_reserve: bool,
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
        if !s.in_supply || s.in_reserve || s.already_supplied {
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
/// from the **end** of the list (its tail, `[list+8]`) until
/// [`can_supply_offensively`] passes.
pub fn trim_offensive_supply(list: &mut Vec<ChosenStack>, supplies: f32, oil: f32, days: f32) {
    while !can_supply_offensively(list, supplies, oil, days) {
        list.pop();
    }
}

/// What [`use_strategic_redeployment`] knows about a stack and its trip.
#[derive(Debug, Clone, PartialEq)]
pub struct RedeployTrip {
    /// The stack's commanding country (`0x5224F0`) has byte `+0x37A3` set
    /// (❓ what it is).
    pub country_flag: bool,
    /// `0x49F780(K, stack, target)`, `K` the stack's commanding country:
    /// redeployment there is possible (🔎).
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
    /// The stack's route (`+0x22E`) is empty; with a route the fuel counts
    /// a quarter.
    pub no_route: bool,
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
    if !trip.no_route {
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

/// The map as the front AI's reserve pass sees it (military-ai.md §6).
/// Provinces are ids; `country` is the front's country `C`.
pub trait FrontMap {
    /// Regular neighbours whose connection is not impassable (type ≠ 4), in
    /// the province's adjacency order (`P+0x298`).
    fn neighbours(&self, p: u32) -> Vec<u32>;
    /// Not Ocean or River terrain (8, 9).
    fn is_land(&self, p: u32) -> bool;
    /// Controller id, `None` for none.
    fn controller(&self, p: u32) -> Option<u32>;
    /// Infrastructure exactly 0 (`0x4E92B0`).
    fn no_infrastructure(&self, p: u32) -> bool;
    fn terrain(&self, p: u32) -> u8;
    /// `C` is at war with `country` (`0x44B240`).
    fn at_war(&self, country: u32) -> bool;
    /// `country` is allied with `C` (`0x44B2C0`, alliance byte `+0x31`).
    fn allied(&self, country: u32) -> bool;
}

/// `0x6810E0`: a front province — it has infrastructure and a land
/// neighbour controlled by a country `C` is at war with.
pub fn is_front_province(map: &impl FrontMap, p: u32) -> bool {
    if map.no_infrastructure(p) {
        return false;
    }
    map.neighbours(p)
        .into_iter()
        .any(|n| map.is_land(n) && map.controller(n).is_some_and(|k| map.at_war(k)))
}

/// `0x6819F0..0x681EB2`: the front's reserve provinces (`Ф+0x12A`) —
/// friendly (own or allied), non-front land provinces with infrastructure
/// next to a front province, in insertion order — cut to
/// `max(1, ⌊front provinces / 2⌋)` in three passes (dead ends; Mountain,
/// Jungle, Marsh; then the lowest `front neighbours − set neighbours
/// (+5 for the capital)`). The capital survives the first two passes.
pub fn reserve_provinces(
    map: &impl FrontMap,
    country: u32,
    capital: u32,
    front: &[u32],
) -> Vec<u32> {
    let mut set: Vec<u32> = Vec::new();
    for &p in front {
        for n in map.neighbours(p) {
            let Some(k) = map.controller(n) else { continue };
            if !map.is_land(n) || map.no_infrastructure(n) {
                continue;
            }
            if k != country && !map.allied(k) {
                continue;
            }
            if is_front_province(map, n) || set.contains(&n) {
                continue;
            }
            set.push(n);
        }
    }
    if set.is_empty() {
        return set;
    }
    let keep = (front.len() as i32 / 2).max(1) as usize;
    // Pass 1: dead ends (one neighbour in the set); that neighbour is
    // spared for the rest of the pass.
    let mut spared: Vec<u32> = Vec::new();
    let snapshot = set.clone();
    for p in snapshot {
        if spared.contains(&p) || !set.contains(&p) {
            continue;
        }
        let inside: Vec<u32> = map
            .neighbours(p)
            .into_iter()
            .filter(|n| set.contains(n))
            .collect();
        if inside.len() == 1 && set.len() > keep && p != capital {
            set.retain(|&x| x != p);
            spared.push(inside[0]);
        }
    }
    // Pass 2: hard terrain.
    let snapshot = set.clone();
    for p in snapshot {
        if set.len() > keep && p != capital && matches!(map.terrain(p), 2 | 4 | 6) {
            set.retain(|&x| x != p);
        }
    }
    // Pass 3: down to `keep`.
    while set.len() > keep {
        let mut best = None;
        let mut best_score = 100_000;
        for &p in &set {
            let ns = map.neighbours(p);
            let front_n = ns.iter().filter(|&&n| is_front_province(map, n)).count() as i32;
            let inside = ns.iter().filter(|n| set.contains(n)).count() as i32;
            let score = front_n - inside + if p == capital { 5 } else { 0 };
            if score < best_score {
                best_score = score;
                best = Some(p);
            }
        }
        let Some(b) = best else { break };
        set.retain(|&x| x != b);
    }
    set
}

/// A front stack as the reserve pass (`0x681FC0..0x682387`) sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReserveStack {
    pub province: u32,
    /// A battle in its province (`0x4E4490`), it is fighting (`+0x11C`),
    /// retreating (`+0x17B`) or has a route: not taken.
    pub busy: bool,
    pub in_reserve: bool,
    /// The front's other standing (no route, not retreating) stacks in
    /// its province, itself included.
    pub standing_here: u32,
    /// `0x525850`: average organisation deficit, %.
    pub org_deficit_percent: f32,
    /// Its worst division's organisation / maximum (`0x525740`), `None`
    /// without divisions.
    pub worst_org_share: Option<f32>,
    /// It has an HQ division (`0x51C9A0`).
    pub hq: bool,
}

/// `T = round(divisions · reserve_prop)` (`fistp`, round half to even).
pub fn reserve_target(front_divisions: i32, reserve_prop: f32) -> i32 {
    let x = (f64::from(front_divisions) * f64::from(reserve_prop)) as f32;
    x.round_ties_even() as i32
}

/// One step of filling the reserve (`0x681FC0..`): the next stack to rest
/// — standing, out of battle, not yet in reserve, not the last standing
/// stack on a front province, average organisation deficit + 1 above 20
/// (and above −50); the worst first, the first of equals. Filling runs only
/// while the front has more than 5 divisions and the reserve fewer than
/// `T − 1`.
pub fn next_reserve_stack(map: &impl FrontMap, stacks: &[ReserveStack]) -> Option<usize> {
    let mut best = None;
    // The best score is kept in an f32 local (`fstp [ebp−0x30]`).
    let mut best_score = -50.0f32;
    for (i, s) in stacks.iter().enumerate() {
        if s.province == 0 || s.busy || s.in_reserve {
            continue;
        }
        if is_front_province(map, s.province) && s.standing_here < 2 {
            continue;
        }
        let score = f64::from(s.org_deficit_percent) + 1.0;
        if score > f64::from(best_score) && score > 20.0 {
            best_score = score as f32;
            best = Some(i);
        }
    }
    best
}

/// `0x6822F2..`: a reserve stack leaves the reserve once its worst division
/// has at least 95 % organisation; HQ stacks never leave.
pub fn leaves_reserve(s: &ReserveStack) -> bool {
    !s.hq
        && s.worst_org_share
            .is_some_and(|x| f64::from(x) >= f64::from(0.95f32))
}

/// `E+0x2C` (`0x682917..0x682979`): a front province's defensibility —
/// `5 · land fort size` plus Forest 25, Hills 20, Marsh 40, Mountain 45,
/// Jungle 50 (other terrain 0), stored as `f32`.
pub fn defensibility(land_fort: f32, terrain: u8) -> f32 {
    let base = (f64::from(land_fort) * 5.0) as f32;
    let bonus = match terrain {
        1 => 25.0,
        5 => 20.0,
        4 => 40.0,
        2 => 45.0,
        6 => 50.0,
        _ => return base,
    };
    (f64::from(base) + bonus) as f32
}

/// What [`importance`] reads from a province.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProvinceWorth {
    /// `P+0x19E` (🔎 victory points).
    pub points: i32,
    /// A national province of its controller (`0x4E8860`).
    pub national: bool,
    /// IC size (`P+0x1CA→+0x10`).
    pub ic: f32,
    /// Oil, rare materials, metal, energy (`+0x1FE`, `+0x202`, `+0x20A`,
    /// `+0x206`).
    pub oil: f32,
    pub rare: f32,
    pub metal: f32,
    pub energy: f32,
    /// The capital of its owner (`0x4E8840`).
    pub owner_capital: bool,
}

/// `E+0x34` (`0x6833F1..0x683485`): how much a front province matters —
/// `100 + 10 · points (+20 national) + IC + 0.5 oil + 0.5 rare + 0.2 metal
/// + 0.1 energy (+50 capital)`, with the engine's `f32` stores.
pub fn importance(w: &ProvinceWorth) -> f32 {
    let mut a = (f64::from(w.points) * 10.0 + 100.0) as f32;
    if w.national {
        a = (f64::from(a) + 20.0) as f32;
    }
    let x = f64::from(w.ic)
        + f64::from(a)
        + f64::from(w.oil) * 0.5
        + f64::from(w.rare) * 0.5
        + f64::from(w.metal) * f64::from(0.2f32)
        + f64::from(w.energy) * f64::from(0.1f32);
    let mut a = x as f32;
    if w.owner_capital {
        a = (f64::from(a) + 50.0) as f32;
    }
    a
}

/// `E+0x30` (`0x68348A..0x6834B7`): the threat to a front province — the
/// weighted enemy strength next to it (`E+0x20`), doubled at its owner's
/// capital, over `0.01 · defensibility + 1`. Also returns the doubled
/// strength `t` the `offensive` distribution sums (§7.6).
pub fn threat(enemy_strength: f32, owner_capital: bool, defensibility: f32) -> (f32, f64) {
    let mut t = f64::from(enemy_strength);
    if owner_capital {
        t *= 2.0;
    }
    let d = f64::from(defensibility) * f64::from(0.01f32) + 1.0;
    ((t / d) as f32, t)
}

/// `0x684CF9..0x684E86`: does the front put its offensive off (`Ф+0x11E`)?
/// Only with more than 3 enemy provinces next to it, more free divisions
/// than provinces + 5, more than one **moving** non-reserve stack
/// (`0x5160E0`: the route is not empty), and fewer
/// than 7 postponements so far; then if the share of front provinces with
/// no standing stack exceeds `recklessness · 0.15`.
pub fn postpone_offensive(
    enemy_provinces: usize,
    free_divisions: i32,
    provinces: usize,
    moving_stacks: usize,
    postponed: i32,
    empty_provinces: usize,
    recklessness: i32,
) -> bool {
    if enemy_provinces <= 3
        || free_divisions <= provinces as i32 + 5
        || moving_stacks <= 1
        || provinces == 0
        || postponed >= 7
    {
        return false;
    }
    empty_provinces as f64 / provinces as f64 > f64::from(recklessness) * f64::from(0.15f32)
}

/// What the panic check (§7.4) decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panic {
    /// Not checked this pass (too early, or never run against nobody).
    Unchecked,
    /// The enemy's divisions are below `panic_ratio` × ours: calm (`Ф+0xF8 := 0`).
    Calm,
    /// Against the AI the front waits one more pass (`Ф+0xF8 += 1`).
    Wait,
    /// Ask the country for this many divisions (`vfunc[0xE0]`).
    Request(i32),
}

/// `0x6835B7..0x683913`: does the front panic? `waited` is `Ф+0xF8`;
/// `has_target` — a front province with infrastructure exists to send the
/// help to (the one with the largest infrastructure size gets it), and
/// only then is `waited` reset after a request.
#[allow(clippy::too_many_arguments)]
pub fn panic_check(
    front: &FrontAi,
    passes: i32,
    passed_before: bool,
    vs_human: bool,
    enemy_divisions: i32,
    our_divisions: i32,
    provinces: i32,
    has_target: bool,
    waited: &mut i32,
) -> Panic {
    if passes <= 10 || !(passed_before || vs_human) {
        return Panic::Unchecked;
    }
    let ratio = if vs_human {
        front.panic_ratio_vs_human
    } else {
        front.panic_ratio_vs_ai
    };
    if our_divisions != 0
        && f64::from(enemy_divisions) / f64::from(our_divisions) < f64::from(ratio)
    {
        *waited = 0;
        return Panic::Calm;
    }
    let quarter = (f64::from(our_divisions) * 0.25) as f32;
    let mut req = (quarter.round_ties_even() as i32).max(2);
    if our_divisions + req < provinces {
        req = provinces - our_divisions;
    }
    if *waited < 1 && !vs_human {
        *waited += 1;
        return Panic::Wait;
    }
    if has_target {
        *waited = 0;
    }
    Panic::Request(req)
}

/// A front province's numbers the distribution (§7.6) uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DistribEntry {
    /// `E+0x30` (after the doubling of §7.3).
    pub threat: f32,
    /// `E+0x20`.
    pub enemy_strength: f32,
    /// `E+0x34`.
    pub importance: f32,
    /// `E+0x14`.
    pub friendly_neighbours: i32,
}

/// The total the shares divide by: `reactive` Σ threat (summed in §7.2,
/// before the §7.3 doubling), `offensive` Σ t (the capital-doubled enemy
/// strength), `op_defensive` max(1, Σ friendly neighbours `Ф+0x100`),
/// `even` / `defensive` Σ importance.
pub fn distribution_total(
    d: Distrib,
    threat_sum: f64,
    t_sum: f64,
    friendly_sum: i32,
    importance_sum: f64,
) -> f64 {
    match d {
        Distrib::Reactive => threat_sum,
        Distrib::Offensive => t_sum,
        Distrib::OpDefensive => f64::from(friendly_sum.max(1)),
        Distrib::Even | Distrib::Defensive => importance_sum,
    }
}

/// The share of the free divisions a receiving front province wants:
/// `reactive` threat / total; `offensive` 1 − `E+0x20` / total (the
/// receiver uses `E+0x20`, the donors `E+0x30` — as the engine does);
/// `defensive` importance / total; `op_defensive` friendly neighbours /
/// total; `even` 1 / provinces — times every `province_priorities`
/// multiplier for it.
pub fn receiver_share(
    d: Distrib,
    e: &DistribEntry,
    total: f64,
    provinces: usize,
    priorities: &[f32],
) -> f64 {
    let base = match d {
        Distrib::Reactive => f64::from(e.threat) / total,
        Distrib::Offensive => 1.0 - f64::from(e.enemy_strength) / total,
        Distrib::Defensive => f64::from(e.importance) / total,
        Distrib::OpDefensive => f64::from(e.friendly_neighbours) / total,
        Distrib::Even => 1.0 / provinces as f64,
    };
    priorities.iter().fold(base, |x, &m| x * f64::from(m))
}

/// The divisions a receiver asks for: none if its `share` is at most what
/// it has (`assigned / own_free`); else `trunc((share − cur) · own_free)`;
/// a 0 becomes 1 only for an empty province under `even`; capped so the
/// province holds at most `cap` (`combat[51] · combat[39]`, 24 in vanilla).
pub fn reinforcement_need(share: f64, assigned: i32, own_free: i32, even: bool, cap: i32) -> i32 {
    let cur = f64::from(assigned) / f64::from(own_free);
    if share <= cur {
        return 0;
    }
    let mut need = ((share - cur) * f64::from(own_free)) as i32;
    if need == 0 {
        if assigned == 0 && even {
            need = 1;
        } else {
            return 0;
        }
    }
    if need + assigned > cap {
        need = cap - assigned;
    }
    need
}

/// The misc values the strength estimate reads (`ai[34..37]`, combat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrengthMisc {
    /// `ai[34] == 1.0`: blend ORG and STR as `O·S`, else `(3O + S)/4`.
    pub product_blend: bool,
    /// `ai[35] == 1.0`: times the commanding country's GDE.
    pub use_gde: bool,
    /// `ai[36]`, min ORG (2.0); `ai[37]`, min STR (0.0).
    pub min_org: f32,
    pub min_str: f32,
    /// `combat[263]` CombatMode.
    pub combat_mode: bool,
    /// `combat[63]` experience (0.5), `combat[38]` dig-in (0.01),
    /// `combat[86]` per leader skill point (0.05), `combat[23]` per land fort
    /// level (−0.07).
    pub experience: f32,
    pub dig_in: f32,
    pub leader_skill: f32,
    pub fort: f32,
}

impl Default for StrengthMisc {
    fn default() -> Self {
        StrengthMisc {
            product_blend: false,
            use_gde: false,
            min_org: 2.0,
            min_str: 0.0,
            combat_mode: false,
            experience: 0.5,
            dig_in: 0.01,
            leader_skill: 0.05,
            fort: -0.07,
        }
    }
}

/// One division as the estimate sees it, its stack and the province.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StrengthInput {
    pub org: f32,
    pub str: f32,
    pub experience: f32,
    pub soft_attack: f32,
    pub hard_attack: f32,
    pub toughness: f32,
    pub defensiveness: f32,
    /// In a stack (`+0x6C ≠ 0`); with it: the stack's dig-in, whether its
    /// division count is within its leader's command limit, the leader's
    /// skill, Engineer trait, and the commanding country's GDE.
    pub in_stack: bool,
    pub dig_in: f32,
    pub within_command_limit: bool,
    /// `0x509D60`'s result, kept in x87 there (not rounded to `f32`).
    pub leader_skill: f64,
    pub engineer: bool,
    pub gde: f32,
    /// The province (`prov_id > 0`) and not Ocean/River terrain: the
    /// division's ATT_/DEF_ modifiers for its weather and terrain (none
    /// for weather/terrain without a row).
    pub on_land: bool,
    pub weather_mod: Option<f32>,
    pub terrain_mod: Option<f32>,
    /// Land fort size there, ATT_FORT, the controller's fort factor
    /// (`country[1]`, 1.0).
    pub land_fort: f32,
    pub att_fort: f32,
    pub country_fort: f32,
    /// ATT_RIVER.
    pub att_river: f32,
}

/// `0x500360` (vtable slot `+0x2C` of a land division): the front AI's
/// estimate of a division's combat strength, attacking or defending, with
/// or without "effective ORG" (`eff_org`), across a river or not. The
/// engine returns `M·V` in `st0`, not rounded to `f32` (the stack sum
/// `0x51C140` adds it to an `f32` accumulator).
pub fn division_strength(
    d: &StrengthInput,
    att: bool,
    eff_org: bool,
    river: bool,
    m: &StrengthMisc,
) -> f64 {
    let f = f64::from;
    let mut o = f(d.org);
    if eff_org {
        if o <= f(m.min_org) {
            return 0.0;
        }
        let k: f32 = if o < 5.0 {
            0.02
        } else if o < 10.0 {
            0.04
        } else if o < 15.0 {
            0.08
        } else if o < 20.0 {
            1.0 / 7.0
        } else if o < 25.0 {
            2.0 / 9.0
        } else if o < 30.0 {
            0.5
        } else if o < 35.0 {
            2.0 / 3.0
        } else {
            1.0
        };
        o *= f(k);
    }
    let hundredth = f(0.01f32);
    let o = o * hundredth;
    let st = f(d.str) * hundredth;
    if st <= f(m.min_str) * hundredth {
        return 0.0;
    }
    let b = if m.product_blend {
        o * st
    } else {
        (o * 3.0 + st) * 0.25
    };
    let a = (f(d.soft_attack) * 2.0 + f(d.hard_attack)) * f(1.0f32 / 3.0);
    let x = f(if att { d.toughness } else { d.defensiveness });
    let mut v = if m.combat_mode {
        let c = ((100.0 - x) / 100.0).max(hundredth);
        (c * a * b) as f32
    } else {
        ((x + a) * b) as f32
    };
    let mut mm = (f(d.experience) * f(m.experience) * hundredth + 1.0) as f32;
    let mul = |mm: f32, k: f64| (f(mm) * (1.0 + k)) as f32;
    if d.in_stack && !att {
        mm = mul(mm, f(d.dig_in) * f(m.dig_in));
    }
    if d.in_stack && d.within_command_limit {
        mm = mul(mm, d.leader_skill * f(m.leader_skill));
    }
    if d.on_land {
        if let Some(w) = d.weather_mod {
            mm = mul(mm, f(w));
        }
        if let Some(t) = d.terrain_mod {
            mm = mul(mm, f(t));
        }
        if d.land_fort > 0.0 && att {
            let t = f(d.country_fort) * (f(d.land_fort) * f(m.fort)) * (1.0 - f(d.att_fort));
            mm = mul(mm, t.clamp(f(-0.99f32), 0.0));
        }
    }
    if river {
        let mut r = f(d.att_river);
        if d.engineer {
            r += f(0.2f32);
        }
        mm = mul(mm, r.min(0.0));
    }
    if m.use_gde && d.in_stack {
        v = (f(v) * f(d.gde)) as f32;
    }
    if mm < -0.99 {
        mm = -0.99;
    }
    f(mm) * f(v)
}

/// The terrain bonus §7.6 gives a division class in a province: Hills and
/// mountain troops (class 8) +30, else Mountain and class 8 +50, else
/// Mountain/Jungle/Marsh and motorised/armour (classes 3, 4, 5) −60, else
/// Plains and classes 3/4/5 +50.
fn transfer_terrain_bonus(terrain: u8, class: u8) -> f64 {
    let armour = matches!(class, 3..=5);
    match terrain {
        5 if class == 8 => 30.0,
        2 if class == 8 => 50.0,
        2 | 6 | 4 if armour => -60.0,
        0 if armour => 50.0,
        _ => 0.0,
    }
}

/// `0x684xxx` (§7.6): how good a donor's division is to send to a
/// receiver — `100 · ORG / max ORG`, plus the bonus of the receiver's
/// terrain for its class (`div+0x134`), minus the donor's. The best one
/// (strictly greater, starting from −1) goes first.
pub fn transfer_score(org: f32, max_org: f32, class: u8, to: u8, from: u8) -> f64 {
    100.0 * f64::from(org) / f64::from(max_org) + transfer_terrain_bonus(to, class)
        - transfer_terrain_bonus(from, class)
}

/// What a donor front province gives (§7.6, `0x684ED0` and the main
/// loop): its standing divisions over what its own share wants,
/// truncated; at least enough to bring it down to the cap `cap`;
/// cut to 80 % when the front has plenty (`1.4 · provinces + 5 < own_free`).
/// `in_main_loop` drops the "surplus > 0" gate the donor search applies.
#[allow(clippy::too_many_arguments)]
pub fn donor_gives(
    present: i32,
    standing: i32,
    assigned: i32,
    share: f64,
    own_free: i32,
    provinces: usize,
    cap: i32,
    in_main_loop: bool,
) -> i32 {
    let avail = present.min(standing);
    let surplus = f64::from(avail) / f64::from(own_free) - share;
    if !in_main_loop && (surplus <= 0.0 || assigned <= 0) {
        return 0;
    }
    let mut give = (surplus * f64::from(own_free)) as i32;
    if in_main_loop && 1.4 * provinces as f64 + 5.0 < f64::from(own_free) {
        give = (f64::from(give) * f64::from(0.8f32)) as i32;
    }
    if assigned > cap && give < assigned - cap {
        give = assigned - cap;
    }
    give
}

/// A front province as the placement of a free stack (§7.5) sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceEntry {
    /// Infrastructure (`0x4E92B0`) is not zero.
    pub passable: bool,
    /// `E+0x20` and `E+0x18`.
    pub enemy_strength: f32,
    pub own_strength: f32,
    /// Divisions already assigned (`E+0xC`).
    pub assigned: i32,
    /// `max(leader limit of the stack, 0x6AFBC0(E))`.
    pub cap: i32,
}

/// `0x68391D..0x683F07`: where a free stack of `divisions` goes. The
/// candidates are the front provinces next to it (`neighbours`, indices
/// into `entries`) that are passable and would not overflow (`≤ cap + 1`),
/// plus its own province if it is on the front (`here`, no cap check) —
/// or every front province if there are none. Among them, passable and
/// not overflowing, the largest `enemy − own` (strictly, from −100000);
/// failing that the first front province if passable.
pub fn place_free_stack(
    entries: &[PlaceEntry],
    neighbours: &[usize],
    here: Option<usize>,
    divisions: i32,
) -> Option<usize> {
    let fits = |e: &PlaceEntry| e.passable && divisions + e.assigned <= e.cap + 1;
    let mut y: Vec<usize> = neighbours
        .iter()
        .copied()
        .filter(|&i| fits(&entries[i]))
        .collect();
    y.extend(here);
    let candidates: Vec<usize> = if y.is_empty() {
        (0..entries.len()).collect()
    } else {
        y
    };
    let mut best = None;
    let mut best_score = -100000.0f64;
    for i in candidates {
        let e = &entries[i];
        if !fits(e) {
            continue;
        }
        let score = f64::from(e.enemy_strength) - f64::from(e.own_strength);
        if score > best_score {
            best_score = score;
            best = Some(i);
        }
    }
    best.or_else(|| entries.first().filter(|e| e.passable).map(|_| 0))
}

/// §8.1: an attacking stack the front stops before weighing the battle —
/// its divisions' mean `ORG / max ORG` is below 0.2 (the sum is kept in
/// `f32`, the mean in x87).
pub fn attacker_exhausted(org_shares: &[f32]) -> bool {
    let sum = org_shares.iter().fold(0.0f32, |a, &q| a + q);
    let mut q = f64::from(sum);
    if !org_shares.is_empty() {
        q /= org_shares.len() as f64;
    }
    // An unordered compare (NaN) sets C0 too: such a stack is stopped.
    q < f64::from(0.2f32) || q.is_nan()
}

/// §8.2.3 (`0x685913..0x6859AA`): what a front province under attack
/// decides — `(retreat, stop attacking)`. `od` is the enemy's odds against
/// it, `points` `P+0x19E` (🔎 victory points), `occupied` `0x4684D0(C)`,
/// `org` the mean raw ORG of its stacks (0 with none). The threshold is
/// `Tv = f32(10 · occupied + 0.1 · points + 2)`; retreat at `od ≥ Tv` or
/// ORG ≤ 5, stop at `od ≥ Tv / 2` or ORG ≤ 15 (NaN odds: decided by ORG
/// for the retreat, always stop).
pub fn defence_decision(od: f32, points: i32, occupied: f32, org: f32) -> (bool, bool) {
    let tv = (f64::from(occupied) * 10.0 + f64::from(points) * f64::from(0.1f32) + 2.0) as f32;
    let od = f64::from(od);
    let retreat = od >= f64::from(tv) || f64::from(org) <= 5.0;
    let stop = od >= f64::from(tv) * 0.5 || od.is_nan() || f64::from(org) <= 15.0;
    (retreat, stop)
}

/// §8.2.4: for an exposed front province (`E+0x40`) the retreat is decided
/// by its friendly front neighbours instead — by the **last** of them only
/// (as the engine overwrites it): no battle there → no; else whether the
/// odds of the attack on it exceed 1.5. No neighbours → no retreat.
pub fn exposed_retreat(neighbour_odds: &[Option<f64>]) -> bool {
    match neighbour_odds.last() {
        None | Some(None) => false,
        Some(Some(odds)) => *odds > 1.5,
    }
}

/// §8.1 (`0x68538F..0x6853D6`): does the front call off its attack on an
/// enemy province? The defence is first scaled by `1 − 0.1 · (n − 1)`,
/// `n` the number of distinct provinces the attackers came from
/// (`стек+0x240`; with none the factor is 1.1), stored as `f32`; the
/// attack is called off when the odds are at most `withdraw_odds` (or NaN).
pub fn call_off_attack(
    front: &FrontAi,
    attack: f32,
    defence: f32,
    directions: usize,
    site: &OddsSite,
) -> bool {
    let k = 1.0 - f64::from((directions as i32 - 1) as f32) * f64::from(0.1f32);
    let defence = (f64::from(defence) * k) as f32;
    let odds = attack_odds(front, attack, defence, site);
    // An unordered compare (NaN) also calls it off.
    odds <= f64::from(front.withdraw_odds) || odds.is_nan()
}

/// §9 phase A: a division whose ORG deficit (`100 · (max − org) / max`)
/// is worse than its stack's mean by more than 30 points is split off
/// into a stack of its own (while the stack keeps more than one). The
/// division's deficit stays in x87, the stack's mean is an `f32`.
pub fn split_off(org_deficit: f64, stack_mean_deficit: f32) -> bool {
    org_deficit - f64::from(stack_mean_deficit) > 30.0
}

/// A stack as §9 phase B compares it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MergeStack {
    pub divisions: i32,
    /// `0x5224F0`: the commanding country.
    pub commander: u16,
    pub has_hq: bool,
    /// Has a garrison division (`0x51A100 == 2`).
    pub garrison: bool,
    /// Mean max speed, mean ORG and STR deficits (%), as computed (x87);
    /// [`may_merge`] rounds `s`'s deficits to `f32` as the engine stores them.
    pub speed: f64,
    pub org_deficit: f64,
    pub str_deficit: f64,
    /// Ready: standing, not fighting, `+0x176` clear (checked for `t`).
    pub ready: bool,
    /// Has the combined arms bonus (`vfunc 0x1C (0x8C, 0)`).
    pub combined_arms: bool,
}

/// §9 phase B: may `t` be merged into `s`, given the room left under the
/// leader's limit and whether the union keeps the combined arms share
/// (`0x68A450`, only asked when either has the bonus). The caller checks
/// that `t` is a land stack other than `s`. The differences
/// are truncated (`__ftol`) before the compare.
pub fn may_merge(s: &MergeStack, t: &MergeStack, room: i32, union_keeps_arms: bool) -> bool {
    let tr = |x: f64| x as i32;
    t.ready
        && t.divisions <= room
        && s.commander == t.commander
        && !s.has_hq
        && !t.has_hq
        && s.garrison == t.garrison
        && tr(s.speed - t.speed).abs() <= 2
        && (!(s.combined_arms || t.combined_arms) || union_keeps_arms)
        && f64::from(tr(f64::from(s.org_deficit as f32) - t.org_deficit).abs()) < 25.0
        && f64::from(tr(f64::from(s.str_deficit as f32) - t.str_deficit).abs()) < 60.0
}

/// `0x68A450`: the union of two stacks keeps the combined arms bonus — no
/// garrison or militia, and `0.332 < armour / divisions < 0.667` (armour
/// = MECH + LARM + ARM).
pub fn union_keeps_arms(armour: i32, divisions: i32, garrison_or_militia: bool) -> bool {
    if garrison_or_militia || divisions == 0 {
        return false;
    }
    let r = f64::from(armour) / f64::from(divisions);
    r > f64::from(0.332f32) && r < f64::from(0.667f32)
}

/// §11.3 (`0x686807..0x686861`): the odds a target needs before the front
/// attacks it — `base_attack_odds − 0.15 · postponed` (`Ф+0xF4`), or
/// `min_attack_odds` when one target was asked for (`target_given`), and
/// never below `min_attack_odds`; then **replaced** by `0.7 · min` when
/// another front of ours also borders it (`T+0x8C`) and by `0.5 · min`
/// when the front's first province is out of supply.
pub fn attack_threshold(
    front: &FrontAi,
    postponed: i32,
    target_given: bool,
    another_front: bool,
    no_supply: bool,
) -> f32 {
    let min = front.min_attack_odds;
    let mut thr = (f64::from(front.base_attack_odds) - f64::from(postponed) * 0.15) as f32;
    if target_given {
        thr = min;
    }
    if thr < min {
        thr = min;
    }
    if another_front {
        thr = (f64::from(min) * f64::from(0.7f32)) as f32;
    }
    if no_supply {
        thr = (f64::from(min) * 0.5) as f32;
    }
    thr
}

/// What [`target_score`] reads about an enemy province (§11.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TargetWorth {
    /// Neighbours (passable) controlled by the front's country.
    pub own_neighbours: i32,
    /// `P+0x19E` (🔎 victory points).
    pub points: i32,
    /// It is its controller's capital.
    pub enemy_capital: bool,
    /// Another front of ours borders it (`T+0x8C`).
    pub another_front: bool,
    /// `T+0x41`: an exposed enemy province in a region of more than three
    /// borders it.
    pub weak_neighbour: bool,
    /// Current IC (`0x4ECE90`), oil, rare materials, metal, energy.
    pub ic: f32,
    pub oil: f32,
    pub rare: f32,
    pub metal: f32,
    pub energy: f32,
}

/// §11.2.2: how much the front wants an enemy province — 100 per own
/// neighbour, 15 per victory point, 100 100 for a capital, 200 000 when
/// another front borders it, then (each step truncated) +1000 for
/// `T+0x41`, 5·IC, 10·oil, 10·rare, 2·metal, energy. Higher goes first.
pub fn target_score(w: &TargetWorth) -> i32 {
    let mut score = 100 * w.own_neighbours + 15 * w.points;
    if w.enemy_capital {
        score += 100_100;
    }
    if w.another_front {
        score += 200_000;
    }
    let step = |score: i32, x: f64| (x + f64::from(score)) as i32;
    if w.weak_neighbour {
        score = step(score, 1000.0);
    }
    score = step(score, f64::from(w.ic) * 5.0);
    score = step(score, f64::from(w.oil) * 10.0);
    score = step(score, f64::from(w.rare) * 10.0);
    score = step(score, f64::from(w.metal) * 2.0);
    step(score, f64::from(w.energy))
}

/// §11.3.3: how many enemy-facing divisions a source province keeps at
/// home — half the enemy divisions next to it, at most 5 (rounded to
/// even); three quarters, unbounded, where the threat was doubled; at
/// least 1 if there are any. `None` when it keeps nothing back
/// (`recklessness` 3 or an all-in attack).
pub fn keep_at_home(
    enemy_divisions: i32,
    doubled_threat: bool,
    recklessness: i32,
    all_in: bool,
) -> Option<i32> {
    if recklessness == 3 || all_in {
        return None;
    }
    let sum = f64::from(enemy_divisions);
    let mut keep = if doubled_threat {
        (sum * 0.75).round_ties_even() as i32
    } else {
        ((sum * 0.5).round_ties_even() as i32).min(5)
    };
    if keep == 0 && enemy_divisions > 0 {
        keep = 1;
    }
    Some(keep)
}

/// What §11.3.3 does with the best stack `s0` of a source province.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupUse {
    /// It attacks whole.
    Whole,
    /// It stays (support / garrison).
    Stays,
    /// Divisions are split off it into a new stack that stays home.
    Split,
}

/// §11.3.3: whole if the province keeps `keep` divisions without it and
/// has other stacks; stays if it has one division or the province would
/// fall below `keep`; else split.
pub fn group_use(
    stack_divisions: i32,
    province_divisions: i32,
    province_stacks: i32,
    keep: i32,
) -> GroupUse {
    if province_divisions - stack_divisions >= keep && province_stacks > 1 {
        GroupUse::Whole
    } else if stack_divisions <= 1 || province_divisions - 1 < keep {
        GroupUse::Stays
    } else {
        GroupUse::Split
    }
}

/// §11.4 (`0x688B30`): the least ORG share a stack needs to lead an
/// attack — 0.66, or 0.2 when another front borders the target or it has
/// no defence.
pub fn attack_org_threshold(another_front: bool, undefended: bool) -> f32 {
    if another_front || undefended {
        0.2
    } else {
        0.66
    }
}

/// §12.3.4.4: a front's weight in the pool distribution — `max_front_ratios`
/// for its main enemy (`ratio`, the caller looks it up; a front against a
/// human uses `max_front_ratio`), ×1.25 against a human and ×0.5 for the
/// others when the theatre has any front against a human.
pub fn front_weight(ratio: f32, vs_human: bool, any_human_front: bool) -> f32 {
    if !any_human_front {
        return ratio;
    }
    (f64::from(ratio) * if vs_human { 1.25 } else { 0.5 }) as f32
}

/// §12.3.4.4: the divisions a front wants — the enemy divisions it faces
/// (`Ф+0xFC`) or its province count + 2 (phases 1–3; + 0 in phase 4),
/// at least 1.
pub fn front_desired(enemy_divisions: i32, provinces: i32, phase4: bool) -> f32 {
    let extra = if phase4 { 0 } else { 2 };
    let d = (enemy_divisions as f32).max((provinces + extra) as f32);
    if d < 1.0 {
        1.0
    } else {
        d
    }
}

/// Phase 2: a front over `1.2 · w · lvl + 1` (by the divisions standing
/// in it, `here`) gives a stack back to the garrison.
pub fn front_over_strength(here: i32, desired: f32, weight: f32, level: f32) -> bool {
    f64::from(here) / f64::from(desired) >= f64::from(weight) * f64::from(level) * 1.2 + 1.0
}

/// Phase 3: how many divisions the garrison sends to an undermanned front
/// (`d / des < 0.95 · w · lvl`), or 0 if it is not undermanned; a result
/// below 1 ends the whole phase. `garrison_share` is the last `gshare`.
#[allow(clippy::too_many_arguments)]
pub fn garrison_sends(
    divisions: i32,
    provinces: i32,
    desired: f32,
    weight: f32,
    level: f32,
    garrison_share: f32,
    max_garrison_prop: f32,
    garrison_divisions: i32,
) -> Option<i32> {
    let (d, des, w) = (f64::from(divisions), f64::from(desired), f64::from(weight));
    if provinces < 1 || d / des >= w * f64::from(level) * 0.95 {
        return None;
    }
    let n1 = (w * des - d) as i32;
    let n2 = if divisions >= provinces {
        ((f64::from(garrison_share) - f64::from(max_garrison_prop)) * f64::from(garrison_divisions))
            as i32
    } else {
        (provinces - divisions).min(garrison_divisions)
    };
    Some(n1.min(n2))
}

/// Phase 4: the front the garrison takes a stack from when it is below
/// `min_garrison_prop` — the largest `d / max(Ф+0xFC, n, 1)` (first on a
/// tie), if at least 0.75. `fronts` are `(divisions, enemy divisions,
/// provinces)`.
pub fn front_to_strip(fronts: &[(i32, i32, i32)]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, &(d, fc, n)) in fronts.iter().enumerate() {
        let r = f64::from(d) / f64::from(front_desired(fc, n, true));
        if best.is_none_or(|(_, b)| r > b) {
            best = Some((i, r));
        }
    }
    best.filter(|&(_, r)| r >= f64::from(0.75f32))
        .map(|(i, _)| i)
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
            in_reserve: false,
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
        v[1].in_reserve = true;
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
    fn the_country_trims_from_the_end() {
        let stack = |daily: f32, eligible| ChosenStack {
            supplies: vec![DivisionUse { daily, ese: 1.0 }],
            oil: vec![],
            eligible,
        };
        // Costs 2·30·daily: 60, 120, 60 → 240 + 100 > 300.
        let mut l = vec![stack(2.0, true), stack(1.0, true), stack(1.0, true)];
        trim_offensive_supply(&mut l, 300.0, 1000.0, 30.0);
        assert_eq!(l, [stack(2.0, true), stack(1.0, true)], "180 + 100 fits");
        let mut l = vec![stack(1.0, true), stack(1.0, false), stack(1.0, true)];
        trim_offensive_supply(&mut l, 1e6, 1e6, 30.0);
        assert_eq!(l, [stack(1.0, true)], "until the ineligible one is gone");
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
            no_route: true,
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
            no_route: false,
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

    /// A strip of provinces 1..=n in a row, each next to its neighbours;
    /// the enemy (country 9) holds `enemy`, the rest is ours (1).
    struct Strip {
        n: u32,
        enemy: Vec<u32>,
        terrain: Vec<(u32, u8)>,
        extra: Vec<(u32, u32)>,
    }

    impl FrontMap for Strip {
        fn neighbours(&self, p: u32) -> Vec<u32> {
            let mut v: Vec<u32> = [p.wrapping_sub(1), p + 1]
                .into_iter()
                .filter(|&x| x >= 1 && x <= self.n)
                .collect();
            for &(a, b) in &self.extra {
                if a == p {
                    v.push(b);
                } else if b == p {
                    v.push(a);
                }
            }
            v
        }
        fn is_land(&self, _: u32) -> bool {
            true
        }
        fn controller(&self, p: u32) -> Option<u32> {
            Some(if self.enemy.contains(&p) { 9 } else { 1 })
        }
        fn no_infrastructure(&self, _: u32) -> bool {
            false
        }
        fn terrain(&self, p: u32) -> u8 {
            self.terrain.iter().find(|t| t.0 == p).map_or(0, |t| t.1)
        }
        fn at_war(&self, c: u32) -> bool {
            c == 9
        }
        fn allied(&self, _: u32) -> bool {
            false
        }
    }

    #[test]
    fn front_provinces_border_the_enemy() {
        let m = Strip {
            n: 6,
            enemy: vec![5, 6],
            terrain: vec![],
            extra: vec![],
        };
        let f: Vec<bool> = (1..=6).map(|p| is_front_province(&m, p)).collect();
        assert_eq!(f, [false, false, false, true, true, true]);
    }

    #[test]
    fn reserve_provinces_are_the_friendly_rear_cut_to_half_the_front() {
        // 1-2-3-4 | 5 6 (enemy). Front: 4. Rear next to it: 3.
        let m = Strip {
            n: 6,
            enemy: vec![5, 6],
            terrain: vec![],
            extra: vec![],
        };
        assert_eq!(reserve_provinces(&m, 1, 1, &[4]), [3]);
        // A wider front: provinces 10, 11 front, 3 and 7 behind them.
        let m = Strip {
            n: 12,
            enemy: vec![12],
            terrain: vec![],
            extra: vec![(10, 3), (11, 7)],
        };
        // 11 is the only front province (next to 12); behind it 10 and 7.
        let r = reserve_provinces(&m, 1, 1, &[11]);
        assert_eq!(r.len(), 1, "K = max(1, 1/2)");
    }

    #[test]
    fn hard_terrain_goes_before_the_score_pass() {
        // Front provinces 5 and 6 (next to enemy 7, 8 via extra links);
        // rear 2 (Mountain) and 3 next to them: K = 1.
        let m = Strip {
            n: 8,
            enemy: vec![7, 8],
            terrain: vec![(2, 2)],
            extra: vec![(5, 2), (6, 3)],
        };
        let front = [5, 6];
        assert!(is_front_province(&m, 6));
        let r = reserve_provinces(&m, 1, 99, &front);
        assert_eq!(r, [3], "the mountain went first");
        // The capital is spared by the terrain pass.
        let r = reserve_provinces(&m, 1, 2, &front);
        assert_eq!(r.len(), 1);
    }

    fn rs(deficit: f32) -> ReserveStack {
        ReserveStack {
            province: 1,
            busy: false,
            in_reserve: false,
            standing_here: 1,
            org_deficit_percent: deficit,
            worst_org_share: Some(0.5),
            hq: false,
        }
    }

    #[test]
    fn the_most_tired_rest_first() {
        let m = Strip {
            n: 6,
            enemy: vec![6],
            terrain: vec![],
            extra: vec![],
        };
        let mut v = vec![rs(10.0), rs(30.0), rs(50.0), rs(19.0)];
        v[2].busy = true;
        assert_eq!(next_reserve_stack(&m, &v), Some(1));
        v[1].in_reserve = true;
        assert_eq!(next_reserve_stack(&m, &v), None, "19 + 1 is not above 20");
        // The last standing stack on a front province stays.
        let mut w = rs(80.0);
        w.province = 5;
        assert_eq!(next_reserve_stack(&m, &[w.clone()]), None);
        w.standing_here = 2;
        assert_eq!(next_reserve_stack(&m, &[w]), Some(0));
        assert_eq!(reserve_target(13, 0.1), 1);
        assert_eq!(reserve_target(25, 0.1), 2, "2.5 rounds to even");
        let mut s = rs(0.0);
        s.worst_org_share = Some(0.95);
        assert!(leaves_reserve(&s));
        s.hq = true;
        assert!(!leaves_reserve(&s));
    }

    #[test]
    fn province_defensibility_importance_threat() {
        assert_eq!(defensibility(2.0, 2), 55.0, "fort 2 in mountains");
        assert_eq!(defensibility(0.0, 0), 0.0);
        assert_eq!(defensibility(1.0, 3), 5.0, "desert: nothing");
        let w = ProvinceWorth {
            points: 5,
            national: true,
            ic: 10.0,
            oil: 4.0,
            rare: 2.0,
            metal: 10.0,
            energy: 20.0,
            owner_capital: true,
        };
        // 150 + 20 + 10 + 2 + 1 + 2 + 2 + 50
        assert_eq!(importance(&w), 237.0);
        let (e, t) = threat(30.0, true, 100.0);
        assert_eq!((e, t), (30.0, 60.0), "60 / (1 + 1)");
        assert_eq!(threat(30.0, false, 0.0).0, 30.0);
    }

    #[test]
    fn offensive_postponed_when_too_many_provinces_are_empty() {
        // 10 provinces, 3 empty: 0.3 > 1 · 0.15.
        assert!(postpone_offensive(4, 16, 10, 2, 0, 3, 1));
        assert!(!postpone_offensive(4, 16, 10, 2, 0, 3, 2), "0.3 ≤ 0.3");
        assert!(
            !postpone_offensive(3, 16, 10, 2, 0, 3, 1),
            "≤ 3 enemy provinces"
        );
        assert!(!postpone_offensive(4, 15, 10, 2, 0, 3, 1), "15 ≤ 10 + 5");
        assert!(!postpone_offensive(4, 16, 10, 1, 0, 3, 1));
        assert!(
            !postpone_offensive(4, 16, 10, 2, 7, 3, 1),
            "postponed 7 times"
        );
        assert!(
            postpone_offensive(4, 16, 10, 2, 0, 1, 0),
            "recklessness 0: any empty"
        );
    }

    #[test]
    fn panic_requests_after_waiting_against_the_ai() {
        let f = FrontAi {
            panic_ratio_vs_ai: 2.5,
            panic_ratio_vs_human: 1.5,
            ..FrontAi::default()
        };
        let mut w = 0;
        let check = |w: &mut i32, human, enemy, ours| {
            panic_check(&f, 11, true, human, enemy, ours, 3, true, w)
        };
        assert_eq!(
            panic_check(&f, 10, true, false, 99, 1, 3, true, &mut w),
            Panic::Unchecked
        );
        assert_eq!(check(&mut w, false, 24, 10), Panic::Calm, "2.4 < 2.5");
        assert_eq!(check(&mut w, false, 25, 10), Panic::Wait);
        assert_eq!(w, 1);
        // 0.25 · 10 = 2.5 → 2 (to even).
        assert_eq!(check(&mut w, false, 25, 10), Panic::Request(2));
        assert_eq!(w, 0);
        // Against a human: no waiting; 14 → 3.5 → 4.
        assert_eq!(check(&mut w, true, 21, 14), Panic::Request(4));
        // No divisions at all: panic; at least as many as provinces.
        let mut w = 1;
        assert_eq!(check(&mut w, false, 0, 0), Panic::Request(3));
    }

    #[test]
    fn distribution_shares_and_needs() {
        let e = DistribEntry {
            threat: 30.0,
            enemy_strength: 20.0,
            importance: 150.0,
            friendly_neighbours: 2,
        };
        let share = |d| receiver_share(d, &e, 100.0, 4, &[]);
        assert_eq!(share(Distrib::Reactive), 0.3);
        assert_eq!(share(Distrib::Offensive), 0.8, "1 − E+0x20 / total");
        assert_eq!(share(Distrib::Defensive), 1.5);
        assert_eq!(share(Distrib::OpDefensive), 0.02);
        assert_eq!(share(Distrib::Even), 0.25);
        assert_eq!(receiver_share(Distrib::Even, &e, 1.0, 4, &[2.0, 1.5]), 0.75);
        assert_eq!(
            distribution_total(Distrib::OpDefensive, 1.0, 2.0, 0, 3.0),
            1.0
        );
        assert_eq!(distribution_total(Distrib::Even, 1.0, 2.0, 5, 3.0), 3.0);
        // 20 free, 2 here (0.1), share 0.3: (0.3 − 0.1) · 20 is 3.999… in
        // binary, truncated to 3 (as `_ftol` does); share 0.5 → 8.
        assert_eq!(reinforcement_need(0.3, 2, 20, false, 24), 3);
        assert_eq!(reinforcement_need(0.5, 2, 20, false, 24), 8);
        assert_eq!(reinforcement_need(0.1, 2, 20, false, 24), 0, "share ≤ cur");
        assert_eq!(
            reinforcement_need(0.04, 0, 20, true, 24),
            1,
            "even: empty gets 1"
        );
        assert_eq!(reinforcement_need(0.04, 0, 20, false, 24), 0);
        assert_eq!(
            reinforcement_need(0.9, 20, 100, false, 24),
            4,
            "capped at 24"
        );
    }

    #[test]
    fn division_strength_vanilla() {
        let m = StrengthMisc::default();
        let d = StrengthInput {
            org: 60.0,
            str: 100.0,
            soft_attack: 6.0,
            hard_attack: 3.0,
            toughness: 4.0,
            defensiveness: 8.0,
            ..StrengthInput::default()
        };
        // (3·0.6 + 1)/4 = 0.7; A = 5; defending: 0.7 · (8 + 5) = 9.1.
        assert!((division_strength(&d, false, true, false, &m) - 9.1).abs() < 1e-5);
        // attacking: 0.7 · (4 + 5) = 6.3.
        assert!((division_strength(&d, true, true, false, &m) - 6.3).abs() < 1e-5);
        // ORG 2 is at the minimum (≤): nothing; without eff_org it counts.
        let low = StrengthInput { org: 2.0, ..d };
        assert_eq!(division_strength(&low, true, true, false, &m), 0.0);
        assert!(division_strength(&low, true, false, false, &m) > 0.0);
        // ORG 4.99 → 4.99 · 0.02; ORG 34.9 vs 35: the scale jumps.
        let a = division_strength(&StrengthInput { org: 34.9, ..d }, true, true, false, &m);
        let b = division_strength(&StrengthInput { org: 35.0, ..d }, true, true, false, &m);
        assert!(a < b);
        // Experience 20 → ×1.1; across a river with ATT_RIVER −0.5 → ×0.5.
        let e = StrengthInput {
            experience: 20.0,
            att_river: -0.5,
            ..d
        };
        let base = division_strength(&d, true, true, false, &m);
        let r = division_strength(&e, true, true, true, &m);
        assert!((r - base * 1.1 * 0.5).abs() < 1e-4);
        // An engineer removes up to 0.2 of it; a positive one is cut to 0.
        let g = StrengthInput {
            att_river: 0.1,
            engineer: true,
            ..d
        };
        assert_eq!(division_strength(&g, true, true, true, &m), base);
        // Attacking a level-5 fort: 1 − 0.35.
        let f = StrengthInput {
            on_land: true,
            land_fort: 5.0,
            country_fort: 1.0,
            ..d
        };
        assert!((division_strength(&f, true, true, false, &m) - base * 0.65).abs() < 1e-4);
        assert_eq!(
            division_strength(&f, false, true, false, &m),
            division_strength(&d, false, true, false, &m),
            "the fort does not help the defender here"
        );
    }

    #[test]
    fn transfers_prefer_rested_troops_for_their_terrain() {
        // A fresh armoured division from mountains to plains: 100 + 50 + 60.
        assert_eq!(transfer_score(30.0, 30.0, 4, 0, 2), 210.0);
        // Mountain troops into mountains, from hills: 50 + 50 − 30.
        assert_eq!(transfer_score(15.0, 30.0, 8, 2, 5), 70.0);
        assert_eq!(
            transfer_score(15.0, 30.0, 0, 2, 0),
            50.0,
            "infantry: no bonus"
        );
        // A donor with 6 standing of 20 free, share 0.1: (0.3 − 0.1)·20 → 3.
        assert_eq!(donor_gives(6, 6, 6, 0.1, 20, 4, 24, false), 3);
        assert_eq!(donor_gives(2, 6, 6, 0.1, 20, 4, 24, false), 0, "no surplus");
        assert_eq!(
            donor_gives(6, 6, 0, 0.1, 20, 4, 24, false),
            0,
            "nothing assigned"
        );
        // Plenty of troops (1.4·4 + 5 < 20): 80 %; over the cap: at least down to it.
        assert_eq!(donor_gives(10, 10, 10, 0.1, 20, 4, 24, true), 6);
        assert_eq!(donor_gives(10, 10, 30, 0.1, 20, 4, 24, true), 6);
        assert_eq!(donor_gives(2, 2, 30, 0.5, 20, 4, 24, true), 6, "30 − 24");
    }

    #[test]
    fn free_stacks_go_where_the_enemy_outweighs_us() {
        let e = |enemy, own, assigned| PlaceEntry {
            passable: true,
            enemy_strength: enemy,
            own_strength: own,
            assigned,
            cap: 12,
        };
        let entries = [
            e(10.0, 0.0, 0),
            e(30.0, 5.0, 0),
            e(50.0, 0.0, 12),
            e(40.0, 0.0, 0),
        ];
        // Neighbours 1 and 2: 2 would overflow, so 1.
        assert_eq!(place_free_stack(&entries, &[1, 2], None, 3), Some(1));
        // With its own province 3 on the front: 40 > 25.
        assert_eq!(place_free_stack(&entries, &[1, 2], Some(3), 3), Some(3));
        // No neighbour fits: every province — 3 (40) beats 2 (overflowing).
        assert_eq!(place_free_stack(&entries, &[2], None, 3), Some(3));
        // Nothing fits at all: the first province.
        let full = [e(1.0, 0.0, 12), e(2.0, 0.0, 12)];
        assert_eq!(place_free_stack(&full, &[], None, 3), Some(0));
        let mut blocked = full;
        blocked[0].passable = false;
        assert_eq!(place_free_stack(&blocked, &[], None, 3), None);
    }

    #[test]
    fn current_attacks_are_called_off_at_poor_odds() {
        assert!(attacker_exhausted(&[0.1, 0.25]));
        assert!(!attacker_exhausted(&[0.2, 0.2]), "0.2 is not below 0.2");
        assert!(attacker_exhausted(&[]), "no divisions: 0");
        let f = FrontAi {
            withdraw_odds: 1.0,
            ..FrontAi::default()
        };
        let site = site(0, Weather::Clear);
        // 10 vs 10 from one province: odds 1 ≤ 1 — called off.
        assert!(call_off_attack(&f, 10.0, 10.0, 1, &site));
        // From three provinces the defence counts 0.8: 1.25 > 1.
        assert!(!call_off_attack(&f, 10.0, 10.0, 3, &site));
        // From nowhere (n = 0) the defence grows by 10 %.
        assert!(call_off_attack(&f, 10.5, 10.0, 0, &site));
    }

    #[test]
    fn a_province_under_attack_retreats_or_stops() {
        // Tv = 0 + 0.1 · 10 + 2 = 3.
        assert_eq!(defence_decision(3.0, 10, 0.0, 50.0), (true, true));
        assert_eq!(
            defence_decision(1.5, 10, 0.0, 50.0),
            (false, true),
            "≥ Tv/2"
        );
        assert_eq!(defence_decision(1.0, 10, 0.0, 50.0), (false, false));
        assert_eq!(
            defence_decision(1.0, 10, 0.0, 15.0),
            (false, true),
            "ORG ≤ 15"
        );
        assert_eq!(defence_decision(1.0, 10, 0.0, 5.0), (true, true), "ORG ≤ 5");
        // Half the home IC occupied: Tv = 8.
        assert_eq!(defence_decision(7.0, 10, 0.5, 50.0), (false, true));
        assert_eq!(defence_decision(f32::NAN, 0, 0.0, 50.0), (false, true));
        assert!(attacker_exhausted(&[f32::NAN]));
        assert!(exposed_retreat(&[None, Some(2.0)]));
        assert!(!exposed_retreat(&[Some(2.0), None]), "only the last counts");
        assert!(!exposed_retreat(&[Some(1.5)]));
        assert!(!exposed_retreat(&[]));
    }

    #[test]
    fn stacks_merge_when_alike() {
        assert!(split_off(70.0, 30.0));
        assert!(!split_off(60.0, 30.0), "strictly more than 30");
        let s = MergeStack {
            divisions: 3,
            commander: 1,
            has_hq: false,
            garrison: false,
            speed: 4.0,
            org_deficit: 10.0,
            str_deficit: 0.0,
            ready: true,
            combined_arms: false,
        };
        let t = MergeStack {
            divisions: 2,
            speed: 6.9,
            org_deficit: 34.9,
            ..s
        };
        assert!(may_merge(&s, &t, 2, false), "Δspeed trunc 2, ΔORG trunc 24");
        assert!(!may_merge(&s, &t, 1, false), "no room");
        assert!(!may_merge(&s, &MergeStack { speed: 7.0, ..t }, 2, false));
        assert!(!may_merge(
            &s,
            &MergeStack {
                org_deficit: 35.0,
                ..t
            },
            2,
            false
        ));
        assert!(!may_merge(&s, &MergeStack { has_hq: true, ..t }, 2, false));
        assert!(!may_merge(
            &s,
            &MergeStack {
                garrison: true,
                ..t
            },
            2,
            false
        ));
        assert!(!may_merge(&s, &MergeStack { commander: 2, ..t }, 2, false));
        let arms = MergeStack {
            combined_arms: true,
            ..t
        };
        assert!(!may_merge(&s, &arms, 2, false));
        assert!(may_merge(&s, &arms, 2, true));
        assert!(union_keeps_arms(2, 5, false));
        assert!(union_keeps_arms(1, 3, false), "1/3 > 0.332");
        assert!(!union_keeps_arms(1, 4, false), "0.25");
        assert!(union_keeps_arms(2, 3, false), "2/3 < 0.667");
        assert!(!union_keeps_arms(7, 10, false), "0.7");
        assert!(!union_keeps_arms(2, 5, true));
    }

    #[test]
    fn the_attack_threshold_falls_as_the_front_waits() {
        let f = FrontAi {
            base_attack_odds: 1.3,
            min_attack_odds: 1.1,
            ..FrontAi::default()
        };
        assert_eq!(attack_threshold(&f, 0, false, false, false), 1.3);
        assert!((attack_threshold(&f, 1, false, false, false) - 1.15).abs() < 1e-6);
        assert_eq!(
            attack_threshold(&f, 5, false, false, false),
            1.1,
            "floored at min"
        );
        assert_eq!(attack_threshold(&f, 0, true, false, false), 1.1);
        assert!((attack_threshold(&f, 0, false, true, false) - 0.77).abs() < 1e-6);
        assert!((attack_threshold(&f, 0, false, true, true) - 0.55).abs() < 1e-6);
    }

    #[test]
    fn targets_groups_and_keeping_home() {
        let w = TargetWorth {
            own_neighbours: 2,
            points: 3,
            ic: 1.5,
            oil: 0.25,
            energy: 0.9,
            ..TargetWorth::default()
        };
        // 200 + 45 → +7.5 → 252 → +2.5 → 254 → +0.9 → 254.
        assert_eq!(target_score(&w), 254);
        let cap = TargetWorth {
            enemy_capital: true,
            another_front: true,
            weak_neighbour: true,
            ..w
        };
        assert_eq!(target_score(&cap), 254 + 100_100 + 200_000 + 1000);
        assert_eq!(keep_at_home(5, false, 1, false), Some(2), "2.5 → 2");
        assert_eq!(keep_at_home(7, false, 1, false), Some(4), "3.5 → 4");
        assert_eq!(keep_at_home(20, false, 1, false), Some(5));
        assert_eq!(keep_at_home(20, true, 1, false), Some(15));
        assert_eq!(keep_at_home(1, false, 1, false), Some(1), "0.5 → 0 → 1");
        assert_eq!(keep_at_home(0, false, 1, false), Some(0));
        assert_eq!(keep_at_home(9, false, 3, false), None);
        assert_eq!(keep_at_home(9, false, 1, true), None);
        assert_eq!(group_use(3, 8, 2, 5), GroupUse::Whole);
        assert_eq!(group_use(3, 8, 1, 5), GroupUse::Split);
        assert_eq!(group_use(1, 8, 1, 5), GroupUse::Stays);
        assert_eq!(group_use(3, 5, 1, 5), GroupUse::Stays, "4 < 5");
        assert_eq!(attack_org_threshold(false, false), 0.66);
        assert_eq!(attack_org_threshold(true, false), 0.2);
    }

    #[test]
    fn king_spreads_the_pool() {
        assert_eq!(front_weight(2.0, false, false), 2.0);
        assert_eq!(front_weight(2.0, true, true), 2.5);
        assert_eq!(front_weight(2.0, false, true), 1.0);
        assert_eq!(front_desired(10, 3, false), 10.0);
        assert_eq!(front_desired(2, 3, false), 5.0);
        assert_eq!(front_desired(0, 0, true), 1.0);
        // lvl 0.5, w 2: over 2.2 per wanted division.
        assert!(front_over_strength(22, 10.0, 2.0, 0.5));
        assert!(!front_over_strength(21, 10.0, 2.0, 0.5));
        // d 5 of des 10 at w 2, lvl 0.5: 0.5 < 0.95 → n1 = 15, n2 = (0.6 − 0.2)·20 = 8.
        assert_eq!(garrison_sends(5, 4, 10.0, 2.0, 0.5, 0.6, 0.2, 20), Some(8));
        // Fewer divisions than provinces: n2 = min(4 − 2, 20).
        assert_eq!(garrison_sends(2, 4, 10.0, 2.0, 0.5, 0.6, 0.2, 20), Some(2));
        assert_eq!(garrison_sends(10, 4, 10.0, 2.0, 0.5, 0.6, 0.2, 20), None);
        assert_eq!(
            garrison_sends(5, 4, 10.0, 2.0, 0.5, 0.2, 0.2, 20),
            Some(0),
            "ends the phase"
        );
        assert_eq!(front_to_strip(&[(3, 4, 2), (8, 4, 2), (8, 2, 4)]), Some(1));
        assert_eq!(front_to_strip(&[(2, 4, 2)]), None, "0.5 < 0.75");
    }
}
