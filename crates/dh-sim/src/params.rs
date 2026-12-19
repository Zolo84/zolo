//! Game constants the simulation reads from `db/misc.txt`, by position
//! (`combat[n]` is the n-th number of the `combat` section). [`Params::default`]
//! holds the values of the shipped file; [`Params::from_misc`] takes them from
//! the install, so a mod's `misc.txt` changes them.

use dh_data::Misc;

/// A division at or below this strength is destroyed (hard-coded in the game).
pub const DESTROYED_BELOW: f32 = 0.1;
/// Divisions with less organisation do not fire (hard-coded in the game).
pub const MIN_ORG_TO_FIRE: f32 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// Land damage of a hit: `min + rand() % (range + 1)` — the ranges
    /// hold the raw `misc.txt` values; the game stores each plus one.
    pub org_min: f32, // combat[90]
    pub org_range: u32,                 // combat[91]
    pub org_range_hard_on_soft: u32,    // combat[92]
    pub str_min: f32,                   // combat[93]
    pub str_range: u32,                 // combat[94]
    pub str_range_hard_on_soft: u32,    // combat[95]
    pub org_damage: f32,                // combat[121]
    pub str_damage: f32,                // combat[125]
    pub evade_with_defences: f32,       // combat[73] × 100
    pub evade_without_defences: f32,    // combat[77] × 100
    pub ground_defence_efficiency: f32, // country[3]
    pub experience: f32,                // combat[63]
    pub multiple_combats: f32,          // combat[14]
    pub combined_arms_attack: f32,      // combat[15]
    pub combined_arms_defence: f32,     // combat[16]
    pub surprise: f32,                  // combat[17]
    pub over_command_limit: f32,        // combat[18]
    /// Per attack direction above two.
    pub envelopment: f32, // combat[21]
    pub encircled: f32,                 // combat[22]
    pub fort_per_level: f32,            // combat[23]
    pub hard_in_city: f32,              // combat[25]
    pub dissent: f32,                   // combat[26]
    pub dig_in: f32,                    // combat[38]
    pub own_terrain_trait: f32,         // combat[83]
    pub similar_terrain_trait: f32,     // combat[84]
    pub event_trait: f32,               // combat[85] × 100
    pub leader_skill: f32,              // combat[86]
    pub retreat_org: f32,               // combat[228]
    pub leader_experience: f32,         // combat[6]
    /// Attrition severity (weather.md §4.3).
    pub attrition: f32, // combat[7]
    /// Daily strength a land division loses out of supply.
    pub out_of_supply_attrition: f32, // combat[8]
    /// Divisions at or below this strength take no attrition.
    pub attrition_floor: f32, // combat[11]
    /// Land speed bonus of a leader's own terrain trait, and of
    /// WinterSpecialist in cold weather (land-movement.md §3.5).
    pub leader_move: f32, // combat[159]
    /// Land speed bonus of a similar terrain trait.
    pub leader_move_similar: f32, // combat[160]
    /// Supply efficiency a Logistics Wizard adds while it is below 1.
    pub logistics_wizard_ese: f32, // combat[161]
    /// Land speed factor out of supply (land-movement.md §3.1).
    pub out_of_supply_speed: f32, // combat[208]
    /// Land travel time factor while a division has no fuel.
    pub no_fuel_travel: f32, // combat[210]
    /// Speed of a division without fuel, when not negative (−1: off).
    pub fuel_speed: f32, // combat[211]
    /// Default combat modifiers of land divisions without supplies / fuel.
    pub no_supplies_combat: f32, // combat[27]
    pub no_fuel_combat: f32,            // combat[30]
    /// Land supply need factors: standing still, in combat.
    pub supply_idle: f32, // economy[63]
    pub supply_combat: f32,             // economy[64]
    /// Land fuel need factors: standing still, in combat.
    pub fuel_idle: f32, // economy[65]
    pub fuel_combat: f32,               // economy[66]
    /// Air supply need at its base, air and naval fuel at base / in port,
    /// naval supply in port, naval fuel idle at sea.
    pub air_supply_base: f32, // economy[67]
    pub fuel_at_base: f32,              // economy[69]
    pub naval_supply_port: f32,         // economy[71]
    pub naval_fuel_idle: f32,           // economy[73]
    /// IC to transport capacity.
    pub ic_to_tc: f32, // economy[1]
    /// IC of provinces outside the national ones: owned, not owned.
    pub non_national_ic: f32, // economy[10]
    pub non_owned_ic: f32,              // economy[11]
    /// Supply load: per occupied province; land, air, naval needs.
    pub load_occupied: f32, // economy[18]
    pub load_land: f32,                 // economy[19]
    pub load_air: f32,                  // economy[20]
    pub load_naval: f32,                // economy[21]
    /// Transport capacity modifiers every country starts with.
    pub tc_modifier: f32, // country[6]
    pub occupied_tc_modifier: f32,      // country[7]
    /// Reinforcement: manpower share, cost and time factors, and the
    /// country "repair" modifier dividing the time.
    pub reinforce_manpower: f32, // economy[35]
    pub reinforce_cost: f32,            // economy[36]
    pub reinforce_time: f32,            // economy[37]
    pub repair_modifier: f32,           // country[11]
    /// Daily economy (`economy.md`): supplies per IC on the supplies
    /// slider, the consumer-goods need divisor, money per IC on consumer
    /// goods.
    pub ic_to_supplies: f32, // economy[2]
    pub ic_to_consumer_goods: f32,      // economy[3]
    pub ic_to_money: f32,               // economy[4]
    /// Resource output of provinces outside the national ones: owned,
    /// occupied, and any of them for AI countries (−1: off).
    pub resource_non_national: f32, // economy[13]
    pub resource_occupied: f32,         // economy[14]
    pub resource_non_national_ai: f32,  // economy[15]
    /// Daily manpower per point of a province's: national, non-national;
    /// the colonial factor, the factor of overseas provinces at war (0:
    /// none), the peace and war factors, and the retired share of the pool.
    pub manpower_national: f32, // economy[26]
    pub manpower_non_national: f32,     // economy[27]
    pub manpower_colonial: f32,         // economy[28]
    pub manpower_overseas_war: f32,     // economy[30]
    pub manpower_peace: f32,            // economy[31]
    pub manpower_war: f32,              // economy[32]
    pub manpower_retired: f32,          // economy[33]
    pub max_manpower: f32,              // economy[61]
    /// Production (production.md §2.2, §3.3): the series discount never
    /// takes a unit below `1 − gearing policy + max_gearing_bonus` of the
    /// first one's time, and each finished unit adds `gearing_increment`
    /// to the gearing bonus, up to `gearing policy − max_gearing_bonus`.
    pub max_gearing_bonus: f32, // economy[8]
    pub gearing_increment: f32,         // economy[9]
    /// Friendly-province ORG regain: `min(2 · infra + bonus, cap)`
    /// (organisation.md §2, old logic).
    pub org_friendly_bonus: f32, // combat[165]
    pub org_friendly_cap: f32,          // combat[166]
    /// The newer ORG regain rules (`combat[167]` exactly 1).
    pub new_org_logic: bool, // combat[167]
    pub org_morale: f32,                // combat[168]
    /// ORG regain factor by weather 0..=6 under the newer rules.
    pub org_weather: [f32; 7], // combat[169..=175]
    /// Newer rules, land: base, no fuel, no supplies, low-ORG boost,
    /// friendly territory, on a transport, moving, retreating.
    pub org_land: [f32; 8], // combat[188..=195]
    /// Supply distance factor of ORG regain.
    pub supply_distance: f32, // economy[87]
    pub country_supply_distance: f32,   // country[10]
    /// Hourly ORG of rebels.
    pub rebel_org: f32, // mod[21]

    // Revolt risk, nationalism and rebels (`re/revolt/revolt.md` §0.2).
    /// TC load per point of a controlled province's revolt risk, × 0.01.
    pub load_partisans: f32, // economy[22]
    /// A province that changes hands outside its new owner's national ones
    /// starts with this nationalism, plus the province's manpower times
    /// the next, at most the maximum.
    pub nationalism_start: f32, // economy[42]
    pub nationalism_per_manpower: f32, // economy[43]
    pub max_nationalism: f32,          // economy[44]
    /// The base revolt risk's cap (`_ftol` when used).
    pub max_revolt_risk: f32, // economy[45]
    /// What nationalism loses every month.
    pub nationalism_decay: f32, // economy[46]
    /// Percent chance that a new rebel division is infantry, not militia
    /// (`_ftol`).
    pub rebel_infantry: i32, // mod[17]
    /// Rebels' models: −1 the first, 0 the controller's newest, `L` one of
    /// the newest `L + 1`.
    pub rebel_tech_level: i32, // mod[18]
    /// A new rebel division's strength range.
    pub rebel_min_str: f32, // mod[19]
    pub rebel_max_str: f32,            // mod[20]
    /// Additions to a revolt roll (`_ftol`): rebel-owned neighbour,
    /// occupied enemy province, mountain, hills, forest, jungle, marsh,
    /// desert, plains, urban, air or naval base.
    pub rebel_bonus: [i32; 11], // mod[22..=32]
    /// Months after which an empty rebel-held province goes back to its
    /// owner.
    pub rebel_return_months: i32, // mod[33]
    /// Starting efficiency of the `anti_partisan_duty` mission and the
    /// suppression factor it gives in the stack's own province.
    pub anti_partisan_efficiency: f32, // mission[21]
    pub anti_partisan_suppression: f32, // mission[22]
    /// Days since a province last changed controller before rebels may
    /// make it a new country ("Min. days after last province controller
    /// change … Used by revolters too").
    pub release_days: i32, // ai[30]
    /// Command limits by leader rank 0..=3; every lower rank counts as 3.
    pub land_command_limit: [u32; 4], // combat[39..=42]
    pub air_command_limit: [u32; 4],   // combat[43..=46]
    pub naval_command_limit: [u32; 4], // combat[47..=50]
    pub hq_command_factor: u32,        // combat[51]
    /// Divisions an air group holds at most ("Maximum sizes of
    /// air-stacks"; `[0xDC15D4]` in `0x49FC40`, units-events.md §2.4).
    pub max_air_stack: u32, // combat[58]
    /// Encirclement and breakthrough grow likelier when the side's stacks
    /// average more than this speed (km/h), by the bonus per km/h above it,
    /// up to the given range.
    pub event_speed_min: f32, // combat[230]
    pub event_speed_range: f32,        // combat[231]
    pub event_speed_bonus: f32,        // combat[232]
    pub event_hours: u64,              // combat[233]
    /// Damage taken during each combat event, by event: ORG and STR taken
    /// by attackers, then ORG and STR taken by defenders.
    pub event_damage: [[f32; 4]; 7], // combat[234..=261]

    // Naval combat and detection (`re/naval` §2.1).
    /// Naval multiplier for a ship over the side's best command limit.
    pub naval_over_command_limit: f32, // combat[20]
    /// Default naval combat modifiers without supplies / fuel.
    pub naval_no_supplies: f32, // combat[29]
    pub naval_no_fuel: f32, // combat[32]
    /// Per non-transport ship above two of friendly owners on the side.
    pub naval_overstacking: f32, // combat[36]
    /// Chance (percent) that a ship evades a shot while it has defences
    /// left this hour, and once they are used up.
    pub naval_evade_with_defences: f32, // combat[75] × 100
    pub naval_evade_without_defences: f32, // combat[79] × 100
    /// Per skill point of an admiral within his limit.
    pub naval_leader_skill: f32, // combat[88]
    /// Damage of one naval hit: ORG `min + rand() % (range + 1)`, likewise
    /// STR (raw `misc.txt` values; the game stores each range plus one).
    pub naval_org_min: f32, // combat[101]
    pub naval_org_range: u32, // combat[102]
    pub naval_str_min: f32, // combat[103]
    pub naval_str_range: u32, // combat[104]
    /// Percent chance of a critical hit on a ship (an integer within
    /// 0..=100) and its STR multiplier.
    pub naval_critical_chance: f32, // combat[116]
    pub naval_critical_str: f32, // combat[117]
    /// ORG and STR a ship takes from other ships, and the extra factors for
    /// submarines.
    pub naval_org_damage: f32, // combat[137]
    pub naval_str_damage: f32, // combat[138]
    pub sub_org_damage: f32, // combat[139]
    pub sub_str_damage: f32, // combat[140]
    /// Detection of fleets made only of submarines.
    pub sub_detection: f32, // combat[141]
    /// Screens-to-capitals factor of a fleet's composition (1: off).
    pub screens_ratio: f32, // combat[218]
    /// Screen or capital targeting: −1 both positionings, else a roll in
    /// `0..n` against the enemy's positioning.
    pub naval_targeting: i32, // combat[220]
    /// Positioning: daytime bonus, per skill point of the side's commander,
    /// per fleet of the side, and by composition (1 − share).
    pub positioning_day: f32, // combat[221]
    pub positioning_skill: f32, // combat[222]
    pub positioning_fleet: f32, // combat[223]
    pub positioning_composition: f32, // combat[224]
    /// Minimum and maximum positioning of every ship type at the start
    /// (`max_positioning` / `min_positioning` commands raise them).
    pub min_positioning: f32, // country[38]
    pub max_positioning: f32, // country[39]
    /// Friendly and enemy army detection chance every country starts with;
    /// naval detection gains 1 % per point their sum is above 120.
    pub friendly_detection: f32, // country[17]
    pub enemy_detection: f32, // country[18]
    /// Chance of surprise in naval battles (`surprise which = naval`).
    pub naval_surprise: f32, // country[33]

    // `country` section: every country starts with these.
    /// Divides attrition (`attrition` commands change it).
    pub country_attrition: f32, // country[8]
    pub hq_ese: f32,          // country[14]
    pub event_hq_chance: f32, // country[15]
    /// Chance of each combat event.
    pub event_chance: f32, // country[16]
    pub land_surprise: f32,   // country[32]
    pub dig_in_max: f32,      // country[44]
    pub dig_in_daily: f32,    // country[45]
    /// Manpower growth factor ("MP boost"; `relative_manpower` commands
    /// change it).
    pub relative_manpower: f32, // country[5]
    /// Energy-to-oil conversion efficiency (`industrial_multiplier which =
    /// energy_to_oil` commands set it).
    pub energy_to_oil: f32, // country[22]
    /// Output of oil, metal, energy and rare materials, money from
    /// consumer goods, supplies.
    pub oil_modifier: f32, // country[24]
    pub metal_modifier: f32,  // country[25]
    pub energy_modifier: f32, // country[26]
    pub rare_modifier: f32,   // country[27]
    pub money_modifier: f32,  // country[28]
    pub supply_modifier: f32, // country[29]
    /// Build time factors of province buildings and of convoys
    /// (`building_prod_mod` / `convoy_prod_mod` commands lower them).
    pub building_time: f32, // country[36]
    pub convoy_time: f32,     // country[37]

    /// Efficiency of amphibious assaults every country starts with
    /// (`task_efficiency` technologies raise it; not applied yet).
    pub amphibious_assault: f32, // mission[73]
    /// Research speed every country starts with (`C+0xE860`;
    /// `research_mod` commands raise it).
    pub research_modifier: f32, // country[12]

    // `research` section (research.md §0).
    /// Factor of daily progress with a blueprint, and the cap of the
    /// post-historical factor.
    pub blueprint_bonus: f32, // research[1]
    /// Per day before the historical year (negative), per day after the
    /// year following it.
    pub pre_historical: f32, // research[2]
    pub post_historical: f32, // research[3]
    /// Money a day per skill level of a working team (humans only).
    pub cost_per_skill: f32, // research[4]
    /// Research slots: at most 50 (`_ftol`), at least
    /// `min_active_teams` (at most the max), one more per
    /// `ic_per_team` base IC.
    pub max_active_teams: i32, // research[8]
    pub min_active_teams: i32, // research[9]
    pub ic_per_team: i32,     // research[10]
    /// Team skills above it are lowered to it (`0x75AEC0`).
    pub max_team_skill: f32, // research[15]
    /// A country's day starts an invention event when `rand() % 360` is
    /// at most this (`0x7008E0`, events.md §2.5).
    pub invention_events: f32, // research[5]

    // Events (events.md §4).
    /// "AI events action selection rules" (`0x877604`): −1 a random
    /// action, −2 the first, −3 the likeliest; 0..=100 the first action's
    /// share (percent) when no action has an `ai_chance`.
    pub event_action_rule: i32, // ai[24]
    /// "Force actions to show" (`0xDC18E4`): 0 off, 1 for actions with a
    /// true trigger, 2 for actions without one too.
    pub force_event_actions: i32, // mod[15]

    // Cabinet and policy (`docs/spec/cabinet.md` §0).
    /// Days a normal slider change bars the next one (`0x4429A0`, `_ftol`).
    pub slider_move_days: f32, // diplomacy[2]
    /// "Use minister personality value when replacing ministers": exactly
    /// 1 makes the cabinet check and `sleepminister` weigh personality
    /// values.
    pub minister_value_replacing: f32, // diplomacy[4]

    // Diplomacy (`re/diplomacy/diplomacy.md` §0.1).
    /// "Masters become masters of new puppet's puppets too": exactly 1.
    pub puppets_of_puppets: f32, // diplomacy[8]
    /// "Should not aligned countries join automatically Allies/Axis when
    /// DoW by Axis/Allies and both alliances are at war?": exactly 1
    /// (REQ_SETUP_WAR, `0x5B3C6A`).
    pub factions_join_attacked: f32, // diplomacy[12]

    // The AI's economy and production planner (`re/ai-production` §1.7,
    // economy.md §0.3).
    /// Overproduction of supplies below the desired stockpile (share of
    /// the need), its factor at war, and the stockpile (in days of all the
    /// IC on supplies) above which none are produced.
    pub ai_supply_overproduce: f32, // ai[1]
    pub ai_supply_overproduce_war: f32, // ai[2]
    pub ai_supply_max_days: f32,        // ai[3]
    /// Largest series of garrisons and militia (`0x877614`).
    pub ai_garrison_series: i32, // ai[4]
    /// IC below which air and naval units come one at a time
    /// (`0x877618`).
    pub ai_serial_min_ic: i32, // ai[5]
    /// At war no new units while the manpower pool is below this times the
    /// reinforcements' manpower need (`0xDC18BC`; 0 off).
    pub ai_war_reinforce_manpower: f32, // ai[6]
    /// No new units while the pool holds less manpower (`0x87761C`).
    pub ai_min_manpower: f32, // ai[7]
    /// No new units while the troops' supplies take more than this share
    /// of the IC (`0x8775E0`; 1 off, and below 0 or above 1 read as 1).
    pub ai_supply_ic_share: f32, // ai[8]
    /// Military strength per IC above which no units are started at peace
    /// and at war (`0x8775F4`, `0x8775F8`; −1 off), and the major
    /// countries' factor on both (`0x8775FC`).
    pub ai_strength_peace: f32, // ai[9]
    pub ai_strength_war: f32,           // ai[10]
    pub ai_strength_major: f32,         // ai[11]
    /// Days after a start or load before trades, and the AI's new units,
    /// may begin (`0x7820D6`: the warm-up flag `[0xDC1500]`).
    pub trade_start_delay: i32, // trade[2]
    /// Desired and critical supply stockpiles, in days of the troops'
    /// need (`0x46F4C0`, 🔎).
    pub desired_supply_days: f32, // trade[6]
    pub critical_supply_days: f32,      // trade[7]
    /// "Load AI files from Moddir only" (`[0xDC191B]`).
    pub ai_files_moddir_only: bool, // mod[40]
}

