//! The `front`, `garrison` and `military` AI-file blocks beyond the production
//! planner's fields: the front AI's settings.
//!
//! The AI file's `front = { … }` block, `garrison = { … }` block and the
//! `military` scalars that belong to them (as written by the vanilla
//! `ai/default.ai`). The parser keeps keys in the order they were written —
//! the order matters wherever the engine reads a block by position.

use crate::ai::{atoi, float};
use dh_text::{Block, Item, Value};
use std::collections::BTreeMap;

/// `distrib_vs_ai` / `distrib_vs_human`: how the AI spreads its troops
/// over its fronts (`F+0x88` / `F+0x8C`). The discriminants are the numbers
/// the front parser (`0x6C0340`) stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Distrib {
    #[default]
    Even = 0,
    Reactive = 1,
    Defensive = 2,
    /// `offensive` — and any other word: the parser checks only the four
    /// others, so everything else lands here.
    Offensive = 3,
    OpDefensive = 4,
}

impl Distrib {
    fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "even" => Distrib::Even,
            "reactive" => Distrib::Reactive,
            "defensive" => Distrib::Defensive,
            "op_defensive" => Distrib::OpDefensive,
            _ => Distrib::Offensive,
        }
    }
}

/// A block read twice: as a map of its keys, and as the list of them in
/// file order. A repeated key is taken at its **first** value — the
/// engine's field scans (`resolve`, `get`) stop at the first match.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    map: BTreeMap<String, Value>,
    order: Vec<String>,
    /// Every field in file order, repeats included.
    all: Vec<(String, Value)>,
}

impl Fields {
    pub fn read(block: &Block) -> Self {
        let mut f = Fields::default();
        for item in &block.items {
            if let Item::Field(field) = item {
                let key = field.key.to_ascii_lowercase();
                f.all.push((key.clone(), field.value.clone()));
                if let std::collections::btree_map::Entry::Vacant(e) = f.map.entry(key.clone()) {
                    f.order.push(key);
                    e.insert(field.value.clone());
                }
            }
        }
        f
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(key)
    }

    /// Every value written for `key`, in file order (repeats included —
    /// lists the engine walks whole, like `enemy_handicap`).
    pub fn all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
        self.all
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn f32(&self, key: &str) -> Option<f32> {
        self.get(key).map(float)
    }

    pub fn i32(&self, key: &str) -> Option<i32> {
        self.get(key).map(|v| int_of(v) as i32)
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key)
            .and_then(Value::as_scalar)
            .map(|s| s.as_str().eq_ignore_ascii_case("yes"))
    }

    pub fn word(&self, key: &str) -> Option<String> {
        self.get(key)
            .and_then(Value::as_scalar)
            .map(|s| s.as_str().to_ascii_lowercase())
    }

    pub fn block(&self, key: &str) -> Option<&Block> {
        self.get(key).and_then(Value::as_block)
    }

    /// A `{ TAG = n … }` or `{ prov = n … }` block (the keys upper-cased,
    /// the numbers as the engine's `atoi`).
    pub fn map(&self, key: &str) -> BTreeMap<String, Value> {
        self.block(key)
            .map(|b| {
                let mut out = BTreeMap::new();
                for f in b.fields() {
                    out.insert(f.key.to_ascii_uppercase(), f.value.clone());
                }
                out
            })
            .unwrap_or_default()
    }

    pub fn map_f32(&self, key: &str) -> BTreeMap<String, f32> {
        self.map(key)
            .iter()
            .map(|(k, v)| (k.clone(), float(v)))
            .collect()
    }

    pub fn map_i32(&self, key: &str) -> BTreeMap<String, i32> {
        self.map(key)
            .iter()
            .map(|(k, v)| (k.clone(), int_of(v) as i32))
            .collect()
    }

    /// The keys in file order, each with the first value written for it.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.order.iter().map(|k| (k.as_str(), &self.map[k]))
    }

    /// Keys not named in `known` (for warnings).
    pub fn unknown<'a>(&'a self, known: &'a [&'a str]) -> impl Iterator<Item = &'a str> + 'a {
        self.order
            .iter()
            .map(String::as_str)
            .filter(move |k| !known.contains(k))
    }
}

fn int_of(v: &Value) -> i64 {
    v.as_scalar().map_or(0, |s| atoi(s.as_str()))
}

