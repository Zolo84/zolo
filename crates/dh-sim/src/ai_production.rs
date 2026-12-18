//! The AI's economy agent and production planner
//! (`docs/spec/ai-production.md` §2–§3, `re/ai-production` §2–§3;
//! economy.md §7.4).
//!
//! Each country the AI plays has an economy agent. It runs a day after it
//! is made and then every `rand() % 2 + 1` days (the cadence lives in
//! [`crate::Deployment`], which already ran its deployment), and when a
//! production series of the country finishes (`0x478A95`). A run
//! ([`World::run_economy_agent`], `0x67A010`):
//! 1. sets the IC sliders (`0x676D10`, [`World::ai_slider_step`]): consumer
//!    goods, supplies, reinforcement and upgrading as needed (the last two
//!    at most the AI file's `reinforcement` / `upgrading`), production `P`
//!    the rest; and the agent's flags ([`AgentState`]);
//! 2. plans production with `P` (`0x679600`, [`World::plan_production`]):
//!    deploys the pool's ships, aircraft and brigades (`0x6791D0`), orders
//!    convoys and buildings within a budget of `IC · (P + 0.05) ·
//!    max_factor` ([`World::plan_buildings`], `0x677840`), then — once the
//!    warm-up of `trade[2]` days after the start is over — orders
//!    divisions until the queue asks for `IC · P` a day: the class (land,
//!    air, naval) furthest below its share of the AI file's `military`
//!    percentages, the type in it furthest below its target (types it may
//!    not build hand their share on along their `transmute` chain), the
//!    brigades drawn by `rand() % 100` against the brigade percentages, the
//!    newest model, as many as fit in `max_batch_*` days;
//! 3. cuts production to what the queue asks for (`0x44AB10`), the rest
//!    going to supplies ([`World::ai_slider_tail`]).
//!
//! The orders are synchronous (`0x13B` → `0x477EF0` in the same call), so
//! the cut sees them. `rand()` is drawn in the game's order: the agent's
//! own rescheduling, the deployment's roles, one `rand() % candidates` per
//! building order, one `rand() % 100` per brigade slot of each division and,
//! when desperate, one more per division for the next type.
//!
//! Not modelled (🔎 / ❓ in the notes): the military strength limit
//! (`ai[9]`, `ai[10]`: the strength fields `C+0x11836..0x1183E` are not
//! known; vanilla turns it off); the separate orders of naval brigades
//! (`0x4A5A00 > 5`, the stack type of fleets is not traced: assumed never);
//! convoys, whose need comes from convoy routes the engine does not model
//! (`C+0x3902`; [`World::plan_convoys`] holds the rule); the province check
//! `0x4E92B0` (never skips); the manpower the reinforcements need
//! (`C+0x39F8`, read only with `ai[6]` ≠ 0, as 0); generated names of
//! single divisions; the upgrade need (0). Estimated: the troops' daily
//! supply need (`C+0x3C0A`: the supply load of the country's divisions,
//! [`World::troop_supply_need`]); the desired and critical supply
//! stockpiles (30 and 15 days of it, at least 250 and 100); the daily
//! surplus of energy, metal and rare materials (the provinces' output less
//! what all the IC uses; trade is not modelled); the share of the home IC
//! the enemy holds (`0x4684D0`, [`World::occupied_share`]); the "home
//! front" (an enemy next to the capital's region); a division count that
//! includes the undeployed pool; the order of the country's provinces
//! (`C+0xE8A4`, taken by ID); the date of the queue's head (its current
//! unit's remaining days at full funding).

use crate::deploy::DeployMap;
use crate::movement::MoveContext;
use crate::production::{building_limit, QueueItem};
use crate::{Country, Rng, World};
use dh_data::ai::{
    brigade_name, division_index, division_name, BuildingAi, MilitaryAi, TYPE_SLOTS,
};
use dh_data::production::{Build, IC_BUILDING, TRANSPORTS};
use dh_data::unitdb::DIVISION_TYPES;
use dh_data::{Branch, Brigade, UnitDb};

/// "No type" (`0x8C`).
pub const NO_TYPE: usize = TYPE_SLOTS;
/// Real types the planner names.
const INFANTRY: usize = 0;
const GARRISON: usize = 9;
const MILITIA: usize = 11;
/// Threshold of the class choice (`0x7E408C`) and the floor of the shares.
const EPS: f32 = 1e-4;
const FLOOR: f32 = 1e-6;

/// `fistp`: the FPU's default rounding, half to even.
fn fistp(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// What a country's AI economy agent keeps between runs (agent `G`,
/// constructor `0x676C60`).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentState {
    /// It may start units (`G+0x908`): set at every run once the warm-up
    /// is over, unless the troops' supplies take more than `ai[8]` of the
    /// IC.
    pub units: bool,
    /// "IC mode" (`G+0x909`): the whole production share goes to
    /// buildings, at least a tenth of the IC in factories.
    pub ic_mode: bool,
    /// Divisions of each type it ordered (`G+0x4A8`), which stand for the
    /// divisions it has when `relative_build_scheme = no`.
    pub ordered: Vec<i32>,
}

impl Default for AgentState {
    fn default() -> Self {
        AgentState {
            units: false,
            ic_mode: false,
            ordered: vec![0; TYPE_SLOTS],
        }
    }
}

/// A division class by its real type: below 12 land, 12..=20 (and "no
/// type") air, the rest naval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Land,
    Air,
    Naval,
}

pub fn class_of(real: usize) -> Class {
    match real {
        0..=11 => Class::Land,
        12..=20 => Class::Air,
        r if r >= NO_TYPE => Class::Air,
        _ => Class::Naval,
    }
}

fn class_of_branch(b: Branch) -> Class {
    match b {
        Branch::Land => Class::Land,
        Branch::Air => Class::Air,
        Branch::Naval => Class::Naval,
    }
}

/// The division and brigade types as the planner sees them for one
/// country: real types (`0xDBD162`), `transmute` (`0xDBD392`), what it may
/// build (`C+0x4AD0`, `C+0x4B5C`), brigade slots (`0xD7C7F0`).
#[derive(Debug, Clone)]
pub struct TypeTable {
    pub names: Vec<String>,
    pub real: Vec<usize>,
    pub transmute: Vec<usize>,
    pub available: Vec<bool>,
    pub max_brigades: Vec<usize>,
    /// The type standing for each real type (`0xDBD5C2`), by real type.
    rep: Vec<usize>,
    pub brigade_names: Vec<String>,
    pub brigade_available: Vec<bool>,
    /// Brigade class (`0xDBF95A[b]+0x18`), and each division type's allowed
    /// brigades (`0xD77B60`).
    brigade_class: Vec<Option<Class>>,
    allowed: Vec<Vec<bool>>,
}

impl TypeTable {
    pub fn new(units: &UnitDb, c: &Country) -> Self {
        let names: Vec<String> = (0..TYPE_SLOTS).map(|t| division_name(t).unwrap()).collect();
        let brigade_names: Vec<String> =
            (0..TYPE_SLOTS).map(|b| brigade_name(b).unwrap()).collect();
        let real = names
            .iter()
            .enumerate()
            .map(|(t, n)| match units.division_types.get(n) {
                Some(d) if d.real < DIVISION_TYPES.len() => d.real,
                Some(_) => NO_TYPE,
                None if t < DIVISION_TYPES.len() => t,
                None => NO_TYPE,
            })
            .collect();
        let transmute = names
            .iter()
            .map(|n| {
                units
                    .division_types
                    .get(n)
                    .and_then(|d| d.transmute.as_deref())
                    .and_then(division_index)
                    .unwrap_or(NO_TYPE)
            })
            .collect();
        let available = names
            .iter()
            .map(|n| match c.unit_types.get(n) {
                Some(&on) => on,
                None => units.division_types.get(n).is_some_and(|d| d.production),
            })
            .collect();
        let max_brigades = names
            .iter()
            .map(|n| units.divisions.get(n).map_or(0, |d| d.max_brigades.min(5)))
            .collect();
        let rep = (0..=TYPE_SLOTS)
            .map(|r| {
                if units.representative.is_empty() {
                    if r < DIVISION_TYPES.len() {
                        r
                    } else {
                        NO_TYPE
                    }
                } else {
                    units
                        .representative
                        .get(&r)
                        .and_then(|n| division_index(n))
                        .unwrap_or(NO_TYPE)
                }
            })
            .collect();
        let brigade_available = brigade_names
            .iter()
            .map(|n| c.unit_types.get(n) == Some(&true))
            .collect();
        let brigade_class = brigade_names
            .iter()
            .map(|n| units.brigades.get(n).map(|b| class_of_branch(b.branch)))
            .collect();
        let allowed = names
            .iter()
            .map(|n| {
                let list = units.divisions.get(n).map(|d| &d.allowed_brigades);
                brigade_names
                    .iter()
                    .map(|b| list.is_some_and(|l| l.iter().any(|x| x == b)))
                    .collect()
            })
            .collect();
        TypeTable {
            names,
            real,
            transmute,
            available,
            max_brigades,
            rep,
            brigade_names,
            brigade_available,
            brigade_class,
            allowed,
        }
    }

    /// The type standing for real type `r` (`rep[r]`); "no type" past the
    /// table.
    pub fn rep(&self, r: usize) -> usize {
        self.rep.get(r).copied().unwrap_or(NO_TYPE)
    }

