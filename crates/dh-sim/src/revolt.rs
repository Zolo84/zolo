//! Revolt risk, nationalism and rebels (`re/revolt/revolt.md`, with the
//! corrections of its independent review `revolt-verify.md`).
//!
//! **State** (§0.1). Each province keeps its nationalism (`P+0x21E`), its
//! base revolt risk (`P+0x226`, 0..=MaxRevoltRisk), the suppression of the
//! troops in and around it (`P+0x22A`) and its effective risk (`P+0x222`,
//! the base less the rounded suppression, at least 0): [`ProvinceRisk`] in
//! [`World::province_risk`]. There are no partisans apart from these (§5):
//! the effective risk takes `risk %` of a controlled province's IC and
//! adds `risk · economy[22] · 0.01` to its controller's supply load
//! ([`crate::logistics`]).
//!
//! **Risk** (§1, `0x4E82F0`), worked out in each land province's day
//! ([`World::update_revolt_risks`]): the holder `C` is the controller, or
//! the owner while rebels hold it. `R = C.dissent + nationalism`; a
//! province national for `C` takes `max(0, R · NATIONAL_DISSENT − 30)`;
//! any other `(R + 1)`, under occupation `+ |ideology(owner) −
//! ideology(C)| + 1` and for a fascist (`+ (3 − ideology) · 3`) or
//! communist (`+ (ideology − 6) · 1.5`) occupier more, times
//! `OCCUPIED_DISSENT`, less 30 (at least 0) in Africa and the regions of
//! [`RELIEF_REGIONS`]; then everything times `PARTISAN_RISK` ([`base_risk`]).
//! While `R > 0`, the land divisions of `C` and its allies suppress it:
//! `suppression · STR · 0.01` in the province (doubled times the
//! efficiency on `anti_partisan_duty`), `· 0.002` in each regular land
//! neighbour (doubled on the mission) ([`World::suppression`]).
//!
//! **Nationalism** (§2) drops by `economy[46]` every month
//! ([`World::decay_nationalism`]); a province that changes owner and is
//! not national for the new one starts at `economy[42]` (15;
//! [`World::set_owner`]), one given by an event (`secedeprovince`,
//! [`World::change_owner`]) or making a new country at 0. The scenario's
//! `province_revoltrisk` sets it; so does the event command of that name,
//! after the action, within 0..=30 ([`World::add_nationalism`]).
//!
//! **Rebels** (§3). Every country rolls on the days with `(day of month +
//! ID) mod 14 = 0` ([`World::revolt_rolls`], `0x4A7B90`): for each
//! province it controls (not changed hands in the last 15 days) with a
//! risk `r` above 0 (plus the `mod` section's bonuses), three draws of
//! `rand() % 200 < r` raise rebels there ([`World::spawn_rebel`],
//! `0x4A8870`): a militia division (infantry by `mod[17]`) of the rebels'
//! country `REB`, which is at war with everyone ([`World::at_war`]). With
//! no other country's land units there they take the province; one they
//! take from an occupier goes back to its owner
//! ([`World::change_control`]). On the same days each country's provinces
//! held by rebels may become a tag of `db/revolt.txt`, or go back to the
//! owner after `mod[33]` months without units ([`World::rebel_provinces`],
//! `0x4A7ED0`).
//!
//! **Not modelled / assumptions.** The game's country IDs come from a
//! table built into its executable that no data file holds: without
//! [`World::country_ids`] a country rolls as its rank among the tags
//! ([`World::country_id`]). Countries roll in ID order and provinces in
//! ID order (the game's set order is not traced). The engine's calendar is
//! the Gregorian one: the day of month is the date's day less one and the
//! 31st has no rolls (as the events count it, `crate::events::game_day`).
//! The province's day handler is taken to run before the country's (the
//! order is not traced, §8.1) and the month's nationalism drop after the
//! day's risk. Missions are read from the scenario (`mission = { type =
//! anti_partisan_duty }`) and their efficiency is `mission[21]`. Rebels
//! spawned among other countries' troops start no battle (battles start
//! only from routes here); they never move. The `norevolts` cheat and the
//! espionage mission that funds partisans (+10 nationalism in the target's
//! provinces of an area) are not modelled, nor PROVGIVEN (`0x480420`,
//! which keeps the old nationalism; no sender is known). Of the
//! conditions for a tag to rise from rebel provinces (§3.4), the lists
//! `S+0x60` / `S+0x72` are taken as empty (no `db/revolt.txt` key is known
//! to fill them) and the tags tried for a province are those whose
//! `minimum` or `extra` list it is in, in tag order.

use crate::movement::MoveContext;
use crate::org::REBELS;
use crate::{Rng, System, World};
use dh_data::{Branch, GameDate};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The rebels' country ID (the game's last slot, `0x157`).
pub const REBEL_ID: u32 = 343;

/// Continent where a province outside its holder's national ones has 30
/// points less revolt risk (`P+0x284 == 6`).
pub const RELIEF_CONTINENT: &str = "Africa";

/// Regions with the same relief (`0x4E8684`, the region IDs 1, 5, 8, 15,
/// 22, 26, 42, 43, 44, 59, 60, 68, 69, 78), by their names in
/// `Province.csv`.
pub const RELIEF_REGIONS: [&str; 14] = [
    "Afghanistan",
    "American Pacific",
    "Asian Pacific",
    "Bismarck Archipelago",
    "Central Asia",
    "Diego Garcia Island",
    "India",
    "Indochine",
    "Indonesia",
    "New Guinea",
    "North Solomon Islands",
    "Persia",
    "Philippines",
    "South Solomon Islands",
];

/// Whether a province of this continent and region has the relief.
pub fn revolt_relief(continent: &str, region: &str) -> bool {
    continent.trim().eq_ignore_ascii_case(RELIEF_CONTINENT)
        || RELIEF_REGIONS
            .iter()
            .any(|r| r.eq_ignore_ascii_case(region.trim()))
}

/// Days a province must have been in its controller's hands before it
/// rolls for rebels (`0x4A7C1A`).
pub const ROLL_QUIET_DAYS: i64 = 15;
/// Rolls happen when `(day of month + ID) mod` this is 0.
pub const ROLL_PERIOD: u32 = 14;
/// Percent chance a tag rises from rebel provinces once its conditions
/// hold (`0x4A80C5`).
pub const RISE_CHANCE: u32 = 34;
/// The `mission` a stack keeps to suppress partisans.
pub const ANTI_PARTISAN_DUTY: &str = "anti_partisan_duty";

/// A province's nationalism and revolt risk (§0.1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProvinceRisk {
    /// `P+0x21E`.
    pub nationalism: f32,
    /// Base revolt risk in percent (`P+0x226`), 0..=MaxRevoltRisk.
    pub base: i32,
    /// What troops take off the base (`P+0x22A`).
    pub suppression: f32,
    /// Effective revolt risk in percent (`P+0x222`).
    pub risk: i32,
}

