//! A naval battle hour's multipliers, targets and shots (`re/naval`
//! §2.5–2.7).
//!
//! Every ship of a side gets its attack and defence multipliers
//! (`0x4C6070`), then the attackers fire and then the defenders
//! (`0x4C6D30`): a ship able to fight and within range of the battle
//! distance keeps its target or picks one — screens or capital ships by
//! the enemy's positioning, submarines for light cruisers and destroyers,
//! sometimes one of its own side by mistake — and fires a burst at it
//! (`0x501D90`). Hits only accumulate damage; it is written off at the end
//! of the hour ([`super::NavalWarfare`]).
//!
//! Rolls use the world's [`crate::Rng`] as the game's `rand()` (15 bits)
//! in the game's order, each made exactly when the game makes it.

use super::fleet::{self, is_sub, Category};
use super::{rand, NavalBattle, NavalWarfare, ShipRef};
use crate::{Rng, World};
use dh_data::leaders::traits;
use dh_data::DivisionStats;
use std::collections::BTreeMap;

/// Trait bonuses the exe hard-codes for admirals (rows 2, 4 and 5).
const TRAIT_BONUS: f32 = 1.1;
/// At most this many ships in each target list (`0x4C6D30`).
const MAX_TARGETS: usize = 1024;
/// Tries to find a target the ship may fire at (`0x4C6D30`).
const AIM_TRIES: u32 = 100;
/// A ship out of range when its range falls short of the battle distance
/// by more than this (`0x502360`).
const RANGE_EPSILON: f32 = 0.0001;

/// One ship taking part in the current hour.
#[derive(Debug, Clone)]
pub(crate) struct Ship {
    pub at: ShipRef,
    pub attacking: bool,
    /// The ship's country (`+0x5C`): its stack's owner.
    pub owner: String,
    /// The country it fights for (its stack's command country).
    pub country: String,
    pub class: usize,
    pub cag: bool,
    pub stats: DivisionStats,
    pub strength: f32,
    pub org: f32,
    /// `+0x74` and `+0x78`.
    pub attack_mult: f32,
    pub defence_mult: f32,
    /// Damage taken this hour (`+0x7C`, `+0x80`) and defences used
    /// (`+0x84`).
    pub acc_str: f32,
    pub acc_org: f32,
    pub defences_used: u32,
}

impl Ship {
    pub fn get(&self, key: &str) -> f32 {
        self.stats.get(key) as f32
    }
    pub fn category(&self) -> Category {
        Category::of(self.class)
    }
    pub fn is_sub(&self) -> bool {
        is_sub(self.class)
    }
    pub fn remaining_str(&self) -> f32 {
        self.strength - self.acc_str
    }
    pub fn remaining_org(&self) -> f32 {
        self.org - self.acc_org
    }
    /// Able to fight (`0x504320(ship, 0)`).
    pub fn capable(&self) -> bool {
        self.org >= crate::params::MIN_ORG_TO_FIRE && self.get("seaattack") > 0.0
    }
}

/// `trunc(x)` plus one with the chance of its fraction (`rand() % 100 <
/// round(frac · 100)`, rounded half to even like the x87); always one roll.
fn stochastic(x: f32, rng: &mut Rng) -> u32 {
    let whole = x.trunc();
    let frac = ((x - whole) * 100.0).round_ties_even();
    whole.max(0.0) as u32 + u32::from((rand(rng, 100) as f32) < frac)
}

impl NavalWarfare {
    /// The ships of both sides with their multipliers for this hour
    /// (`0x4B9350` → `0x4BE9F0` → `0x4C6070`, §2.5), attackers first, each
    /// side's fleets in the order they joined.
    pub(crate) fn ships(&self, world: &World, battle: &NavalBattle) -> Vec<Ship> {
        let mut out = Vec::new();
        for attacking in [true, false] {
            self.fighting_ships(world, battle, attacking, &mut out);
        }
        out
    }