    pub fn class(&self, t: usize) -> Class {
        class_of(self.real.get(t).copied().unwrap_or(NO_TYPE))
    }

    fn may_build(&self, t: usize) -> bool {
        self.available.get(t).copied().unwrap_or(false)
    }

    /// Whether brigade `b` may join division type `t` (`0x4A41F0`): same
    /// class and allowed by the type.
    pub fn compatible(&self, b: usize, t: usize) -> bool {
        t < TYPE_SLOTS && self.brigade_class[b] == Some(self.class(t)) && self.allowed[t][b]
    }
}

/// What the class and type choice (`0x677210`) reads besides the counts.
#[derive(Debug, Clone)]
pub struct Choice<'a> {
    pub types: &'a TypeTable,
    pub military: &'a MilitaryAi,
    /// `construction.max_factor`.
    pub max_factor: f32,
    /// The country has naval bases (`C+0x117E8 > 0`) and air bases
    /// (`C+0x117EC > 0`).
    pub ports: bool,
    pub air_bases: bool,
    /// Share of the home IC the enemy holds (`0x4684D0`).
    pub occupied: f32,
}

/// The planner's counters for one run (`0x677160`).
#[derive(Debug, Clone, PartialEq)]
pub struct Counts {
    /// Divisions of each type (`G+0x48`), and their sum (`G+0x44`).
    pub cnt: Vec<i32>,
    pub total: i32,
    /// Target of each type (`G+0x278`).
    pub want: Vec<f32>,
}

impl Counts {
    /// `0x677160`: with `relative_build_scheme` the divisions it has and
    /// builds (the agent's own tally reset), else that tally.
    pub fn new(relative: bool, have: &[i32], ordered: &mut [i32]) -> Self {
        let mut cnt = vec![0; TYPE_SLOTS];
        let mut total = 0;
        for t in 0..TYPE_SLOTS {
            if relative {
                ordered[t] = 0;
                cnt[t] = have[t];
            } else {
                cnt[t] = ordered[t];
            }
            total += cnt[t];
        }
        Counts {
            cnt,
            total,
            want: vec![0.0; TYPE_SLOTS],
        }
    }
}

impl Choice<'_> {
    /// The class to build in: the one whose share of the divisions is
    /// furthest below its share of the percentages (`0x677210`, first
    /// part).
    pub fn class(&self, k: &Counts) -> Class {
        let t = self.types;
        let m = self.military;
        let (mut land_t, mut air_t) = (0.0f32, 0.0f32);
        let (mut land_n, mut air_n) = (0i64, 0i64);
        for (x, &n) in k.cnt.iter().enumerate().take(TYPE_SLOTS) {
            match t.class(x) {
                Class::Land => {
                    land_t += m.division(x);
                    land_n += i64::from(n);
                }
                Class::Air => {
                    air_t += m.division(x);
                    air_n += i64::from(n);
                }
                Class::Naval => {}
            }
        }
        let mut land_f = (f64::from(land_t) * 0.01) as f32;
        let mut air_f = (f64::from(air_t) * 0.01) as f32;
        let mut nav_f = 1.0 - air_f - land_f;
        if !self.ports {
            if self.air_bases {
                land_f += 0.75 * nav_f;
                air_f += 0.25 * nav_f;
            } else {
                land_f += nav_f;
            }
            nav_f = FLOOR;
        }
        if !self.air_bases {
            if self.ports {
                land_f += 0.75 * air_f;
                nav_f += 0.25 * air_f;
            } else {
                land_f += air_f;
            }
            air_f = FLOOR;
        }
        let total = i64::from(k.total);
        let nav_n = total - land_n - air_n;
        let n = total.max(1) as f32;
        let share = |x: i64| (x as f32 / n).max(FLOOR);
        let (rl, ra, rn) = (
            share(land_n) / land_f,
            share(air_n) / air_f,
            share(nav_n) / nav_f,
        );
        let class = if !self.air_bases {
            if !self.ports || nav_f <= EPS || rn >= rl {
                Class::Land
            } else {
                Class::Naval
            }
        } else if !self.ports {
            if air_f <= EPS || ra >= rl {
                Class::Land
            } else {
                Class::Air
            }
        } else if rl <= ra && rn >= rl {
            Class::Land
        } else if air_f > EPS && rn >= ra && ra <= rl {
            Class::Air
        } else if nav_f > EPS && rn <= ra && rn <= rl {
            Class::Naval
        } else {
            Class::Land
        };
        if self.occupied > 0.1 {
            Class::Land
        } else {
            class
        }
    }

    /// Whether the country may build type `t` here: allowed, and a naval
    /// type only with naval bases, an air type only with air bases.
    fn buildable(&self, t: usize) -> bool {
        let x = self.types;
        t < TYPE_SLOTS
            && x.may_build(t)
            && !(x.class(t) == Class::Naval && !self.ports)
            && !(x.class(t) == Class::Air && !self.air_bases)
    }

    /// The division type to build next (`0x677210`), or [`NO_TYPE`]:
    /// targets from the percentages (each type's share goes down its
    /// `transmute` chain to a type it may build, militia last), then the
    /// type of the chosen class furthest below its target (the later on a
    /// tie).
    pub fn choose(&self, k: &mut Counts, ordered: &mut [i32]) -> usize {
        let x = self.types;
        let m = self.military;
        let relative = m.relative_build_scheme;
        let class = self.class(k);
        if relative {
            k.want.fill(0.0);
        }
        let militia = x.rep(MILITIA);
        let militia_ok = x.may_build(militia);
        'types: for t in 0..TYPE_SLOTS {
            let mut tt = t;
            let mut steps = 0;
            while !self.buildable(tt) {
                tt = if tt < TYPE_SLOTS {
                    x.transmute[tt]
                } else {
                    militia
                };
                steps += 1;
                // A loop of types none of which may be built (not in the
                // game, which would hang) ends here too.
                if (!militia_ok && tt == militia) || steps > 2 * TYPE_SLOTS + 2 {
                    continue 'types;
                }
            }
            if tt >= TYPE_SLOTS {
                continue;
            }
            let r = m.division(t);
            k.want[tt] = if relative {
                (f64::from(k.want[tt]) + f64::from(r) * 0.01 * f64::from(k.total)) as f32
            } else {
                (f64::from(k.want[tt]) + fistp(f64::from(r)) as f64) as f32
            };
        }
        let mut best = -1.0f32;
        let mut choice = NO_TYPE;
        for t in 0..TYPE_SLOTS {
            if x.class(t) != class
                || f64::from(m.division(t)) < 0.01
                || k.cnt[t] as f32 > k.want[t]
                || !x.may_build(t)
            {
                continue;
            }
            let s = if relative {
                k.want[t] - k.cnt[t] as f32
            } else {
                k.want[t] / k.cnt[t].max(1) as f32
            };
            if s >= best {
                best = s;
                choice = t;
            }
        }
        if choice == NO_TYPE && self.max_factor != 1.0 {
            if relative {
                if x.may_build(INFANTRY) && m.division(INFANTRY) > 0.0 {
                    choice = INFANTRY;
                }
            } else {
                ordered.fill(0);
            }
        }
        choice
    }
}

/// The brigades of a new division (`0x67984D..0x6799F6`): for each of its
/// slots `r = rand() % 100`, then the cursor `b` — not reset between slots
/// — walks the brigade types, `r` losing each passed type's percentage
/// (truncated), until a type with a percentage, that the country may
/// build, that fits the division and is not in it yet has `r` below its
/// percentage. A share passed over thus goes to the next type that fits.
pub fn draw_brigades(
    types: &TypeTable,
    military: &MilitaryAi,
    kind: usize,
    rng: &mut Rng,
) -> [Option<usize>; 5] {
    let mut slots = [None; 5];
    let mut b = 0;
    let n = types.max_brigades.get(kind).copied().unwrap_or(0);
    for s in 0..n {
        let mut r = (rng.rand15() % 100) as i64;
        while b < TYPE_SLOTS {
            let ratio = military.brigade(b);
            if ratio > 0.0
                && types.brigade_available[b]
                && types.compatible(b, kind)
                && (r as f32) < ratio
                && !slots[..s].contains(&Some(b))
            {
                slots[s] = Some(b);
                break;
            }
            r = (r as f64 - f64::from(ratio)).trunc() as i64;
            b += 1;
        }
    }
    slots
}

/// What the slider step (`0x676D10`) leaves for after the planner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SliderStep {
    /// The production share `P` the planner fills.
    pub production: f32,
    /// The supplies stockpile and its desired level.
    pub stock: f64,
    pub desired: f64,
    /// The reinforcement need as a share of the IC.
    pub reinforcement_need: f32,
}

impl World {
    /// The divisions of each type `tag` has: on the map, in the undeployed
    /// pool, and still to be built in its queue (`C+0x3C22 + C+0x3E52`).
    pub fn division_counts(&self, tag: &str) -> Vec<i32> {
        let mut cnt = vec![0; TYPE_SLOTS];
        let mut add = |kind: &str, n: i32| {
            if let Some(t) = division_index(kind) {
                cnt[t] += n;
            }
        };
        for u in self.units_of(tag) {
            for d in &u.unit.divisions {
                add(&d.kind, 1);
            }
        }
        let Some(c) = self.countries.get(tag) else {
            return cnt;
        };
        for u in &c.undeployed {
            if let crate::Undeployed::Division(d) = u {
                add(&d.kind, 1);
            }
        }
        for i in &c.production {
            if let Build::Division { kind, .. } = &i.build {
                add(kind, (i.size - i.done).max(0));
            }
        }
        cnt
    }

