//! Naval combat (`re/naval` §2, §3.3): fleets that meet at sea, spot each
//! other and are ready to attack fight a naval battle.
//!
//! A battle starts at a distance between what the two sides want
//! ([`fleet::desired_distance`]) and each side's positioning, which shields
//! its capital ships and decides how readily its ships find targets. Every
//! hour the distance moves towards the faster (or better led) side's wish
//! and positioning drifts; then the battle hour the game shares with land
//! battles (`0x4B9850`) runs: surprise in the first hour (on the
//! countries' naval surprise; nothing reads the flag at sea), the sides'
//! commanders, the ships' multipliers, the attackers' fire and then the
//! defenders' ([`fire`]), and the damage written off side by side. Ships
//! under 0.1 strength sink into the list of sunk ships; a fleet left
//! without ships is gone. No side can withdraw before the fourth hour;
//! from then on a side whose strength is gone or whose average
//! organisation is below `combat[228]` withdraws, and the battle ends.
//!
//! Fleet movement is [`crate::march::March`]'s, with naval routes and hop
//! times ([`MoveContext::naval_route`], [`MoveContext::naval_hop_hours`]).
//!
//! Not modelled: missions (convoy raids, anti-submarine patrols, sneak
//! moves, naval scramble and the rest), convoy battles, shore and port
//! bombardment, air strikes on fleets, the stacks' "avoid combat" order,
//! the AI's decision to break off (`0x661A90`), naval experience, the
//! countries' carrier levels (equal for all) and detection technologies
//! (every country has the `misc.txt` values). A withdrawing fleet sails to
//! its base, or else to the nearest port of its own or a friend (assumed,
//! re/naval §6.5).

pub mod detect;
pub mod fire;
pub mod fleet;

use crate::battle::BattleSide;
use crate::combat::events as shared;
use crate::combat::is_night;
use crate::march::March;
use crate::movement::MoveContext;
use crate::{Rng, System, World};
use dh_data::{Difficulty, Division, GameDate};
use fire::Ship;
use fleet::ShipInfo;
use std::collections::BTreeMap;
use std::sync::Arc;

/// No side may withdraw before this many hours (`0x4C7610`, slot `+0x24`).
pub const MIN_HOURS: u32 = 4;
/// Hours after the first that a side stays surprised (as on land).
const SURPRISE_HOURS: u32 = crate::combat::events::SURPRISE_HOURS;

/// The game's `rand() % n` (`n` 0 gives 0 and draws nothing).
pub(crate) fn rand(rng: &mut Rng, n: u32) -> u32 {
    if n == 0 {
        0
    } else {
        rng.rand15() % n
    }
}

/// A ship in battle: its stack and its index there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShipRef {
    pub unit: usize,
    pub division: usize,
}

/// A ship that went down (`0xD77B36`).
#[derive(Debug, Clone)]
pub struct SunkShip {
    pub owner: String,
    pub ship: Division,
    pub province: u32,
    pub date: GameDate,
    /// The country whose ships did it the most damage in the battle
    /// (assumed for the "killer" of `0x45EC00`).
    pub by: Option<String>,
}

/// One side of a naval battle (`+0x80` attackers, `+0x84` defenders; size
/// `0x68`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NavalSide {
    /// Commander, country, surprise and fleets, as on land.
    pub base: BattleSide,
    /// Positioning, 0..=1 (`+0x64`; 0.5 until the battle starts).
    pub positioning: f32,
    /// Has left the battle (`+0x3F`).
    pub left: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NavalBattle {
    /// The battle's number (`+0x0E`), part of the tie-break seed.
    pub id: u32,
    /// The sea zone.
    pub province: u32,
    /// Simulation hour it started.
    pub started: u64,
    /// Hours fought so far (`+0x64`).
    pub hours: u32,
    /// Battle distance (`+0xB4`), in the ships' `distance` unit.
    pub distance: f32,
    /// The attacking side, then the defending one.
    pub sides: [NavalSide; 2],
    /// Each ship's current target (`+0x4C`): `None` for one that went
    /// down. A ship without an entry has no target.
    pub targets: BTreeMap<ShipRef, Option<ShipRef>>,
    /// STR each ship lost in this battle, by the country that fired.
    pub damage: BTreeMap<ShipRef, BTreeMap<String, f32>>,
    /// Ships sunk so far: attackers', defenders'.
    pub sunk: [usize; 2],
}

impl NavalBattle {
    pub fn new(id: u32, province: u32, attacker: usize, defender: usize, started: u64) -> Self {
        let side = |u| NavalSide {
            base: BattleSide {
                stacks: vec![u],
                ..Default::default()
            },
            positioning: 0.5,
            left: false,
        };
        NavalBattle {
            id,
            province,
            started,
            hours: 0,
            distance: 1.0,
            sides: [side(attacker), side(defender)],
            targets: BTreeMap::new(),
            damage: BTreeMap::new(),
            sunk: [0; 2],
        }
    }

    pub fn side(&self, attacking: bool) -> &NavalSide {
        &self.sides[usize::from(!attacking)]
    }

    pub fn side_mut(&mut self, attacking: bool) -> &mut NavalSide {
        &mut self.sides[usize::from(!attacking)]
    }

    /// Whether the battle is over (`0x4B9B00`): a side has left.
    pub fn over(&self) -> bool {
        self.sides.iter().any(|s| s.left)
    }

    /// Forgets the targets of ships that are gone and marks targets that
    /// went down; `new_index(ref)` gives a ship's place after removals.
    fn remap(&mut self, new_index: impl Fn(ShipRef) -> Option<ShipRef>) {
        let targets = std::mem::take(&mut self.targets);
        for (k, t) in targets {
            if let Some(k) = new_index(k) {
                self.targets.insert(k, t.and_then(&new_index));
            }
        }
        let damage = std::mem::take(&mut self.damage);
        for (k, d) in damage {
            if let Some(k) = new_index(k) {
                self.damage.insert(k, d);
            }
        }
    }
}

/// An ended battle.
#[derive(Debug, Clone, PartialEq)]
pub struct NavalResult {
    pub province: u32,
    pub started: u64,
    pub hours: u32,
    /// `Some(true)` when only the defenders left, `Some(false)` when only
    /// the attackers did (`0x4B9B30`).
    pub attacker_won: Option<bool>,
    /// Ships sunk on each side: attackers, defenders.
    pub sunk: [usize; 2],
}

/// Naval detection, battles and their hours: a [`System`] to run with
/// [`March`], which moves the fleets.
pub struct NavalWarfare {
    pub(crate) ctx: Arc<MoveContext>,
    /// Night at sea (on in the game; switchable for comparisons).
    pub night: bool,
    /// Roll surprise in the first hour (on in the game).
    pub surprise: bool,
    /// `db/difficulty.csv`; empty means no difficulty modifier.
    pub difficulty: Difficulty,
    pub difficulty_level: usize,
    /// Ended battles, newest last.
    pub results: Vec<NavalResult>,
    next_id: u32,
}

impl NavalWarfare {
    pub fn new(ctx: Arc<MoveContext>) -> Self {
        NavalWarfare {
            ctx,
            night: true,
            surprise: true,
            difficulty: Difficulty::default(),
            difficulty_level: dh_data::difficulty::NORMAL,
            results: Vec::new(),
            next_id: 0,
        }
    }

    /// Night in a province (`0x4E57F0`), when night is on.
    pub(crate) fn night_at(&self, world: &World, province: u32) -> bool {
        self.night
            && self
                .ctx
                .province(province)
                .is_some_and(|p| is_night(world.date, p.army_pos))
    }

