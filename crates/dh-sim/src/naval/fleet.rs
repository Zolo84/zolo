//! What a naval battle reads from its fleets (`re/naval` §1.2, §2.2–2.5):
//! ship categories, fleet roles and who is ready to attack whom, the
//! fleets' composition and speed, the distance each side wants to fight
//! at, the battle distance and how it moves, and the sides' positioning.
//!
//! The functions here are pure: the battle ([`super::NavalWarfare`]) feeds
//! them what it reads from the world.

use crate::Params;
use dh_data::Weather;

/// Real ship types (`+0x134`, the `#ID` of `division_types.txt`).
pub mod class {
    pub const BB: usize = 21;
    pub const CL: usize = 22;
    pub const CA: usize = 23;
    pub const BC: usize = 24;
    pub const DD: usize = 25;
    pub const CV: usize = 26;
    pub const CVE: usize = 27;
    pub const SS: usize = 28;
    pub const NSS: usize = 29;
    pub const TP: usize = 30;
}

/// Fleet roles (`0x517F20`), named by the ship type that stands for them.
pub mod role {
    /// Surface fleet (battleships and cruisers).
    pub const SURFACE: u32 = 21;
    pub const DESTROYERS: u32 = 25;
    pub const CARRIERS: u32 = 26;
    pub const ESCORT_CARRIERS: u32 = 27;
    pub const SUBMARINES: u32 = 28;
    pub const TRANSPORTS: u32 = 30;
    pub const MIXED: u32 = 140;
}

/// Target category of a ship (`0x4FCA80`, the battle's three target lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    /// Battleships, heavy and battle cruisers, carriers, transports and
    /// anything else.
    Capital = 0,
    /// Submarines.
    Sub = 1,
    /// Light cruisers and destroyers ("screens").
    Screen = 2,
}

impl Category {
    pub fn of(class: usize) -> Self {
        match class {
            class::CL | class::DD => Category::Screen,
            class::SS | class::NSS => Category::Sub,
            _ => Category::Capital,
        }
    }
}

/// A submarine (`+0x15E`).
pub fn is_sub(class: usize) -> bool {
    matches!(class, class::SS | class::NSS)
}

/// What the fleet-level formulas read of one ship.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShipInfo {
    /// Real type ([`class`]).
    pub class: usize,
    /// Carries an air group (`+0x2FC`).
    pub cag: bool,
    /// Current organisation (`+0xF4`).
    pub org: f32,
    /// `seaattack` (`+0x2E4`).
    pub sea_attack: f32,
    /// Firing range `distance` (`+0x2D8`).
    pub distance: f32,
    /// `maxspeed` (`+0x110`).
    pub max_speed: f32,
}

impl ShipInfo {
    /// Able to fight (`0x504320(ship, 0)`): organisation at least 0.5 and
    /// some sea attack.
    pub fn capable(&self) -> bool {
        self.org >= crate::params::MIN_ORG_TO_FIRE && self.sea_attack > 0.0
    }
}

/// A side as the fleet formulas see it: its fleets in the order they
/// joined, each a list of ships.
pub type SideShips = [Vec<ShipInfo>];

/// A fleet of submarines only (`0x518810`): at least one ship, all
/// submarines.
pub fn sub_fleet(ships: &[ShipInfo]) -> bool {
    !ships.is_empty() && ships.iter().all(|s| is_sub(s.class))
}

/// Every fleet of the side is a submarine fleet (`0x5271E0`; true for no
/// fleets).
pub fn all_sub_fleets(side: &SideShips) -> bool {
    side.iter().all(|f| sub_fleet(f))
}

/// No fleet of the side but its submarine fleets has a surface ship able
/// to fight (`0x527210`).
pub fn no_capable_surface(side: &SideShips) -> bool {
    side.iter()
        .filter(|f| !sub_fleet(f))
        .all(|f| !f.iter().any(|s| !is_sub(s.class) && s.capable()))
}