/// The `front = { … }` block: the front AI's settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrontAi {
    /// 0–3, how far the AI pushes beyond the odds it likes; a number
    /// outside 0–3 is ignored.
    pub recklessness: i32,
    pub distrib_vs_ai: Distrib,
    pub distrib_vs_human: Distrib,
    /// Days to wait for reinforcements before attacking.
    pub enemy_reinf_days: i32,
    /// Share of the troops kept out of the fronts.
    pub reserve_prop: f32,
    /// `support_defense_prop` (`F+0x60`): not in `ai/default.ai`.
    pub support_defense_prop: Option<f32>,
    /// `largefort` / `smallfort` (`F+0x38` / `F+0x3C`): fort weights of
    /// the combat estimation, not in `ai/default.ai`.
    pub largefort: Option<f32>,
    pub smallfort: Option<f32>,
    /// `front_leader_home` / `front_leader_overseas` (`F+0xC6` / `F+0xCA`,
    /// tokens 0x683 / 0x684, integers): weights of choosing the theatre's
    /// front leader at home or overseas (military-ai.md §12); written only
    /// by two Darkest Hour Full files.
    pub front_leader_home: Option<i32>,
    pub front_leader_overseas: Option<i32>,
    pub panic_ratio_vs_ai: f32,
    pub panic_ratio_vs_human: f32,
    /// Odds (attack strength ÷ defence) the front AI looks for, may refuse
    /// below, and reinforces or withdraws by.
    pub base_attack_odds: f32,
    pub min_attack_odds: f32,
    pub max_attack_odds: f32,
    pub reinforce_odds: f32,
    pub withdraw_odds: f32,
    pub weights: CombatWeights,
    /// `province_priorities { prov = n }` (`F+0x94`).
    pub province_priorities: BTreeMap<String, Value>,
    /// The per-country `enemy_handicap` and `passivity` blocks.
    pub enemy_handicap: Fields,
    pub passivity: Fields,
    /// Every key of the block, in file order.
    pub other: Fields,
}

/// The multipliers of the front AI's combat estimation (`front { … }`).
#[derive(Debug, Clone, PartialEq)]
pub struct CombatWeights {
    /// `strength`, `organisation`, `soft_attack`, `hard_attack`,
    /// `ground_defense`, `dig_in` (against a defender).
    pub strength: f32,
    pub organisation: f32,
    pub soft_attack: f32,
    pub hard_attack: f32,
    pub ground_defense: f32,
    pub dig_in: f32,
    /// `occupied`, `owned`.
    pub occupied: f32,
    pub owned: f32,
    /// `frozen_attack`, `snow_attack`, `blizzard_attack`, `storm_attack`,
    /// `muddy_attack`.
    pub frozen_attack: f32,
    pub snow_attack: f32,
    pub blizzard_attack: f32,
    pub storm_attack: f32,
    pub muddy_attack: f32,
    /// `jungle_attack`, `mountain_attack`, `swamp_attack`, `forest_attack`,
    /// `hill_attack`, `urban_attack`, `river`.
    pub jungle_attack: f32,
    pub mountain_attack: f32,
    pub swamp_attack: f32,
    pub forest_attack: f32,
    pub hill_attack: f32,
    pub urban_attack: f32,
    pub river: f32,
}

impl Default for CombatWeights {
    fn default() -> Self {
        CombatWeights {
            strength: 1.0,
            organisation: 1.0,
            soft_attack: 1.0,
            hard_attack: 1.0,
            ground_defense: 1.0,
            dig_in: 1.0,
            occupied: 0.7,
            owned: 0.7,
            frozen_attack: 1.0,
            snow_attack: 1.0,
            blizzard_attack: 1.0,
            storm_attack: 1.0,
            muddy_attack: 1.0,
            jungle_attack: 1.0,
            mountain_attack: 1.0,
            swamp_attack: 1.0,
            forest_attack: 1.0,
            hill_attack: 1.0,
            urban_attack: 1.0,
            river: 1.0,
        }
    }
}

macro_rules! set_f32 {
    ($dst:expr, $f:expr, $($k:literal => $field:ident),* $(,)?) => {
        $(if let Some(x) = $f.f32($k) { $dst.$field = x; })*
    };
}