    /// Provinces `tag` controls, by ID (`C+0xE8A4`, 🔎 order).
    fn controlled_by(&self, tag: &str) -> Vec<u32> {
        self.controller
            .iter()
            .filter(|(_, c)| c.as_str() == tag)
            .map(|(&p, _)| p)
            .collect()
    }

    /// The share of the home IC of `tag` held by countries at war with it,
    /// plus 0.1 without its capital (`0x4684D0`, 🔎); 0 at peace.
    pub fn occupied_share(&self, ctx: &MoveContext, tag: &str) -> f32 {
        let Some(c) = self.countries.get(tag) else {
            return 0.0;
        };
        if !self.diplomacy.in_war(tag) {
            return 0.0;
        }
        let (mut all, mut lost) = (0.0f32, 0.0f32);
        for &p in &c.national {
            let ic = self.province_ic_size(ctx, p);
            all += ic;
            if self.controller.get(&p).is_some_and(|k| self.at_war(tag, k)) {
                lost += ic;
            }
        }
        let mut x = if all > 0.0 { lost / all } else { 0.0 };
        if c.capital
            .is_some_and(|p| self.controller.get(&p).map(String::as_str) != Some(tag))
        {
            x += 0.1;
        }
        x
    }

    /// The "home front" (🔎): at war with the controller of a land province
    /// next to the capital's region.
    fn home_front(&self, ctx: &MoveContext, tag: &str) -> bool {
        let Some(region) = self.capital_region(ctx, tag) else {
            return false;
        };
        region.provinces.iter().any(|&p| {
            ctx.regular_neighbours(p).any(|l| {
                ctx.province(l.to).is_some_and(|i| !i.is_water())
                    && self
                        .controller
                        .get(&l.to)
                        .is_some_and(|k| self.at_war(tag, k))
            })
        })
    }

    /// The supplies the troops of `tag` need a day (`C+0x3C0A`, estimated):
    /// the supply load of its divisions on the map ([`World::transport`]'s,
    /// without the load factors) and what its undeployed pool and the
    /// divisions being built draw.
    pub fn troop_supply_need(&self, ctx: &MoveContext, tag: &str) -> f32 {
        let mut need = 0.0f32;
        for (i, u) in self.units.iter().enumerate() {
            if u.owner != tag || u.unit.location.is_none() {
                continue;
            }
            for d in &u.unit.divisions {
                need += self.load_need(ctx, i, d).1;
            }
        }
        need + self
            .production_supply_draws(&ctx.units, tag)
            .iter()
            .sum::<f32>()
    }

    /// Daily surplus of energy, metal and rare materials of `tag` (`0x49B360
    /// − 0x49B3E0`, estimated): what the provinces of the capital's allied
    /// area and the `free` resources bring, less what all its IC uses (2,
    /// 1 and 0.5 a point).
    pub fn resource_surplus(&self, ctx: &MoveContext, tag: &str) -> [f32; 3] {
        let Some(c) = self.countries.get(tag) else {
            return [0.0; 3];
        };
        let area = self.capital_area(ctx, tag, true);
        let mut got = [c.free.energy, c.free.metal, c.free.rare_materials];
        for (&p, k) in &self.controller {
            if k != tag || area.as_ref().is_some_and(|a| !a.contains(&p)) {
                continue;
            }
            let o = self.resource_output(ctx, tag, p, 0.0);
            got[0] += o.energy;
            got[1] += o.metal;
            got[2] += o.rare_materials;
        }
        let ic = c.ic as f64;
        [
            (got[0] - 2.0 * ic) as f32,
            (got[1] - ic) as f32,
            (got[2] - 0.5 * ic) as f32,
        ]
    }

    /// The slider step of the agent (`0x676D10`, economy.md §7.4, up to
    /// the planner): consumer goods their need (more with dissent),
    /// supplies the troops' need (more below the desired stockpile, none
    /// above `ai[3]` days of all the IC on supplies), reinforcement and
    /// upgrading their need up to the AI file's `reinforcement` /
    /// `upgrading`, production the rest; and the agent's flags. Returns
    /// what the planner and [`World::ai_slider_tail`] need.
    pub fn ai_slider_step(
        &mut self,
        ctx: &MoveContext,
        tag: &str,
        dissent_difficulty: f32,
    ) -> SliderStep {
        let Some(c) = self.countries.get(tag) else {
            return SliderStep::default();
        };
        let p = &self.params;
        let war = self.diplomacy.in_war(tag);
        let ic = (c.ic as f32).max(1.0);
        let cg_need = self.consumer_goods_need(tag, dissent_difficulty);
        let mut cg = cg_need;
        let troops = self.troop_supply_need(ctx, tag);
        let d = (f64::from(troops) - c.free.supplies) as f32;
        let p1 = (f64::from(c.supply_modifier)
            * f64::from(c.ministers.supplies)
            * f64::from(p.ic_to_supplies)
            * f64::from(ic)) as f32;
        let s = c.stock.supplies;
        let desired = f64::from(p.desired_supply_days * troops).max(250.0);
        let critical = f64::from(p.critical_supply_days * troops).max(100.0);
        let mut sup = if f64::from(p.ai_supply_max_days * p1) < s {
            0.0
        } else if s < desired {
            let f = p.ai_supply_overproduce
                * if war {
                    p.ai_supply_overproduce_war
                } else {
                    1.0
                };
            let v = if s > critical {
                f64::from(f) * (1.0 - 0.5 * s / desired)
            } else {
                f64::from(f) * (2.0 - s / desired)
            };
            let x = (1.0 + v) * f64::from(d);
            if x > 0.0 {
                (x / f64::from(p1)) as f32
            } else {
                1.0 / p1
            }
        } else {
            d / p1
        };
        // A larger `free` supply than the need would make it negative.
        sup = sup.max(0.0);
        let dissent = c.dissent;
        if dissent > 1.0 {
            cg = if war {
                cg + (0.01 * dissent).max(0.1)
            } else {
                2.0 * cg
            };
        }
        if cg + sup > 1.0 {
            cg = cg.min(1.0);
            sup = sup.min(1.0);
            if (war && dissent < 35.0) || s < critical {
                cg = cg_need.max(1.0 - sup);
            }
            sup = 1.0 - cg;
        }
        let mut rest = 1.0 - cg - sup;
        let need_r = self.reinforcement_need(ctx, tag) / ic;
        let reinforcement = need_r.min(c.ai.reinforcement).min(rest).max(0.0);
        rest -= reinforcement;
        // The upgrade need is not modelled.
        let upgrade = 0.0f32.min(c.ai.upgrading).min(rest).max(0.0);
        rest -= upgrade;
        let mut production = rest.max(0.0);
        let sum = cg + sup + reinforcement + upgrade + production;
        if sum > 0.0 && cg / sum < cg_need {
            cg = sum * cg_need;
        }
        if sum < 1.0 {
            production = 1.0 - (cg + sup + reinforcement + upgrade);
        }
        // The agent's flags (warm-up: `[0xDC1500]`).
        let warm = self.hour / 24 >= u64::try_from(p.trade_start_delay).unwrap_or(0);
        let (share, ic_end) = (p.ai_supply_ic_share, c.ai.construction.ic_end_year);
        let year = self.date.year;
        let c = self.countries.get_mut(tag).unwrap();
        c.sliders = crate::IcSliders {
            consumer: cg,
            production,
            supplies: sup,
            reinforcement,
            upgrade,
        };
        if warm {
            let a = &mut c.ai_agent;
            a.units = true;
            a.ic_mode = false;
            if share != 1.0 && troops / p1 > share {
                a.units = false;
                if year <= ic_end {
                    a.ic_mode = true;
                }
            }
        }
        SliderStep {
            production,
            stock: s,
            desired,
            reinforcement_need: need_r,
        }
    }

    /// The step after the planner (`0x67A010`, economy.md §7.4): production
    /// down to what the queue asks for (`0x44AB10`: items not done nor
    /// waiting for manpower); with dissent above 0.5 consumer goods get the
    /// rest, else (at or above the desired stockpile, at war with 5
    /// manpower, reinforcement up to its full need — the game compares the
    /// upgrade share with it) supplies.
    pub fn ai_slider_tail(&mut self, tag: &str, step: SliderStep) {
        let need = self.production_need(tag);
        let war = self.diplomacy.in_war(tag);
        let Some(c) = self.countries.get_mut(tag) else {
            return;
        };
        let ic = (c.ic as f32).max(1.0);
        let s = &mut c.sliders;
        s.production = step.production.min(need / ic).max(0.0);
        if c.dissent > 0.5 {
            s.consumer = (1.0 - (s.supplies + s.reinforcement + s.upgrade + s.production)).max(0.0);
        } else {
            if step.stock >= step.desired
                && war
                && c.stock.manpower >= 5.0
                && s.upgrade < step.reinforcement_need
            {
                let room = 1.0 - s.consumer - s.production - s.upgrade;
                s.reinforcement = step.reinforcement_need.min(room).max(s.reinforcement);
            }
            s.supplies = (1.0 - (s.consumer + s.reinforcement + s.upgrade + s.production)).max(0.0);
        }
    }