    fn fighting_ships(
        &self,
        world: &World,
        battle: &NavalBattle,
        attacking: bool,
        out: &mut Vec<Ship>,
    ) {
        let p = &world.params;
        let ctx = &self.ctx;
        let stacks = &battle.side(attacking).base.stacks;
        let enemy_stacks = &battle.side(!attacking).base.stacks;
        let night = self.night_at(world, battle.province);
        let weather = world.weather_at(battle.province);
        let side = if attacking { "ATT" } else { "DEF" };
        // `0x4BE9F0`: the best command limit among the side's stacks.
        let side_limit = stacks
            .iter()
            .map(|&u| world.stack_leader(u).command_limit(p))
            .max()
            .unwrap_or(0) as usize;
        let mut counter = 0usize;
        for &u in stacks {
            let unit = &world.units[u];
            let k = unit.controller();
            let leader = world.stack_leader(u);
            let within = unit.unit.divisions.len() <= leader.command_limit(p) as usize;
            let skill = world.leader_skill(&leader);
            // Row 13: non-transport ships of the side's stacks of this
            // stack's owner or a friend of it.
            let friends = stacks
                .iter()
                .filter(|&&v| {
                    let o = &world.units[v].owner;
                    *o == unit.owner || world.diplomacy.allied(&unit.owner, o)
                })
                .flat_map(|&v| world.units[v].unit.divisions.iter())
                .filter(|d| ctx.units.real_type(&d.kind) != fleet::class::TP)
                .count();
            let classes = world.ship_classes(ctx, u);
            let combined = fleet::combined_arms(&classes, leader.command_limit(p) as usize);
            let country = world.countries.get(k);
            let dissent = country.map_or(0.0, |c| c.dissent) * p.dissent;
            let difficulty = self.difficulty.modifier(
                "COMBAT",
                self.difficulty_level,
                world.player.as_deref() == Some(k),
                world.diplomacy.faction_of(k),
            );
            for (i, d) in unit.unit.divisions.iter().enumerate() {
                counter += 1;
                let Some(stats) = ctx.units.division_stats(d) else {
                    continue;
                };
                let class = classes[i];
                let m = |name: &str| ctx.modifiers.named(name, class);
                let (mut a, mut w) = (1.0f32, 1.0f32);
                // Row 1: the weather, in A (the land battle puts it in W).
                let wm = m(&format!("{side}_{}", weather.modifier_suffix()));
                if wm != 0.0 {
                    a = 1.0 + wm;
                }
                // Row 2: doctrines.
                let doctrine = if attacking {
                    traits::OFFENSIVE_DOCTRINE
                } else {
                    traits::DEFENSIVE_DOCTRINE
                };
                if within && leader.has_trait(doctrine) {
                    a *= TRAIT_BONUS;
                }
                // Row 3: fleet combined arms, which never applies.
                let ca = if attacking {
                    p.combined_arms_attack
                } else {
                    p.combined_arms_defence
                };
                if ca != 0.0 && combined == 1 {
                    a *= 1.0 + ca;
                }
                // Rows 4 and 5: SeaWolf for submarines, SuperiorTactician.
                if within && leader.has_trait(traits::SEA_WOLF) && is_sub(class) {
                    a *= TRAIT_BONUS;
                }
                if within && leader.has_trait(traits::SUPERIOR_TACTICIAN) {
                    a *= TRAIT_BONUS;
                }
                // Row 6: night, in W.
                if night {
                    w = 1.0 + m(&format!("{side}_NIGHT"));
                }
                // Row 7: experience.
                let experience = d.experience.unwrap_or(0.0) as f32;
                if experience > 0.0 {
                    a *= 1.0 + experience * 0.01 * p.experience;
                }
                // Row 8: the admiral's skill.
                if within {
                    a *= 1.0 + skill * p.naval_leader_skill;
                }
                // Row 9: mission efficiency (no missions, 0 in vanilla).
                // Row 10: the command country's cabinet bonus for the type.
                if let Some(c) = country {
                    let column = if attacking {
                        crate::ministers::ATTACK
                    } else {
                        crate::ministers::DEFENCE
                    };
                    let v =
                        c.ministers
                            .combat_bonus(&d.kind, &crate::org::brigade_kinds(d), column);
                    if v != 0.0 {
                        a *= 1.0 + v;
                    }
                }
                // Row 11: a carrier's air group against any enemy, by the
                // two countries' carrier levels — not modelled, so equal
                // (0.1 · 0).
                let cag = ctx.units.has_cag(d);
                if cag && !enemy_stacks.is_empty() {
                    a *= 1.0 + 0.0;
                }
                // Row 12: past the side's best command limit.
                if counter > side_limit {
                    a *= 1.0 + p.naval_over_command_limit;
                }
                // Row 13: overstacking.
                if friends > 2 {
                    a *= 1.0 + ((friends - 2) as f32 * p.naval_overstacking).max(-0.75);
                }
                // Rows 14, 15: short of supplies or fuel.
                if d.no_supplies && p.naval_no_supplies != 0.0 {
                    a *= 1.0 + p.naval_no_supplies;
                }
                if d.no_fuel && p.naval_no_fuel != 0.0 {
                    a *= 1.0 + p.naval_no_fuel;
                }
                // Rows 16, 17: dissent and difficulty.
                if dissent != 0.0 {
                    a *= 1.0 + dissent;
                }
                if difficulty != 0.0 {
                    a *= 1.0 + difficulty;
                }
                out.push(Ship {
                    at: ShipRef {
                        unit: u,
                        division: i,
                    },
                    attacking,
                    owner: unit.owner.clone(),
                    country: k.to_owned(),
                    class,
                    cag,
                    strength: d.strength.unwrap_or(100.0) as f32,
                    org: d.organisation.unwrap_or(stats.get("defaultorganisation")) as f32,
                    stats,
                    attack_mult: (w * a).max(0.01),
                    defence_mult: a.max(0.01),
                    acc_str: 0.0,
                    acc_org: 0.0,
                    defences_used: 0,
                });
            }
        }
    }