macro_rules! set_i32 {
    ($dst:expr, $f:expr, $($k:literal => $field:ident),* $(,)?) => {
        $(if let Some(x) = $f.i32($k) { $dst.$field = x; })*
    };
}

impl CombatWeights {
    pub const KEYS: [&'static str; 20] = [
        "strength",
        "organisation",
        "soft_attack",
        "hard_attack",
        "ground_defense",
        "dig_in",
        "occupied",
        "owned",
        "frozen_attack",
        "snow_attack",
        "blizzard_attack",
        "storm_attack",
        "muddy_attack",
        "jungle_attack",
        "mountain_attack",
        "swamp_attack",
        "forest_attack",
        "hill_attack",
        "urban_attack",
        "river",
    ];

    fn apply(&mut self, f: &Fields) {
        set_f32!(
            self, f,
            "strength" => strength,
            "organisation" => organisation,
            "soft_attack" => soft_attack,
            "hard_attack" => hard_attack,
            "ground_defense" => ground_defense,
            "dig_in" => dig_in,
            "occupied" => occupied,
            "owned" => owned,
            "frozen_attack" => frozen_attack,
            "snow_attack" => snow_attack,
            "blizzard_attack" => blizzard_attack,
            "storm_attack" => storm_attack,
            "muddy_attack" => muddy_attack,
            "jungle_attack" => jungle_attack,
            "mountain_attack" => mountain_attack,
            "swamp_attack" => swamp_attack,
            "forest_attack" => forest_attack,
            "hill_attack" => hill_attack,
            "urban_attack" => urban_attack,
            "river" => river,
        );
    }
}

impl FrontAi {
    const SCALAR_KEYS: [&'static str; 18] = [
        "recklessness",
        "front_leader_home",
        "front_leader_overseas",
        "support_defense_prop",
        "largefort",
        "smallfort",
        "distrib_vs_ai",
        "distrib_vs_human",
        "enemy_reinf_days",
        "reserve_prop",
        "panic_ratio_vs_ai",
        "panic_ratio_vs_human",
        "base_attack_odds",
        "min_attack_odds",
        "max_attack_odds",
        "reinforce_odds",
        "withdraw_odds",
        "enemy_handicap",
    ];

    /// Reads one `front { … }` block over the current values (`0x6C0340`).
    pub fn apply(&mut self, block: &Block) {
        let f = Fields::read(block);
        set_i32!(self, f, "enemy_reinf_days" => enemy_reinf_days);
        for (key, dst) in [
            ("front_leader_home", &mut self.front_leader_home),
            ("front_leader_overseas", &mut self.front_leader_overseas),
        ] {
            if let Some(x) = f.i32(key) {
                *dst = Some(x);
            }
        }
        if let Some(x) = f.i32("recklessness").filter(|x| (0..=3).contains(x)) {
            self.recklessness = x;
        }
        for (key, dst) in [
            ("support_defense_prop", &mut self.support_defense_prop),
            ("largefort", &mut self.largefort),
            ("smallfort", &mut self.smallfort),
        ] {
            if let Some(x) = f.f32(key) {
                *dst = Some(x);
            }
        }
        for (key, dst) in [
            ("distrib_vs_ai", &mut self.distrib_vs_ai),
            ("distrib_vs_human", &mut self.distrib_vs_human),
        ] {
            if let Some(w) = f.word(key) {
                *dst = Distrib::parse(&w);
            }
        }
        set_f32!(
            self, f,
            "reserve_prop" => reserve_prop,
            "panic_ratio_vs_ai" => panic_ratio_vs_ai,
            "panic_ratio_vs_human" => panic_ratio_vs_human,
            "base_attack_odds" => base_attack_odds,
            "min_attack_odds" => min_attack_odds,
            "max_attack_odds" => max_attack_odds,
            "reinforce_odds" => reinforce_odds,
            "withdraw_odds" => withdraw_odds,
        );
        self.weights.apply(&f);
        if f.block("province_priorities").is_some() {
            self.province_priorities = f.map("province_priorities");
        }
        // A list replaces its old numbers.
        for (key, dst) in [
            ("enemy_handicap", &mut self.enemy_handicap),
            ("passivity", &mut self.passivity),
        ] {
            if let Some(b) = f.block(key) {
                *dst = Fields::read(b);
            }
        }
        self.other = f;
    }