/// What a province's base risk depends on (§1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskInputs {
    /// Dissent of the holder `C` (`C+0x234`).
    pub dissent: f32,
    pub nationalism: f32,
    /// The province is national for `C`.
    pub national: bool,
    /// Under occupation (the owner is not `C`): the ideologies (0..=9,
    /// `0x44D7D0`) of the owner and of `C`.
    pub occupation: Option<(i32, i32)>,
    /// `C`'s policy multipliers `MODIFIER_NATIONAL_DISSENT` (`+0x7A`),
    /// `MODIFIER_OCCUPIED_DISSENT` (`+0x7E`), `MODIFIER_PARTISAN_RISK`
    /// (`+0x5E`).
    pub national_dissent: f32,
    pub occupied_dissent: f32,
    pub partisan_risk: f32,
    /// Africa or a region of [`RELIEF_REGIONS`].
    pub relief: bool,
}

/// `fistp`: the FPU's default rounding, half to even.
fn fistp(x: f32) -> i64 {
    f64::from(x).round_ties_even() as i64
}

/// The risk `R` of `0x4E82F0` before rounding, as the FPU holds it
/// (53-bit). Values go through f32 where the game stores them: `dissent +
/// nationalism` and, under occupation, `|Δideology| + (R + 1) + 1`
/// (revolt-verify.md §2).
pub fn base_risk(i: &RiskInputs) -> f64 {
    let t = f64::from((f64::from(i.dissent) + f64::from(i.nationalism)) as f32);
    // `0x4E842A`: `R − min(R, 30)`.
    let minus30 = |r: f64| r - r.min(30.0);
    let r = if i.national {
        minus30(f64::from(i.national_dissent) * t)
    } else {
        let mut r = t + 1.0;
        if let Some((owner, holder)) = i.occupation {
            let stored = f64::from(r as f32);
            let u = f64::from((f64::from((owner - holder).abs()) + stored + 1.0) as f32);
            r = match holder {
                0..=2 => f64::from(3 - holder) * 3.0 + u,
                7..=9 => f64::from(holder - 6) * 1.5 + u,
                _ => u,
            };
        }
        r *= f64::from(i.occupied_dissent);
        if i.relief {
            r = minus30(r);
        }
        r
    };
    r * f64::from(i.partisan_risk)
}

/// The province's fields from `R`, the suppression and the cap
/// `MaxRevoltRisk` (`0x4E8611..0x4E8670`): the base is `R` rounded,
/// within 0 and the cap (truncated); the effective risk is the base less
/// the rounded suppression, at least 0.
pub fn risk_from(r: f64, suppression: f32, max: f32) -> (i32, i32) {
    let cap = max as i32;
    let base = fistp(r as f32).min(i64::from(cap)).max(0) as i32;
    let risk = (i64::from(base) - fistp(suppression)).max(0) as i32;
    (base, risk)
}

/// Whether a stack is on the `anti_partisan_duty` mission (its scenario
/// `mission = { type = … }`).
fn on_anti_partisan_duty(u: &crate::UnitState) -> bool {
    u.unit
        .raw
        .get_block("mission")
        .and_then(|m| m.get_str("type"))
        .is_some_and(|t| t.trim().eq_ignore_ascii_case(ANTI_PARTISAN_DUTY))
}

/// Stacks on the map by province, in their order.
fn stacks_by_province(world: &World) -> BTreeMap<u32, Vec<usize>> {
    let mut at: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, u) in world.units.iter().enumerate() {
        if let Some(p) = u.unit.location {
            at.entry(p).or_default().push(i);
        }
    }
    at
}

/// The bonus slot (`mod[22 + k]`) of a terrain's roll bonus: plains,
/// forest, mountain, desert, marsh, hills, jungle, urban (`0x4A7CB5`).
const TERRAIN_BONUS: [usize; 8] = [8, 4, 2, 7, 6, 3, 5, 9];
const BONUS_NEIGHBOUR: usize = 0;
const BONUS_OCCUPIED: usize = 1;
const BONUS_BASES: usize = 10;

impl World {
    /// A province's nationalism (`P+0x21E`).
    pub fn nationalism(&self, p: u32) -> f32 {
        self.province_risk.get(&p).map_or(0.0, |r| r.nationalism)
    }

    /// A province's effective revolt risk in percent (`P+0x222`).
    pub fn revolt_risk(&self, p: u32) -> i32 {
        self.province_risk.get(&p).map_or(0, |r| r.risk)
    }

    pub fn set_nationalism(&mut self, p: u32, value: f32) {
        if value != 0.0 || self.province_risk.contains_key(&p) {
            self.province_risk.entry(p).or_default().nationalism = value;
        }
    }

    /// What SetOwner (`0x4E6F40`) gives a province that changes hands
    /// outside the new owner's national ones: `MP · economy[43] +
    /// economy[42]`, at most `economy[44]`.
    pub(crate) fn set_starting_nationalism(&mut self, p: u32, manpower: f32) {
        let pr = &self.params;
        let x = f64::from(manpower) * f64::from(pr.nationalism_per_manpower)
            + f64::from(pr.nationalism_start);
        let n = if x > f64::from(pr.max_nationalism) {
            pr.max_nationalism
        } else {
            x as f32
        };
        self.set_nationalism(p, n);
    }

    /// `_CEUEVT_CHANGE_PROVINCE_RRISK_` (0x113, the event command
    /// `province_revoltrisk`, §4.1): nationalism `+= value`, within 0 and
    /// `economy[44]`. The risk follows on the province's next day.
    pub fn add_nationalism(&mut self, p: u32, value: f32) {
        let max = self.params.max_nationalism;
        let n = self.nationalism(p) + value;
        let n = if n < 0.0 {
            0.0
        } else if n > max {
            max
        } else {
            n
        };
        self.set_nationalism(p, n);
    }

    /// The month's drop (`0x4E5E8E`, §2.1): every province's nationalism
    /// loses `economy[46]`, within 0 and `economy[44]`.
    pub fn decay_nationalism(&mut self) {
        let (decay, max) = (self.params.nationalism_decay, self.params.max_nationalism);
        for r in self.province_risk.values_mut() {
            let mut n = r.nationalism - decay;
            if n < 0.0 {
                n = 0.0;
            }
            if n > max {
                n = max;
            }
            r.nationalism = n;
        }
    }

    /// The game's ID of a country (`C+6`): [`World::country_ids`]'s if set,
    /// else the game's built-in table ([`crate::country_ids`]; 343 for the
    /// rebels), else (not the game's) 344 plus its rank among the tags.
    pub fn country_id(&self, tag: &str) -> u32 {
        if tag == REBELS {
            return REBEL_ID;
        }
        if let Some(&id) = self.country_ids.get(tag) {
            return id;
        }
        if let Some(id) = crate::country_ids::game_country_id(tag) {
            return id;
        }
        self.countries
            .keys()
            .position(|t| t == tag)
            .map_or(0, |i| 344 + i as u32)
    }

    /// The country whose dissent and policy set a province's risk: its
    /// controller, or its owner while rebels hold it.
    pub fn risk_holder(&self, p: u32) -> Option<&str> {
        let ctl = self.controller.get(&p)?;
        if ctl == REBELS {
            self.owner.get(&p).map(String::as_str)
        } else {
            Some(ctl)
        }
    }