/// The distance a side wants to fight at (`0x4C5E30`, §2.2): 0.9 times
/// the shortest range among its ships of the class that sets it, so that
/// all of them can fire. Only ships able to fight count. Carriers with
/// their air groups set it, else capital ships, else screens and
/// submarines — screens alone against an enemy without surface ships
/// able to fight, or made only of submarines.
pub fn desired_distance(own: &SideShips, enemy: &SideShips) -> f32 {
    let (mut cag, mut cap, mut scr) = (false, false, false);
    let (mut m_cag, mut m_cap, mut m_scr, mut m_any) = (5.0f32, 5.0f32, 5.0f32, 5.0f32);
    for s in own.iter().flatten().filter(|s| s.capable()) {
        let d = s.distance;
        if s.cag {
            if d < m_cag {
                m_cag = d;
            }
            cag = true;
        } else if Category::of(s.class) == Category::Capital {
            if d < m_cap {
                m_cap = d;
            }
            cap = true;
        } else {
            if Category::of(s.class) == Category::Screen {
                if d < m_scr {
                    m_scr = d;
                }
                scr = true;
            }
            if d < m_any {
                m_any = d;
            }
        }
    }
    let m = if no_capable_surface(enemy) && scr {
        m_scr
    } else if cag {
        if all_sub_fleets(enemy) && scr {
            m_scr
        } else {
            m_cag
        }
    } else if all_sub_fleets(enemy) && scr {
        m_scr
    } else if cap {
        m_cap
    } else {
        m_any
    };
    (0.9 * f64::from(m)) as f32
}

/// Screens and capital ships of a side (`0x526FC0`): light cruisers and
/// destroyers; battleships, cruisers and carriers (no transports, no
/// submarines).
pub fn screens_and_capitals(side: &SideShips) -> (u32, u32) {
    let (mut s, mut c) = (0, 0);
    for ship in side.iter().flatten() {
        match Category::of(ship.class) {
            Category::Screen => s += 1,
            Category::Capital if ship.class != class::TP => c += 1,
            _ => {}
        }
    }
    (s, c)
}

/// A side's composition (`0x526FC0`, §2.2): 1 with at least as many
/// screens as capital ships, 0 without screens, else screens over
/// capitals; with `combat[218]` (`ratio`) other than 1 the screens are
/// counted times it.
pub fn composition(screens: u32, capitals: u32, ratio: f32) -> f32 {
    if ratio != 1.0 {
        let s = screens as f32 * ratio;
        if s < capitals as f32 && capitals != 0 {
            if s == 0.0 {
                0.0
            } else {
                s / capitals as f32
            }
        } else {
            1.0
        }
    } else if screens >= capitals {
        1.0
    } else if screens == 0 {
        0.0
    } else {
        (f64::from(screens) / f64::from(capitals)) as f32
    }
}

/// Average over a side's fleets of each fleet's average `maxspeed`
/// (`0x5274C0`, `0x51A090`); 0 without fleets.
pub fn average_speed(side: &SideShips) -> f32 {
    let fleets: Vec<f32> = side
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| f.iter().map(|s| s.max_speed).sum::<f32>() / f.len() as f32)
        .collect();
    if fleets.is_empty() {
        return 0.0;
    }
    fleets.iter().sum::<f32>() / fleets.len() as f32
}

/// A side has a fleet with a carrier and its air group (`0x516AB0`).
pub fn has_cag(side: &SideShips) -> bool {
    side.iter().flatten().any(|s| s.cag)
}

/// A fleet's role by what it is made of (`0x517F20`): transports (at
/// least 3/4), carriers or submarines only, destroyers (at least half),
/// battleships and cruisers (at least half), else mixed.
pub fn fleet_role(classes: &[usize]) -> u32 {
    let n = classes.len() as f32;
    let count = |cs: &[usize]| classes.iter().filter(|c| cs.contains(c)).count() as f32;
    if n == 0.0 {
        return role::MIXED;
    }
    if count(&[class::TP]) / n >= 0.75 {
        role::TRANSPORTS
    } else if count(&[class::CV, class::CVE]) == n {
        role::CARRIERS
    } else if count(&[class::SS, class::NSS]) == n {
        role::SUBMARINES
    } else if count(&[class::DD]) / n >= 0.5 {
        role::DESTROYERS
    } else if count(&[class::BB, class::CL, class::CA, class::BC]) / n >= 0.5 {
        role::SURFACE
    } else {
        role::MIXED
    }
}