    /// Keys of the block this type models (`enemy_handicap`, `passivity` and
    /// the combat weights included).
    pub fn known_keys() -> Vec<&'static str> {
        let mut k = Self::SCALAR_KEYS.to_vec();
        k.extend(["passivity", "province_priorities"]);
        k.extend(CombatWeights::KEYS);
        k
    }
}

/// The `garrison = { … }` block.
#[derive(Debug, Clone, PartialEq)]
pub struct GarrisonAi {
    /// `defend_overseas_beaches = yes` (the vanilla files' value).
    pub defend_overseas_beaches: bool,
    pub home_multiplier: f32,
    pub overseas_multiplier: f32,
    pub home_peace_cap: i32,
    pub war_zone_odds: f32,
    pub key_point_prio_mult: f32,
    pub revolt_risk_mult: f32,
    /// `reserves` (`G+0x0E`): not in `ai/default.ai` (others write 0–80).
    pub reserves: Option<i32>,
    /// `beach`, `capital`, `human_border`, `war_target`,
    /// `opposing_alliance`, `claim_threat`, `unstable_border`.
    pub priorities: BTreeMap<String, i32>,
    /// `country_priorities`, `ignore`, `province_priorities` and
    /// `area_multiplier` (`{ TAG = n }` / `{ prov = n }`).
    pub country_priorities: BTreeMap<String, Value>,
    pub ignore: BTreeMap<String, Value>,
    pub province_priorities: BTreeMap<String, Value>,
    pub area_multiplier: BTreeMap<String, Value>,
    pub other: Fields,
}

impl Default for GarrisonAi {
    fn default() -> Self {
        let priorities = [
            ("beach", 10),
            ("capital", 40),
            ("human_border", 0),
            ("war_target", 50),
            ("opposing_alliance", 50),
            ("claim_threat", 0),
            ("unstable_border", 0),
        ];
        GarrisonAi {
            defend_overseas_beaches: true,
            home_multiplier: 1.0,
            overseas_multiplier: 0.5,
            home_peace_cap: 100,
            war_zone_odds: 2.0,
            key_point_prio_mult: 1.0,
            revolt_risk_mult: 1.0,
            reserves: None,
            priorities: priorities
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            country_priorities: BTreeMap::new(),
            ignore: BTreeMap::new(),
            province_priorities: BTreeMap::new(),
            area_multiplier: BTreeMap::new(),
            other: Fields::default(),
        }
    }
}

impl GarrisonAi {
    pub const PRIORITY_KEYS: [&'static str; 7] = [
        "beach",
        "capital",
        "human_border",
        "war_target",
        "opposing_alliance",
        "claim_threat",
        "unstable_border",
    ];

    pub const KEYS: [&'static str; 19] = [
        "defend_overseas_beaches",
        "reserves",
        "home_multiplier",
        "overseas_multiplier",
        "home_peace_cap",
        "war_zone_odds",
        "key_point_prio_mult",
        "revolt_risk_mult",
        "beach",
        "capital",
        "human_border",
        "war_target",
        "opposing_alliance",
        "claim_threat",
        "unstable_border",
        "country_priorities",
        "ignore",
        "province_priorities",
        "area_multiplier",
    ];

    pub fn apply(&mut self, block: &Block) {
        let f = Fields::read(block);
        if let Some(b) = f.bool("defend_overseas_beaches") {
            self.defend_overseas_beaches = b;
        }
        set_f32!(
            self, f,
            "home_multiplier" => home_multiplier,
            "overseas_multiplier" => overseas_multiplier,
            "war_zone_odds" => war_zone_odds,
            "key_point_prio_mult" => key_point_prio_mult,
            "revolt_risk_mult" => revolt_risk_mult,
        );
        if let Some(x) = f.i32("home_peace_cap") {
            self.home_peace_cap = x;
        }
        if let Some(x) = f.i32("reserves") {
            self.reserves = Some(x);
        }
        for k in Self::PRIORITY_KEYS {
            if let Some(x) = f.i32(k) {
                self.priorities.insert(k.to_owned(), x);
            }
        }
        for (k, dst) in [
            ("country_priorities", &mut self.country_priorities),
            ("ignore", &mut self.ignore),
            ("province_priorities", &mut self.province_priorities),
            ("area_multiplier", &mut self.area_multiplier),
        ] {
            if f.block(k).is_some() {
                *dst = f.map(k);
            }
        }
        self.other = f;
    }