    /// One side fires at the other (`0x4C6D30`, §2.6): `attacking` picks
    /// the side that fires. Targets change in the battle's target table at
    /// once (assumed for the game's message `0x1C0`).
    pub(crate) fn fire(
        &self,
        world: &World,
        battle: &mut NavalBattle,
        ships: &mut [Ship],
        attacking: bool,
        rng: &mut Rng,
    ) {
        let p = &world.params;
        // The enemy ships with strength or organisation left, by category.
        let mut lists: [Vec<usize>; 3] = Default::default();
        for (i, t) in ships.iter().enumerate() {
            if t.attacking != attacking && (t.remaining_str() > 0.0 || t.remaining_org() > 0.0) {
                let list = &mut lists[t.category() as usize];
                if list.len() < MAX_TARGETS {
                    list.push(i);
                }
            }
        }
        if lists.iter().all(Vec::is_empty) {
            return;
        }
        let own_pos = battle.side(attacking).positioning * 100.0;
        let enemy_pos = battle.side(!attacking).positioning * 100.0;
        let day = !self.night_at(world, battle.province);
        let d = battle.distance;
        let index: BTreeMap<ShipRef, usize> =
            ships.iter().enumerate().map(|(i, s)| (s.at, i)).collect();
        let own: Vec<usize> = (0..ships.len())
            .filter(|&i| ships[i].attacking == attacking)
            .collect();
        let enemy_stacks = battle.side(!attacking).base.stacks.clone();
        // The enemy side defends (`+0x4E` is 0) when this side attacks.
        let target_defending = attacking;
        for &k in &own {
            if !ships[k].capable() {
                continue;
            }
            let at = ships[k].at;
            if ships[k].get("distance") - d <= -RANGE_EPSILON {
                battle.targets.remove(&at);
                continue;
            }
            // The current target, unless it went down or left (`0x4FD350`).
            let had = battle.targets.get(&at).copied();
            let mut t = had.flatten().and_then(|r| index.get(&r).copied());
            if had.is_some() {
                if own_pos < 20.0 && rand(rng, 20) as f32 > own_pos {
                    t = None;
                }
                if let Some(ti) = t {
                    if ships[ti].owner == ships[k].owner {
                        // Last hour's mistake: dropped by day, at night
                        // kept seven times in ten.
                        if day || rand(rng, 100) < 30 {
                            t = None;
                        }
                    } else if !enemy_stacks.contains(&ships[ti].at.unit) {
                        t = None;
                    }
                }
                if let Some(ti) = t {
                    if ships[ti].category() == Category::Screen
                        && !lists[Category::Capital as usize].is_empty()
                        && own_pos > enemy_pos
                        && (rand(rng, 1000) as f32) < own_pos
                    {
                        t = None;
                    }
                }
            }
            if t.is_none() {
                if rand(rng, 100) as f32 <= own_pos {
                    t = self.aim(p, battle, ships, k, &lists, own_pos, enemy_pos, rng);
                } else {
                    let threshold = if day { 1 } else { 3 };
                    if rand(rng, 100) < threshold {
                        // One of its own side's ships by mistake.
                        let i = rand(rng, own.len() as u32) as usize;
                        t = own.iter().copied().filter(|&o| o != k).nth(i);
                    }
                }
            }
            let Some(ti) = t else {
                battle.targets.remove(&at);
                continue;
            };
            battle.targets.insert(at, Some(ships[ti].at));
            self.shoot(world, battle, ships, k, ti, target_defending, rng);
        }
    }