    /// The inputs of [`base_risk`] for province `p` held by `c`.
    pub fn risk_inputs(&self, ctx: &MoveContext, p: u32, c: &str) -> Option<RiskInputs> {
        let x = self.countries.get(c)?;
        let owner = self.owner.get(&p)?;
        let ideology = |t: &str| self.ideology(t).map_or(0, |i| i as i32);
        let factor = |name: &str| self.policies.factor(name, &x.policy);
        Some(RiskInputs {
            dissent: x.dissent,
            nationalism: self.nationalism(p),
            national: x.national.contains(&p),
            occupation: (owner != c).then(|| (ideology(owner), ideology(c))),
            national_dissent: factor("MODIFIER_NATIONAL_DISSENT"),
            occupied_dissent: factor("MODIFIER_OCCUPIED_DISSENT"),
            partisan_risk: factor("MODIFIER_PARTISAN_RISK"),
            relief: ctx.province(p).is_some_and(|i| i.revolt_relief),
        })
    }

    /// The suppression of province `p` against holder `c` (§3.3,
    /// `0x4E846A..0x4E860B`): every land division of a stack of `c` or of
    /// an ally of `c` adds `suppression · STR · k · 0.01` in the province
    /// (`k` = the stack owner's mission efficiency times `mission[22]` on
    /// `anti_partisan_duty`, else 1) and `· 0.002` in a regular neighbour
    /// that is not water (`k` = twice the efficiency on the mission),
    /// summed in f32.
    pub fn suppression(&self, ctx: &MoveContext, p: u32, c: &str) -> f32 {
        self.suppression_in(ctx, p, c, &stacks_by_province(self))
    }

    fn suppression_in(
        &self,
        ctx: &MoveContext,
        p: u32,
        c: &str,
        at: &BTreeMap<u32, Vec<usize>>,
    ) -> f32 {
        let pr = &self.params;
        let mut acc = 0.0f32;
        let mut add = |q: u32, factor: f32, neighbour: bool| {
            for &i in at.get(&q).into_iter().flatten() {
                let u = &self.units[i];
                if u.unit.branch != Branch::Land
                    || !(u.owner == c || self.diplomacy.allied(&u.owner, c))
                {
                    continue;
                }
                let e = f64::from(pr.anti_partisan_efficiency);
                let k = match (on_anti_partisan_duty(u), neighbour) {
                    (false, _) => 1.0,
                    (true, false) => e * f64::from(pr.anti_partisan_suppression),
                    (true, true) => e + e,
                };
                for d in &u.unit.divisions {
                    let Some(stats) = ctx.units.division_stats(d) else {
                        continue;
                    };
                    let land = ctx
                        .units
                        .divisions
                        .get(&d.kind)
                        .is_some_and(|x| x.branch == Branch::Land);
                    if !land {
                        continue;
                    }
                    let s = f64::from(stats.get("suppression") as f32);
                    let str = f64::from(d.strength.unwrap_or(100.0) as f32);
                    acc = (s * str * k * f64::from(factor) + f64::from(acc)) as f32;
                }
            }
        };
        add(p, 0.01, false);
        for link in ctx.regular_neighbours(p) {
            if ctx.province(link.to).is_some_and(|i| !i.is_water()) {
                add(link.to, 0.002, true);
            }
        }
        acc
    }

    /// `0x4E82F0` for one province: its base risk, suppression and
    /// effective risk; nothing without an owner, a controller or a record
    /// of the holder.
    pub fn update_revolt_risk(&mut self, ctx: &MoveContext, p: u32) {
        let at = stacks_by_province(self);
        self.update_revolt_risk_in(ctx, p, &at);
    }

    fn update_revolt_risk_in(&mut self, ctx: &MoveContext, p: u32, at: &BTreeMap<u32, Vec<usize>>) {
        let Some(c) = self.risk_holder(p).map(str::to_owned) else {
            return;
        };
        let Some(inputs) = self.risk_inputs(ctx, p, &c) else {
            return;
        };
        let r = base_risk(&inputs);
        let suppression = if r > 0.0 {
            self.suppression_in(ctx, p, &c, at)
        } else {
            0.0
        };
        let (base, risk) = risk_from(r, suppression, self.params.max_revolt_risk);
        if base == 0 && suppression == 0.0 && !self.province_risk.contains_key(&p) {
            return;
        }
        let e = self.province_risk.entry(p).or_default();
        e.base = base;
        e.suppression = suppression;
        e.risk = risk;
    }

    /// The day's risk of every owned land province (§1.1).
    pub fn update_revolt_risks(&mut self, ctx: &MoveContext) {
        let at = stacks_by_province(self);
        let provinces: Vec<u32> = self
            .owner
            .keys()
            .copied()
            .filter(|&p| ctx.province(p).is_some_and(|i| !i.is_water()))
            .collect();
        for p in provinces {
            self.update_revolt_risk_in(ctx, p, &at);
        }
    }

    /// Days since province `p` last changed controller, on the game's
    /// calendar; `None` when it has not since the start.
    fn days_since_control(&self, p: u32) -> Option<i64> {
        let d = self.control_dates.get(&p)?;
        Some(crate::events::game_day(self.date) - crate::events::game_day(*d))
    }

    /// A revolt roll's chance `r` for province `p` controlled by `c`
    /// (`0x4A7C46..0x4A7D6A`): its risk plus `extra` and the bonuses of
    /// `mod[22..=32]`.
    pub fn roll_chance(&self, ctx: &MoveContext, p: u32, c: &str, extra: i32) -> i64 {
        let pr = &self.params;
        let mut r = i64::from(self.revolt_risk(p)) + i64::from(extra);
        if r <= 0 {
            return r;
        }
        let bonus = |k: usize| i64::from(pr.rebel_bonus[k]);
        for link in ctx.regular_neighbours(p) {
            if self.owner.get(&link.to).is_some_and(|o| o == REBELS) {
                r += bonus(BONUS_NEIGHBOUR);
            }
        }
        if let Some(o) = self.owner.get(&p) {
            let national = self
                .countries
                .get(c)
                .is_some_and(|x| x.national.contains(&p));
            if o != c && !national && self.at_war(o, c) {
                r += bonus(BONUS_OCCUPIED);
            }
        }
        if let Some(&k) = ctx
            .province(p)
            .and_then(|i| TERRAIN_BONUS.get(usize::from(i.terrain)))
        {
            r += bonus(k);
        }
        if self.building_level(p, crate::deploy::AIR_BASE) > 0.0
            || self.building_level(p, crate::deploy::NAVAL_BASE) > 0.0
        {
            r += bonus(BONUS_BASES);
        }
        r
    }

    /// The revolt roll of country `c` (`0x4A7B90(C, extra)`): nothing for a
    /// country that does not exist or controls at most one province;
    /// otherwise each province it controls, unless it changed hands in the
    /// last 15 days, with a chance `r > 0` ([`World::roll_chance`]) raises
    /// rebels when three draws of `rand() % 200` are all below `r` (the
    /// later ones only after a hit). Returns the provinces where rebels
    /// rose.
    pub fn revolt_rolls(
        &mut self,
        ctx: &MoveContext,
        c: &str,
        extra: i32,
        rng: &mut Rng,
    ) -> Vec<u32> {
        let mut risen = Vec::new();
        if !self.exists(c) {
            return risen;
        }
        let controlled: Vec<u32> = self
            .controller
            .iter()
            .filter(|(_, k)| k.as_str() == c)
            .map(|(&p, _)| p)
            .collect();
        if controlled.len() <= 1 {
            return risen;
        }
        for p in controlled {
            if self
                .days_since_control(p)
                .is_some_and(|d| d < ROLL_QUIET_DAYS)
            {
                continue;
            }
            let r = self.roll_chance(ctx, p, c, extra);
            if r <= 0 {
                continue;
            }
            let hit = (0..3).all(|_| i64::from(rng.rand15() % 200) < r);
            if hit && self.spawn_rebel(ctx, p, rng).is_some() {
                risen.push(p);
            }
        }
        risen
    }