    /// A `garrison` priority number (`beach`, `capital`, …); a key the file
    /// does not write keeps its default.
    pub fn priority(&self, key: &str) -> i32 {
        self.priorities.get(key).copied().unwrap_or(0)
    }
}

/// The front AI's settings from the top level of an AI file
/// (`max_front_ratio`, the garrison shares, …), read by `0x6B3890`. The
/// `military` block's parser does not know these keys: written there, they
/// are skipped.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MilitaryFront {
    /// `max_front_ratio` (`A+0xE0`).
    pub max_front_ratio: Option<f32>,
    /// `max_front_ratios { TAG = n }`.
    pub max_front_ratios: BTreeMap<String, f32>,
    pub max_garrison_prop: Option<f32>,
    pub min_garrison_prop: Option<f32>,
    /// An integer (`A+0xD0`, `atoi`).
    pub strat_redeploy_threshold: Option<i32>,
    pub max_redeploying: Option<f32>,
    pub max_fuel_offensive: Option<f32>,
    pub exp_force_ratio: Option<f32>,
    pub exp_force_ratios: BTreeMap<String, f32>,
    pub no_exp_forces_to: Vec<String>,
    pub evac_islands: Option<bool>,
    pub use_offensive_supply: Option<bool>,
}

impl MilitaryFront {
    /// The top-level keys it reads.
    pub const KEYS: [&'static str; 12] = [
        "max_front_ratio",
        "max_redeploying",
        "max_fuel_offensive",
        "evac_islands",
        "use_offensive_supply",
        "max_front_ratios",
        "max_garrison_prop",
        "min_garrison_prop",
        "strat_redeploy_threshold",
        "exp_force_ratio",
        "exp_force_ratios",
        "no_exp_forces_to",
    ];