impl Default for Params {
    fn default() -> Self {
        Params {
            org_min: 1.0,
            org_range: 2,
            org_range_hard_on_soft: 4,
            str_min: 1.0,
            str_range: 2,
            str_range_hard_on_soft: 1,
            org_damage: 0.6,
            str_damage: 0.1,
            evade_with_defences: 100.0,
            evade_without_defences: 60.0,
            ground_defence_efficiency: 0.8,
            experience: 0.5,
            multiple_combats: -0.5,
            combined_arms_attack: 0.05,
            combined_arms_defence: 0.15,
            surprise: -0.2,
            over_command_limit: -0.75,
            envelopment: -0.1,
            encircled: -0.1,
            fort_per_level: -0.07,
            hard_in_city: -0.5,
            dissent: -0.005,
            dig_in: 0.01,
            own_terrain_trait: 0.1,
            similar_terrain_trait: 0.05,
            event_trait: 5.0,
            leader_skill: 0.05,
            retreat_org: 5.0,
            leader_experience: 1.3,
            attrition: 0.05,
            out_of_supply_attrition: 0.5,
            attrition_floor: 0.0,
            leader_move: 0.05,
            leader_move_similar: 0.025,
            logistics_wizard_ese: 0.1,
            out_of_supply_speed: 0.1,
            no_fuel_travel: 3.0,
            fuel_speed: -1.0,
            no_supplies_combat: -0.2,
            no_fuel_combat: 0.0,
            supply_idle: 1.0,
            supply_combat: 1.0,
            fuel_idle: 0.25,
            fuel_combat: 1.0,
            air_supply_base: 1.0,
            fuel_at_base: 0.01,
            naval_supply_port: 0.5,
            naval_fuel_idle: 0.25,
            ic_to_tc: 1.5,
            non_national_ic: 0.2,
            non_owned_ic: 0.2,
            load_occupied: 1.0,
            load_land: 1.0,
            load_air: 1.0,
            load_naval: 0.3333,
            tc_modifier: 1.0,
            occupied_tc_modifier: 1.0,
            reinforce_manpower: 0.8,
            reinforce_cost: 0.8,
            reinforce_time: 0.5,
            repair_modifier: 1.0,
            ic_to_supplies: 4.0,
            ic_to_consumer_goods: 1.0,
            ic_to_money: 0.25,
            resource_non_national: 0.5,
            resource_occupied: 0.4,
            resource_non_national_ai: 0.75,
            manpower_national: 0.01,
            manpower_non_national: 0.001,
            manpower_colonial: 0.1,
            manpower_overseas_war: 0.0,
            manpower_peace: 1.0,
            manpower_war: 1.0,
            manpower_retired: 0.0,
            max_manpower: 9999.0,
            max_gearing_bonus: 0.65,
            gearing_increment: 0.05,
            org_friendly_bonus: 0.0,
            org_friendly_cap: 1.2,
            new_org_logic: false,
            org_morale: 0.01,
            org_weather: [1.0, 1.0, 1.0, 0.8, 0.8, 0.6, 0.7],
            org_land: [1.0, 1.0, 1.0, 3.0, 1.3, 0.0, 0.0, 1.0],
            supply_distance: 1.0,
            country_supply_distance: 1.0,
            rebel_org: 0.2,
            load_partisans: 12.0,
            nationalism_start: 15.0,
            nationalism_per_manpower: 0.0,
            max_nationalism: 30.0,
            max_revolt_risk: 100.0,
            nationalism_decay: 0.125,
            rebel_infantry: 0,
            rebel_tech_level: -1,
            rebel_min_str: 100.0,
            rebel_max_str: 100.0,
            rebel_bonus: [0; 11],
            rebel_return_months: 1_000_000,
            anti_partisan_efficiency: 1.0,
            anti_partisan_suppression: 2.0,
            release_days: 90,
            land_command_limit: [12, 9, 3, 1],
            air_command_limit: [24, 16, 8, 4],
            naval_command_limit: [30, 18, 12, 6],
            hq_command_factor: 2,
            max_air_stack: 4,
            event_speed_min: 3.0,
            event_speed_range: 4.0,
            event_speed_bonus: 0.1,
            event_hours: 8,
            event_damage: [
                [1.5, 1.0, 1.0, 1.25],  // counterattack
                [1.0, 1.25, 1.5, 1.0],  // assault
                [0.9, 1.0, 1.0, 1.75],  // encirclement
                [0.8, 0.8, 1.2, 1.2],   // ambush
                [1.0, 1.0, 1.0, 0.5],   // delay
                [0.75, 0.5, 0.25, 0.5], // tactical withdrawal
                [1.0, 0.8, 1.5, 1.0],   // breakthrough
            ],
            naval_over_command_limit: -0.25,
            naval_no_supplies: 0.0,
            naval_no_fuel: 0.0,
            naval_overstacking: -0.01,
            naval_evade_with_defences: 80.0,
            naval_evade_without_defences: 60.0,
            naval_leader_skill: 0.02,
            naval_org_min: 3.0,
            naval_org_range: 6,
            naval_str_min: 1.0,
            naval_str_range: 2,
            naval_critical_chance: 10.0,
            naval_critical_str: 10.0,
            naval_org_damage: 1.0,
            naval_str_damage: 1.0,
            sub_org_damage: 6.0,
            sub_str_damage: 1.0,
            sub_detection: 0.5,
            screens_ratio: 1.0,
            naval_targeting: 100,
            positioning_day: 0.4,
            positioning_skill: 0.1,
            positioning_fleet: -0.02,
            positioning_composition: -0.5,
            min_positioning: 0.1,
            max_positioning: 0.2,
            friendly_detection: 40.0,
            enemy_detection: 80.0,
            naval_surprise: 1.0,
            country_attrition: 1.0,
            hq_ese: 0.01,
            event_hq_chance: 1.0,
            event_chance: 0.01,
            land_surprise: 1.0,
            dig_in_max: 20.0,
            dig_in_daily: 1.0,
            relative_manpower: 0.9,
            energy_to_oil: 0.0,
            oil_modifier: 1.0,
            metal_modifier: 1.0,
            energy_modifier: 1.0,
            rare_modifier: 1.0,
            money_modifier: 1.0,
            supply_modifier: 1.0,
            building_time: 1.0,
            convoy_time: 1.0,
            amphibious_assault: 0.5,
            research_modifier: 1.0,
            blueprint_bonus: 2.0,
            pre_historical: -0.00125,
            post_historical: 0.000925,
            cost_per_skill: 0.1,
            max_active_teams: 5,
            min_active_teams: 1,
            ic_per_team: 20,
            max_team_skill: 10.0,
            invention_events: 4.0,
            event_action_rule: 85,
            force_event_actions: 0,
            slider_move_days: 360.0,
            minister_value_replacing: 1.0,
            puppets_of_puppets: 0.0,
            factions_join_attacked: 1.0,
            ai_supply_overproduce: 0.2,
            ai_supply_overproduce_war: 2.0,
            ai_supply_max_days: 7.0,
            ai_garrison_series: 1,
            ai_serial_min_ic: 40,
            ai_war_reinforce_manpower: 0.0,
            ai_min_manpower: 5.0,
            ai_supply_ic_share: 1.0,
            ai_strength_peace: -1.0,
            ai_strength_war: -1.0,
            ai_strength_major: 1.0,
            trade_start_delay: 2,
            desired_supply_days: 30.0,
            critical_supply_days: 15.0,
            ai_files_moddir_only: false,
        }
    }
}