    /// A run of the AI economy agent of `tag` (`0x67A010`): the sliders,
    /// the planner and the cut ([`crate::ai_production`]). With the
    /// scenario's `production` rule off only the deployment runs.
    pub fn run_economy_agent(
        &mut self,
        map: &DeployMap,
        tag: &str,
        rng: &mut Rng,
        dissent_difficulty: f32,
    ) {
        if !self.rules.production {
            self.deploy_naval_air(map, tag, rng);
            return;
        }
        let step = self.ai_slider_step(&map.ctx, tag, dissent_difficulty);
        self.plan_production(map, tag, rng, step.production);
        self.ai_slider_tail(tag, step);
    }

    /// The production planner (`0x679600`) for `tag` with production
    /// share `p`.
    pub fn plan_production(&mut self, map: &DeployMap, tag: &str, rng: &mut Rng, p: f32) {
        self.deploy_naval_air(map, tag, rng);
        let ctx = map.ctx.clone();
        self.plan_buildings(&ctx, tag, rng, p);
        self.plan_divisions(&ctx, tag, rng, p);
    }

    /// The division part of the planner (`0x679600` after `0x677840`).
    pub fn plan_divisions(&mut self, ctx: &MoveContext, tag: &str, rng: &mut Rng, p: f32) {
        let Some(c) = self.countries.get(tag) else {
            return;
        };
        if !c.ai_agent.units {
            return;
        }
        // The military strength limit (`ai[9]`, `ai[10]`) is not modelled.
        let units = &ctx.units;
        let types = TypeTable::new(units, c);
        let military = c.ai.military.clone();
        let (max_factor, desperation) = (c.ai.construction.max_factor, c.ai.desperation);
        let mut ordered = c.ai_agent.ordered.clone();
        ordered.resize(TYPE_SLOTS, 0);
        let mut queue_ic = c
            .production
            .iter()
            .filter(|i| !i.series_done())
            .fold(0.0f32, |s, i| (f64::from(s) + f64::from(i.ic)) as f32);
        let avail = (f64::from(c.ic as f32) * f64::from(p)) as f32;
        let have = self.division_counts(tag);
        let mut k = Counts::new(military.relative_build_scheme, &have, &mut ordered);
        let occupied = self.occupied_share(ctx, tag);
        let (ports, air_bases) = self.base_counts(tag);
        let choice = Choice {
            types: &types,
            military: &military,
            max_factor,
            ports: ports > 0,
            air_bases: air_bases > 0,
            occupied,
        };
        let desperate = occupied > desperation;
        let mut kind = if desperate {
            types.rep(MILITIA)
        } else {
            choice.choose(&mut k, &mut ordered)
        };
        let war = self.diplomacy.in_war(tag);
        // `C+0x39F8 · ai[6]`: the reinforcements' manpower need is not
        // modelled (0).
        let mp_reserve = 0.0f64 * f64::from(self.params.ai_war_reinforce_manpower);
        if kind < TYPE_SLOTS && avail > queue_ic {
            let home_front = war && self.home_front(ctx, tag);
            loop {
                if war && self.countries[tag].stock.manpower < mp_reserve {
                    break;
                }
                let brigades = draw_brigades(&types, &military, kind, rng);
                let at = OrderAt {
                    kind,
                    war,
                    home_front,
                };
                let Some(order) = self.division_order(units, tag, &types, &military, at, &brigades)
                else {
                    break;
                };
                let (n, ic, days) = (order.item.size, order.item.ic, order.days);
                ordered[kind] += n;
                self.add_production(tag, order.item);
                k.total += n;
                k.cnt[kind] += n;
                queue_ic = (f64::from(queue_ic) + f64::from(ic)) as f32;
                // To the front of the queue (`0x679E86` → 0x183 / 999): the
                // raw series days against the days left on the head's unit
                // (the new item is in the queue already).
                if desperate || types.class(kind) == Class::Land {
                    let q = &self.countries[tag].production;
                    if q.first().is_some_and(|h| due_days(h) >= i64::from(days)) {
                        let i = q.len() - 1;
                        self.move_production(tag, i, 999);
                    }
                }
                if self.countries[tag].stock.manpower < f64::from(self.params.ai_min_manpower) {
                    break;
                }
                kind = if desperate {
                    let r = f64::from(rng.rand15() % 100) * 0.01;
                    if r < f64::from(occupied) * 0.5 {
                        types.rep(MILITIA)
                    } else if r < f64::from(occupied) {
                        let infantry = types.rep(INFANTRY);
                        if types.may_build(infantry) {
                            infantry
                        } else {
                            types.rep(MILITIA)
                        }
                    } else {
                        kind
                    }
                } else {
                    choice.choose(&mut k, &mut ordered)
                };
                if kind >= TYPE_SLOTS || avail <= queue_ic {
                    break;
                }
            }
        }
        if let Some(c) = self.countries.get_mut(tag) {
            c.ai_agent.ordered = ordered;
        }
    }

    /// Naval and air bases among the provinces `tag` controls (`C+0x117E8`,
    /// `C+0x117EC`).
    pub fn base_counts(&self, tag: &str) -> (usize, usize) {
        let ps = self.controlled_by(tag);
        let n = |b| {
            ps.iter()
                .filter(|&&p| self.building_level(p, b) > 0.0)
                .count()
        };
        (n(crate::deploy::NAVAL_BASE), n(crate::deploy::AIR_BASE))
    }

    /// The order of one series of type `kind` (`0x679A11..0x679D6A`):
    /// the newest model, the series size (99, one for air and naval units
    /// below `ai[5]` IC, `ai[4]` for garrisons and militia; the most whose
    /// days fit in `max_batch_*` and before the scenario's end less three
    /// months), the manpower of a unit with its first brigade and the IC
    /// of the division alone. `None` when the pool lacks the manpower or
    /// no unit fits.
    fn division_order(
        &self,
        units: &UnitDb,
        tag: &str,
        types: &TypeTable,
        military: &MilitaryAi,
        at: OrderAt,
        brigades: &[Option<usize>; 5],
    ) -> Option<DivisionOrder> {
        let OrderAt {
            kind,
            war,
            home_front,
        } = at;
        let c = self.countries.get(tag)?;
        let name = &types.names[kind];
        let model = c.newest_models.get(name).copied().unwrap_or(-1);
        let brigades: [Option<Brigade>; 5] = brigades.map(|b| {
            b.map(|b| {
                let n = &types.brigade_names[b];
                Brigade {
                    kind: n.clone(),
                    model: Some(c.newest_models.get(n).copied().unwrap_or(-1)),
                }
            })
        });
        let mut cap = 99;
        if c.ic < i64::from(self.params.ai_serial_min_ic) && types.real[kind] >= 12 {
            cap = 1;
        }
        // `rep` indexed by the type, not its real type (as the game does).
        if [GARRISON, MILITIA].contains(&types.rep(kind)) {
            cap = self.params.ai_garrison_series;
        }
        let days_left = self.end_date.map_or(i64::MAX / 4, |e| {
            let d = self.date;
            30 * (12 * i64::from(e.year - d.year) + i64::from(e.month) - i64::from(d.month) - 3)
                + i64::from(e.day)
                - i64::from(d.day)
        });
        let batch = if !war {
            military.max_batch_peace
        } else if home_front {
            military.max_batch_home_front
        } else {
            military.max_batch_war
        };
        let limit = days_left.min(i64::from(batch));
        let rates = self.production_rates(tag, units)?;
        let days = |n: i32| i64::from(rates.division_days(name, model, n));
        let mut n = cap;
        while n >= 1 && days(n) > limit {
            n -= 1;
        }
        if n < 1 {
            n = i32::from(days(1) < days_left);
        }
        let mp = rates.division_manpower(name, model, brigades[0].as_ref()) as f32;
        if c.stock.manpower < f64::from(mp) || n < 1 {
            return None;
        }
        let d = rates.division_days(name, model, n);
        let build = Build::Division {
            kind: name.clone(),
            model,
            brigades,
        };
        let mut item = QueueItem::new("", build, n, &rates);
        item.manpower = mp;
        item.ic = rates.division_ic(name, model) as f32;
        Some(DivisionOrder { item, days: d })
    }