    /// Reads the top-level (or `military`) keys it knows.
    pub fn apply(&mut self, block: &Block) {
        let f = Fields::read(block);
        if let Some(x) = f.f32("max_front_ratio") {
            self.max_front_ratio = Some(x);
        }
        for (key, dst) in [
            ("max_front_ratios", &mut self.max_front_ratios),
            ("exp_force_ratios", &mut self.exp_force_ratios),
        ] {
            if f.block(key).is_some() {
                *dst = f.map_f32(key);
            }
        }
        for (key, dst) in [
            ("max_garrison_prop", &mut self.max_garrison_prop),
            ("min_garrison_prop", &mut self.min_garrison_prop),
            ("max_redeploying", &mut self.max_redeploying),
            ("max_fuel_offensive", &mut self.max_fuel_offensive),
            ("exp_force_ratio", &mut self.exp_force_ratio),
        ] {
            if let Some(x) = f.f32(key) {
                *dst = Some(x);
            }
        }
        if let Some(x) = f.i32("strat_redeploy_threshold") {
            self.strat_redeploy_threshold = Some(x);
        }
        for (key, dst) in [
            ("evac_islands", &mut self.evac_islands),
            ("use_offensive_supply", &mut self.use_offensive_supply),
        ] {
            if let Some(b) = f.bool(key) {
                *dst = Some(b);
            }
        }
        if let Some(b) = f.block("no_exp_forces_to") {
            self.no_exp_forces_to = b
                .values()
                .filter_map(|v| v.as_scalar())
                .map(|s| s.as_str().to_ascii_uppercase())
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dh_text::script::parse_str;

    fn block(s: &str) -> Block {
        parse_str(s).root
    }

    /// A value of a `{ TAG = n }` block as the engine's `atoi`.
    fn i32_of(v: &Value) -> i32 {
        v.as_scalar()
            .map_or(0, |s| crate::ai::atoi(s.as_str()) as i32)
    }

    #[test]
    fn vanilla_front_block() {
        let mut f = FrontAi::default();
        f.apply(&block(
            "recklessness = 1 # 0-3
             distrib_vs_ai = even
             distrib_vs_human = reactive
             enemy_reinf_days = 6
             reserve_prop = 0.1
             base_attack_odds = 1.3
             occupied = 0.8
             front_leader_home = 100
             enemy_handicap = { SOV = 1.5 }
             passivity = { }",
        ));
        assert_eq!(f.recklessness, 1);
        assert_eq!(f.distrib_vs_ai, Distrib::Even);
        assert_eq!(f.distrib_vs_human, Distrib::Reactive);
        assert_eq!(f.enemy_reinf_days, 6);
        assert_eq!(f.front_leader_home, Some(100));
        assert_eq!(f.front_leader_overseas, None);
        assert_eq!(f.reserve_prop, 0.1);
        assert_eq!(f.weights.occupied, 0.8);
        assert_eq!(f.weights.strength, 1.0, "untouched keeps its default");
        assert_eq!(f.enemy_handicap.f32("sov"), Some(1.5));
        let known = FrontAi::known_keys();
        assert_eq!(
            f.other.unknown(&known).collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn distrib_words_and_recklessness_range() {
        let mut f = FrontAi {
            distrib_vs_human: Distrib::Reactive,
            recklessness: 2,
            ..FrontAi::default()
        };
        f.apply(&block("distrib_vs_ai = odd recklessness = 4"));
        assert_eq!(f.distrib_vs_ai, Distrib::Offensive, "an unknown word is 3");
        assert_eq!(f.distrib_vs_ai as u8, 3);
        f.apply(&block("distrib_vs_ai = offensive"));
        assert_eq!(f.distrib_vs_ai as u8, 3);
        assert_eq!(f.distrib_vs_human, Distrib::Reactive, "the other stays");
        assert_eq!(f.recklessness, 2, "outside 0-3: ignored");
        f.apply(&block(
            "distrib_vs_ai = OP_DEFENSIVE distrib_vs_human = defensive recklessness = 0",
        ));
        assert_eq!(f.distrib_vs_ai as u8, 4);
        assert_eq!(f.distrib_vs_human as u8, 2);
        assert_eq!(f.recklessness, 0);
        f.apply(&block("recklessness = -1 support_defense_prop = 0.33"));
        assert_eq!(f.recklessness, 0);
        assert_eq!(f.support_defense_prop, Some(0.33));
    }

    /// A key written twice in one block is read at its first value (the
    /// engine's field scans stop at the first match). No shipped file
    /// repeats a key in the top level, `front` or `garrison`.
    #[test]
    fn a_repeated_key_is_read_at_its_first_value() {
        let f = Fields::read(&block(
            "max_front_ratio = 1.2 max_front_ratios = { } max_front_ratio = 6",
        ));
        assert_eq!(f.f32("max_front_ratio"), Some(1.2));
        assert_eq!(
            f.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            ["max_front_ratio", "max_front_ratios"]
        );
    }

    #[test]
    fn garrison_defaults_and_overrides() {
        let mut g = GarrisonAi::default();
        g.apply(&block(
            "defend_overseas_beaches = no home_multiplier = 2 beach = 0
             country_priorities = { fra = -1 } province_priorities = { 1492 = 15 }",
        ));
        assert!(!g.defend_overseas_beaches);
        assert_eq!(g.home_multiplier, 2.0);
        assert_eq!(g.priority("beach"), 0);
        assert_eq!(g.priority("capital"), 40, "untouched");
        assert_eq!(g.country_priorities.get("FRA").map(i32_of), Some(-1));
        assert_eq!(g.province_priorities.get("1492").map(i32_of), Some(15));
    }

    #[test]
    fn top_level_military_settings() {
        let mut m = MilitaryFront::default();
        m.apply(&block(
            "max_front_ratio = 1.2 max_garrison_prop = 0.30
             max_front_ratios = { TUR = 8 } no_exp_forces_to = { SOV ENG }",
        ));
        assert_eq!(m.max_front_ratio, Some(1.2));
        assert_eq!(m.max_garrison_prop, Some(0.3));
        assert_eq!(m.max_front_ratios.get("TUR"), Some(&8.0));
        assert_eq!(m.no_exp_forces_to, ["SOV", "ENG"]);
        m.apply(&block(
            "evac_islands = yes strat_redeploy_threshold = 25.9 max_redeploying = 0.25",
        ));
        assert_eq!(m.evac_islands, Some(true));
        assert_eq!(m.strat_redeploy_threshold, Some(25), "atoi");
        assert_eq!(m.max_redeploying, Some(0.25));
        assert_eq!(m.max_front_ratio, Some(1.2), "not written again: kept");
        assert_eq!(m.use_offensive_supply, None);
    }
}