    /// A side's fleets as the fleet formulas see them.
    pub fn side_ships(&self, world: &World, stacks: &[usize]) -> Vec<Vec<ShipInfo>> {
        stacks
            .iter()
            .map(|&u| {
                world.units[u]
                    .unit
                    .divisions
                    .iter()
                    .map(|d| self.ship_info(d))
                    .collect()
            })
            .collect()
    }

    fn ship_info(&self, d: &Division) -> ShipInfo {
        let stats = self.ctx.units.division_stats(d);
        let get = |k: &str| stats.as_ref().map_or(0.0, |s| s.get(k) as f32);
        ShipInfo {
            class: self.ctx.units.real_type(&d.kind),
            cag: self.ctx.units.has_cag(d),
            org: d
                .organisation
                .map_or_else(|| get("defaultorganisation"), |o| o as f32),
            sea_attack: get("seaattack"),
            distance: get("distance"),
            max_speed: get("maxspeed"),
        }
    }

    /// The side's average minimum and maximum positioning over all its
    /// ships (`0x4C6BE0`, `0x4C6B60`): each by its stack's command country
    /// and its type; 0 for a side without ships.
    pub fn positioning_bounds(&self, world: &World, stacks: &[usize]) -> (f32, f32) {
        let p = &world.params;
        let (mut min, mut max, mut n) = (0.0f32, 0.0f32, 0u32);
        for &u in stacks {
            let unit = &world.units[u];
            let country = world.countries.get(unit.controller());
            for d in &unit.unit.divisions {
                let add = country
                    .and_then(|c| c.positioning.get(&d.kind))
                    .copied()
                    .unwrap_or([0.0; 2]);
                min += p.min_positioning + add[0];
                max += p.max_positioning + add[1];
                n += 1;
            }
        }
        if n == 0 {
            return (0.0, 0.0);
        }
        (min / n as f32, max / n as f32)
    }

    /// The skill of a side's commander (`0x509D60`), 0 without one.
    fn commander_skill(world: &World, side: &NavalSide) -> f32 {
        side.base
            .commander
            .map_or(0.0, |c| world.leader_skill(&world.stack_leader(c)))
    }

    /// A side's composition (`0x526FC0`).
    fn side_composition(world: &World, ships: &[Vec<ShipInfo>]) -> f32 {
        let (s, c) = fleet::screens_and_capitals(ships);
        fleet::composition(s, c, world.params.screens_ratio)
    }

    /// Starts a battle of fleet `attacker` against `defender` in their sea
    /// zone (`0x5AF210`, then the battle's start `0x4C55E0`, §2.3): the
    /// commanders, the distance and both sides' positioning.
    pub fn start_battle(
        &mut self,
        world: &mut World,
        attacker: usize,
        defender: usize,
        rng: &mut Rng,
    ) -> usize {
        self.next_id += 1;
        let province = world.units[attacker].unit.location.unwrap_or(0);
        let mut battle = NavalBattle::new(self.next_id, province, attacker, defender, world.hour);
        for attacking in [true, false] {
            let stacks = battle.side(attacking).base.stacks.clone();
            let side = &mut battle.side_mut(attacking).base;
            side.stacks.clear();
            shared::muster(side, &stacks, |u| world.stack_leader(u));
        }
        self.begin(world, &mut battle, rng);
        world.naval_battles.push(battle);
        world.naval_battles.len() - 1
    }

