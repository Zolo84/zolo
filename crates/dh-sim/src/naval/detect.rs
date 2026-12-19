//! Who sees whom at sea and who attacks (`re/naval` §3.2, §3.3, §1.2).
//!
//! Every hour each free fleet in a sea zone tries to join a naval battle
//! there or to start one with each enemy fleet of the zone in turn: it
//! must spot it — one roll in 10 000 per pair of ships, the first success
//! ends the search — and be ready to attack it ([`super::fleet`]).
//! Missions, convoy raids and anti-submarine patrols are not modelled, so
//! every fleet looks by day and by night with the factors of a fleet
//! without a mission.

use super::fleet::{self, is_sub};
use super::rand;
use crate::movement::MoveContext;
use crate::{Rng, World};
use dh_data::{Branch, Weather};

/// Moving fleets are harder to spot than fleets standing still (`0x5180D0`).
const STANDING: f32 = 0.5;
const MOVING: f32 = 1.0 / 3.0;

impl World {
    /// Whether stack `u` takes part in a naval battle.
    pub fn in_naval_battle(&self, u: usize) -> bool {
        self.naval_battles
            .iter()
            .any(|b| b.sides.iter().any(|s| s.base.stacks.contains(&u)))
    }

    /// Whether a fleet of `tag` may enter or pass through the coastal
    /// province `p` (assumed for the checks of base owners the game makes
    /// when it routes a real unit, map-distances.md §7.2): its own,
    /// allied, or one it has military access to.
    pub fn can_use_port(&self, tag: &str, p: u32) -> bool {
        self.controller
            .get(&p)
            .is_some_and(|c| c == tag || self.diplomacy.allied(tag, c) || self.has_access(tag, c))
    }

    /// A fleet that looks for battles this hour (`0x51E730` → `0x5AFA70`):
    /// it has ships, stands in water, is not withdrawing and is not in a
    /// naval battle.
    pub fn free_fleet(&self, ctx: &MoveContext, u: usize) -> bool {
        let unit = &self.units[u];
        unit.unit.branch == Branch::Naval
            && !unit.unit.divisions.is_empty()
            && !unit.retreating
            && unit
                .unit
                .location
                .and_then(|p| ctx.province(p))
                .is_some_and(|i| i.is_water())
            && !self.in_naval_battle(u)
    }

    /// The real types of a stack's ships.
    pub(crate) fn ship_classes(&self, ctx: &MoveContext, u: usize) -> Vec<usize> {
        self.units[u]
            .unit
            .divisions
            .iter()
            .map(|d| ctx.units.real_type(&d.kind))
            .collect()
    }

    /// Whether fleet `a` attacks fleet `b` (`0x518550`): their countries
    /// are at war and `a`'s role and numbers allow it ([`fleet::ready_to_attack`]).
    pub fn ready_to_attack(&self, ctx: &MoveContext, a: usize, b: usize) -> bool {
        if !self.at_war(self.units[a].controller(), self.units[b].controller()) {
            return false;
        }
        let (ca, cb) = (self.ship_classes(ctx, a), self.ship_classes(ctx, b));
        fleet::ready_to_attack(
            fleet::fleet_role(&ca),
            ca.len(),
            fleet::fleet_role(&cb),
            cb.len(),
        )
    }

    /// Whether fleet `s` spots stack `e` (`0x5180D0`, §3.2). A stack that
    /// is no fleet, withdraws, belongs to a friend of `s`'s owner, or —
    /// when `fighting_counts` (the game's flag 0) — is in a naval battle,
    /// is seen anyway, without a roll. Otherwise every pair of an enemy
    /// ship and one of `s`'s gets one roll in 10 000 against
    /// `detection · visibility`, halved (enemy standing) or a third
    /// (moving), times the country's naval-detection minister factor and
    /// the weather where the enemy is (rain, snow ½; storm, blizzard ⅒),
    /// at least 1; fleets of submarines only are spotted at `combat[141]`.
    /// Countries whose friendly and enemy detection chances
    /// (`country[17]` + `country[18]`) add up to more than 120 see 1 %
    /// better per point (not on submarines, nor by submarines).
    pub fn naval_detects(
        &self,
        ctx: &MoveContext,
        s: usize,
        e: usize,
        fighting_counts: bool,
        rng: &mut Rng,
    ) -> bool {
        let (su, eu) = (&self.units[s], &self.units[e]);
        // `0x523830`: seen anyway. (Bombarding and landing stacks are not
        // modelled.)
        if eu.unit.branch != Branch::Naval
            || eu.retreating
            || (fighting_counts && self.in_naval_battle(e))
            || self.diplomacy.allied(&su.owner, &eu.owner)
        {
            return true;
        }
        self.detection_odds(ctx, s, e)
            .into_iter()
            .any(|odds| (rand(rng, 10_000) as f32) < odds)
    }

    /// The chance in 10 000 of each roll [`World::naval_detects`] makes, in
    /// the game's order (enemy ships outside, `s`'s ships inside), rounded
    /// half to even; none when either stack has no ships.
    pub fn detection_odds(&self, ctx: &MoveContext, s: usize, e: usize) -> Vec<f32> {
        let (su, eu) = (&self.units[s], &self.units[e]);
        let p = &self.params;
        let i = p.friendly_detection + p.enemy_detection - 120.0;
        let f_i = if i > 0.0 { 1.0 + 0.01 * i } else { 1.0 };
        let stats = |d| ctx.units.division_stats(d);
        let e_classes = self.ship_classes(ctx, e);
        let s_classes = self.ship_classes(ctx, s);
        let sub_e = !e_classes.is_empty() && e_classes.iter().all(|&c| is_sub(c));
        let moving = if eu.route.is_empty() {
            STANDING
        } else {
            MOVING
        };
        let minister = self
            .countries
            .get(su.controller())
            .map_or(1.0, |c| c.ministers.naval_detection);
        let weather = match eu.unit.location.map(|l| self.weather_at(l)) {
            Some(Weather::Raining | Weather::Snowing) => 0.5,
            Some(Weather::Storm | Weather::Blizzard) => 0.1,
            _ => 1.0,
        };
        let mut odds = Vec::new();
        for (ed, &ec) in eu.unit.divisions.iter().zip(&e_classes) {
            let vis = stats(ed).map_or(0.0, |st| st.get("visibility") as f32);
            let vis_i = vis * f_i;
            for (sd, &sc) in su.unit.divisions.iter().zip(&s_classes) {
                let st = stats(sd);
                let get = |k: &str| st.as_ref().map_or(0.0, |st| st.get(k) as f32);
                let mut det = if is_sub(ec) {
                    get("subdetectioncapability") * vis
                } else {
                    get("surfacedetectioncapability") * if is_sub(sc) { vis } else { vis_i }
                };
                det *= moving;
                det *= minister;
                det *= weather;
                if sub_e {
                    det *= p.sub_detection;
                }
                odds.push(det.max(1.0).round_ties_even());
            }
        }
        odds
    }
}