/// Whether a fleet of role `a` with `n_a` ships attacks one of role `b`
/// with `n_b` (`0x518550`, §2.2, the war between the owners aside):
/// surface fleets and destroyers always go for transports and carriers,
/// submarines for transports and carriers too; otherwise numbers decide.
/// Carrier and transport fleets never attack.
pub fn ready_to_attack(a: u32, n_a: usize, b: u32, n_b: usize) -> bool {
    use role::*;
    match a {
        SURFACE => match b {
            TRANSPORTS | CARRIERS | ESCORT_CARRIERS => true,
            DESTROYERS => 2 * n_a >= n_b,
            _ => n_a >= n_b,
        },
        DESTROYERS => match b {
            TRANSPORTS | SUBMARINES | CARRIERS | ESCORT_CARRIERS => true,
            DESTROYERS => n_a >= n_b,
            _ => n_a >= 2 * n_b,
        },
        SUBMARINES => match b {
            TRANSPORTS | CARRIERS | ESCORT_CARRIERS => true,
            SUBMARINES => n_a >= n_b,
            _ => n_a >= 4 * n_b,
        },
        MIXED => n_a >= n_b,
        _ => false,
    }
}

/// The battle distance a battle starts at (`0x4C55E0`, §2.3): from the
/// attackers' wish `x` towards the defenders' `y` by 5 %, or by 60 % when
/// the defenders want to fight farther off and `spotted` the attackers;
/// 0.3 less at night, less in bad weather, within 0.05..=2.
pub fn initial_distance(x: f32, y: f32, spotted: bool, night: bool, weather: Weather) -> f32 {
    let diff = y - x;
    let k = if diff > 0.0 && spotted { 0.6 } else { 0.05 };
    let mut b = x + k * diff;
    if night {
        b -= 0.3;
    }
    b -= match weather {
        Weather::Clear => 0.0,
        Weather::Frozen | Weather::Muddy => 0.1,
        Weather::Raining => 0.2,
        Weather::Snowing => 0.3,
        Weather::Storm | Weather::Blizzard => 0.5,
    };
    b.clamp(0.05, 2.0)
}

/// The speed-and-skill term of an hour (`0x4C5780`): half the difference
/// of the sides' average speeds plus the difference of their commanders'
/// skill; exactly 0 gives a number from −2 to 2 by the date and the
/// battle (`seed mod 5 − 2`).
pub fn initiative(speed_a: f32, speed_d: f32, skill_a: f32, skill_d: f32, seed: i64) -> f32 {
    let t = 0.5 * (speed_a - speed_d) + (skill_a - skill_d);
    if t == 0.0 {
        (seed.rem_euclid(5) - 2) as f32
    } else {
        t
    }
}

/// One hour's move of the battle distance `b` (`0x4C5780`, §2.3): towards
/// the distance the side with the initiative `t` wants (`d_a` for the
/// attackers when `t > 0`, else `d_d`) by `0.02·|t|`, plus a fifth of how
/// far 0.9·`b` is beyond both; when both sides have carriers with their
/// air groups, towards 0.95 of the nearer wish by 0.04. Never past the
/// target, within 0.01..=2.
pub fn distance_step(b: f32, d_a: f32, d_d: f32, t: f32, carriers: bool) -> f32 {
    let step = 0.02 * f64::from(t);
    let cur = 0.9 * f64::from(b);
    let mut extra = 0.0;
    if f64::from(d_a) < cur && cur > f64::from(d_d) {
        extra = (cur - f64::from(d_a)).min(cur - f64::from(d_d));
    }
    let (target, delta) = if carriers {
        ((0.95 * f64::from(d_a.min(d_d))) as f32, 0.04)
    } else if step > 0.0 {
        (d_a, step + 0.2 * extra)
    } else {
        (d_d, -step + 0.2 * extra)
    };
    let mut b = f64::from(b);
    let target = f64::from(target);
    if b > target {
        b = (b - delta).max(target);
    } else if b < target {
        b = (b + delta).min(target);
    }
    (b as f32).clamp(0.01, 2.0)
}