    /// The battle's start (`0x4C55E0`): the distance between the sides'
    /// wishes — 60 % of the way to the defenders' when they want more range
    /// and one of their fleets spots one of the attackers' — and each
    /// side's starting positioning.
    pub(crate) fn begin(&self, world: &World, battle: &mut NavalBattle, rng: &mut Rng) {
        let attackers = battle.side(true).base.stacks.clone();
        let defenders = battle.side(false).base.stacks.clone();
        let a = self.side_ships(world, &attackers);
        let d = self.side_ships(world, &defenders);
        let x = fleet::desired_distance(&a, &d);
        let y = fleet::desired_distance(&d, &a);
        let mut spotted = false;
        if y - x > 0.0 {
            'pairs: for &df in &defenders {
                for &af in &attackers {
                    if world.naval_detects(&self.ctx, df, af, false, &mut *rng) {
                        spotted = true;
                        break 'pairs;
                    }
                }
            }
        }
        let night = self.night_at(world, battle.province);
        battle.distance =
            fleet::initial_distance(x, y, spotted, night, world.weather_at(battle.province));
        for (attacking, ships) in [(true, &a), (false, &d)] {
            let side = battle.side(attacking);
            let bounds = self.positioning_bounds(world, &side.base.stacks);
            let pos = fleet::start_positioning(
                &world.params,
                bounds,
                night,
                Self::commander_skill(world, side),
                side.base.stacks.len(),
                Self::side_composition(world, ships),
            );
            battle.side_mut(attacking).positioning = pos;
        }
    }

    /// Every free fleet joins a naval battle in its sea zone or starts one
    /// (`0x5AFA70`, §3.3): it joins the side it is not hostile to when it
    /// is hostile to the other only; else it tries each enemy fleet of the
    /// zone in turn, in the order of the stacks, and attacks the first it
    /// spots and is ready to attack. Fleets that withdraw, or already
    /// fight there, are not attacked.
    pub fn engage(&mut self, world: &mut World, rng: &mut Rng) {
        for s in 0..world.units.len() {
            if !world.free_fleet(&self.ctx, s) {
                continue;
            }
            let p = world.units[s].unit.location.unwrap_or(0);
            let tag = world.units[s].controller().to_owned();
            // `0x5AF110`: join a battle there.
            let hostile = |world: &World, b: &NavalBattle, attacking: bool| {
                b.side(attacking)
                    .base
                    .stacks
                    .iter()
                    .any(|&u| world.at_war(&tag, world.units[u].controller()))
            };
            let join = world.naval_battles.iter().position(|b| {
                b.province == p && !b.over() && hostile(world, b, true) != hostile(world, b, false)
            });
            if let Some(i) = join {
                let attacking = hostile(world, &world.naval_battles[i], false);
                let mut battle = world.naval_battles[i].clone();
                let mut stacks = battle.side(attacking).base.stacks.clone();
                stacks.push(s);
                shared::muster(&mut battle.side_mut(attacking).base, &stacks, |u| {
                    world.stack_leader(u)
                });
                world.naval_battles[i] = battle;
                continue;
            }
            // `0x5AF210`: the first enemy fleet it spots and attacks.
            for e in 0..world.units.len() {
                let eu = &world.units[e];
                if e == s
                    || eu.unit.branch != dh_data::Branch::Naval
                    || eu.unit.location != Some(p)
                    || eu.unit.divisions.is_empty()
                    || eu.retreating
                    || !world.at_war(&tag, eu.controller())
                    || world.in_naval_battle(e)
                {
                    continue;
                }
                if world.naval_detects(&self.ctx, s, e, true, rng)
                    && world.ready_to_attack(&self.ctx, s, e)
                {
                    self.start_battle(world, s, e, rng);
                    break;
                }
            }
        }
    }

    /// One hour of a battle (`0x4C5780` and the shared `0x4B9850`, §2.3).
    pub fn hour(&self, world: &mut World, battle: &mut NavalBattle, rng: &mut Rng) {
        self.refresh(world, battle);
        if battle.over() {
            return;
        }
        let attackers = battle.side(true).base.stacks.clone();
        let defenders = battle.side(false).base.stacks.clone();
        let a = self.side_ships(world, &attackers);
        let d = self.side_ships(world, &defenders);
        let (comp_a, comp_d) = (
            Self::side_composition(world, &a),
            Self::side_composition(world, &d),
        );
        // The distance.
        let date = world.date;
        let seed = 30 * (12 * i64::from(date.year) + i64::from(date.month))
            + i64::from(date.day)
            + i64::from(battle.id);
        let d_a = fleet::desired_distance(&a, &d) * comp_a;
        let d_d = fleet::desired_distance(&d, &a) * comp_d;
        let t = fleet::initiative(
            fleet::average_speed(&a),
            fleet::average_speed(&d),
            Self::commander_skill(world, battle.side(true)),
            Self::commander_skill(world, battle.side(false)),
            seed,
        );
        let carriers = fleet::has_cag(&a) && fleet::has_cag(&d);
        battle.distance = fleet::distance_step(battle.distance, d_a, d_d, t, carriers);
        // Positioning.
        let night = self.night_at(world, battle.province);
        for (attacking, comp) in [(true, comp_a), (false, comp_d)] {
            let side = battle.side(attacking);
            let bounds = self.positioning_bounds(world, &side.base.stacks);
            let skill = side
                .base
                .commander
                .map(|_| Self::commander_skill(world, side));
            let pos = fleet::hourly_positioning(
                side.positioning,
                bounds,
                skill,
                night,
                side.base.stacks.len(),
                comp,
            );
            battle.side_mut(attacking).positioning = pos;
        }
        // The shared battle hour: surprise, commanders, multipliers.
        if battle.hours == 0 && self.surprise {
            self.roll_surprise(world, battle, &attackers, &defenders, rng);
        }
        for (attacking, stacks) in [(true, &attackers), (false, &defenders)] {
            shared::elect_commander(&mut battle.side_mut(attacking).base, stacks, |u| {
                world.stack_leader(u)
            });
        }
        let mut ships = self.ships(world, battle);
        battle.hours += 1;
        if battle.hours > SURPRISE_HOURS {
            for side in &mut battle.sides {
                side.base.surprised = false;
            }
        }
        self.fire(world, battle, &mut ships, true, rng);
        self.fire(world, battle, &mut ships, false, rng);
        for attacking in [true, false] {
            self.write_off(world, battle, &ships, attacking);
        }
    }

    /// Surprise in the first hour (`0x4B9500` for a naval battle, which
    /// reads `country[33]`): one roll when the odds are not 0. The flag it
    /// sets is never read at sea.
    fn roll_surprise(
        &self,
        world: &World,
        battle: &mut NavalBattle,
        attackers: &[usize],
        defenders: &[usize],
        rng: &mut Rng,
    ) {
        let country = |attacking: bool| {
            let tag = battle.side(attacking).base.country.as_ref()?;
            world.countries.get(tag)
        };
        let (Some(a), Some(d)) = (country(true), country(false)) else {
            return;
        };
        let leader = |u: usize| world.stack_leader(u);
        let odds = shared::surprise_odds(
            world,
            (a.naval_surprise, d.naval_surprise),
            shared::surprise_leader(world, attackers, leader),
            shared::surprise_leader(world, defenders, leader),
        );
        if let Some((attacking, chance)) = odds {
            if i64::from(rand(rng, 1000)) < chance {
                battle.side_mut(attacking).base.surprised = true;
            }
        }
    }

    /// Drops fleets that are gone from the sides (`0x4BDCE0`): a side left
    /// without fleets has left the battle.
    fn refresh(&self, world: &World, battle: &mut NavalBattle) {
        for side in &mut battle.sides {
            side.base.stacks.retain(|&u| {
                let unit = &world.units[u];
                !unit.unit.divisions.is_empty() && unit.unit.location == Some(battle.province)
            });
            if side.base.stacks.is_empty() {
                side.left = true;
            }
        }
        let units = &world.units;
        battle.remap(|r| {
            (r.division < units.get(r.unit).map_or(0, |u| u.unit.divisions.len())).then_some(r)
        });
    }

    /// Writes off a side's damage (`0x4BC7A0`, §2.8): ships under 0.1
    /// strength sink, fleets without ships are gone; then, unless the other
    /// side has left, a side whose strength is gone, or whose average
    /// organisation is below `combat[228]`, withdraws — from the fourth
    /// hour only (`0x4BDF00`).
    fn write_off(
        &self,
        world: &mut World,
        battle: &mut NavalBattle,
        ships: &[Ship],
        attacking: bool,
    ) {
        let mut sunk: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for s in ships.iter().filter(|s| s.attacking == attacking) {
            let strength = (s.strength - s.acc_str).max(0.0);
            let org = (s.org - s.acc_org).max(0.0);
            let Some(d) = world.units[s.at.unit].unit.divisions.get_mut(s.at.division) else {
                continue;
            };
            d.strength = Some(f64::from(strength));
            d.organisation = Some(f64::from(org));
            if strength < crate::params::DESTROYED_BELOW {
                sunk.entry(s.at.unit).or_default().push(s.at.division);
            }
        }
        if !sunk.is_empty() {
            self.sink(world, battle, &sunk);
        }
        let side = battle.side(attacking);
        if battle.side(!attacking).left || side.left {
            return;
        }
        let stacks = side.base.stacks.clone();
        let total: f32 = stacks
            .iter()
            .flat_map(|&u| world.units[u].unit.divisions.iter())
            .map(|d| d.strength.unwrap_or(100.0) as f32)
            .sum();
        let average_org = {
            let per_stack: Vec<f32> = stacks
                .iter()
                .map(|&u| &world.units[u].unit.divisions)
                .filter(|ds| !ds.is_empty())
                .map(|ds| ds.iter().map(|d| self.ship_info(d).org).sum::<f32>() / ds.len() as f32)
                .collect();
            per_stack.iter().sum::<f32>() / per_stack.len().max(1) as f32
        };
        let withdraw =
            battle.hours >= MIN_HOURS && (total < 1.0 || average_org < world.params.retreat_org);
        if withdraw {
            self.withdraw(world, battle, attacking);
        }
    }

    /// Sinks ships (`0x45EC00`): `sunk` lists, by stack, the ships to go.
    fn sink(
        &self,
        world: &mut World,
        battle: &mut NavalBattle,
        sunk: &BTreeMap<usize, Vec<usize>>,
    ) {
        for (&u, gone) in sunk {
            let side = usize::from(!battle.sides[0].base.stacks.contains(&u));
            battle.sunk[side] += gone.len();
            let owner = world.units[u].owner.clone();
            for &i in gone {
                let at = ShipRef {
                    unit: u,
                    division: i,
                };
                let by = battle.damage.get(&at).and_then(|m| {
                    m.iter()
                        .max_by(|a, b| a.1.total_cmp(b.1))
                        .map(|(c, _)| c.clone())
                });
                world.sunk_ships.push(SunkShip {
                    owner: owner.clone(),
                    ship: world.units[u].unit.divisions[i].clone(),
                    province: battle.province,
                    date: world.date,
                    by,
                });
            }
            let mut k = 0;
            world.units[u].unit.divisions.retain(|_| {
                k += 1;
                !gone.contains(&(k - 1))
            });
        }
        battle.remap(|r| match sunk.get(&r.unit) {
            Some(gone) if gone.contains(&r.division) => None,
            Some(gone) => Some(ShipRef {
                unit: r.unit,
                division: r.division - gone.iter().filter(|&&g| g < r.division).count(),
            }),
            None => Some(r),
        });
        // Empty fleets leave and are gone (`0x4BDA70`).
        for &u in sunk.keys() {
            if world.units[u].unit.divisions.is_empty() {
                world.destroy_stack(u);
                for side in &mut battle.sides {
                    side.base.stacks.retain(|&x| x != u);
                    if side.base.commander == Some(u) {
                        side.base.commander = None;
                    }
                    if side.base.stacks.is_empty() {
                        side.left = true;
                    }
                }
            }
        }
    }

    /// A whole side withdraws (`0x4BDF00`, message `0x25`): it leaves the
    /// battle and each of its fleets sails for a port.
    fn withdraw(&self, world: &mut World, battle: &mut NavalBattle, attacking: bool) {
        let side = battle.side_mut(attacking);
        side.left = true;
        for u in side.base.stacks.clone() {
            self.retreat_to_port(world, u);
        }
    }

    /// Sends a withdrawing fleet to its base, or else to the nearest port
    /// (by distance) of its country or a friend it can reach (assumed).
    pub fn retreat_to_port(&self, world: &mut World, u: usize) {
        let Some(from) = world.units[u].unit.location else {
            return;
        };
        let tag = world.units[u].controller().to_owned();
        let ctx = &self.ctx;
        let usable = |world: &World, p: u32| {
            ctx.province(p).is_some_and(|i| i.port && i.port_sea != 0)
                && world.can_use_port(&tag, p)
        };
        let mut candidates: Vec<(f32, u32)> = world
            .controller
            .keys()
            .copied()
            .filter(|&p| usable(world, p))
            .map(|p| (ctx.distance(from, p).unwrap_or(f32::MAX), p))
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let base = world.units[u].unit.base.filter(|&b| usable(world, b));
        let order = base
            .into_iter()
            .chain(candidates.into_iter().map(|(_, p)| p).take(8));
        let path = order
            .filter(|&p| p != from)
            .find_map(|p| ctx.naval_route(from, p, |q| world.can_use_port(&tag, q)));
        let unit = &mut world.units[u];
        unit.route = path.map_or_else(Default::default, |p| {
            p.provinces[1..].iter().copied().collect()
        });
        unit.retreating = !unit.route.is_empty();
        unit.depart = world.hour;
        let hours = March::next_hop_hours(ctx, world, u).unwrap_or(1);
        world.units[u].arrive = world.hour + u64::from(hours);
    }
}