    /// The building and convoy part of the planner (`0x677840`): see
    /// `docs/spec/ai-production.md` §2.4.
    pub fn plan_buildings(&mut self, ctx: &MoveContext, tag: &str, rng: &mut Rng, p: f32) {
        let Some(c) = self.countries.get(tag) else {
            return;
        };
        let k = c.ai.construction.clone();
        let ic = c.ic;
        let budget = if c.ai_agent.ic_mode {
            (ic as f64 * f64::from(p)) as f32
        } else {
            (ic as f64 * (f64::from(p) + 0.05) * f64::from(k.max_factor)) as f32
        };
        let convoy_size = self.production_costs.convoys.map(|x| x.size);
        let mut queued = 0.0f32;
        let mut in_q = [0i32; 11];
        let (mut transports, mut escorts) = (0.0f32, 0.0f32);
        for i in c.production.iter().filter(|i| !i.series_done()) {
            match i.build {
                Build::Building(b) => {
                    queued = (f64::from(queued) + f64::from(i.ic)) as f32;
                    if let Some(x) = in_q.get_mut(b) {
                        *x += i.size - i.done;
                    }
                }
                Build::Convoy(t) => {
                    queued = (f64::from(queued) + f64::from(i.ic)) as f32;
                    let n = convoy_size[t.min(1)] * (i.size - i.done) as f32;
                    if t == TRANSPORTS {
                        transports += n;
                    } else {
                        escorts += n;
                    }
                }
                _ => {}
            }
        }
        let free = budget - queued;
        if free <= 0.0 {
            return;
        }
        let war = self.diplomacy.in_war(tag);
        let steps = (ic / 50).clamp(1, 10) as i32;
        let time = |b: usize| -> i32 {
            let t = self.production_costs.buildings[b].buildtime;
            (360 / t.max(1)).max(1)
        };
        let allowed = c.allowed_buildings;
        let provinces = self.controlled_by(tag);
        let level = |w: &World, p: u32, b: usize| -> f64 {
            if b == IC_BUILDING {
                f64::from(w.province_ic_size(ctx, p))
                    + w.buildings_built.get(&p).map_or(0.0, |l| f64::from(l[b]))
            } else {
                f64::from(w.building_level(p, b))
            }
        };
        let queued_size = |w: &World, p: u32, b: usize| -> f64 {
            w.countries[tag]
                .production
                .iter()
                .filter(|i| i.build == Build::Building(b) && i.location == p)
                .map(|i| f64::from(i.size))
                .sum()
        };
        let mut cands: Vec<(usize, f64, u32)> = Vec::new();

        // The nuclear reactor, then the rocket test site.
        for (b, ai, prov) in [
            (9, &k.nuclear, k.nuclear_province),
            (10, &k.rocket, k.rocket_province),
        ] {
            let ok = ai.mode.allows(war) && allowed[b];
            let have = provinces
                .iter()
                .map(|&p| level(self, p, b))
                .fold(0.0f64, f64::max);
            let cur = have + f64::from(in_q[b]);
            let limit = f64::from(building_limit(b));
            let need = f64::from(ai.max_level).min(limit) - cur;
            if ok && need > 0.0 && in_q[b] < 1 {
                let p = if have > 0.0 {
                    provinces.iter().copied().find(|&p| level(self, p, b) > 0.0)
                } else if prov < 1 {
                    c.capital
                } else {
                    Some(prov as u32)
                };
                let q = f64::from(time(b).min(steps))
                    .min(need)
                    .min((limit - cur).trunc());
                if let Some(p) = p {
                    cands.push((b, q, p));
                }
            }
        }

        // IC factories.
        let rates_ic = self.production_rates(tag, &ctx.units).map(|r| {
            (
                r.building_ic(IC_BUILDING),
                r.manpower(&Build::Building(IC_BUILDING)),
            )
        });
        let (factory_ic, factory_mp) = rates_ic.unwrap_or((5.0, 1.0));
        let surplus = self.resource_surplus(ctx, tag);
        let mut n_ic = (0.5 * surplus[0])
            .trunc()
            .min(surplus[1].trunc())
            .min((2.0 * surplus[2]).trunc()) as i64;
        if c.ai_agent.ic_mode {
            n_ic = (ic / 10).max(1);
        }
        if self.date.year < k.force_ic_until {
            n_ic = ((ic as f64 / factory_ic).trunc() as i64).max(1);
        }
        if self.date.year > k.ic_end_year {
            n_ic = 0;
        }
        n_ic -= i64::from(in_q[IC_BUILDING]);
        if !allowed[IC_BUILDING] {
            n_ic = 0;
        }
        if n_ic > 0 && (!war || k.ic_at_war) {
            let in_queue = |q: u32| {
                c.production
                    .iter()
                    .any(|i| i.build == Build::Building(IC_BUILDING) && i.location == q)
            };
            let base = |q: u32| -> f32 {
                let mut s = -(level(self, q, IC_BUILDING) as f32);
                if k.ic_provinces.contains(&i64::from(q)) {
                    s += 1000.0;
                }
                if in_queue(q) {
                    s -= 1300.0;
                }
                s
            };
            let sites = provinces
                .iter()
                .copied()
                .filter(|&p| ctx.province(p).is_some_and(|i| i.infra >= 0.33));
            let list = factory_sites(sites, base, |q| c.national.contains(&q));
            let step = i64::from(time(IC_BUILDING).min(steps));
            let mut k_left =
                fistp((f64::from(free) / factory_ic).min(c.stock.manpower / f64::from(factory_mp)));
            for &p in &list {
                if n_ic <= 0 || k_left <= 0 {
                    break;
                }
                let room = (100.0 - level(self, p, IC_BUILDING)).trunc() as i64;
                let q = step.min(room).min(n_ic);
                // A full province (100 IC) would give an empty series:
                // left out here.
                if q >= 1 {
                    cands.push((IC_BUILDING, q as f64, p));
                }
                n_ic -= q;
                k_left -= q;
            }
        }

        // Anti-aircraft, land and coastal forts, radar, air and naval bases.
        let mode = |ai: &BuildingAi, b: usize| allowed[b] && ai.mode.allows(war);
        let ok = [
            (4, mode(&k.aa, 4)),
            (3, mode(&k.land_fort, 3)),
            (2, mode(&k.coastal_fort, 2)),
            (8, mode(&k.radar, 8)),
            (6, mode(&k.air_base, 6)),
            (7, mode(&k.naval_base, 7)),
        ];
        for &p in &provinces {
            for &(b, on) in &ok {
                if !on {
                    continue;
                }
                let (ai, wanted) = match b {
                    4 => (&k.aa, k.aa.provinces.contains(&i64::from(p))),
                    3 => (
                        &k.land_fort,
                        k.land_fort.provinces.contains(&i64::from(p))
                            || ctx.regular_neighbours(p).any(|l| {
                                self.controller
                                    .get(&l.to)
                                    .is_some_and(|t| k.fort_borders.contains(t))
                            }),
                    ),
                    2 => {
                        let info = ctx.province(p);
                        let coastal = ctx
                            .adjacency
                            .neighbours(p)
                            .iter()
                            .any(|l| ctx.province(l.to).is_some_and(|i| i.is_water()));
                        let port = info.is_some_and(|i| i.port);
                        let list = &k.coastal_fort.provinces;
                        (
                            &k.coastal_fort,
                            coastal && (list.contains(&i64::from(p)) || (list.is_empty() && port)),
                        )
                    }
                    8 => (&k.radar, k.radar.provinces.contains(&i64::from(p))),
                    6 => (&k.air_base, k.air_base.provinces.contains(&i64::from(p))),
                    _ => (
                        &k.naval_base,
                        k.naval_base.provinces.contains(&i64::from(p)),
                    ),
                };
                if !wanted {
                    continue;
                }
                let cur = (level(self, p, b) + queued_size(self, p, b)).trunc();
                let need = f64::from(ai.max_level).min(f64::from(building_limit(b))) - cur;
                if need > 0.0 {
                    cands.push((b, f64::from(time(b)).min(need), p));
                }
            }
        }

        // Convoys come first: their need (convoy routes) is not modelled.
        self.plan_convoys(tag, budget, &mut queued, (transports, escorts), 0.0, 0);

        // The orders: a random candidate at a time.
        while queued < budget && !cands.is_empty() {
            let i = rng.rand15() as usize % cands.len();
            let (b, q, p) = cands.remove(i);
            let cur = level(self, p, b) + q + queued_size(self, p, b);
            if f64::from(building_limit(b)) < cur {
                continue;
            }
            let Some(rates) = self.production_rates(tag, &ctx.units) else {
                break;
            };
            let mut item = QueueItem::new("", Build::Building(b), q.trunc() as i32, &rates);
            item.location = p;
            let ic = item.ic;
            self.add_production(tag, item);
            queued = (f64::from(queued) + f64::from(ic)) as f32;
        }
    }

    /// Convoy orders (`0x678D2A`) for `tag` needing `need` transports on
    /// its convoy routes (`C+0x3902`) over `routes` routes (`C+0xE86A`),
    /// with `queued_convoys` transports and escorts in its queue: transports
    /// up to `1 + extra_convoys_*` of the need, escorts a quarter of that,
    /// in series of at most `max_batch_*` days, while the budget lasts and
    /// fewer than 50 transports (20 escorts to begin) are queued. Needs a
    /// port in the capital's region (`C+0x117E4`, taken as any port) and
    /// more than one route.
    pub fn plan_convoys(
        &mut self,
        tag: &str,
        budget: f32,
        queued: &mut f32,
        queued_convoys: (f32, f32),
        need: f32,
        routes: usize,
    ) {
        let Some(c) = self.countries.get(tag) else {
            return;
        };
        if routes <= 1 {
            return;
        }
        // Convoy rates read no unit models.
        let units = UnitDb::default();
        let war = self.diplomacy.in_war(tag);
        let m = &c.ai.military;
        let (mut tq, mut eq) = queued_convoys;
        let have = c.stock.transports.trunc() + f64::from(tq);
        let extra = f64::from(if war {
            m.extra_convoys_war
        } else {
            m.extra_convoys_peace
        });
        // On the x87, at double precision here.
        let need_t = (1.0 + extra) * f64::from(need) - have;
        let need_e = 0.25 * need_t;
        let size = self.production_costs.convoys.map(|x| x.size);
        let batch = i64::from(if war {
            m.max_batch_war
        } else {
            m.max_batch_peace
        });
        let mut plan = [
            fistp(need_t / f64::from(size[0])),
            fistp(need_e / f64::from(size[1])),
        ];
        let mut orders = [1i64; 2];
        {
            let Some(rates) = self.production_rates(tag, &units) else {
                return;
            };
            for x in 0..2 {
                let days = i64::from(rates.convoy_days(x, plan[x] as i32));
                if days > batch {
                    let one = i64::from(rates.convoy_days(x, 1));
                    plan[x] = batch / (one + 1);
                    orders[x] = (days / batch).max(1);
                }
            }
        }
        for x in 0..2 {
            let (count, entry) = if x == 0 {
                (&mut tq, 50.0)
            } else {
                (&mut eq, 20.0)
            };
            if plan[x] <= 0 || *count >= entry {
                continue;
            }
            while *queued < budget && orders[x] > 0 && *count < 50.0 {
                let Some(rates) = self.production_rates(tag, &units) else {
                    return;
                };
                let item = QueueItem::new("", Build::Convoy(x), plan[x] as i32, &rates);
                let ic = item.ic;
                self.add_production(tag, item);
                *queued += ic;
                *count += plan[x] as f32;
                orders[x] -= 1;
            }
        }
    }
}