/// A side's positioning when the battle starts (`0x4C6AA0`, §2.4): from
/// its minimum, plus `combat[221]` by day and `combat[222]` per skill
/// point of its commander, `combat[223]` per fleet and `combat[224]` times
/// the share of capital ships it lacks screens for; within its minimum and
/// maximum (the minimum first).
pub fn start_positioning(
    p: &Params,
    (min, max): (f32, f32),
    night: bool,
    skill: f32,
    fleets: usize,
    composition: f32,
) -> f32 {
    let mut pos = min;
    if !night {
        pos += p.positioning_day;
    }
    pos += skill * p.positioning_skill;
    pos += fleets as f32 * p.positioning_fleet;
    pos += (1.0 - composition) * p.positioning_composition;
    pos.max(min).min(max)
}

/// A side's positioning one hour later (`0x4C6C60`, §2.4): 0.005 per
/// skill level of the commander plus one, 0.04 less at night, and with
/// several fleets 0.02 times the share of capital ships without screens
/// less; within the minimum and maximum (the minimum first).
pub fn hourly_positioning(
    pos: f32,
    (min, max): (f32, f32),
    commander_skill: Option<f32>,
    night: bool,
    fleets: usize,
    composition: f32,
) -> f32 {
    let mut inc = match commander_skill {
        Some(skill) => (f64::from(skill) + 1.0) * 0.005,
        None => 0.005,
    };
    if night {
        inc -= 0.04;
    }
    if fleets > 1 {
        inc -= (1.0 - f64::from(composition)) * 0.02;
    }
    ((f64::from(pos) + inc) as f32).max(min).min(max)
}