impl System for NavalWarfare {
    fn name(&self) -> &str {
        "naval"
    }

    fn on_hour(&mut self, world: &mut World, rng: &mut Rng) {
        self.engage(world, rng);
        let mut battles = std::mem::take(&mut world.naval_battles);
        let mut kept = Vec::with_capacity(battles.len());
        for mut battle in battles.drain(..) {
            self.hour(world, &mut battle, rng);
            if battle.over() {
                let (a, d) = (battle.side(true).left, battle.side(false).left);
                self.results.push(NavalResult {
                    province: battle.province,
                    started: battle.started,
                    hours: battle.hours,
                    attacker_won: (a != d).then_some(d),
                    sunk: battle.sunk,
                });
            } else {
                kept.push(battle);
            }
        }
        kept.append(&mut world.naval_battles);
        world.naval_battles = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::fleet::Category;
    use super::*;
    use crate::movement::{terrain, ProvinceInfo, UnitModifiers};
    use crate::{Country, LeaderState, UnitState};
    use dh_data::unitdb::{BrigadeClass, DivisionClass, Model};
    use dh_data::{Branch, Unit, UnitDb, Weather};
    use dh_map::{AdjKind, Adjacency, Link};

    /// Naval columns of `modifiers.csv`: storms take half the attack and
    /// defence, nights half the attack of surface ships; submarines gain
    /// 15 % at night.
    fn modifiers() -> UnitModifiers {
        let row = |name: &str, surface: i32, sub: i32| {
            let mut cols = vec![name.to_owned()];
            for t in 0..33 {
                let v = match t {
                    28 | 29 => sub,
                    21..=30 => surface,
                    _ => 0,
                };
                cols.push(v.to_string());
            }
            cols.join(";")
        };
        let mut csv = String::from("MODIFIER");
        for t in dh_data::unitdb::DIVISION_TYPES {
            csv.push(';');
            csv.push_str(t);
        }
        for line in [
            row("ATT_STORM", -50, -50),
            row("DEF_STORM", -50, -50),
            row("ATT_NIGHT", -50, 15),
            row("DEF_NIGHT", 0, 15),
        ] {
            csv.push('\n');
            csv.push_str(&line);
        }
        UnitModifiers::parse(csv.as_bytes())
    }

    fn model(pairs: &[(&str, f64)]) -> Model {
        let mut stats: BTreeMap<String, f64> =
            pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        stats.entry("defaultorganisation".into()).or_insert(30.0);
        Model { stats }
    }

    /// The ships of the §4 example (heavy cruiser model 1 and 2, light
    /// cruiser, destroyer, transport) plus a submarine, a carrier that takes
    /// an air group, and a fast destroyer (model 1, 150 km/h).
    fn units() -> UnitDb {
        let mut db = UnitDb::default();
        let ship = |name: &str, models: Vec<Model>, max_brigades| DivisionClass {
            name: name.into(),
            branch: Branch::Naval,
            models,
            allowed_brigades: Vec::new(),
            max_brigades,
        };
        let ca = |speed, attack, defence, distance| {
            model(&[
                ("maxspeed", speed),
                ("seaattack", attack),
                ("seadefence", defence),
                ("distance", distance),
                ("visibility", 70.0),
                ("surfacedetectioncapability", 1.0),
                ("subdetectioncapability", 4.0),
                ("airdefence", 1.0),
            ])
        };
        let dd = |speed| {
            model(&[
                ("maxspeed", speed),
                ("seaattack", 3.0),
                ("seadefence", 1.0),
                ("distance", 0.14),
                ("visibility", 40.0),
                ("surfacedetectioncapability", 1.0),
                ("subdetectioncapability", 6.0),
                ("subattack", 2.0),
            ])
        };
        for (name, models, brigades) in [
            (
                "heavy_cruiser",
                vec![
                    ca(20.0, 8.0, 5.0, 0.22),
                    ca(23.0, 9.0, 5.0, 0.24),
                    ca(25.0, 10.0, 6.0, 0.26),
                ],
                3,
            ),
            ("light_cruiser", vec![ca(26.0, 8.0, 5.0, 0.20)], 2),
            ("destroyer", vec![dd(24.0), dd(150.0)], 1),
            (
                "transport",
                vec![model(&[
                    ("maxspeed", 18.0),
                    ("distance", 0.1),
                    ("visibility", 80.0),
                ])],
                0,
            ),
            (
                "submarine",
                vec![model(&[
                    ("maxspeed", 15.0),
                    ("seaattack", 4.0),
                    ("seadefence", 2.0),
                    ("distance", 0.2),
                    ("visibility", 10.0),
                    ("surfacedetectioncapability", 1.0),
                ])],
                0,
            ),
            ("carrier", vec![ca(30.0, 4.0, 4.0, 1.2)], 1),
        ] {
            db.divisions
                .insert(name.into(), ship(name, models, brigades));
        }
        db.brigades.insert(
            "cag".into(),
            BrigadeClass {
                name: "cag".into(),
                branch: Branch::Naval,
                models: vec![model(&[])],
            },
        );
        db.cag_brigades.insert("cag".into());
        db
    }

    /// ENG's port 1 opens on the sea zone 2, which borders the sea zone 3
    /// (660 km away); ITA's port 4 opens on 3, and so does the lake 5.
    /// Province 6 is a French port on 2.
    fn ctx() -> Arc<MoveContext> {
        let link = |to| Link {
            to,
            kind: AdjKind::Normal,
            through: None,
        };
        let province = |terrain, x, port_sea, lake| {
            Some(ProvinceInfo {
                terrain,
                infra: 1.0,
                army_pos: (x, 5000),
                centre: (x, 5000),
                north: true,
                port: port_sea != 0,
                port_sea,
                lake,
                ..Default::default()
            })
        };
        Arc::new(MoveContext {
            adjacency: Adjacency::from_lists(vec![
                vec![],
                vec![link(2)],
                vec![link(1), link(3), link(6)],
                vec![link(2), link(4), link(5)],
                vec![link(3)],
                vec![link(3)],
                vec![link(2)],
            ]),
            provinces: vec![
                None,
                province(terrain::PLAINS, 0, 2, false),
                province(terrain::OCEAN, 0, 0, false),
                province(terrain::OCEAN, 1000, 0, false),
                province(terrain::PLAINS, 1000, 3, false),
                province(terrain::RIVER, 1200, 0, true),
                province(terrain::PLAINS, 100, 2, false),
            ],
            terrain_move: [1.0; 12],
            modifiers: modifiers(),
            units: units(),
            airdist: None,
        })
    }

    /// ITA and ENG at war; ENG holds 1, ITA 4, FRA 6.
    fn world() -> World {
        let mut world = World::empty(GameDate::new(1936, 6, 1));
        for tag in ["ITA", "ENG", "FRA"] {
            world.countries.insert(tag.into(), Country::new(tag));
        }
        for (p, tag) in [(1, "ENG"), (4, "ITA"), (6, "FRA")] {
            world.controller.insert(p, tag.into());
            world.owner.insert(p, tag.into());
        }
        world.add_war("ITA", "ENG");
        world
    }

    /// A fleet of `owner` in `location`; ships as `type` or `type:model`,
    /// a `+cag` suffix giving it an air group.
    fn fleet(world: &mut World, owner: &str, location: u32, ships: &[&str]) -> usize {
        let divisions: String = ships
            .iter()
            .map(|s| {
                let (s, cag) = match s.strip_suffix("+cag") {
                    Some(s) => (s, " extra = cag"),
                    None => (*s, ""),
                };
                let (kind, model) = s.split_once(':').unwrap_or((s, "0"));
                format!("division = {{ type = {kind} model = {model}{cag} }} ")
            })
            .collect();
        let doc = dh_text::script::parse_str(&format!(
            "navalunit = {{ location = {location} base = {location} {divisions}}}"
        ));
        let unit = Unit::all_in(&doc.root).remove(0);
        world.units.push(UnitState::new(owner, unit));
        world.units.len() - 1
    }

    fn naval() -> NavalWarfare {
        let mut n = NavalWarfare::new(ctx());
        n.night = false;
        n
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn hop_times_by_the_slowest_ship() {
        let ctx = ctx();
        let mut world = world();
        let f = fleet(&mut world, "ITA", 4, &["heavy_cruiser:1", "transport"]);
        let ships = world.units[f].unit.divisions.clone();
        // Leaving port: trunc(100 / 18) at the transport's speed.
        assert_eq!(ctx.naval_hop_hours(&ships, 4, 3, 1.0, None), Some(5));
        assert_eq!(ctx.naval_hop_hours(&ships, 3, 4, 1.0, None), Some(5));
        // Sea to sea: 660 km / 18 km/h; three times without fuel.
        let km = ctx.distance(2, 3).unwrap() * 100.0;
        assert_eq!(
            ctx.naval_hop_hours(&ships, 3, 2, 1.0, None),
            Some((km / 18.0) as u32)
        );
        assert_eq!(
            ctx.naval_hop_hours(&ships, 3, 2, 1.0, Some(3.0)),
            Some((km * 3.0 / 18.0) as u32)
        );
        // A difficulty bonus of 20 % speeds it up.
        assert_eq!(ctx.naval_hop_hours(&ships, 4, 3, 1.2, None), Some(4));
        // A fleet faster than 100 km/h leaves port at once (no minimum),
        // but a sea hop takes at least an hour.
        let fast = fleet(&mut world, "ITA", 4, &["destroyer:1"]);
        let fast = world.units[fast].unit.divisions.clone();
        assert_eq!(ctx.naval_hop_hours(&fast, 4, 3, 1.0, None), Some(0));
        assert_eq!(ctx.naval_hop_hours(&fast, 2, 6, 1.0, None), Some(0));
        assert_eq!(movement_speed_cap(&ctx), 200.0);
    }

    /// The speed cap of an empty fleet.
    fn movement_speed_cap(ctx: &MoveContext) -> f32 {
        crate::movement::fleet_speed(&ctx.units, &[])
    }

    #[test]
    fn naval_routes_avoid_lakes_and_foreign_ports() {
        let ctx = ctx();
        let world = world();
        let route = |tag: &str, from, to| {
            ctx.naval_route(from, to, |p| world.can_use_port(tag, p))
                .map(|p| p.provinces)
        };
        assert_eq!(route("ITA", 4, 2), Some(vec![4, 3, 2]));
        // Not into a port of a country it is at war with, nor a neutral's.
        assert_eq!(route("ITA", 4, 1), None);
        assert_eq!(route("ITA", 4, 6), None);
        assert_eq!(route("ENG", 1, 4), None);
        assert_eq!(route("ENG", 1, 3), Some(vec![1, 2, 3]));
        // Lakes are no naval nodes.
        assert_eq!(route("ITA", 4, 5), None);
    }

    #[test]
    fn sailing_holds_in_battle() {
        let ctx = ctx();
        let mut world = world();
        let f = fleet(&mut world, "ITA", 4, &["heavy_cruiser:1"]);
        let route = March::order(&ctx, &mut world, f, 2).unwrap();
        assert_eq!(route, [4, 3, 2]);
        let mut sim = crate::Simulation::new(world, 1);
        sim.add_system(March::new(ctx.clone()));
        // 100 / 23 → 4 hours to leave port.
        sim.run_hours(4);
        assert_eq!(sim.world.units[f].unit.location, Some(3));
        let arrive = sim.world.units[f].arrive;
        // A battle holds it where it is, the hop waiting.
        let e = fleet(&mut sim.world, "ENG", 3, &["destroyer"]);
        sim.world
            .naval_battles
            .push(NavalBattle::new(1, 3, f, e, sim.world.hour));
        sim.run_hours(5);
        assert_eq!(sim.world.units[f].unit.location, Some(3));
        assert_eq!(sim.world.units[f].arrive, arrive + 5);
        assert_eq!(
            sim.world.controller.get(&4).map(String::as_str),
            Some("ITA")
        );
    }

    #[test]
    fn detection_odds_per_pair_of_ships() {
        let ctx = ctx();
        let mut world = world();
        let s = fleet(&mut world, "ITA", 2, &["heavy_cruiser:1", "destroyer"]);
        let e = fleet(&mut world, "ENG", 2, &["heavy_cruiser:1"]);
        // Visibility 70 · surface detection 1 · ½ (standing): 35 each.
        assert_eq!(world.detection_odds(&ctx, s, e), [35.0, 35.0]);
        // Moving: a third, 23.33 → 23.
        world.units[e].route.push_back(3);
        assert_eq!(world.detection_odds(&ctx, s, e), [23.0, 23.0]);
        world.units[e].route.clear();
        // A storm: 3.5 → 4 (half to even); a minister's +20 % before it.
        world.set_weather(2, Weather::Storm);
        assert_eq!(world.detection_odds(&ctx, s, e), [4.0, 4.0]);
        world
            .countries
            .get_mut("ITA")
            .unwrap()
            .ministers
            .naval_detection = 1.2;
        assert_eq!(world.detection_odds(&ctx, s, e), [4.0, 4.0]);
        world.set_weather(2, Weather::Clear);
        assert_eq!(world.detection_odds(&ctx, s, e), [42.0, 42.0]);
        world
            .countries
            .get_mut("ITA")
            .unwrap()
            .ministers
            .naval_detection = 1.0;
        // Submarines: sub detection (cruiser 4, destroyer 6) times their
        // visibility 10 · ½, and half again for a fleet of submarines only.
        let subs = fleet(&mut world, "ENG", 2, &["submarine"]);
        assert_eq!(world.detection_odds(&ctx, s, subs), [10.0, 15.0]);
        // Nothing to spot with: at least 1.
        assert_eq!(world.detection_odds(&ctx, subs, subs), [1.0]);
        // Better intelligence: 40 + 90 − 120 = 10 → +10 % on surface ships.
        world.params.enemy_detection = 90.0;
        assert_eq!(world.detection_odds(&ctx, s, e), [38.0, 38.0]);
        assert_eq!(world.detection_odds(&ctx, s, subs), [10.0, 15.0]);
    }

    #[test]
    fn seen_without_a_roll() {
        let ctx = ctx();
        let mut world = world();
        let s = fleet(&mut world, "ITA", 2, &["heavy_cruiser:1"]);
        let e = fleet(&mut world, "ENG", 2, &["heavy_cruiser:1"]);
        let mut rng = Rng::new(7);
        let before = rng.clone().next_u64();
        world.units[e].retreating = true;
        assert!(world.naval_detects(&ctx, s, e, true, &mut rng));
        world.units[e].retreating = false;
        world.naval_battles.push(NavalBattle::new(1, 2, e, s, 0));
        assert!(world.naval_detects(&ctx, s, e, true, &mut rng));
        assert_eq!(rng.clone().next_u64(), before, "no roll");
        // With the game's flag 1 (a battle's start) the battle does not count.
        let mut hits = 0;
        for _ in 0..2000 {
            hits += u32::from(world.naval_detects(&ctx, s, e, false, &mut rng));
        }
        // One pair at 35 in 10 000.
        assert!((2..=20).contains(&hits), "{hits}");
    }

    #[test]
    fn engagement_and_joining() {
        let ctx = ctx();
        let mut world = world();
        // Sharp-eyed Italians spot for sure.
        let mut units = ctx.units.clone();
        for m in &mut units.divisions.get_mut("heavy_cruiser").unwrap().models {
            m.stats.insert("surfacedetectioncapability".into(), 400.0);
        }
        let mut c = Arc::try_unwrap(ctx).ok().unwrap();
        c.units = units;
        let ctx = Arc::new(c);
        let mut naval = NavalWarfare::new(ctx.clone());
        naval.night = false;
        let ita = fleet(&mut world, "ITA", 2, &["heavy_cruiser:1"; 3]);
        let eng = fleet(
            &mut world,
            "ENG",
            2,
            &["light_cruiser", "destroyer", "destroyer"],
        );
        let mut rng = Rng::new(3);
        naval.engage(&mut world, &mut rng);
        assert_eq!(world.naval_battles.len(), 1);
        let b = &world.naval_battles[0];
        assert_eq!(b.side(true).base.stacks, [ita]);
        assert_eq!(b.side(false).base.stacks, [eng]);
        assert_eq!(b.side(true).base.country.as_deref(), Some("ITA"));
        // A second British fleet joins the defenders, an Italian one the
        // attackers; a French one, at war with nobody, stays out.
        let eng2 = fleet(&mut world, "ENG", 2, &["destroyer"]);
        let ita2 = fleet(&mut world, "ITA", 2, &["transport"]);
        let fra = fleet(&mut world, "FRA", 2, &["destroyer"]);
        naval.engage(&mut world, &mut rng);
        let b = &world.naval_battles[0];
        assert_eq!(b.side(true).base.stacks, [ita, ita2]);
        assert_eq!(b.side(false).base.stacks, [eng, eng2]);
        assert!(!world.in_naval_battle(fra));
        assert_eq!(world.naval_battles.len(), 1);
        // A lone British destroyer meeting three cruisers does not attack.
        let mut world2 = self::world();
        let dd = fleet(&mut world2, "ENG", 3, &["destroyer"]);
        let _ = fleet(&mut world2, "ITA", 3, &["light_cruiser:0"; 3]);
        assert!(!world2.ready_to_attack(&ctx, dd, 1));
        assert!(world2.ready_to_attack(&ctx, 1, dd));
        world2.diplomacy.wars.clear();
        world2.refresh_diplomacy();
        assert!(!world2.ready_to_attack(&ctx, 1, dd));
    }

    /// The §4 battle in clear daylight: ITA's three heavy cruisers and a
    /// transport attack two light cruisers and two destroyers, both with
    /// the doctrine bounds of the example (CA/CL 0.3..=0.6, DD
    /// 0.2..=0.5).
    fn example() -> (NavalWarfare, World, NavalBattle) {
        let naval = naval();
        let mut world = world();
        for tag in ["ITA", "ENG"] {
            let c = world.countries.get_mut(tag).unwrap();
            for kind in ["heavy_cruiser", "light_cruiser"] {
                c.positioning.insert(kind.into(), [0.2, 0.4]);
            }
            c.positioning.insert("destroyer".into(), [0.1, 0.3]);
        }
        let ita = fleet(
            &mut world,
            "ITA",
            2,
            &[
                "heavy_cruiser:1",
                "heavy_cruiser:2",
                "heavy_cruiser:1",
                "transport",
            ],
        );
        let eng = fleet(
            &mut world,
            "ENG",
            2,
            &["light_cruiser", "light_cruiser", "destroyer", "destroyer"],
        );
        // Light cruiser models as in the game: 0 Carlisle (range 0.16,
        // 22 km/h, attack 4, defence 3), 2 Leander.
        let mut naval = naval;
        let mut units = naval.ctx.units.clone();
        let cl = units.divisions.get_mut("light_cruiser").unwrap();
        let mut carlisle = cl.models[0].clone();
        for (k, v) in [
            ("distance", 0.16),
            ("maxspeed", 22.0),
            ("seaattack", 4.0),
            ("seadefence", 3.0),
        ] {
            carlisle.stats.insert(k.into(), v);
        }
        let leander = cl.models[0].clone();
        cl.models = vec![carlisle, leander.clone(), leander];
        naval.ctx = Arc::new(MoveContext {
            adjacency: naval.ctx.adjacency.clone(),
            provinces: naval.ctx.provinces.clone(),
            terrain_move: naval.ctx.terrain_move,
            modifiers: modifiers(),
            units,
            airdist: None,
        });
        world.units[eng].unit.divisions[0].model = Some(2);
        world.units[eng].unit.divisions[1].model = Some(0);
        let mut rng = Rng::new(1);
        let i = naval.start_battle(&mut world, ita, eng, &mut rng);
        let battle = world.naval_battles.remove(i);
        (naval, world, battle)
    }

    #[test]
    fn the_example_starts_and_closes_in() {
        let (naval, mut world, mut battle) = example();
        // 0.216 + 0.05 · (0.126 − 0.216).
        assert!(close(battle.distance, 0.2115), "{}", battle.distance);
        assert!(close(battle.side(true).positioning, 0.25));
        assert!(close(battle.side(false).positioning, 0.55));
        let ita = battle.side(true).base.stacks[0];
        let mut rng = Rng::new(5);
        naval.hour(&mut world, &mut battle, &mut rng);
        assert!((battle.distance - 0.18113).abs() < 5e-5);
        assert!(close(battle.side(true).positioning, 0.255));
        assert!(close(battle.side(false).positioning, 0.55));
        assert_eq!(battle.hours, 1);
        // Who could fire: every cruiser of ITA; of ENG only the 0.20
        // light cruiser.
        let ships = naval.ships(&world, &battle);
        let in_range: Vec<bool> = ships
            .iter()
            .map(|s| s.get("distance") - battle.distance > -0.0001)
            .collect();
        assert_eq!(
            in_range,
            [true, true, true, false, true, false, false, false]
        );
        // Overstacking only: three Italian warships 0.99, four British 0.98.
        for s in &ships {
            let want = if s.attacking { 0.99 } else { 0.98 };
            assert!(close(s.defence_mult, want), "{s:?}");
            assert!(close(s.attack_mult, want));
        }
        assert_eq!(world.units[ita].unit.divisions.len(), 4);
    }

    #[test]
    fn modifiers_by_weather_night_doctrine_and_limit() {
        let (mut naval, mut world, battle) = example();
        let ships = |naval: &NavalWarfare, world: &World| -> Vec<(f32, f32)> {
            naval
                .ships(world, &battle)
                .iter()
                .map(|s| (s.attack_mult, s.defence_mult))
                .collect()
        };
        // A storm halves attack and defence (row 1 is in A).
        world.set_weather(2, Weather::Storm);
        let v = ships(&naval, &world);
        assert!(close(v[0].0, 0.5 * 0.99) && close(v[0].1, 0.5 * 0.99));
        world.set_weather(2, Weather::Clear);
        // Night halves only the surface ships' attack (row 6 is in W).
        naval.night = true;
        let hour = (0..24)
            .find(|&h| {
                let mut w = world.clone();
                w.date.hour = h;
                naval.night_at(&w, 2)
            })
            .expect("a night hour");
        world.date.hour = hour;
        let v = ships(&naval, &world);
        assert!(close(v[0].0, 0.5 * 0.99) && close(v[0].1, 0.99));
        naval.night = false;
        // An admiral of rank 3 (limit 6), skill 2, offensive doctrine and
        // SuperiorTactician: 1.1 · 1.1 · (1 + 2 · 0.02).
        let ita = battle.side(true).base.stacks[0];
        let mut l = LeaderState::built_in("ITA", Branch::Naval);
        l.id = Some(77);
        l.rank = 3;
        l.max_skill = 10;
        l.set_skill(2);
        l.traits = dh_data::leaders::traits::OFFENSIVE_DOCTRINE
            | dh_data::leaders::traits::DEFENSIVE_DOCTRINE
            | dh_data::leaders::traits::SUPERIOR_TACTICIAN;
        l.unit = Some(ita);
        world.leaders.insert(77, l);
        world.units[ita].unit.leader = Some(77);
        let v = ships(&naval, &world);
        assert!(close(v[0].1, 1.1 * 1.1 * 1.04 * 0.99), "{v:?}");
        assert!(close(v[4].1, 0.98));
        // Seven ships: over his limit, no leader bonus; the side's best
        // limit is 6, so the seventh ship is over it.
        let extra = world.units[ita].unit.divisions[0].clone();
        world.units[ita]
            .unit
            .divisions
            .extend([extra.clone(), extra.clone(), extra]);
        let v = ships(&naval, &world);
        // Six warships and the transport: (6 − 2) · 1 % overstacking.
        let over = 1.0 - 4.0 * 0.01;
        assert!(close(v[0].1, over), "{v:?}");
        assert!(close(v[6].1, over * 0.75), "{v:?}");
    }

    /// A battle of `att` against `def` in sea zone 2, both standing.
    fn battle_of(
        world: &mut World,
        att: usize,
        def: usize,
        naval: &mut NavalWarfare,
    ) -> NavalBattle {
        let i = naval.start_battle(world, att, def, &mut Rng::new(9));
        world.naval_battles.remove(i)
    }

    #[test]
    fn new_targets_come_with_positioning() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:1"]);
        let def = fleet(&mut world, "ENG", 2, &["light_cruiser"; 3]);
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        battle.distance = 0.1;
        battle.side_mut(true).positioning = 0.255;
        let mut rng = Rng::new(11);
        let mut got = 0;
        let n = 20_000;
        for _ in 0..n {
            battle.targets.clear();
            let mut ships = naval.ships(&world, &battle);
            naval.fire(&world, &mut battle, &mut ships, true, &mut rng);
            if let Some(Some(t)) = battle.targets.values().next() {
                assert_eq!(t.unit, def);
                got += 1;
            }
        }
        // (⌊25.5⌋ + 1) in 100; a lone ship never fires at itself.
        let share = got as f64 / n as f64;
        assert!((share - 0.26).abs() < 0.015, "{share}");
    }

    #[test]
    fn aimed_fire_prefers_screens_by_the_enemy_positioning() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(
            &mut world,
            "ITA",
            2,
            &["heavy_cruiser:1", "destroyer", "carrier+cag"],
        );
        let def = fleet(
            &mut world,
            "ENG",
            2,
            &["heavy_cruiser:1", "light_cruiser", "transport"],
        );
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        let ships = naval.ships(&world, &battle);
        let p = world.params.clone();
        let lists = |ships: &[fire::Ship]| {
            let mut l: [Vec<usize>; 3] = Default::default();
            for (i, s) in ships.iter().enumerate().filter(|(_, s)| !s.attacking) {
                l[s.category() as usize].push(i);
            }
            l
        };
        let l = lists(&ships);
        assert_eq!(l[Category::Capital as usize].len(), 2);
        let mut rng = Rng::new(2);
        let mut screens = 0;
        let n = 20_000;
        for _ in 0..n {
            let t = naval.aim(&p, &battle, &ships, 0, &l, 25.0, 25.5, &mut rng);
            screens += u32::from(ships[t.unwrap()].category() == Category::Screen);
        }
        // Screens when rand() % 100 ≤ 25.5.
        let share = screens as f64 / n as f64;
        assert!((share - 0.26).abs() < 0.015, "{share}");
        // A carrier with its air group always goes for capital ships.
        for _ in 0..200 {
            let t = naval.aim(&p, &battle, &ships, 2, &l, 25.0, 99.0, &mut rng);
            assert_eq!(ships[t.unwrap()].category(), Category::Capital);
        }
        // No screens left: capital ships.
        let mut only_capitals = l.clone();
        only_capitals[Category::Screen as usize].clear();
        for _ in 0..200 {
            let t = naval.aim(&p, &battle, &ships, 0, &only_capitals, 25.0, 99.0, &mut rng);
            assert_eq!(ships[t.unwrap()].category(), Category::Capital);
        }
        // With a submarine about, the destroyer hunts it; one that has not
        // fired is spotted 6 · 5 = 30 times in 100 per try, so it is found
        // within the hundred tries; the cruiser (sub attack 0) never fires
        // at it.
        let sub = fleet(&mut world, "ENG", 2, &["submarine"]);
        battle.side_mut(false).base.stacks.push(sub);
        let ships = naval.ships(&world, &battle);
        let l = lists(&ships);
        assert_eq!(l[Category::Sub as usize].len(), 1);
        let t = naval.aim(&p, &battle, &ships, 1, &l, 25.0, 25.5, &mut rng);
        assert!(ships[t.unwrap()].is_sub());
        let mut only_subs: [Vec<usize>; 3] = Default::default();
        only_subs[Category::Sub as usize] = l[Category::Sub as usize].clone();
        assert_eq!(
            naval.aim(&p, &battle, &ships, 0, &only_subs, 25.0, 25.5, &mut rng),
            None
        );
    }