/// The type of a division order and what decides its series' length.
#[derive(Debug, Clone, Copy)]
struct OrderAt {
    kind: usize,
    war: bool,
    home_front: bool,
}

/// The provinces for new factories in the order the planner tries them
/// (`0x677D9E..0x6780E2`): each in turn scores `base(P)` (−IC, +1000 in
/// `IC_provs`, −1300 with a factory queued there) plus 200 if national
/// (🔎 `0x4E8860`) or −500 if not; one scoring 0 or less is left out; the
/// others go in before the first already listed that scores less (an
/// equal one after). The game's flaw (`0x67807A`): comparing with a
/// non-national province already listed, the 500 comes off the newcomer's
/// score, not off the listed one's, and adds up along the list.
pub fn factory_sites(
    provinces: impl IntoIterator<Item = u32>,
    base: impl Fn(u32) -> f32,
    national: impl Fn(u32) -> bool,
) -> Vec<u32> {
    let mut list: Vec<u32> = Vec::new();
    for p in provinces {
        let mut s = base(p) + if national(p) { 200.0 } else { -500.0 };
        if s <= 0.0 {
            continue;
        }
        let mut at = list.len();
        for (i, &q) in list.iter().enumerate() {
            let mut sq = base(q);
            if national(q) {
                sq += 200.0;
            } else {
                s -= 500.0;
            }
            if s > sq {
                at = i;
                break;
            }
        }
        list.insert(at, p);
    }
    list
}

/// A division order the planner makes.
struct DivisionOrder {
    item: QueueItem,
    /// Days of the whole series (`0x466B00(n)`).
    days: i32,
}