/// Fleet combined arms (`0x518930`, row 3 of the ship modifiers): with
/// the fleet within its admiral's limit, the game wants the carriers'
/// share (carriers and escort carriers) within 0.2..=0.4, the cruisers'
/// (heavy and light) above 0.332 up to 0.6 and the battleships' (with
/// battle cruisers) within 0.2..=0.4 — but divides the counts as integers,
/// so every share is 0 or 1 and the bands are never met: always 0, and the
/// multiplier `1 + combat[15/16]` never applies (the modifier's branch for
/// 2 is dead too: the function returns only 0 or 1). Kept to document it.
pub fn combined_arms(classes: &[usize], limit: usize) -> u32 {
    let n = classes.len();
    if n == 0 || n > limit {
        return 0;
    }
    let count = |cs: &[usize]| classes.iter().filter(|c| cs.contains(c)).count();
    // Integer division, as the game does it (`idiv` at `0x5189F7`).
    let a = (count(&[class::BB, class::BC]) / n) as f32;
    let b = (count(&[class::CA, class::CL]) / n) as f32;
    let c = (count(&[class::CV, class::CVE]) / n) as f32;
    u32::from((0.2..=0.4).contains(&c) && b > 0.332 && b <= 0.6 && (0.2..=0.4).contains(&a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ship(class: usize, distance: f32) -> ShipInfo {
        ShipInfo {
            class,
            cag: false,
            org: 30.0,
            sea_attack: 5.0,
            distance,
            max_speed: 20.0,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// §4: three heavy cruisers and a transport against two light
    /// cruisers and two destroyers.
    fn example() -> (Vec<Vec<ShipInfo>>, Vec<Vec<ShipInfo>>) {
        let mut tp = ship(class::TP, 0.10);
        tp.sea_attack = 0.0;
        let ita = vec![vec![
            ship(class::CA, 0.24),
            ship(class::CA, 0.26),
            ship(class::CA, 0.24),
            tp,
        ]];
        let eng = vec![vec![
            ship(class::CL, 0.20),
            ship(class::CL, 0.16),
            ship(class::DD, 0.14),
            ship(class::DD, 0.14),
        ]];
        (ita, eng)
    }

    #[test]
    fn categories_and_roles() {
        assert_eq!(Category::of(class::CL), Category::Screen);
        assert_eq!(Category::of(class::DD), Category::Screen);
        assert_eq!(Category::of(class::NSS), Category::Sub);
        for c in [
            class::BB,
            class::CA,
            class::BC,
            class::CV,
            class::CVE,
            class::TP,
        ] {
            assert_eq!(Category::of(c), Category::Capital);
        }
        use class::*;
        assert_eq!(fleet_role(&[CA, CA, CA, TP]), role::SURFACE);
        assert_eq!(fleet_role(&[CL, CL, DD, DD]), role::DESTROYERS);
        assert_eq!(fleet_role(&[TP, TP, TP, DD]), role::TRANSPORTS);
        assert_eq!(fleet_role(&[TP, TP, DD]), role::MIXED);
        assert_eq!(fleet_role(&[CV, CVE]), role::CARRIERS);
        assert_eq!(fleet_role(&[SS, NSS]), role::SUBMARINES);
        assert_eq!(fleet_role(&[BB, CV, CV]), role::MIXED);
    }

    #[test]
    fn who_attacks_whom() {
        use role::*;
        // §4: the Italian surface fleet (4 ships) takes on the British
        // destroyer fleet (4): 2·4 ≥ 4; the British would need 4 ≥ 2·4.
        assert!(ready_to_attack(SURFACE, 4, DESTROYERS, 4));
        assert!(!ready_to_attack(DESTROYERS, 4, SURFACE, 4));
        assert!(ready_to_attack(DESTROYERS, 1, SUBMARINES, 9));
        assert!(ready_to_attack(SUBMARINES, 1, TRANSPORTS, 9));
        assert!(!ready_to_attack(SUBMARINES, 2, SURFACE, 1));
        assert!(ready_to_attack(SUBMARINES, 4, SURFACE, 1));
        assert!(ready_to_attack(MIXED, 3, SURFACE, 3));
        assert!(!ready_to_attack(MIXED, 2, SURFACE, 3));
        assert!(!ready_to_attack(CARRIERS, 9, TRANSPORTS, 1));
        assert!(!ready_to_attack(TRANSPORTS, 9, TRANSPORTS, 1));
        assert!(ready_to_attack(SURFACE, 1, ESCORT_CARRIERS, 9));
    }

    #[test]
    fn desired_distance_of_the_example() {
        let (ita, eng) = example();
        // 0.9 · min(0.24, 0.26, 0.24): the transport cannot fight.
        assert!(close(desired_distance(&ita, &eng), 0.216));
        // Screens only: 0.9 · 0.14.
        assert!(close(desired_distance(&eng, &ita), 0.126));
    }

    #[test]
    fn desired_distance_by_class() {
        let cv = ShipInfo {
            cag: true,
            ..ship(class::CV, 1.2)
        };
        let surface = vec![vec![ship(class::BB, 0.3)]];
        let subs = vec![vec![ship(class::SS, 0.1)]];
        // Carriers set it; against submarines only, screens do.
        let mixed = vec![vec![cv, ship(class::BB, 0.3), ship(class::DD, 0.14)]];
        assert!(close(desired_distance(&mixed, &surface), 0.9 * 1.2));
        assert!(close(desired_distance(&mixed, &subs), 0.9 * 0.14));
        // Without carriers, capitals; screens against submarines.
        let gun = vec![vec![ship(class::BB, 0.3), ship(class::DD, 0.14)]];
        assert!(close(desired_distance(&gun, &surface), 0.9 * 0.3));
        assert!(close(desired_distance(&gun, &subs), 0.9 * 0.14));
        // An enemy whose surface ships cannot fight (worn out) counts as
        // without surface ships.
        let mut tired = ship(class::BB, 0.3);
        tired.org = 0.4;
        let worn = vec![vec![tired], vec![ship(class::SS, 0.1)]];
        assert!(close(desired_distance(&gun, &worn), 0.9 * 0.14));
        // Submarines alone: the shortest range of any of them.
        let wolves = vec![vec![ship(class::SS, 0.1), ship(class::SS, 0.08)]];
        assert!(close(desired_distance(&wolves, &surface), 0.9 * 0.08));
        // Nobody able to fight: 0.9 · 5.
        assert!(close(desired_distance(&[vec![tired]], &surface), 4.5));
    }

    #[test]
    fn composition_of_screens_and_capitals() {
        let (ita, eng) = example();
        assert_eq!(screens_and_capitals(&ita), (0, 3));
        assert_eq!(screens_and_capitals(&eng), (4, 0));
        assert_eq!(composition(0, 3, 1.0), 0.0);
        assert_eq!(composition(4, 0, 1.0), 1.0);
        assert_eq!(composition(0, 0, 1.0), 1.0);
        assert!(close(composition(1, 4, 1.0), 0.25));
        assert_eq!(composition(5, 4, 1.0), 1.0);
        // combat[218] counts each screen twice.
        assert!(close(composition(1, 4, 2.0), 0.5));
        assert_eq!(composition(2, 4, 2.0), 1.0);
        assert_eq!(composition(0, 4, 2.0), 0.0);
    }

    #[test]
    fn speed_is_averaged_by_fleet() {
        let mut a = vec![ship(class::CA, 0.2), ship(class::TP, 0.1)];
        a[0].max_speed = 23.0;
        a[1].max_speed = 18.0;
        let b = vec![ship(class::DD, 0.1); 3];
        assert!(close(average_speed(&[a.clone()]), 20.5));
        assert!(close(average_speed(&[a, b]), (20.5 + 20.0) / 2.0));
        assert_eq!(average_speed(&[]), 0.0);
    }

    #[test]
    fn initial_distance_moves_towards_the_defenders() {
        // §4: 0.216 + 0.05 · (0.126 − 0.216), no roll.
        assert!(close(
            initial_distance(0.216, 0.126, false, false, Weather::Clear),
            0.2115
        ));
        // Defenders who spotted the attackers and want more range get 60 %.
        assert!(close(
            initial_distance(0.2, 1.2, true, false, Weather::Clear),
            0.8
        ));
        assert!(close(
            initial_distance(0.2, 1.2, false, false, Weather::Clear),
            0.25
        ));
        // Night and storms pull it in, never below 0.05.
        assert!(close(
            initial_distance(0.9, 0.9, false, true, Weather::Raining),
            0.4
        ));
        assert_eq!(
            initial_distance(0.2, 0.2, false, true, Weather::Storm),
            0.05
        );
        assert_eq!(
            initial_distance(4.5, 4.5, false, false, Weather::Clear),
            2.0
        );
    }

    #[test]
    fn distance_steps_of_the_example() {
        // §4: the British are faster (t = 0.5 · (22.25 − 24) = −0.875) and
        // close in to their 0.126; the Italians' wish is 0.216 · 0 = 0.
        let t = initiative(22.25, 24.0, 0.0, 0.0, 0);
        assert!(close(t, -0.875));
        let mut b = 0.2115;
        let mut seen = Vec::new();
        for _ in 0..5 {
            b = distance_step(b, 0.0, 0.126, t, false);
            seen.push(b);
        }
        for (b, want) in seen.iter().zip([0.18113, 0.15623, 0.13581, 0.126, 0.126]) {
            assert!((b - want).abs() < 5e-5, "{seen:?}");
        }
    }

    #[test]
    fn distance_steps_otherwise() {
        // The attackers have the initiative: towards their wish by
        // 0.04 plus a fifth of min(0.9 − 0.5, 0.9 − 0.8).
        assert!(close(distance_step(1.0, 0.5, 0.8, 2.0, false), 0.94));
        // Never past the target.
        assert!(close(distance_step(0.51, 0.5, 0.8, 2.0, false), 0.5));
        // From below.
        assert!(close(distance_step(0.3, 0.5, 0.8, 2.0, false), 0.34));
        // Carriers on both sides: towards 0.95 of the nearer wish by 0.04.
        assert!(close(distance_step(1.5, 1.2, 1.0, -9.0, true), 1.46));
        assert!(close(distance_step(0.96, 1.2, 1.0, -9.0, true), 0.95));
        // Within 0.01..=2.
        assert_eq!(distance_step(0.02, 0.0, 0.0, 3.0, false), 0.01);
        // A tie in speed and skill falls back on the date.
        assert_eq!(initiative(20.0, 20.0, 1.0, 1.0, 7), 0.0);
        assert_eq!(initiative(20.0, 20.0, 0.0, 0.0, 7), 0.0);
        assert_eq!(initiative(20.0, 20.0, 0.0, 0.0, 9), 2.0);
        assert_eq!(initiative(20.0, 20.0, 0.0, 0.0, 10), -2.0);
    }

    #[test]
    fn positioning_of_the_example() {
        let p = Params::default();
        // Italy: 0.25 + 0.4 − 0.02 − 0.5 = 0.13, held at its minimum.
        let ita = start_positioning(&p, (0.25, 0.5), false, 0.0, 1, 0.0);
        assert!(close(ita, 0.25));
        // Britain: 0.25 + 0.4 − 0.02 = 0.63, held at its maximum.
        let eng = start_positioning(&p, (0.25, 0.55), false, 0.0, 1, 1.0);
        assert!(close(eng, 0.55));
        // An hour later: + (0 + 1) · 0.005.
        let ita = hourly_positioning(ita, (0.25, 0.5), Some(0.0), false, 1, 0.0);
        assert!(close(ita, 0.255));
        assert!(close(
            hourly_positioning(eng, (0.25, 0.55), Some(0.0), false, 1, 1.0),
            0.55
        ));
    }

    #[test]
    fn positioning_bounds_and_drift() {
        let p = Params::default();
        // A skilled commander by day with enough screens.
        assert!(close(
            start_positioning(&p, (0.1, 0.9), false, 3.0, 2, 1.0),
            0.1 + 0.4 + 0.3 - 0.04
        ));
        // At night no daytime bonus; the minimum still holds.
        assert!(close(
            start_positioning(&p, (0.1, 0.9), true, 0.0, 1, 1.0),
            0.1
        ));
        // Skill 4: +0.025 an hour; at night 0.04 less; several fleets
        // short of screens lose 0.02 times the share.
        assert!(close(
            hourly_positioning(0.3, (0.1, 0.9), Some(4.0), false, 1, 0.0),
            0.325
        ));
        assert!(close(
            hourly_positioning(0.3, (0.1, 0.9), Some(4.0), true, 1, 0.0),
            0.285
        ));
        assert!(close(
            hourly_positioning(0.3, (0.1, 0.9), Some(0.0), false, 2, 0.5),
            0.295
        ));
        assert!(close(
            hourly_positioning(0.1, (0.1, 0.9), None, true, 3, 0.0),
            0.1
        ));
        assert!(close(
            hourly_positioning(0.9, (0.1, 0.9), Some(9.0), false, 1, 1.0),
            0.9
        ));
    }

    #[test]
    fn fleet_combined_arms_never_applies() {
        use class::*;
        // Three battleships, four cruisers and three carriers: real shares
        // 0.3, 0.4 and 0.3 would meet every band, but the integer shares
        // are 0; a fleet of one kind only gives a share of 1.
        let ideal = [BB, BB, BB, CA, CA, CL, CL, CV, CV, CVE];
        for fleet in [
            &ideal[..],
            &[BB, CV, CA][..],
            &[BB, BB, CA, CA, CA, CV, CV][..],
            &[BC, CV][..],
            &[BB][..],
            &[CV][..],
            &[CA, CL][..],
            &[][..],
        ] {
            for limit in [1, 3, 6, 10, 30] {
                assert_eq!(combined_arms(fleet, limit), 0, "{fleet:?} {limit}");
            }
        }
    }
}