    /// SpawnRebel (`0x4A8870`, §3.2; also the event command `revolt`): a
    /// new land stack of the rebels in province `p` with one division —
    /// militia, or infantry when `rand() % 100 < mod[17]`; model 0, or by
    /// `mod[18]` the controller's newest (less `rand() % (L + 1)` from the
    /// newest `L + 1`); strength `rand() % 100` within `mod[19]..=mod[20]`
    /// of 100; full organisation (assumed for the new division). With no
    /// other country's land units in
    /// `p` the rebels take it as in battle (§3.5, 🔎). Returns the stack.
    pub fn spawn_rebel(&mut self, ctx: &MoveContext, p: u32, rng: &mut Rng) -> Option<usize> {
        if p == 0 || !self.owner.contains_key(&p) {
            return None;
        }
        let pr = self.params.clone();
        let kind = if i64::from(rng.rand15() % 100) < i64::from(pr.rebel_infantry) {
            "infantry"
        } else {
            "militia"
        };
        let mut model = 0i64;
        if let Some(ctl) = self.controller.get(&p) {
            let level = pr.rebel_tech_level;
            if level > -1 {
                let newest = self.countries.get(ctl).map_or(0, |x| x.newest_model(kind));
                model = if level == 0 {
                    newest
                } else {
                    let l = i64::from(level);
                    (newest + i64::from(rng.rand15()) % (l + 1) - l).max(0)
                };
            }
        }
        let models = ctx.units.divisions.get(kind).map_or(0, |x| x.models.len()) as i64;
        if models > 0 {
            model = model.min(models - 1);
        }
        let id = self.new_unit_id();
        let max = crate::production::STRENGTH_PERCENT;
        let mut d = dh_data::Division {
            id: Some(id),
            name: String::new(),
            kind: kind.to_owned(),
            model: Some(model),
            strength: Some(f64::from(max)),
            max_strength: Some(f64::from(max)),
            organisation: None,
            experience: Some(0.0),
            brigades: Vec::new(),
            locked: false,
            no_supplies: false,
            no_fuel: false,
            raw: Default::default(),
        };
        d.organisation = Some(f64::from(self.max_org(ctx, REBELS, &d)));
        let stack = self.create_stack(REBELS, Branch::Land, Some(p), "");
        // Message 0x13E with `+0x16 = 1` (`0x4FBD9B`): the strength drawn
        // replaces the division's; its organisation stays.
        let whole = (max as i32).max(1) as u32;
        let mut s = (rng.rand15() % whole) as f32;
        if s < pr.rebel_min_str {
            s = pr.rebel_min_str;
        }
        if s > pr.rebel_max_str {
            s = pr.rebel_max_str;
        }
        if s > max {
            s = max;
        }
        d.strength = Some(f64::from(s));
        self.units[stack].unit.divisions.push(d);
        let defended = self.units.iter().any(|u| {
            u.unit.location == Some(p)
                && u.unit.branch == Branch::Land
                && u.owner != REBELS
                && !u.unit.divisions.is_empty()
        });
        if !defended {
            self.change_control(p, REBELS, true);
        }
        Some(stack)
    }

    /// The tags of `db/revolt.txt` whose `minimum` or `extra` list holds
    /// province `p` (`P+0x172`, 🔎), in tag order.
    fn revolt_tags_of(&self, p: u32) -> Vec<String> {
        self.revolt
            .by_tag
            .iter()
            .filter(|(_, e)| e.minimum.contains(&p) || e.extra.contains(&p))
            .map(|(t, _)| t.clone())
            .collect()
    }

    /// Whether tag `t` may rise from the rebels of province `p` today
    /// (`0x4A7F54..0x4A8068`): it does not exist, its `revolt` is on,
    /// today is within its `date` and `expirydate` (a missing one does not
    /// limit) and every province of its `minimum` list that someone
    /// controls is held by rebels.
    fn may_rise(&self, t: &str) -> bool {
        if t == REBELS || self.exists(t) {
            return false;
        }
        let Some(e) = self.revolt.get(t) else {
            return false;
        };
        let today = crate::events::game_day(self.date);
        let from = e.date.map_or(i64::MIN, |d| d.day_number());
        let until = e.expiry.map_or(i64::MAX, |d| d.day_number());
        e.revolt
            && today >= from
            && today <= until
            && e.minimum
                .iter()
                .all(|q| self.controller.get(q).is_none_or(|k| k == REBELS))
    }

    /// `0x4A7ED0(C, forced)` (§3.4): for each province `c` owns that rebels
    /// hold, a tag that may rise there (`may_rise`) — after
    /// `ai[30]` days in rebel hands and a 34 % draw, or at once when
    /// `forced` — becomes a country of the provinces of its `minimum` and
    /// `extra` lists that rebels hold (CREATE_COUNTRY), takes them as in
    /// battle with the rebel stacks in them, and unless `forced` declares
    /// war on `c`; that ends the call. Otherwise a province without
    /// units, held by rebels for `mod[33]` months, goes back to its
    /// owner. Returns the tag that rose.
    pub fn rebel_provinces(&mut self, c: &str, forced: bool, rng: &mut Rng) -> Option<String> {
        let owned: Vec<u32> = self.provinces_owned_by(c).collect();
        for p in owned {
            if self.controller.get(&p).is_none_or(|k| k != REBELS) {
                continue;
            }
            for t in self.revolt_tags_of(p) {
                if !self.may_rise(&t) {
                    continue;
                }
                if !forced {
                    let held = self.days_since_control(p).unwrap_or(i64::MAX);
                    if held < i64::from(self.params.release_days) {
                        continue;
                    }
                    if rng.rand15() % 100 >= RISE_CHANCE {
                        continue;
                    }
                }
                self.rise(&t, c, forced);
                return Some(t);
            }
            let empty = !self.units.iter().any(|u| u.unit.location == Some(p));
            let months = self.days_since_control(p).map_or(i64::MAX, |d| d / 30);
            if empty && months >= i64::from(self.params.rebel_return_months) {
                if let Some(o) = self.owner.get(&p).cloned() {
                    self.change_control(p, &o, true);
                }
            }
        }
        None
    }

    /// Tag `t` rises from the rebel provinces of its lists
    /// (`0x4A8231..0x4A8613`).
    fn rise(&mut self, t: &str, c: &str, forced: bool) {
        let Some(e) = self.revolt.get(t).cloned() else {
            return;
        };
        let held = |w: &World, q: &u32| w.controller.get(q).is_some_and(|k| k == REBELS);
        let list: Vec<u32> = e
            .minimum
            .iter()
            .chain(&e.extra)
            .copied()
            .filter(|q| held(self, q))
            .collect();
        self.create_country(t, c, &list, false);
        for &q in &list {
            if held(self, &q) {
                self.change_control(q, t, true);
            }
            for u in &mut self.units {
                if u.owner == REBELS && u.unit.location == Some(q) {
                    u.owner = t.to_owned();
                    u.unit.control = None;
                }
            }
        }
        if !forced {
            self.request_war(
                t,
                c,
                crate::WarFlags {
                    no_penalties: false,
                    force: true,
                },
            );
        }
        self.refresh_diplomacy();
    }
}