impl Params {
    /// Values from a loaded `misc.txt`; any the file lacks keep the default.
    pub fn from_misc(misc: &Misc) -> Self {
        let mut p = Params::default();
        let f = |section: &str, n: usize, v: &mut f32| {
            if let Some(x) = misc.get(section, n) {
                *v = x as f32;
            }
        };
        // Stored as chances; the rules use percentages.
        let percent = |n: usize, v: &mut f32| {
            if let Some(x) = misc.get("combat", n) {
                *v = (x * 100.0) as f32;
            }
        };
        // Integer slots are read like the game's `(int)` cast.
        let i = |n: usize, v: &mut u32| {
            if let Some(x) = misc.get("combat", n) {
                *v = x.max(0.0) as u32;
            }
        };
        i(91, &mut p.org_range);
        i(92, &mut p.org_range_hard_on_soft);
        i(94, &mut p.str_range);
        i(95, &mut p.str_range_hard_on_soft);
        i(51, &mut p.hq_command_factor);
        i(58, &mut p.max_air_stack);
        for (r, v) in p.land_command_limit.iter_mut().enumerate() {
            i(39 + r, v);
        }
        for (r, v) in p.air_command_limit.iter_mut().enumerate() {
            i(43 + r, v);
        }
        for (r, v) in p.naval_command_limit.iter_mut().enumerate() {
            i(47 + r, v);
        }
        if let Some(x) = misc.get("combat", 233) {
            p.event_hours = x.max(0.0) as u64;
        }
        for (e, row) in p.event_damage.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                f("combat", 234 + 4 * e + k, v);
            }
        }
        for (n, v) in [
            (90, &mut p.org_min),
            (93, &mut p.str_min),
            (121, &mut p.org_damage),
            (125, &mut p.str_damage),
            (63, &mut p.experience),
            (14, &mut p.multiple_combats),
            (15, &mut p.combined_arms_attack),
            (16, &mut p.combined_arms_defence),
            (17, &mut p.surprise),
            (18, &mut p.over_command_limit),
            (21, &mut p.envelopment),
            (22, &mut p.encircled),
            (23, &mut p.fort_per_level),
            (25, &mut p.hard_in_city),
            (26, &mut p.dissent),
            (38, &mut p.dig_in),
            (83, &mut p.own_terrain_trait),
            (84, &mut p.similar_terrain_trait),
            (86, &mut p.leader_skill),
            (228, &mut p.retreat_org),
            (6, &mut p.leader_experience),
            (7, &mut p.attrition),
            (8, &mut p.out_of_supply_attrition),
            (11, &mut p.attrition_floor),
            (159, &mut p.leader_move),
            (160, &mut p.leader_move_similar),
            (161, &mut p.logistics_wizard_ese),
            (208, &mut p.out_of_supply_speed),
            (230, &mut p.event_speed_min),
            (231, &mut p.event_speed_range),
            (232, &mut p.event_speed_bonus),
        ] {
            f("combat", n, v);
        }
        // Naval combat (`re/naval` §2.1).
        for (n, v) in [
            (20, &mut p.naval_over_command_limit),
            (29, &mut p.naval_no_supplies),
            (32, &mut p.naval_no_fuel),
            (36, &mut p.naval_overstacking),
            (88, &mut p.naval_leader_skill),
            (101, &mut p.naval_org_min),
            (103, &mut p.naval_str_min),
            (117, &mut p.naval_critical_str),
            (137, &mut p.naval_org_damage),
            (138, &mut p.naval_str_damage),
            (139, &mut p.sub_org_damage),
            (140, &mut p.sub_str_damage),
            (141, &mut p.sub_detection),
            (218, &mut p.screens_ratio),
            (221, &mut p.positioning_day),
            (222, &mut p.positioning_skill),
            (223, &mut p.positioning_fleet),
            (224, &mut p.positioning_composition),
        ] {
            f("combat", n, v);
        }
        percent(75, &mut p.naval_evade_with_defences);
        percent(79, &mut p.naval_evade_without_defences);
        i(102, &mut p.naval_org_range);
        i(104, &mut p.naval_str_range);
        // `0x78AEAB..0x78AF48`: an integer, kept within 0..=100, stored as f32.
        if let Some(x) = misc.get("combat", 116) {
            p.naval_critical_chance = (x as i32).clamp(0, 100) as f32;
        }
        if let Some(x) = misc.get("combat", 220) {
            p.naval_targeting = x as i32;
        }
        for (n, v) in [
            (17, &mut p.friendly_detection),
            (18, &mut p.enemy_detection),
            (33, &mut p.naval_surprise),
            (38, &mut p.min_positioning),
            (39, &mut p.max_positioning),
        ] {
            f("country", n, v);
        }
        percent(73, &mut p.evade_with_defences);
        percent(77, &mut p.evade_without_defences);
        percent(85, &mut p.event_trait);
        for (n, v) in [
            (3, &mut p.ground_defence_efficiency),
            (8, &mut p.country_attrition),
            (14, &mut p.hq_ese),
            (15, &mut p.event_hq_chance),
            (16, &mut p.event_chance),
            (32, &mut p.land_surprise),
            (44, &mut p.dig_in_max),
            (45, &mut p.dig_in_daily),
            (5, &mut p.relative_manpower),
            (22, &mut p.energy_to_oil),
            (24, &mut p.oil_modifier),
            (25, &mut p.metal_modifier),
            (26, &mut p.energy_modifier),
            (27, &mut p.rare_modifier),
            (28, &mut p.money_modifier),
            (29, &mut p.supply_modifier),
            (36, &mut p.building_time),
            (37, &mut p.convoy_time),
        ] {
            f("country", n, v);
        }
        for (n, v) in [
            (2, &mut p.ic_to_supplies),
            (3, &mut p.ic_to_consumer_goods),
            (4, &mut p.ic_to_money),
            (13, &mut p.resource_non_national),
            (14, &mut p.resource_occupied),
            (15, &mut p.resource_non_national_ai),
            (26, &mut p.manpower_national),
            (27, &mut p.manpower_non_national),
            (28, &mut p.manpower_colonial),
            (30, &mut p.manpower_overseas_war),
            (31, &mut p.manpower_peace),
            (32, &mut p.manpower_war),
            (33, &mut p.manpower_retired),
            (61, &mut p.max_manpower),
            (8, &mut p.max_gearing_bonus),
            (9, &mut p.gearing_increment),
        ] {
            f("economy", n, v);
        }
        f("mission", 73, &mut p.amphibious_assault);
        f("combat", 165, &mut p.org_friendly_bonus);
        f("combat", 166, &mut p.org_friendly_cap);
        if let Some(x) = misc.get("combat", 167) {
            p.new_org_logic = x == 1.0;
        }
        f("combat", 168, &mut p.org_morale);
        for (w, v) in p.org_weather.iter_mut().enumerate() {
            f("combat", 169 + w, v);
        }
        for (k, v) in p.org_land.iter_mut().enumerate() {
            f("combat", 188 + k, v);
        }
        f("economy", 87, &mut p.supply_distance);
        f("combat", 210, &mut p.no_fuel_travel);
        f("combat", 211, &mut p.fuel_speed);
        f("combat", 27, &mut p.no_supplies_combat);
        f("combat", 30, &mut p.no_fuel_combat);
        f("economy", 63, &mut p.supply_idle);
        f("economy", 64, &mut p.supply_combat);
        f("economy", 65, &mut p.fuel_idle);
        f("economy", 66, &mut p.fuel_combat);
        f("economy", 67, &mut p.air_supply_base);
        f("economy", 69, &mut p.fuel_at_base);
        f("economy", 71, &mut p.naval_supply_port);
        f("economy", 73, &mut p.naval_fuel_idle);
        f("economy", 1, &mut p.ic_to_tc);
        f("economy", 10, &mut p.non_national_ic);
        f("economy", 11, &mut p.non_owned_ic);
        f("economy", 18, &mut p.load_occupied);
        f("economy", 19, &mut p.load_land);
        f("economy", 20, &mut p.load_air);
        f("economy", 21, &mut p.load_naval);
        f("country", 6, &mut p.tc_modifier);
        f("country", 7, &mut p.occupied_tc_modifier);
        f("economy", 35, &mut p.reinforce_manpower);
        f("economy", 36, &mut p.reinforce_cost);
        f("economy", 37, &mut p.reinforce_time);
        f("country", 11, &mut p.repair_modifier);
        f("country", 10, &mut p.country_supply_distance);
        f("mod", 21, &mut p.rebel_org);
        for (section, n, v) in [
            ("economy", 22, &mut p.load_partisans),
            ("economy", 42, &mut p.nationalism_start),
            ("economy", 43, &mut p.nationalism_per_manpower),
            ("economy", 44, &mut p.max_nationalism),
            ("economy", 45, &mut p.max_revolt_risk),
            ("economy", 46, &mut p.nationalism_decay),
            ("mod", 19, &mut p.rebel_min_str),
            ("mod", 20, &mut p.rebel_max_str),
            ("mission", 21, &mut p.anti_partisan_efficiency),
            ("mission", 22, &mut p.anti_partisan_suppression),
        ] {
            f(section, n, v);
        }
        // `_ftol` of the stored floats (`0x78C273..0x78C31E`).
        let ftol = |section: &str, n: usize, v: &mut i32| {
            if let Some(x) = misc.get(section, n) {
                *v = x as f32 as i32;
            }
        };
        ftol("mod", 17, &mut p.rebel_infantry);
        ftol("mod", 18, &mut p.rebel_tech_level);
        for (k, v) in p.rebel_bonus.iter_mut().enumerate() {
            ftol("mod", 22 + k, v);
        }
        ftol("mod", 33, &mut p.rebel_return_months);
        ftol("ai", 30, &mut p.release_days);
        f("country", 12, &mut p.research_modifier);
        for (n, v) in [
            (5, &mut p.invention_events),
            (1, &mut p.blueprint_bonus),
            (2, &mut p.pre_historical),
            (3, &mut p.post_historical),
            (4, &mut p.cost_per_skill),
            (15, &mut p.max_team_skill),
        ] {
            f("research", n, v);
        }
        // `0x78B557`: `_ftol` of the stored floats; the max at most 50,
        // the min at most the max.
        let int = |n: usize, v: &mut i32| {
            if let Some(x) = misc.get("research", n) {
                *v = x as f32 as i32;
            }
        };
        int(8, &mut p.max_active_teams);
        int(9, &mut p.min_active_teams);
        int(10, &mut p.ic_per_team);
        // Read as integers (`_ftol`).
        if let Some(x) = misc.get("ai", 24) {
            p.event_action_rule = x as i32;
        }
        if let Some(x) = misc.get("mod", 15) {
            p.force_event_actions = x as i32;
        }
        f("diplomacy", 2, &mut p.slider_move_days);
        f("diplomacy", 4, &mut p.minister_value_replacing);
        f("diplomacy", 8, &mut p.puppets_of_puppets);
        f("diplomacy", 12, &mut p.factions_join_attacked);
        for (n, v) in [
            (1, &mut p.ai_supply_overproduce),
            (2, &mut p.ai_supply_overproduce_war),
            (3, &mut p.ai_supply_max_days),
            (6, &mut p.ai_war_reinforce_manpower),
            (7, &mut p.ai_min_manpower),
            (8, &mut p.ai_supply_ic_share),
            (9, &mut p.ai_strength_peace),
            (10, &mut p.ai_strength_war),
            (11, &mut p.ai_strength_major),
        ] {
            f("ai", n, v);
        }
        // `0x78BDE5`: ai[8] below 0 or above 1 is 1.
        if !(0.0..=1.0).contains(&p.ai_supply_ic_share) {
            p.ai_supply_ic_share = 1.0;
        }
        ftol("ai", 4, &mut p.ai_garrison_series);
        ftol("ai", 5, &mut p.ai_serial_min_ic);
        ftol("trade", 2, &mut p.trade_start_delay);
        f("trade", 6, &mut p.desired_supply_days);
        f("trade", 7, &mut p.critical_supply_days);
        if let Some(x) = misc.get("mod", 40) {
            p.ai_files_moddir_only = x != 0.0;
        }
        p.max_active_teams = p.max_active_teams.min(50);
        p.min_active_teams = p.min_active_teams.min(p.max_active_teams);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misc_positions_fill_the_fields() {
        let mut combat = vec!["0"; 263];
        combat[16] = "-0.4"; // combat[17]
        combat[40] = "6"; // combat[41]
        combat[72] = "0.9"; // combat[73]
        combat[234] = "2.5"; // combat[235]
        let mut economy = vec!["0"; 61];
        economy[1] = "5.0"; // economy[2]
        economy[60] = "500"; // economy[61]
        let text = format!(
            "combat = {{ {} }}\ncountry = {{ 0 0 1.0 }}\neconomy = {{ {} }}",
            combat.join(" "),
            economy.join(" ")
        );
        let p = Params::from_misc(&Misc::parse(text.as_bytes()));
        assert_eq!(p.surprise, -0.4);
        assert_eq!(p.land_command_limit[2], 6);
        assert_eq!(p.evade_with_defences, 90.0);
        assert_eq!(p.event_damage[0][1], 2.5);
        assert_eq!(p.ground_defence_efficiency, 1.0);
        assert_eq!((p.ic_to_supplies, p.max_manpower), (5.0, 500.0));
        // Absent from the file: the default.
        assert_eq!(p.dig_in_max, 20.0);
        let text = "research = { 3 0 0 0 0 0 0 60.7 70 25 }";
        let p = Params::from_misc(&Misc::parse(text.as_bytes()));
        assert_eq!(p.blueprint_bonus, 3.0);
        assert_eq!((p.max_active_teams, p.min_active_teams), (50, 50));
        assert_eq!((p.ic_per_team, p.max_team_skill), (25, 10.0));
    }
}