    #[test]
    fn shots_hits_and_damage() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:2"]);
        let def = fleet(&mut world, "ENG", 2, &["light_cruiser"]);
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        let mut rng = Rng::new(4);
        // Without defences every shot is evaded 60 % of the time.
        let mut p = world.params.clone();
        let mut target = naval.ships(&world, &battle).remove(1);
        let n = 20_000;
        let hits = (0..n)
            .filter(|_| NavalWarfare::hit(&p, &mut target, 0.0, &mut rng))
            .count();
        assert!((hits as f64 / n as f64 - 0.4).abs() < 0.015);
        // Two defences: the first two shots at 80 %, then 60 %.
        target.defences_used = 0;
        let mut first = 0;
        for _ in 0..n {
            target.defences_used = 0;
            first += u32::from(NavalWarfare::hit(&p, &mut target, 2.0, &mut rng));
            assert_eq!(target.defences_used, 1);
        }
        assert!((first as f64 / n as f64 - 0.2).abs() < 0.015);
        // Damage of a hit without crits: ORG 3..=9, STR 1..=3.
        p.naval_critical_chance = 0.0;
        world.params = p.clone();
        let (mut orgs, mut strs) = (Vec::new(), Vec::new());
        for _ in 0..3000 {
            let mut ships = naval.ships(&world, &battle);
            ships[1].strength = 1e6;
            ships[1].org = 1e6;
            naval.shoot(&world, &mut battle, &mut ships, 0, 1, true, &mut rng);
            let t = &ships[1];
            if t.acc_str > 0.0 {
                // One hit per burst is not certain; the per-hit damage is
                // within the bounds times the number of hits.
                orgs.push(t.acc_org);
                strs.push(t.acc_str);
            }
        }
        let min = |v: &[f32]| v.iter().copied().fold(f32::MAX, f32::min);
        assert_eq!(min(&orgs), 3.0);
        assert_eq!(min(&strs), 1.0);
        // A single hit: give the shooter one shot and no defences to the
        // target, many times.
        let mut single_org = std::collections::BTreeSet::new();
        let mut single_str = std::collections::BTreeSet::new();
        for _ in 0..3000 {
            let mut ships = naval.ships(&world, &battle);
            ships[0].attack_mult = 1.0 / 10.0; // 10 · 0.1 = 1 shot
            ships[1].strength = 1e6;
            ships[1].org = 1e6;
            naval.shoot(&world, &mut battle, &mut ships, 0, 1, true, &mut rng);
            if ships[1].acc_str > 0.0 {
                single_org.insert(ships[1].acc_org as i32);
                single_str.insert(ships[1].acc_str as i32);
            }
        }
        assert_eq!(
            single_org.into_iter().collect::<Vec<_>>(),
            (3..=9).collect::<Vec<_>>()
        );
        assert_eq!(single_str.into_iter().collect::<Vec<_>>(), [1, 2, 3]);
        // Every hit critical: STR ten times; a submarine takes six times the
        // ORG.
        world.params.naval_critical_chance = 100.0;
        let mut ships = naval.ships(&world, &battle);
        ships[0].attack_mult = 100.0;
        ships[1].strength = 1e6;
        ships[1].org = 1e6;
        naval.shoot(&world, &mut battle, &mut ships, 0, 1, true, &mut rng);
        let hits = (ships[1].acc_str / 10.0).round();
        assert!(hits >= 1.0);
        assert!(ships[1].acc_str >= 10.0 * hits && ships[1].acc_str <= 30.0 * hits);
        // A burst ends once the target has nothing left; the last hit takes
        // whatever strength (and organisation) remains.
        let mut ships = naval.ships(&world, &battle);
        ships[0].attack_mult = 100.0;
        ships[1].strength = 5.0;
        ships[1].org = 4.0;
        naval.shoot(&world, &mut battle, &mut ships, 0, 1, true, &mut rng);
        assert_eq!(ships[1].remaining_str(), 0.0);
        assert!(ships[1].remaining_org() <= 0.0);
        assert!(battle.damage[&ships[1].at]["ITA"] > 0.0);
    }

    #[test]
    fn no_withdrawal_before_the_fourth_hour_then_sinking() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:2"; 3]);
        let def = fleet(&mut world, "ENG", 2, &["destroyer", "transport"]);
        // Worn-out defenders: organisation 1, under combat[228].
        for d in &mut world.units[def].unit.divisions {
            d.organisation = Some(1.0);
        }
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        let mut rng = Rng::new(8);
        for hour in 1..=3 {
            naval.hour(&mut world, &mut battle, &mut rng);
            assert!(
                !battle.over() || battle.side(false).base.stacks.is_empty(),
                "hour {hour}"
            );
            if battle.over() {
                return; // every defender sank before the fourth hour
            }
        }
        naval.hour(&mut world, &mut battle, &mut rng);
        assert!(battle.over());
        assert!(battle.side(false).left && !battle.side(true).left);
        // The survivors sail for their base, the port 1.
        if !world.units[def].unit.divisions.is_empty() {
            assert!(world.units[def].retreating);
            assert_eq!(world.units[def].route.back(), Some(&1));
        }
    }

    #[test]
    fn ships_under_a_tenth_sink() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:2"; 3]);
        let def = fleet(&mut world, "ENG", 2, &["destroyer"]);
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        let mut ships = naval.ships(&world, &battle);
        ships[3].acc_str = 99.95;
        ships[3].acc_org = 10.0;
        battle
            .damage
            .entry(ships[3].at)
            .or_default()
            .insert("ITA".into(), 99.95);
        battle.hours = 1;
        naval.write_off(&mut world, &mut battle, &ships, false);
        assert_eq!(world.sunk_ships.len(), 1);
        let sunk = &world.sunk_ships[0];
        assert_eq!(
            (sunk.owner.as_str(), sunk.by.as_deref()),
            ("ENG", Some("ITA"))
        );
        assert_eq!(sunk.ship.kind, "destroyer");
        // The empty fleet is gone and the side has left.
        assert!(world.units[def].unit.location.is_none());
        assert!(battle.side(false).left && battle.over());
        assert_eq!(battle.sunk, [0, 1]);
        // A friendly hit on an attacker: written off with the attackers,
        // the targets re-indexed.
        let mut world = self::world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:2"; 3]);
        let def = fleet(&mut world, "ENG", 2, &["destroyer"]);
        let mut battle = battle_of(&mut world, att, def, &mut naval);
        let mut ships = naval.ships(&world, &battle);
        battle.targets.insert(ships[2].at, Some(ships[3].at));
        battle.targets.insert(ships[3].at, Some(ships[0].at));
        ships[0].acc_str = 100.0;
        naval.write_off(&mut world, &mut battle, &ships, true);
        assert_eq!(world.units[att].unit.divisions.len(), 2);
        assert_eq!(world.sunk_ships[0].by, None);
        // Ship 2 is now ship 1; ship 3's target went down.
        assert_eq!(
            battle.targets.get(&ShipRef {
                unit: att,
                division: 1
            }),
            Some(&Some(ships[3].at))
        );
        assert_eq!(battle.targets.get(&ships[3].at), Some(&None));
        assert!(!battle.over());
    }

    #[test]
    fn surprise_reads_naval_surprise() {
        let mut naval = naval();
        let mut world = world();
        let att = fleet(&mut world, "ITA", 2, &["heavy_cruiser:2"]);
        let def = fleet(&mut world, "ENG", 2, &["destroyer"]);
        let battle = battle_of(&mut world, att, def, &mut naval);
        // Equal countries and no admirals: no roll.
        let mut b = battle.clone();
        let mut rng = Rng::new(1);
        let before = rng.clone().next_u64();
        naval.roll_surprise(&world, &mut b, &[att], &[def], &mut rng);
        assert_eq!(rng.clone().next_u64(), before);
        // Italy at 2.0 (+100) surprises the British for certain... within
        // 1000: 100 in 1000.
        world.countries.get_mut("ITA").unwrap().naval_surprise = 11.0;
        naval.roll_surprise(&world, &mut b, &[att], &[def], &mut rng);
        assert!(b.side(false).base.surprised && !b.side(true).base.surprised);
        assert_ne!(rng.clone().next_u64(), before);
    }
}