    /// A deliberate choice of target (`0x4C6D30`, §2.6): screens or
    /// capital ships by a roll against the enemy's positioning (always
    /// capital ships for a carrier with its air group), whichever list has
    /// ships, submarines for light cruisers and destroyers; then up to 100
    /// draws from the list for one the ship may fire at — a submarine that
    /// has not fired must be spotted (`5 · subdetection` in 100), and only
    /// a ship with `subattack` of at least 1 fires at submarines.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn aim(
        &self,
        p: &crate::Params,
        battle: &NavalBattle,
        ships: &[Ship],
        k: usize,
        lists: &[Vec<usize>; 3],
        own_pos: f32,
        enemy_pos: f32,
        rng: &mut Rng,
    ) -> Option<usize> {
        let shooter = &ships[k];
        let mut c = Category::Screen;
        if shooter.cag {
            c = Category::Capital;
        } else {
            let n = if p.naval_targeting == -1 {
                (enemy_pos + own_pos).trunc() as i64
            } else {
                i64::from(p.naval_targeting)
            };
            let r = if n > 0 {
                rand(rng, n as u32)
            } else {
                rng.rand15();
                0
            };
            if r as f32 > enemy_pos {
                c = Category::Capital;
            }
        }
        let count = |c: Category| lists[c as usize].len();
        if count(Category::Screen) == 0 {
            if count(Category::Capital) > 0 {
                c = Category::Capital;
            } else if count(Category::Sub) > 0 {
                c = Category::Sub;
            }
        }
        if count(Category::Capital) == 0 {
            if count(Category::Screen) > 0 {
                c = Category::Screen;
            } else if count(Category::Sub) > 0 {
                c = Category::Sub;
            }
        }
        if shooter.category() == Category::Screen && count(Category::Sub) > 0 {
            c = Category::Sub;
        }
        let list = &lists[c as usize];
        if list.is_empty() {
            return None;
        }
        for _ in 0..AIM_TRIES {
            let t = list[rand(rng, list.len() as u32) as usize];
            if c == Category::Sub && !battle.targets.contains_key(&ships[t].at) {
                let chance = (shooter.get("subdetectioncapability") * 5.0).trunc() as i64;
                if i64::from(rand(rng, 100)) >= chance {
                    continue;
                }
            }
            if ships[t].is_sub() && shooter.get("subattack") < 1.0 {
                continue;
            }
            return Some(t);
        }
        None
    }

    /// Ship `k` fires a burst at ship `t` (`0x501D90`, §2.7): `sea attack`
    /// (`sub attack` at a submarine) times its attack multiplier in shots,
    /// each of which `t` may evade ([`NavalWarfare::hit`]); a hit takes
    /// `3 + rand() % 7` ORG and `1 + rand() % 3` STR (submarines six times
    /// the ORG), a critical one ten times the STR. No factor for the
    /// shooter's own strength. The burst stops once `t` has nothing left.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shoot(
        &self,
        world: &World,
        battle: &mut NavalBattle,
        ships: &mut [Ship],
        k: usize,
        t: usize,
        _target_defending: bool,
        rng: &mut Rng,
    ) {
        let p = &world.params;
        let (base, cag, a1, country) = {
            let s = &ships[k];
            let base = if ships[t].is_sub() {
                s.get("subattack")
            } else {
                s.get("seaattack")
            };
            (base, s.cag, s.attack_mult, s.country.clone())
        };
        let shots = stochastic(base * a1, rng);
        let target = &mut ships[t];
        let str_before = target.acc_str;
        for _ in 0..shots {
            if target.remaining_str() <= 0.0 && target.remaining_org() <= 0.0 {
                break;
            }
            let defence = if cag {
                target.get("airdefence")
            } else {
                target.get("seadefence")
            } * target.defence_mult;
            if !Self::hit(p, target, defence, rng) {
                continue;
            }
            // The misc reader stores both ranges as `ftol(value) + 1`
            // (`inc eax` at `0x78A535` / `0x78A552` into `0x877240` /
            // `0x877248`): vanilla 3..=9 ORG and 1..=3 STR.
            let mut org = p.naval_org_min + rand(rng, p.naval_org_range + 1) as f32;
            let mut str = p.naval_str_min + rand(rng, p.naval_str_range + 1) as f32;
            if target.is_sub() {
                org *= p.sub_org_damage;
                str *= p.sub_str_damage;
            }
            if (rand(rng, 100) as f32) < p.naval_critical_chance {
                str *= p.naval_critical_str;
            }
            let rem = target.remaining_str();
            if rem <= 0.0 {
                continue;
            }
            str *= p.naval_str_damage;
            org *= p.naval_org_damage;
            if rem - str < crate::params::DESTROYED_BELOW {
                str = rem;
                org = target.remaining_org();
            }
            target.acc_str += str;
            target.acc_org += org;
        }
        let dealt = target.acc_str - str_before;
        if dealt > 0.0 {
            *battle
                .damage
                .entry(target.at)
                .or_default()
                .entry(country)
                .or_insert(0.0) += dealt;
        }
    }

    /// Whether a shot hits (`0x4FC960`, §2.7): the target's defence makes
    /// `trunc(d)` (plus one by its fraction) defences this hour; while it
    /// has unused ones it evades with `combat[75]` (80 %), afterwards with
    /// `combat[79]` (60 %), at most 99 %.
    pub(crate) fn hit(p: &crate::Params, target: &mut Ship, defence: f32, rng: &mut Rng) -> bool {
        let n = stochastic(defence, rng);
        let evade = if i64::from(n) - i64::from(target.defences_used) > 0 {
            target.defences_used += 1;
            p.naval_evade_with_defences
        } else {
            p.naval_evade_without_defences
        };
        rand(rng, 100) >= evade.min(99.0) as u32
    }
}