/// Days until the current unit of an item is done (its date `E+0x1A`,
/// 🔎): what is left of it at full funding, rounded up.
fn due_days(item: &QueueItem) -> i64 {
    let left = (1.0 - f64::from(item.progress)).max(0.0)
        * f64::from(item.days)
        * (1.0 - f64::from(item.gearing));
    left.ceil() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use dh_data::unitdb::{BrigadeClass, DivisionClass, Model};
    use dh_data::AiFile;

    fn model(cost: f64, time: f64, mp: f64) -> Model {
        Model {
            stats: [
                ("cost".to_owned(), cost),
                ("buildtime".to_owned(), time),
                ("manpower".to_owned(), mp),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// Germany's 1936 types in short: infantry, garrison (one slot, the
    /// land brigades), militia, interceptor, tactical bomber, destroyer,
    /// transport, and brigades artillery, sp_artillery, anti_tank,
    /// tank_destroyer, anti_air, police, engineer, cag.
    fn units() -> UnitDb {
        let mut db = UnitDb::default();
        let land = [
            "artillery",
            "sp_artillery",
            "rocket_artillery",
            "anti_tank",
            "tank_destroyer",
            "light_armor_brigade",
            "heavy_armor",
            "anti_air",
            "police",
            "engineer",
        ];
        for (name, branch, slots, allowed, m) in [
            (
                "infantry",
                Branch::Land,
                1,
                &land[..],
                model(6.0, 100.0, 1.0),
            ),
            (
                "garrison",
                Branch::Land,
                1,
                &[
                    "artillery",
                    "rocket_artillery",
                    "anti_tank",
                    "anti_air",
                    "police",
                    "engineer",
                ][..],
                model(5.0, 60.0, 8.0),
            ),
            ("militia", Branch::Land, 1, &[][..], model(2.0, 50.0, 1.0)),
            (
                "interceptor",
                Branch::Air,
                0,
                &[][..],
                model(11.0, 150.0, 1.0),
            ),
            (
                "tactical_bomber",
                Branch::Air,
                0,
                &[][..],
                model(12.0, 200.0, 1.0),
            ),
            (
                "destroyer",
                Branch::Naval,
                1,
                &["naval_asw"][..],
                model(2.0, 120.0, 0.5),
            ),
            (
                "transport",
                Branch::Naval,
                0,
                &[][..],
                model(1.0, 75.0, 0.5),
            ),
        ] {
            db.divisions.insert(
                name.into(),
                DivisionClass {
                    name: name.into(),
                    branch,
                    models: vec![m],
                    allowed_brigades: allowed.iter().map(|s| s.to_string()).collect(),
                    max_brigades: slots,
                },
            );
        }
        for name in land {
            db.brigades.insert(
                name.into(),
                BrigadeClass {
                    name: name.into(),
                    branch: Branch::Land,
                    models: vec![model(1.0, 100.0, 0.5)],
                },
            );
        }
        for name in ["cag", "naval_asw"] {
            db.brigades.insert(
                name.into(),
                BrigadeClass {
                    name: name.into(),
                    branch: Branch::Naval,
                    models: vec![model(1.0, 100.0, 0.5)],
                },
            );
        }
        for (name, transmute, production) in [
            ("infantry", "garrison", false),
            ("garrison", "militia", false),
            ("militia", "militia", true),
            ("multi_role", "interceptor", false),
            ("interceptor", "infantry", false),
            ("tactical_bomber", "multi_role", false),
            ("cas", "tactical_bomber", false),
            ("motorized", "infantry", false),
            ("destroyer", "submarine", false),
            ("submarine", "transport", false),
            ("transport", "infantry", true),
            ("light_armor", "mechanized", false),
            ("bergsjaeger", "infantry", false),
            ("hq", "garrison", false),
            ("naval_bomber", "tactical_bomber", false),
            ("light_cruiser", "destroyer", false),
        ] {
            db.division_types.insert(
                name.into(),
                dh_data::DivisionType {
                    real: division_index(name).unwrap(),
                    transmute: Some(transmute.into()),
                    production,
                },
            );
        }
        db
    }

    fn country(file: &str) -> Country {
        let mut c = Country::new("GER");
        c.ai = AiFile::from_root(&dh_text::script::parse_str(file).root);
        for t in [
            "infantry",
            "garrison",
            "light_armor",
            "bergsjaeger",
            "hq",
            "interceptor",
            "tactical_bomber",
            "destroyer",
            "artillery",
            "anti_tank",
            "anti_air",
            "police",
            "engineer",
        ] {
            c.unit_types.insert(t.into(), true);
        }
        c
    }

    const GER: &str = "military = { infantry = 40 motorized = 3 light_armor = 5 bergsjaeger = 1
        garrison = 9 hq = 2 interceptor = 5 multi_role = 5 cas = 4 tactical_bomber = 5
        naval_bomber = 1 destroyer = 5 light_cruiser = 3 submarine = 10 transports = 2
        artillery = 20 sp_artillery = 8 anti_tank = 11 tank_destroyer = 5
        light_armor_brigade = 2 heavy_armor = 5 anti_air = 6 police = 3 engineer = 5
        cag = 100 escort = 100 }";

    fn at(cnt: &[(&str, i32)]) -> Vec<i32> {
        let mut v = vec![0; TYPE_SLOTS];
        for (k, n) in cnt {
            v[division_index(k).unwrap()] = *n;
        }
        v
    }

    #[test]
    fn classes_by_real_type() {
        assert_eq!(class_of(0), Class::Land);
        assert_eq!(class_of(11), Class::Land);
        assert_eq!(class_of(12), Class::Air);
        assert_eq!(class_of(20), Class::Air);
        assert_eq!(class_of(21), Class::Naval);
        assert_eq!(class_of(NO_TYPE), Class::Air);
    }

    /// `0x677210` on Germany 1936 (notes §4.3): air first (interceptor:
    /// multi_role's share goes to it; tactical bombers have their 7.1),
    /// then land (garrison, the furthest below).
    #[test]
    fn class_and_type_choice_with_transmute() {
        let units = units();
        let c = country(GER);
        let types = TypeTable::new(&units, &c);
        // Tactical bombers get cas's share too.
        assert_eq!(types.transmute[division_index("cas").unwrap()], 15);
        let choice = Choice {
            types: &types,
            military: &c.ai.military,
            max_factor: 0.02,
            ports: true,
            air_bases: true,
            occupied: 0.0,
        };
        let have = at(&[
            ("infantry", 36),
            ("tactical_bomber", 8),
            ("light_cruiser", 6),
            ("destroyer", 5),
            ("submarine", 4),
            ("light_armor", 3),
            ("interceptor", 3),
            ("heavy_cruiser", 3),
            ("battlecruiser", 2),
            ("hq", 1),
        ]);
        let mut ordered = vec![0; TYPE_SLOTS];
        let mut k = Counts::new(true, &have, &mut ordered);
        assert_eq!(k.total, 71);
        assert_eq!(choice.class(&k), Class::Air);
        let t = choice.choose(&mut k, &mut ordered);
        assert_eq!(t, division_index("interceptor").unwrap());
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(k.want[13], 7.1), "{}", k.want[13]);
        assert!(close(k.want[15], 7.1), "{}", k.want[15]);
        // Two interceptors more, twice: then land, and garrison.
        k.cnt[13] += 2;
        k.total += 2;
        assert_eq!(choice.choose(&mut k, &mut ordered), 13);
        k.cnt[13] += 2;
        k.total += 2;
        assert_eq!(choice.class(&k), Class::Land);
        assert_eq!(choice.choose(&mut k, &mut ordered), GARRISON);
        // Infantry's 40 + motorized's 3 (·0.75), below its 36.
        assert!(close(k.want[0], 32.25), "{}", k.want[0]);
        // Without naval or air bases, land takes their shares.
        let land = Choice {
            ports: false,
            air_bases: false,
            ..choice.clone()
        };
        assert_eq!(land.class(&k), Class::Land);
        // Desperate countries build only land.
        let occupied = Choice {
            occupied: 0.2,
            ..choice.clone()
        };
        let mut k = Counts::new(true, &have, &mut ordered);
        assert_eq!(occupied.class(&k), Class::Land);
        assert_eq!(occupied.choose(&mut k, &mut ordered), GARRISON);
    }

    /// Without `relative_build_scheme` the targets are the rounded
    /// percentages, added again at each choice of a run, and the counts are
    /// what the agent ordered; with nothing to build and `max_factor ≠ 1`
    /// the tally starts over.
    #[test]
    fn absolute_scheme_targets_add_up_within_a_run() {
        let units = units();
        let c =
            country("military = { relative_build_scheme = no infantry = 60.5 interceptor = 39.5 }");
        let types = TypeTable::new(&units, &c);
        let choice = Choice {
            types: &types,
            military: &c.ai.military,
            max_factor: 0.2,
            ports: true,
            air_bases: true,
            occupied: 0.0,
        };
        let choice = Choice {
            ports: false,
            ..choice
        };
        let mut ordered = at(&[("infantry", 10), ("interceptor", 30)]);
        let mut k = Counts::new(false, &at(&[("infantry", 99)]), &mut ordered);
        assert_eq!((k.cnt[0], k.total), (10, 40));
        // Land is behind (0.25 / 0.605 < 0.75 / 0.395); fistp: 60.5 → 60,
        // 39.5 → 40.
        assert_eq!(choice.choose(&mut k, &mut ordered), 0);
        assert_eq!((k.want[0], k.want[13]), (60.0, 40.0));
        choice.choose(&mut k, &mut ordered);
        assert_eq!((k.want[0], k.want[13]), (120.0, 80.0));
        // Everything over its target: nothing, and the tally is reset.
        let mut k = Counts::new(false, &[], &mut ordered);
        k.cnt[0] = 1000;
        k.cnt[13] = 1000;
        k.total = 2000;
        assert_eq!(choice.choose(&mut k, &mut ordered), NO_TYPE);
        assert!(ordered.iter().all(|&x| x == 0));
    }

    /// The cursor quirk (verified, `0x679889`): Germany's garrison takes
    /// artillery [0, 20), anti_tank [20, 39) (with sp_artillery's 8),
    /// anti_air [39, 57) (with tank destroyers', light and heavy armour's
    /// 12), police [57, 60), engineer [60, 65), none from 65.
    #[test]
    fn brigade_draw_intervals() {
        let units = units();
        let c = country(GER);
        let types = TypeTable::new(&units, &c);
        let m = &c.ai.military;
        let garrison = GARRISON;
        // Replay the draw for every r.
        let pick = |r: i64| -> Option<&str> {
            let mut b = 0;
            let mut r = r;
            while b < TYPE_SLOTS {
                let ratio = m.brigade(b);
                if ratio > 0.0
                    && types.brigade_available[b]
                    && types.compatible(b, garrison)
                    && (r as f32) < ratio
                {
                    return Some(types.brigade_names[b].as_str());
                }
                r = (r as f64 - f64::from(ratio)).trunc() as i64;
                b += 1;
            }
            None
        };
        let mut runs: Vec<(Option<&str>, i64, i64)> = Vec::new();
        for r in 0..100 {
            let p = pick(r);
            match runs.last_mut() {
                Some(x) if x.0 == p => x.2 = r + 1,
                _ => runs.push((p, r, r + 1)),
            }
        }
        assert_eq!(
            runs,
            [
                (Some("artillery"), 0, 20),
                (Some("anti_tank"), 20, 39),
                (Some("anti_air"), 39, 57),
                (Some("police"), 57, 60),
                (Some("engineer"), 60, 65),
                (None, 65, 100)
            ]
        );
        // The real draw agrees, one rand() per slot.
        let mut rng = Rng::new(7);
        let mut copy = rng.clone();
        let slots = draw_brigades(&types, m, garrison, &mut rng);
        let r = i64::from(copy.rand15() % 100);
        assert_eq!(slots[0].map(|b| types.brigade_names[b].as_str()), pick(r));
        assert_eq!(rng.next_u64(), copy.next_u64(), "one draw");
        // Interceptors have no slot: no draw.
        let mut rng = Rng::new(7);
        let slots = draw_brigades(&types, m, 13, &mut rng);
        assert_eq!(slots, [None; 5]);
        assert_eq!(rng.next_u64(), Rng::new(7).next_u64());
    }

    /// Cursor kept between slots, a brigade only once: with two slots and
    /// artillery 50 / anti_tank 50, a second slot can only go past
    /// artillery.
    #[test]
    fn brigade_cursor_is_not_reset() {
        let mut units = units();
        units.divisions.get_mut("infantry").unwrap().max_brigades = 2;
        let c = country("military = { infantry = 100 artillery = 50 anti_tank = 50 }");
        let types = TypeTable::new(&units, &c);
        for seed in 0..50 {
            let mut rng = Rng::new(seed);
            let s = draw_brigades(&types, &c.ai.military, 0, &mut rng);
            let names: Vec<&str> = s
                .iter()
                .flatten()
                .map(|&b| types.brigade_names[b].as_str())
                .collect();
            assert!(
                matches!(
                    names.as_slice(),
                    ["artillery", "anti_tank"] | ["anti_tank"] | ["artillery"] | []
                ),
                "{names:?}"
            );
            assert!(!names.is_empty(), "r < 100 always lands");
        }
    }

    /// 1 national with 10 IC scores 190; 2, not national but in
    /// `IC_provs`, 500 and goes first; 3, national, 200 — above 1, but
    /// passing 2 (not national) cost it 500, so it ends up last.
    #[test]
    fn factory_sites_and_the_sorting_flaw() {
        let base = |p: u32| match p {
            1 => -10.0,
            2 => 1000.0,
            _ => 0.0,
        };
        let national = |p: u32| p != 2;
        assert_eq!(factory_sites([1, 2, 3], base, national), [2, 1, 3]);
        // Without province 2 the order is by score.
        assert_eq!(factory_sites([1, 3], base, national), [3, 1]);
        // Equal scores: after the one listed; 0 or less: left out.
        assert_eq!(factory_sites([3, 4], base, national), [3, 4]);
        assert_eq!(factory_sites([5], |_| -200.0, |_| true), Vec::<u32>::new());
    }

    /// Provinces 1, 2, 3 on land in a row, 4 sea; air and naval bases in 1.
    fn ctx() -> MoveContext {
        use crate::movement::{terrain, ProvinceInfo, UnitModifiers};
        use dh_map::{AdjKind, Adjacency, Link};
        let link = |to| Link {
            to,
            kind: AdjKind::Normal,
            through: None,
        };
        let land = Some(ProvinceInfo {
            infra: 1.0,
            ..Default::default()
        });
        let sea = Some(ProvinceInfo {
            terrain: terrain::OCEAN,
            ..Default::default()
        });
        MoveContext {
            adjacency: Adjacency::from_lists(vec![
                vec![],
                vec![link(2), link(4)],
                vec![link(1), link(3)],
                vec![link(2)],
                vec![link(1)],
            ]),
            provinces: vec![None, land, land, land, sea],
            terrain_move: [1.0; 12],
            modifiers: UnitModifiers::default(),
            units: units(),
            airdist: None,
        }
    }

    fn world(file: &str) -> World {
        let mut w = World::empty(dh_data::GameDate::new(1936, 1, 1));
        w.end_date = Some(dh_data::GameDate::new(1964, 1, 1));
        let mut c = country(file);
        c.ic = 100;
        c.capital = Some(1);
        c.stock.manpower = 100.0;
        c.ai_agent.units = true;
        c.allowed_buildings[4] = true;
        for p in [1, 2, 3] {
            c.national.insert(p);
            w.owner.insert(p, "GER".into());
            w.controller.insert(p, "GER".into());
        }
        w.countries.insert("GER".into(), c);
        let b = w.province_buildings.entry(1).or_insert([0.0; 11]);
        b[6] = 1.0;
        b[7] = 1.0;
        w
    }

    /// Series size (`0x679A11..`): interceptors (150 days, model 0) fit
    /// two in `max_batch_peace` 360 (150 + 142.5 → 292); one below 40 IC;
    /// garrisons `ai[4]`; none when the scenario ends too soon.
    #[test]
    fn series_size() {
        let ctx = ctx();
        let mut w = world("military = { max_batch_peace = 360 interceptor = 100 }");
        let c = &w.countries["GER"];
        let types = TypeTable::new(&ctx.units, c);
        let m = c.ai.military.clone();
        let at = |kind| OrderAt {
            kind,
            war: false,
            home_front: false,
        };
        let order = |w: &World, kind| {
            w.division_order(&ctx.units, "GER", &types, &m, at(kind), &[None; 5])
                .map(|o| (o.item.size, o.days, o.item.ic, o.item.manpower))
        };
        assert_eq!(order(&w, 13), Some((2, 292, 11.0, 1.0)));
        assert_eq!(order(&w, GARRISON), Some((1, 60, 5.0, 8.0)));
        w.params.ai_garrison_series = 3;
        assert_eq!(order(&w, GARRISON).unwrap().0, 3);
        w.countries.get_mut("GER").unwrap().ic = 39;
        assert_eq!(order(&w, 13).unwrap().0, 1);
        w.countries.get_mut("GER").unwrap().ic = 100;
        // Five months to the end, less three: 60 days, enough for one
        // garrison (60 days), not for an interceptor; 59 for neither.
        w.end_date = Some(dh_data::GameDate::new(1936, 6, 1));
        assert_eq!(order(&w, 13), None);
        assert_eq!(order(&w, GARRISON).unwrap().0, 1);
        w.end_date = Some(dh_data::GameDate::new(1936, 5, 30));
        assert_eq!(order(&w, GARRISON), None);
        // Without the manpower for a unit: none.
        w.end_date = None;
        w.countries.get_mut("GER").unwrap().stock.manpower = 7.0;
        assert_eq!(order(&w, GARRISON), None);
    }

    /// The loop (`0x679600`): orders until the queue asks for `IC · P`
    /// (30 IC: three series of two interceptors at 11); `ai[7]` stops it
    /// only after an order.
    #[test]
    fn divisions_until_the_queue_asks_for_the_share() {
        let ctx = ctx();
        let mut w = world("military = { max_batch_peace = 360 interceptor = 100 }");
        let mut rng = Rng::new(1);
        w.plan_divisions(&ctx, "GER", &mut rng, 0.3);
        let q = &w.countries["GER"].production;
        let got: Vec<(i32, f32)> = q.iter().map(|i| (i.size, i.ic)).collect();
        assert_eq!(got, [(2, 11.0); 3]);
        assert_eq!(w.countries["GER"].stock.manpower, 97.0);
        // A full queue: nothing more.
        w.plan_divisions(&ctx, "GER", &mut rng, 0.3);
        assert_eq!(w.countries["GER"].production.len(), 3);
        // 6 manpower: the first order leaves 5, the second 4 < 5.
        let mut w = world("military = { max_batch_peace = 360 interceptor = 100 }");
        w.countries.get_mut("GER").unwrap().stock.manpower = 6.0;
        w.plan_divisions(&ctx, "GER", &mut rng, 0.3);
        assert_eq!(w.countries["GER"].production.len(), 2);
        // Before the warm-up nothing.
        let mut w = world("military = { interceptor = 100 }");
        w.countries.get_mut("GER").unwrap().ai_agent.units = false;
        w.plan_divisions(&ctx, "GER", &mut rng, 0.3);
        assert!(w.countries["GER"].production.is_empty());
    }

    /// Garrisons (land) go to the front of the queue when its head's unit
    /// is due no sooner than their series.
    #[test]
    fn land_series_to_the_front() {
        let ctx = ctx();
        let mut w = world("military = { garrison = 100 }");
        let rates_units = ctx.units.clone();
        let item = {
            let rates = w.production_rates("GER", &rates_units).unwrap();
            QueueItem::new("long", Build::Building(4), 1, &rates)
        };
        w.add_production("GER", item);
        w.countries.get_mut("GER").unwrap().production[0].days = 100;
        let mut rng = Rng::new(3);
        w.plan_divisions(&ctx, "GER", &mut rng, 0.1);
        let names: Vec<&str> = w.countries["GER"]
            .production
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        // 3 IC + 5 a garrison: two garrisons, each to the front.
        assert_eq!(names, ["", "", "long"]);
        // A head due in 59 days stays ahead of a 60-day garrison.
        let mut w = world("military = { garrison = 100 }");
        let item = {
            let rates = w.production_rates("GER", &rates_units).unwrap();
            QueueItem::new("soon", Build::Building(4), 1, &rates)
        };
        w.add_production("GER", item);
        w.countries.get_mut("GER").unwrap().production[0].days = 59;
        w.plan_divisions(&ctx, "GER", &mut rng, 0.05);
        let first = &w.countries["GER"].production[0];
        assert_eq!(first.name, "soon");
    }

    /// The building budget (`0x677840`): `IC · (P + 0.05) · max_factor`
    /// less what buildings and convoys in the queue take; anti-aircraft
    /// wherever `AA_provs` lists below `max_AA_level`, a random candidate
    /// at a time (one `rand()` each); in IC mode the whole `IC · P`.
    #[test]
    fn building_budget_and_candidates() {
        let ctx = ctx();
        let file = "construction = { max_factor = 0.02 AA_batteries = yes max_AA_level = 4
            AA_provs = { 1 2 3 } }";
        let mut w = world(file);
        w.province_buildings.entry(2).or_insert([0.0; 11])[4] = 3.0;
        w.province_buildings.entry(3).or_insert([0.0; 11])[4] = 4.0;
        let mut rng = Rng::new(5);
        let mut copy = rng.clone();
        // 100 · 0.35 · 0.02 = 0.7: one order of 3 IC.
        w.plan_buildings(&ctx, "GER", &mut rng, 0.3);
        let q = &w.countries["GER"].production;
        assert_eq!(q.len(), 1);
        let pick = copy.rand15() % 2;
        let (p, n) = if pick == 0 { (1, 4) } else { (2, 1) };
        assert_eq!(
            (q[0].build.clone(), q[0].location, q[0].size),
            (Build::Building(4), p, n)
        );
        assert_eq!(q[0].ic, 3.0);
        assert_eq!(rng.next_u64(), copy.next_u64(), "one rand()");
        // Its 3 IC fill the budget: nothing, no rand().
        let before = rng.clone().next_u64();
        w.plan_buildings(&ctx, "GER", &mut rng, 0.3);
        assert_eq!(w.countries["GER"].production.len(), 1);
        assert_eq!(rng.next_u64(), before);
        // IC mode: 30 IC, both provinces get theirs (the queued one counted).
        let mut w = world(file);
        w.province_buildings.entry(2).or_insert([0.0; 11])[4] = 3.0;
        w.countries.get_mut("GER").unwrap().ai_agent.ic_mode = true;
        w.plan_buildings(&ctx, "GER", &mut rng, 0.3);
        let mut got: Vec<(u32, i32)> = w.countries["GER"]
            .production
            .iter()
            .map(|i| (i.location, i.size))
            .collect();
        got.sort();
        assert_eq!(got, [(1, 4), (2, 1), (3, 4)]);
        // Not allowed: none.
        let mut w = world(file);
        w.countries.get_mut("GER").unwrap().allowed_buildings[4] = false;
        w.plan_buildings(&ctx, "GER", &mut rng, 1.0);
        assert!(w.countries["GER"].production.is_empty());
    }

    #[test]
    fn convoy_rules() {
        let mut w = World::empty(dh_data::GameDate::new(1936, 1, 1));
        let mut c = Country::new("AAA");
        c.stock.transports = 30.0;
        c.stock.manpower = 100.0;
        w.countries.insert("AAA".into(), c);
        let mut queued = 0.0;
        // Need 100: transports 1.05 · 100 − 30 = 75 → 8 units (of 10), 600
        // days > 800? no: one order; escorts 18.75 → 2.
        w.plan_convoys("AAA", 100.0, &mut queued, (0.0, 0.0), 100.0, 2);
        let q = &w.countries["AAA"].production;
        let sizes: Vec<(Build, i32)> = q.iter().map(|i| (i.build.clone(), i.size)).collect();
        assert_eq!(sizes, [(Build::Convoy(0), 8), (Build::Convoy(1), 2)]);
        assert_eq!(queued, 8.0);
        // One route only: nothing.
        let mut queued = 0.0;
        w.plan_convoys("AAA", 100.0, &mut queued, (0.0, 0.0), 100.0, 1);
        assert_eq!(w.countries["AAA"].production.len(), 2);
    }

    #[test]
    fn due_days_of_the_current_unit() {
        let rates_units = UnitDb::default();
        let costs = dh_data::ProductionCosts::default();
        let m = crate::MinisterModifiers::default();
        let rates = crate::production::Rates {
            units: &rates_units,
            costs: &costs,
            ministers: &m,
            time: 1.0,
            cost: 1.0,
            gearing: 1.0,
            max_gearing_bonus: 0.65,
            gearing_increment: 0.05,
            building_time: [1.0; 11],
            convoy_time: [1.0; 2],
        };
        let mut i = QueueItem::new("", Build::Building(4), 1, &rates);
        assert_eq!(due_days(&i), 60);
        i.progress = 0.5;
        i.gearing = 0.1;
        assert_eq!(due_days(&i), 27);
    }
}