/// The daily round of risk, nationalism and rebels.
pub struct Revolts {
    ctx: Arc<MoveContext>,
    started: bool,
    /// Where rebels rose by a roll, and when.
    pub uprisings: Vec<(GameDate, u32)>,
    /// Tags that rose from rebel provinces, and when.
    pub risen: Vec<(GameDate, String)>,
}

impl Revolts {
    pub fn new(ctx: Arc<MoveContext>) -> Self {
        Revolts {
            ctx,
            started: false,
            uprisings: Vec::new(),
            risen: Vec::new(),
        }
    }

    /// Whether a country of this ID rolls on this date: `(day of month +
    /// ID) mod 14 = 0`, the day counted from 0; never on the 31st.
    pub fn rolls_on(date: GameDate, id: u32) -> bool {
        date.day <= 30 && (u32::from(date.day) - 1 + id) % ROLL_PERIOD == 0
    }
}

impl System for Revolts {
    fn name(&self) -> &str {
        "revolts"
    }

    /// At the start the risks; at 00:00 the provinces' day (the risks),
    /// on the first of a month the nationalism drop, then the countries'
    /// rolls and rebel provinces. Add it before [`crate::Logistics`] for
    /// the IC and TC to see the day's risks.
    fn on_hour(&mut self, world: &mut World, rng: &mut Rng) {
        let ctx = self.ctx.clone();
        if !self.started {
            self.started = true;
            world.update_revolt_risks(&ctx);
            return;
        }
        if world.date.hour != 0 {
            return;
        }
        world.update_revolt_risks(&ctx);
        if world.date.day == 1 {
            world.decay_nationalism();
        }
        let mut countries: Vec<(u32, String)> = world
            .alive()
            .into_iter()
            .map(|t| (world.country_id(&t), t))
            .filter(|(id, _)| Self::rolls_on(world.date, *id))
            .collect();
        countries.sort();
        for (_, c) in countries {
            for p in world.revolt_rolls(&ctx, &c, 0, rng) {
                self.uprisings.push((world.date, p));
            }
            if let Some(t) = world.rebel_provinces(&c, false, rng) {
                self.risen.push((world.date, t));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{terrain, ProvinceInfo, UnitModifiers};
    use crate::Country;
    use dh_data::unitdb::{BrigadeClass, DivisionClass, Model};
    use dh_data::{Ideology, UnitDb};
    use dh_map::{AdjKind, Adjacency, Link};

    fn inputs() -> RiskInputs {
        RiskInputs {
            dissent: 0.0,
            nationalism: 0.0,
            national: false,
            occupation: None,
            national_dissent: 1.0,
            occupied_dissent: 1.0,
            partisan_risk: 1.0,
            relief: false,
        }
    }

    /// The base and effective risk with the shipped cap and no troops.
    fn base(i: RiskInputs) -> i32 {
        risk_from(base_risk(&i), 0.0, 100.0).0
    }

    /// revolt.md §6: Bilbao, a Spanish core (dissent 30, freedom 7 →
    /// NATIONAL_DISSENT 1.1, democratic 9 → PARTISAN_RISK 0.96): 2.88 → 3;
    /// 3 down to a dissent of 29.6402, 2 to 28.693, 1 to 27.7462, then 0
    /// (the notes' thresholds 29.64 and 28.69 fall just short).
    #[test]
    fn a_national_province_needs_dissent_above_thirty() {
        let core = RiskInputs {
            dissent: 30.0,
            national: true,
            national_dissent: 1.1,
            partisan_risk: 0.96,
            ..inputs()
        };
        assert!((base_risk(&core) - 2.88).abs() < 1e-5);
        assert_eq!(base(core), 3);
        let steps = [
            (29.65, 3),
            (29.64, 2),
            (28.70, 2),
            (28.69, 1),
            (27.75, 1),
            (27.74, 0),
            (0.0, 0),
        ];
        for (dissent, risk) in steps {
            assert_eq!(base(RiskInputs { dissent, ..core }), risk, "{dissent}");
        }
        // Nationalism counts like dissent; the relief does not apply.
        let nat = RiskInputs {
            dissent: 20.0,
            nationalism: 15.0,
            relief: true,
            ..core
        };
        assert_eq!(
            base(nat),
            fistp(((35.0f64 * 1.1f32 as f64 - 30.0) * 0.96f32 as f64) as f32) as i32
        );
    }

    /// A non-national colony: `(0 + 1) · OCCUPIED_DISSENT 0.6 ·
    /// PARTISAN_RISK 0.95` = 0.57 → 1; in Africa or a relief region the 30
    /// points take it all, unless nationalism is high.
    #[test]
    fn a_colony_and_the_relief() {
        let colony = RiskInputs {
            occupied_dissent: 0.6,
            partisan_risk: 0.95,
            ..inputs()
        };
        assert_eq!(base(colony), 1);
        let africa = RiskInputs {
            relief: true,
            ..colony
        };
        assert_eq!(base(africa), 0);
        let restless = RiskInputs {
            nationalism: 30.0,
            relief: true,
            occupied_dissent: 1.0,
            partisan_risk: 1.0,
            ..inputs()
        };
        assert_eq!(base(restless), 1);
        assert_eq!(
            base(RiskInputs {
                relief: false,
                ..restless
            }),
            31
        );
    }

    /// Occupation (§6): a paternal autocrat's province held by a national
    /// socialist: `1 + |2 − 0| + 1 + (3 − 0) · 3` = 13, `· 1.4 · 1.05` =
    /// 19.11 → 19; a Stalinist occupier of a social conservative's
    /// province: `1 + 6 + 1 + 3 · 1.5` = 12.5 → 12 (ties to even); a
    /// social democrat (neither fascist nor communist): `1 + 3 + 1` = 5.
    #[test]
    fn occupiers_by_ideology() {
        let occupied = |owner: Ideology, holder: Ideology| RiskInputs {
            occupation: Some((owner as i32, holder as i32)),
            ..inputs()
        };
        let ger = RiskInputs {
            occupied_dissent: 1.4,
            partisan_risk: 1.05,
            ..occupied(Ideology::PaternalAutocrat, Ideology::NationalSocialist)
        };
        assert!((base_risk(&ger) - 19.11).abs() < 1e-5);
        assert_eq!(base(ger), 19);
        let cases = [
            (Ideology::SocialConservative, Ideology::Stalinist, 12.5, 12),
            (Ideology::SocialConservative, Ideology::Leninist, 10.0, 10),
            (
                Ideology::SocialConservative,
                Ideology::LeftWingRadical,
                7.5,
                8,
            ),
            (
                Ideology::SocialConservative,
                Ideology::SocialDemocrat,
                5.0,
                5,
            ),
            (Ideology::SocialConservative, Ideology::Fascist, 10.0, 10),
            (
                Ideology::SocialConservative,
                Ideology::PaternalAutocrat,
                6.0,
                6,
            ),
            (
                Ideology::NationalSocialist,
                Ideology::NationalSocialist,
                11.0,
                11,
            ),
        ];
        for (owner, holder, r, b) in cases {
            let i = occupied(owner, holder);
            assert_eq!((base_risk(&i), base(i)), (r, b), "{owner:?} {holder:?}");
        }
        // The relief applies after OCCUPIED_DISSENT.
        let relief = RiskInputs {
            relief: true,
            nationalism: 25.0,
            ..occupied(Ideology::NationalSocialist, Ideology::NationalSocialist)
        };
        assert_eq!(base(relief), 6);
    }

    /// The cap is `MaxRevoltRisk` truncated; suppression is rounded half
    /// to even and the effective risk never goes below 0.
    #[test]
    fn caps_and_rounding() {
        assert_eq!(risk_from(150.0, 0.0, 100.0), (100, 100));
        assert_eq!(risk_from(150.0, 0.0, 99.9), (99, 99));
        assert_eq!(risk_from(-3.0, 0.0, 100.0), (0, 0));
        assert_eq!(risk_from(2.5, 0.0, 100.0), (2, 2));
        assert_eq!(risk_from(19.11, 2.0, 100.0), (19, 17));
        assert_eq!(risk_from(19.11, 2.5, 100.0), (19, 17));
        assert_eq!(risk_from(19.11, 3.5, 100.0), (19, 15));
        assert_eq!(risk_from(3.0, 8.3, 100.0), (3, 0));
    }

    fn model(stats: &[(&str, f64)]) -> Model {
        Model {
            stats: stats.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        }
    }

    /// Land 1 with neighbours 2 and 4 (land) and 3 (sea); 5 beyond 4; 6
    /// in Africa next to 1. Infantry (suppression 2, two models), militia
    /// (1), garrison (10), a destroyer; police brigades (3).
    fn ctx() -> MoveContext {
        let link = |to| Link {
            to,
            kind: AdjKind::Normal,
            through: None,
        };
        let land = || {
            Some(ProvinceInfo {
                infra: 1.0,
                ..Default::default()
            })
        };
        let mut units = UnitDb::default();
        let class = |name: &str, branch, models: Vec<Model>| DivisionClass {
            name: name.into(),
            branch,
            models,
            allowed_brigades: vec!["police".into()],
            max_brigades: 1,
        };
        let unit = |s: f64| model(&[("suppression", s), ("defaultorganisation", 30.0)]);
        for (name, branch, models) in [
            ("infantry", Branch::Land, vec![unit(2.0), unit(2.0)]),
            ("militia", Branch::Land, vec![unit(1.0)]),
            ("garrison", Branch::Land, vec![unit(10.0)]),
            ("destroyer", Branch::Naval, vec![unit(0.0)]),
        ] {
            units
                .divisions
                .insert(name.into(), class(name, branch, models));
        }
        units.brigades.insert(
            "police".into(),
            BrigadeClass {
                name: "police".into(),
                branch: Branch::Land,
                models: vec![model(&[("suppression", 3.0)])],
            },
        );
        MoveContext {
            adjacency: Adjacency::from_lists(vec![
                vec![],
                vec![link(2), link(3), link(4), link(6)],
                vec![link(1)],
                vec![link(1)],
                vec![link(1), link(5)],
                vec![link(4)],
                vec![link(1)],
            ]),
            provinces: vec![
                None,
                land(),
                land(),
                Some(ProvinceInfo {
                    terrain: terrain::OCEAN,
                    ..Default::default()
                }),
                land(),
                land(),
                Some(ProvinceInfo {
                    infra: 1.0,
                    revolt_relief: true,
                    ..Default::default()
                }),
            ],
            terrain_move: [1.0; 12],
            modifiers: UnitModifiers::default(),
            units,
            airdist: None,
        }
    }

    /// Position d of the `democratic` slider is ideology d − 1.
    fn matrix() -> dh_data::IdeologyMatrix {
        let mut text = String::new();
        for r in 0..10 {
            let code = Ideology::from_index(9 - r).unwrap().code();
            text.push_str(&[code; 10].join(";"));
            text.push('\n');
        }
        dh_data::IdeologyMatrix::parse(text.as_bytes())
    }

    /// POL (paternal autocrat) owns 1, 2, 4, 5 and 6, GER (national
    /// socialist) controls 1; 1 March 1939.
    fn world() -> World {
        let mut w = World::empty(GameDate::new(1939, 3, 1));
        w.ideologies = matrix();
        for (tag, democratic) in [("POL", 3), ("GER", 1), ("ENG", 7)] {
            let mut c = Country::new(tag);
            c.policy[0] = democratic;
            w.countries.insert(tag.into(), c);
        }
        for p in [1, 2, 4, 5, 6] {
            w.owner.insert(p, "POL".into());
            w.controller.insert(p, "POL".into());
            w.countries.get_mut("POL").unwrap().national.insert(p);
        }
        w.controller.insert(1, "GER".into());
        w
    }

    fn division(kind: &str, strength: f64, brigade: Option<&str>) -> dh_data::Division {
        dh_data::Division {
            id: None,
            name: String::new(),
            kind: kind.into(),
            model: Some(0),
            strength: Some(strength),
            max_strength: Some(100.0),
            organisation: None,
            experience: None,
            brigades: brigade
                .map(|b| dh_data::Brigade {
                    kind: b.into(),
                    model: Some(0),
                })
                .into_iter()
                .collect(),
            locked: false,
            no_supplies: false,
            no_fuel: false,
            raw: Default::default(),
        }
    }

    fn stack(w: &mut World, owner: &str, p: u32, divisions: &[dh_data::Division]) -> usize {
        let s = w.create_stack(owner, Branch::Land, Some(p), "");
        w.units[s].unit.divisions.extend_from_slice(divisions);
        s
    }

    fn on_duty(w: &mut World, s: usize) {
        w.units[s].unit.raw =
            dh_text::script::parse_str("mission = { type = anti_partisan_duty }").root;
    }

    /// §3.3: infantry (2) at full strength gives 2 in the province, 0.4
    /// next door; on `anti_partisan_duty` 4 and 0.8; a garrison 10 / 2; a
    /// police brigade adds its 3; strength scales it. Allies count, other
    /// countries and the sea do not; the neighbours' share needs no
    /// passable link.
    #[test]
    fn troops_suppress() {
        let ctx = ctx();
        let mut w = world();
        let inf = division("infantry", 100.0, None);
        stack(&mut w, "GER", 1, std::slice::from_ref(&inf));
        assert_eq!(w.suppression(&ctx, 1, "GER"), 2.0);
        let s = stack(&mut w, "GER", 2, std::slice::from_ref(&inf));
        assert!((w.suppression(&ctx, 1, "GER") - 2.4).abs() < 1e-6);
        on_duty(&mut w, s);
        assert!((w.suppression(&ctx, 1, "GER") - 2.8).abs() < 1e-6);
        let s = stack(&mut w, "GER", 1, &[division("garrison", 50.0, None)]);
        assert!((w.suppression(&ctx, 1, "GER") - 7.8).abs() < 1e-5);
        on_duty(&mut w, s);
        assert!((w.suppression(&ctx, 1, "GER") - 12.8).abs() < 1e-5);
        // Not GER's: Poland's troops and a German fleet at sea.
        stack(&mut w, "POL", 1, std::slice::from_ref(&inf));
        let fleet = w.create_stack("GER", Branch::Naval, Some(3), "");
        w.units[fleet]
            .unit
            .divisions
            .push(division("destroyer", 100.0, None));
        assert!((w.suppression(&ctx, 1, "GER") - 12.8).abs() < 1e-5);
        // An ally's police in 4: (2 + 3) · 0.002 · 100.
        w.diplomacy.alliances.push(dh_data::diplomacy::Alliance {
            faction: dh_data::diplomacy::Faction::Axis,
            id: None,
            name: None,
            members: vec!["GER".into(), "ENG".into()],
            defensive: false,
        });
        stack(
            &mut w,
            "ENG",
            4,
            &[division("infantry", 100.0, Some("police"))],
        );
        assert!((w.suppression(&ctx, 1, "GER") - 13.8).abs() < 1e-5);
        // Province 5 is two steps away.
        stack(&mut w, "GER", 5, &[inf]);
        assert!((w.suppression(&ctx, 1, "GER") - 13.8).abs() < 1e-5);
    }

    /// revolt.md §6, hypothetically: Germany (national socialist) holding
    /// a Polish (paternal autocrat) province has a risk of `1 + 2 + 1 + 9`
    /// = 13 here (the sliders give no policy factors), 11 with one
    /// infantry division, 9 with it on `anti_partisan_duty`; Poland's own
    /// provinces at dissent 0 have none, and nothing is suppressed then.
    #[test]
    fn the_daily_risk_of_a_province() {
        let ctx = ctx();
        let mut w = world();
        w.update_revolt_risks(&ctx);
        let r = w.province_risk[&1];
        assert_eq!((r.base, r.suppression, r.risk), (13, 0.0, 13));
        assert_eq!(w.revolt_risk(2), 0);
        let s = stack(&mut w, "GER", 1, &[division("infantry", 100.0, None)]);
        w.update_revolt_risks(&ctx);
        assert_eq!((w.province_risk[&1].base, w.revolt_risk(1)), (13, 11));
        on_duty(&mut w, s);
        w.update_revolt_risk(&ctx, 1);
        assert_eq!(w.revolt_risk(1), 9);
        // Polish troops in 2 and dissent: suppression only when R > 0.
        stack(&mut w, "POL", 2, &[division("garrison", 100.0, None)]);
        w.update_revolt_risk(&ctx, 2);
        assert_eq!(w.province_risk.get(&2).map(|r| r.suppression), None);
        w.countries.get_mut("POL").unwrap().dissent = 40.0;
        w.update_revolt_risks(&ctx);
        let r = w.province_risk[&2];
        assert_eq!((r.base, r.suppression, r.risk), (10, 10.0, 0));
        // Rebels hold 4: Poland's own risk applies.
        w.controller.insert(4, REBELS.into());
        w.update_revolt_risk(&ctx, 4);
        assert_eq!(w.revolt_risk(4), 10);
        // A non-national province in Africa: 1 − 30 → 0.
        w.countries.get_mut("POL").unwrap().national.remove(&6);
        w.countries.get_mut("POL").unwrap().dissent = 0.0;
        w.update_revolt_risk(&ctx, 6);
        assert_eq!(w.revolt_risk(6), 0);
        w.countries.get_mut("POL").unwrap().dissent = 30.0;
        w.update_revolt_risk(&ctx, 6);
        assert_eq!(w.revolt_risk(6), 1);
    }

    /// §2: a province changing hands outside its new owner's national
    /// ones starts at 15; an event's secession and a new country set 0;
    /// the month takes 0.125; the event command stays within 0..=30.
    #[test]
    fn nationalism() {
        let mut w = world();
        w.set_owner(2, "GER");
        assert_eq!(w.nationalism(2), 15.0);
        assert_eq!(w.controller[&2], "GER");
        w.countries.get_mut("GER").unwrap().national.insert(4);
        w.set_owner(4, "GER");
        assert_eq!(w.nationalism(4), 0.0);
        w.set_owner(5, "GER");
        w.change_owner(5, "POL");
        assert_eq!(w.nationalism(5), 0.0);
        w.params.nationalism_per_manpower = 1.0;
        w.province_manpower = vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 20.0];
        w.set_owner(6, "ENG");
        assert_eq!(w.nationalism(6), 30.0);
        for _ in 0..8 {
            w.decay_nationalism();
        }
        assert_eq!((w.nationalism(2), w.nationalism(6)), (14.0, 29.0));
        w.add_nationalism(2, 50.0);
        assert_eq!(w.nationalism(2), 30.0);
        w.add_nationalism(2, -50.0);
        assert_eq!(w.nationalism(2), 0.0);
        w.decay_nationalism();
        assert_eq!(w.nationalism(2), 0.0);
    }

    /// The roll days (§3.1): ID 52 (Spain in the game) rolls on day 4 and
    /// 18 of the month (the 5th and the 19th), ID 14 on days 0, 14, 28;
    /// nobody on the 31st.
    #[test]
    fn roll_days() {
        let days = |id: u32| -> Vec<u8> {
            (1..=31)
                .filter(|&d| Revolts::rolls_on(GameDate::new(1936, 1, d), id))
                .collect()
        };
        assert_eq!(days(52), [5, 19]);
        assert_eq!(days(14), [1, 15, 29]);
        assert_eq!(days(343), [8, 22]);
        assert_eq!(days(13), [2, 16, 30]);
        assert!(!Revolts::rolls_on(GameDate::new(1936, 1, 31), 41));
        let mut w = world();
        assert_eq!(w.country_id(REBELS), 343);
        assert_eq!(w.country_id("GER"), 3, "the game's table");
        assert_eq!(w.country_id("SPR"), 52);
        w.country_ids.insert("GER".into(), 7);
        assert_eq!(w.country_id("GER"), 7);
    }

    /// `rand() % 200 < r` three times over 15-bit numbers: the share of
    /// hits is `(163 · r + min(r, 168)) / 32768` per draw (12.5 % in all
    /// at 100, 3.4e−6 at 3, 6.2e−4 at 17); 200 always hits.
    #[test]
    fn roll_odds() {
        let per_draw = |r: u32| (0..32768u32).filter(|x| x % 200 < r).count() as f64 / 32768.0;
        for r in [3, 17, 100, 168, 199] {
            assert_eq!(per_draw(r), f64::from(163 * r + r.min(168)) / 32768.0);
        }
        assert!((per_draw(100).powi(3) - 0.1254).abs() < 1e-4);
        assert!((per_draw(3).powi(3) - 3.385e-6).abs() < 1e-8);
        assert!((per_draw(17).powi(3) - 6.16e-4).abs() < 1e-5);
        assert_eq!(per_draw(200), 1.0);
        // The draws in a seeded run land near the odds.
        let mut rng = Rng::new(7);
        let n = 200_000;
        let hits = (0..n)
            .filter(|_| (0..3).all(|_| rng.rand15() % 200 < 100))
            .count();
        assert!((hits as f64 / f64::from(n) - per_draw(100).powi(3)).abs() < 0.005);
    }

    /// With a risk of 200 every roll hits: rebels rise in the empty
    /// province and take it from Germany, but a province occupied by
    /// Germany goes back to Poland. Provinces that changed hands in the
    /// last 15 days do not roll; a country with one province does not.
    #[test]
    fn rolls_raise_rebels() {
        let ctx = ctx();
        let mut w = world();
        let mut rng = Rng::new(1);
        for p in [1, 2] {
            w.province_risk.entry(p).or_default().risk = 200;
        }
        // GER owns nothing: no roll; nor with 1 alone.
        assert!(w.revolt_rolls(&ctx, "GER", 0, &mut rng).is_empty());
        w.owner.insert(7, "GER".into());
        assert!(w.revolt_rolls(&ctx, "GER", 0, &mut rng).is_empty());
        w.controller.insert(5, "GER".into());
        w.control_dates.insert(5, w.date);
        w.province_risk.entry(5).or_default().risk = 200;
        assert_eq!(w.revolt_rolls(&ctx, "GER", 0, &mut rng), [1]);
        // GER's province 1 is free again, for Poland; rebels stand in it.
        assert_eq!(w.controller[&1], "POL");
        let s = w.units.len() - 1;
        let u = &w.units[s];
        assert_eq!((u.owner.as_str(), u.unit.location), (REBELS, Some(1)));
        assert_eq!(u.unit.divisions[0].kind, "militia");
        assert_eq!(u.unit.divisions[0].strength, Some(100.0));
        assert!(w.at_war(REBELS, "POL") && w.at_war("GER", REBELS));
        // Poland's own province 2 falls to the rebels; 4 has a garrison.
        w.province_risk.entry(4).or_default().risk = 200;
        stack(&mut w, "POL", 4, &[division("garrison", 100.0, None)]);
        let risen = w.revolt_rolls(&ctx, "POL", 0, &mut rng);
        assert_eq!(risen, [2, 4]);
        assert_eq!(w.controller[&2], REBELS);
        assert_eq!(w.controller[&4], "POL");
        // A day later 1 (freed yesterday) does not roll; 2 is the
        // rebels'.
        w.date = GameDate::new(1939, 3, 2);
        assert_eq!(w.days_since_control(1), Some(1));
        assert_eq!(w.revolt_rolls(&ctx, "POL", 0, &mut rng), [4]);
        w.date = GameDate::new(1939, 3, 16);
        assert_eq!(w.revolt_rolls(&ctx, "POL", 0, &mut rng), [1, 4]);
    }

    /// `mod[17..=20]`: infantry always, the controller's newest model,
    /// strength drawn within 30..=60.
    #[test]
    fn rebel_divisions_follow_the_mod_values() {
        let ctx = ctx();
        let mut w = world();
        w.params.rebel_infantry = 100;
        w.params.rebel_tech_level = 0;
        w.params.rebel_min_str = 30.0;
        w.params.rebel_max_str = 60.0;
        w.countries
            .get_mut("POL")
            .unwrap()
            .newest_models
            .insert("infantry".into(), 1);
        let mut rng = Rng::new(3);
        // Poland keeps 2 (its garrison): the model is Poland's.
        stack(&mut w, "POL", 2, &[division("garrison", 100.0, None)]);
        for _ in 0..20 {
            let s = w.spawn_rebel(&ctx, 2, &mut rng).unwrap();
            let d = &w.units[s].unit.divisions[0];
            assert_eq!((d.kind.as_str(), d.model), ("infantry", Some(1)));
            let str = d.strength.unwrap();
            assert!((30.0..=60.0).contains(&str), "{str}");
            assert_eq!(d.organisation, Some(30.0));
        }
        assert!(w.spawn_rebel(&ctx, 3, &mut rng).is_none());
    }

    /// §3.4: rebels holding every province of a tag's `minimum` for 90
    /// days make it a country (34 % a check), at war with the owner; their
    /// division becomes its army. Forced, it happens at once and without
    /// the war. A province rebels held long enough without units goes back
    /// to its owner.
    #[test]
    fn rebel_provinces_become_a_country() {
        let ctx = ctx();
        let mut w = world();
        w.revolt = dh_data::Revolt::parse_str(
            "MAZ = { date = { day = 0 month = january year = 1936 }
                     expirydate = { day = 29 month = december year = 1963 }
                     minimum = { 2 4 } extra = { 5 } capital = 4 }",
        );
        let mut rng = Rng::new(5);
        for p in [2, 4] {
            w.spawn_rebel(&ctx, p, &mut rng).unwrap();
        }
        assert_eq!(w.rebel_provinces("POL", false, &mut rng), None);
        w.date = GameDate::new(1939, 6, 1);
        let mut tries = 0;
        let risen = loop {
            tries += 1;
            if let Some(t) = w.rebel_provinces("POL", false, &mut rng) {
                break t;
            }
        };
        assert!(tries < 40, "{tries}");
        assert_eq!(risen, "MAZ");
        assert!(w.exists("MAZ") && w.at_war("MAZ", "POL"));
        for p in [2, 4] {
            assert_eq!(
                (w.owner[&p].as_str(), w.controller[&p].as_str()),
                ("MAZ", "MAZ")
            );
            assert_eq!(w.nationalism(p), 0.0);
        }
        // 5 was not the rebels'.
        assert_eq!(w.owner[&5], "POL");
        assert!(w.units.iter().all(|u| u.owner != REBELS));
        assert_eq!(w.countries["MAZ"].capital, Some(4));

        let mut w = world();
        w.revolt = dh_data::Revolt::parse_str("MAZ = { minimum = { 2 } }");
        w.spawn_rebel(&ctx, 2, &mut rng).unwrap();
        assert_eq!(
            w.rebel_provinces("POL", true, &mut rng).as_deref(),
            Some("MAZ")
        );
        assert!(w.exists("MAZ") && !w.at_war("MAZ", "POL"));

        let mut w = world();
        w.params.rebel_return_months = 2;
        let s = w.spawn_rebel(&ctx, 2, &mut rng).unwrap();
        w.date = GameDate::new(1939, 6, 1);
        assert_eq!(w.rebel_provinces("POL", false, &mut rng), None);
        assert_eq!(w.controller[&2], REBELS);
        w.destroy_stack(s);
        w.rebel_provinces("POL", false, &mut rng);
        assert_eq!(w.controller[&2], "POL");
    }

    /// The system: risks at the start and every day, rolls on the
    /// country's days only.
    #[test]
    fn the_system_runs_daily() {
        let ctx = Arc::new(ctx());
        let mut w = world();
        // GER owns and holds 5 too: it exists and holds two provinces.
        w.owner.insert(5, "GER".into());
        w.controller.insert(5, "GER".into());
        w.set_nationalism(2, 1.0);
        let mut sim = crate::Simulation::new(w, 9);
        sim.add_system(Revolts::new(ctx));
        sim.run_hours(1);
        assert_eq!(sim.world.revolt_risk(1), 13);
        // Past 200 every draw hits (the cap raised for it).
        sim.world.params.max_revolt_risk = 300.0;
        sim.world.countries.get_mut("GER").unwrap().dissent = 250.0;
        sim.run_hours(23);
        assert_eq!(sim.world.revolt_risk(1), 263);
        assert_eq!(sim.world.country_id("GER"), 3);
        sim.run_days(60);
        // 1 April and 1 May took 0.125 each.
        assert_eq!(sim.world.nationalism(2), 0.75);
        // GER (ID 3) rolls on the 12th: rebels free 1 for Poland and take 5.
        let r = sim.system::<Revolts>().unwrap();
        let day = GameDate::new(1939, 3, 12);
        assert_eq!(r.uprisings, [(day, 1), (day, 5)]);
        assert_eq!(sim.world.controller[&1], "POL");
        assert_eq!(sim.world.controller[&5], REBELS);
    }
}
