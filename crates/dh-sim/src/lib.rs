//! Deterministic simulation core.
//!
//! The original engine advances the world in one-hour ticks; daily and monthly
//! logic (production, events, politics) hangs off day boundaries. Game rules are
//! added as [`System`]s as they are reverse engineered, so each one can be
//! tested in isolation against recorded behaviour of the original game.

pub mod ai_files;
pub mod ai_production;
pub mod attrition;
pub mod battle;
pub mod cabinet;
pub mod combat;
pub mod consumption;
pub mod country_ids;
pub mod deploy;
pub mod dig_in;
pub mod diplomacy;
pub mod economy;
pub mod events;
pub mod leaders;
pub mod logistics;
pub mod march;
pub mod military_ai;
pub mod ministers;
pub mod movement;
pub mod naval;
pub mod org;
pub mod params;
pub mod production;
pub mod reinforce;
pub mod research;
pub mod revolt;
pub mod rng;
pub mod supply;
pub mod weather;
pub mod world;

pub use attrition::Attrition;
pub use battle::{ActiveEvent, Battle, BattleSide, CombatEvent, Engage};
pub use combat::Combat;
pub use deploy::Deployment;
pub use dig_in::DigIn;
pub use diplomacy::{Message, Side, WarFlags};
pub use economy::Economy;
pub use events::Events;
pub use leaders::LeaderState;
pub use logistics::Logistics;
pub use ministers::MinisterModifiers;
pub use naval::{NavalBattle, NavalWarfare};
pub use org::OrgRegain;
pub use params::Params;
pub use production::{QueueItem, Undeployed};
pub use reinforce::Reinforce;
pub use research::Research;
pub use revolt::Revolts;
pub use rng::Rng;
pub use weather::WeatherSystem;
pub use world::{Country, IcSliders, UnitState, World};

use dh_data::GameDate;

/// Access to a [`System`] as its concrete type ([`Simulation::system`]).
pub trait AsAny {
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl<T: std::any::Any> AsAny for T {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// A piece of game logic driven by the clock.
pub trait System: AsAny {
    fn name(&self) -> &str;
    fn on_hour(&mut self, _world: &mut World, _rng: &mut Rng) {}
    fn on_day(&mut self, _world: &mut World, _rng: &mut Rng) {}
}

pub struct Simulation {
    pub world: World,
    pub rng: Rng,
    systems: Vec<Box<dyn System>>,
}

impl Simulation {
    pub fn new(world: World, seed: u64) -> Self {
        Simulation {
            world,
            rng: Rng::new(seed),
            systems: Vec::new(),
        }
    }

    pub fn add_system(&mut self, system: impl System + 'static) {
        self.systems.push(Box::new(system));
    }

    /// The first added system of type `T`.
    pub fn system<T: System + 'static>(&self) -> Option<&T> {
        self.systems
            .iter()
            .find_map(|s| s.as_ref().as_any().downcast_ref())
    }

    pub fn system_mut<T: System + 'static>(&mut self) -> Option<&mut T> {
        self.systems
            .iter_mut()
            .find_map(|s| s.as_mut().as_any_mut().downcast_mut())
    }

    pub fn date(&self) -> GameDate {
        self.world.date
    }

    /// Advances one hour.
    pub fn tick(&mut self) {
        self.world.date = self.world.date.add_hours(1);
        self.world.hour += 1;
        for s in &mut self.systems {
            s.on_hour(&mut self.world, &mut self.rng);
        }
        if self.world.date.hour == 0 {
            for s in &mut self.systems {
                s.on_day(&mut self.world, &mut self.rng);
            }
        }
    }

    pub fn run_hours(&mut self, hours: u32) {
        for _ in 0..hours {
            self.tick();
        }
    }

    pub fn run_days(&mut self, days: u32) {
        self.run_hours(days * 24);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DayCounter(u32);

    impl System for DayCounter {
        fn name(&self) -> &str {
            "day-counter"
        }
        fn on_day(&mut self, world: &mut World, _rng: &mut Rng) {
            self.0 += 1;
            world.flags.insert(format!("day{}", self.0), 1);
        }
    }

    #[test]
    fn days_fire_on_midnight() {
        let mut sim = Simulation::new(World::empty(GameDate::new(1936, 1, 1)), 1);
        sim.add_system(DayCounter(0));
        sim.run_hours(23);
        assert!(sim.world.flags.is_empty());
        sim.run_days(366);
        assert_eq!(sim.date().to_string(), "1937-01-01 23:00");
        assert!(sim.world.flags.contains_key("day366"));
        assert!(!sim.world.flags.contains_key("day367"));
    }
}
