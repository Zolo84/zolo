//! AI files (`ai/*.ai`; `re/ai-production/ai-production.md` §1): what a
//! country's AI wants to research, build and do.
//!
//! The game keeps one AI object per country (`[C+0x120]`, built by
//! `0x6AFD50` with the defaults of [`AiFile::default`]) and reads AI files
//! into it as an **overlay** (`0x6B3890`): a key the file has overwrites the
//! field, everything else stays as the earlier files (or the constructor)
//! left it. A list (`protect`, `*_provs`, `preference`, …) is emptied when
//! its key comes and read anew. In the `military` block the division
//! percentages are zeroed at the block's first division-type key and the
//! brigade percentages at its first brigade-type key; at the block's end the
//! division percentages are made to add up to 100 ([`MilitaryAi::apply`]).
//!
//! Which file a country starts with ([`choose_ai_file`], `0x540C10`): the
//! newest `<TAG>_<year>.ai` from the current year back nine years, then
//! `<TAG>.ai`, then `default.ai` for fifteen major countries and
//! `minor_default.ai` for the rest; each name is looked up in the mod's
//! `ai` folder first, then (unless `LoadAiFilesModdirOnly`, `mod[40]`) the
//! game's ([`AiLibrary`]).
//!
//! The keys the production planner and the research AI read are modelled
//! field by field, and so are the front AI's ([`crate::front`]); the others
//! (diplomacy, spies…) are kept as written in [`AiFile::other`].

pub(crate) use crate::events::{atof, atoi};
use crate::tech::CATEGORIES;
use crate::{load_script, Vfs, Warning};
use dh_text::{Block, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Slots of the division and brigade type tables (`0x87765C`,
/// `0x877670`): 140 each.
pub const TYPE_SLOTS: usize = 140;

/// Division types by index as the AI files name them (`0x4FD890`); 33..=40
/// are `d_rsv_33..40` and 41..=139 `d_01..d_99`. The order is the engine's
/// ([`crate::unitdb::DIVISION_TYPES`]).
pub use crate::unitdb::DIVISION_TYPES;

/// Brigade types by index (`0x4FDF10`); 36..=40 are `b_rsv_36..40` and
/// 41..=139 `b_01..b_99`.
pub const BRIGADE_TYPES: [&str; 36] = [
    "none",
    "artillery",
    "sp_artillery",
    "rocket_artillery",
    "sp_rct_artillery",
    "anti_tank",
    "tank_destroyer",
    "light_armor_brigade",
    "heavy_armor",
    "super_heavy_armor",
    "armored_car",
    "anti_air",
    "police",
    "engineer",
    "cag",
    "escort",
    "naval_asw",
    "naval_anti_air_s",
    "naval_radar_s",
    "naval_fire_controll_s",
    "naval_improved_hull_s",
    "naval_torpedoes_s",
    "naval_anti_air_l",
    "naval_radar_l",
    "naval_fire_controll_l",
    "naval_improved_hull_l",
    "naval_torpedoes_l",
    "cavalry_brigade",
    "sp_anti_air",
    "medium_armor",
    "floatplane",
    "light_cag",
    "amph_armor",
    "glider_armor",
    "glider_artillery",
    "super_heavy_artillery",
];

/// The index of a division type by name (case-insensitive): the engine's
/// 33 names, `transports` for `transport` (30), `d_rsv_33..40` and
/// `d_01..d_99`.
pub fn division_index(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    if n == "transports" {
        return Some(30);
    }
    if let Some(i) = DIVISION_TYPES.iter().position(|t| *t == n) {
        return Some(i);
    }
    reserved_index(&n, "d_rsv_", 33, "d_")
}

/// The index of a brigade type by name (case-insensitive).
pub fn brigade_index(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    if let Some(i) = BRIGADE_TYPES.iter().position(|t| *t == n) {
        return Some(i);
    }
    reserved_index(&n, "b_rsv_", 36, "b_")
}

/// The name of division type `t` (`d_rsv_33`…, `d_01`…); `None` past the
/// table.
pub fn division_name(t: usize) -> Option<String> {
    match t {
        _ if t < DIVISION_TYPES.len() => Some(DIVISION_TYPES[t].to_owned()),
        33..=40 => Some(format!("d_rsv_{t}")),
        41..=139 => Some(format!("d_{:02}", t - 40)),
        _ => None,
    }
}

/// The name of brigade type `b` (`b_rsv_36`…, `b_01`…); `None` past the
/// table.
pub fn brigade_name(b: usize) -> Option<String> {
    match b {
        _ if b < BRIGADE_TYPES.len() => Some(BRIGADE_TYPES[b].to_owned()),
        36..=40 => Some(format!("b_rsv_{b}")),
        41..=139 => Some(format!("b_{:02}", b - 40)),
        _ => None,
    }
}

/// `<rsv><first>..40` and `<extra>01..99` → 41..=139.
fn reserved_index(n: &str, rsv: &str, first: usize, extra: &str) -> Option<usize> {
    if let Some(k) = n.strip_prefix(rsv) {
        let k: usize = k.parse().ok()?;
        return (first..=40).contains(&k).then_some(k);
    }
    let k = n.strip_prefix(extra)?;
    if k.len() != 2 {
        return None;
    }
    let k: usize = k.parse().ok()?;
    (1..=99).contains(&k).then_some(40 + k)
}

/// A scalar's `atof` / `atoi` (0 for a block or no number).
pub(crate) fn float(v: &Value) -> f32 {
    v.as_scalar().map_or(0.0, |s| atof(s.as_str()) as f32)
}

fn int(v: &Value) -> i32 {
    v.as_scalar().map_or(0, |s| atoi(s.as_str()) as i32)
}

/// `= yes` (the parser compares the value token with `yes`).
fn yes(v: &Value) -> bool {
    v.as_scalar()
        .is_some_and(|s| s.as_str().eq_ignore_ascii_case("yes"))
}

/// The integers of a `{ … }` list (a scalar or anything else: empty).
fn ints(v: &Value) -> Vec<i64> {
    v.as_block().map_or_else(Vec::new, |b| b.ints().collect())
}

/// When the AI may build a kind of building (`0x6C3360`): `yes` 0, `no` 1,
/// `atwar` 2, `not_atwar` 3; any other word reads as `no`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BuildMode {
    Yes,
    #[default]
    No,
    AtWar,
    NotAtWar,
}

impl BuildMode {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "yes" => BuildMode::Yes,
            "atwar" => BuildMode::AtWar,
            "not_atwar" => BuildMode::NotAtWar,
            _ => BuildMode::No,
        }
    }

    /// Whether it allows building now (`yes`; `atwar` at war; `not_atwar`
    /// at peace).
    pub fn allows(self, at_war: bool) -> bool {
        match self {
            BuildMode::Yes => true,
            BuildMode::No => false,
            BuildMode::AtWar => at_war,
            BuildMode::NotAtWar => !at_war,
        }
    }
}

/// One kind of building of the `construction` block: when, up to which
/// level, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingAi {
    pub mode: BuildMode,
    pub max_level: i32,
    pub provinces: Vec<i64>,
}

impl BuildingAi {
    fn new(max_level: i32) -> Self {
        BuildingAi {
            mode: BuildMode::No,
            max_level,
            provinces: Vec::new(),
        }
    }
}

/// The `construction` block (`K = A+0x9CA`; constructor `0x6C1220`, parser
/// `0x6C3360`; §1.6).
#[derive(Debug, Clone, PartialEq)]
pub struct ConstructionAi {
    /// Share of the production slider (plus 0.05) the buildings may take
    /// (`K+0x04`).
    pub max_factor: f32,
    /// `transports`, `escorts` (`K+0x08`, `K+0x0C`); kept, not read.
    pub transports: i32,
    pub escorts: i32,
    /// `AA_batteries` / `max_AA_level` / `AA_provs`.
    pub aa: BuildingAi,
    /// `coastal_fort` / `max_coastal_level` / `coastal_fort_provs`.
    pub coastal_fort: BuildingAi,
    /// `radar_station` / `max_radar` / `radar_provs`.
    pub radar: BuildingAi,
    /// `air_base` / `max_air_base` / `air_base_provs`.
    pub air_base: BuildingAi,
    /// `naval_base` / `max_naval_base` / `naval_base_provs`.
    pub naval_base: BuildingAi,
    /// `land_fort` / `max_land_level` / `fort_provs`, and `fort_borders`.
    pub land_fort: BuildingAi,
    pub fort_borders: Vec<String>,
    /// `nuclear_reactor` / `max_nuclear` / `nuclear_reactor_prov`.
    pub nuclear: BuildingAi,
    pub nuclear_province: i32,
    /// `rocket_test` / `max_rocket` / `rocket_test_prov`.
    pub rocket: BuildingAi,
    pub rocket_province: i32,
    /// `ic_at_war`, `force_ic_until`, `ic_end_year`, `IC_provs`.
    pub ic_at_war: bool,
    pub force_ic_until: i32,
    pub ic_end_year: i32,
    pub ic_provinces: Vec<i64>,
}

impl Default for ConstructionAi {
    fn default() -> Self {
        ConstructionAi {
            max_factor: 0.2,
            transports: -1,
            escorts: -1,
            aa: BuildingAi::new(10),
            coastal_fort: BuildingAi::new(5),
            radar: BuildingAi::new(5),
            air_base: BuildingAi::new(5),
            naval_base: BuildingAi::new(5),
            land_fort: BuildingAi::new(5),
            fort_borders: Vec::new(),
            nuclear: BuildingAi::new(10),
            nuclear_province: 0,
            rocket: BuildingAi::new(10),
            rocket_province: 0,
            ic_at_war: true,
            force_ic_until: 1900,
            ic_end_year: 1946,
            ic_provinces: Vec::new(),
        }
    }
}

impl ConstructionAi {
    /// Reads a `construction` block over the current values; returns the
    /// keys it does not know.
    pub fn apply(&mut self, b: &Block) -> Vec<String> {
        let mut unknown = Vec::new();
        for f in b.fields() {
            let v = &f.value;
            let mode = || BuildMode::parse(v.as_scalar().map_or("", |s| s.as_str()));
            match f.key.to_ascii_lowercase().as_str() {
                "max_factor" => self.max_factor = float(v),
                "transports" => self.transports = int(v),
                "escorts" => self.escorts = int(v),
                "aa_batteries" => self.aa.mode = mode(),
                "max_aa_level" => self.aa.max_level = int(v),
                "aa_provs" => self.aa.provinces = ints(v),
                "coastal_fort" => self.coastal_fort.mode = mode(),
                "max_coastal_level" => self.coastal_fort.max_level = int(v),
                "coastal_fort_provs" => self.coastal_fort.provinces = ints(v),
                "radar_station" => self.radar.mode = mode(),
                "max_radar" => self.radar.max_level = int(v),
                "radar_provs" => self.radar.provinces = ints(v),
                "air_base" => self.air_base.mode = mode(),
                "max_air_base" => self.air_base.max_level = int(v),
                "air_base_provs" => self.air_base.provinces = ints(v),
                "naval_base" => self.naval_base.mode = mode(),
                "max_naval_base" => self.naval_base.max_level = int(v),
                "naval_base_provs" => self.naval_base.provinces = ints(v),
                "nuclear_reactor" => self.nuclear.mode = mode(),
                "max_nuclear" => self.nuclear.max_level = int(v),
                "nuclear_reactor_prov" => self.nuclear_province = int(v),
                "rocket_test" => self.rocket.mode = mode(),
                "max_rocket" => self.rocket.max_level = int(v),
                "rocket_test_prov" => self.rocket_province = int(v),
                "land_fort" => self.land_fort.mode = mode(),
                "max_land_level" => self.land_fort.max_level = int(v),
                "fort_provs" => self.land_fort.provinces = ints(v),
                "fort_borders" => {
                    self.fort_borders = v.as_block().map_or_else(Vec::new, |l| {
                        l.values()
                            .filter_map(|x| Some(x.as_scalar()?.as_str().to_ascii_uppercase()))
                            .collect()
                    });
                }
                "ic_at_war" => self.ic_at_war = yes(v),
                "force_ic_until" => self.force_ic_until = int(v),
                "ic_end_year" => self.ic_end_year = int(v),
                "ic_provs" => self.ic_provinces = ints(v),
                _ => unknown.push(f.key.clone()),
            }
        }
        unknown
    }
}

/// The `military` block (`M = A+0x366`; constructor `0x6C4330`, parser
/// `0x6C4B70`; §1.5).
#[derive(Debug, Clone, PartialEq)]
pub struct MilitaryAi {
    /// Shares are of the divisions it has (yes) or of what it ordered
    /// itself (no) (`M+0x04`).
    pub relative_build_scheme: bool,
    /// Days a series may take at most at peace, at war, and at war with an
    /// enemy next to the capital's region (`M+0x06`, `+0x0A`, `+0x0E`).
    pub max_batch_peace: i32,
    pub max_batch_war: i32,
    pub max_batch_home_front: i32,
    /// Transports to keep over the convoys' need (`M+0x12`, `+0x16`).
    pub extra_convoys_peace: f32,
    pub extra_convoys_war: f32,
    /// Percentage of each division type (`M+0x24A`), adding up to 100.
    pub divisions: [f32; TYPE_SLOTS],
    /// Chance (percent) of each brigade type (`M+0x1A`).
    pub brigades: [f32; TYPE_SLOTS],
}

impl Default for MilitaryAi {
    fn default() -> Self {
        let mut divisions = [0.0; TYPE_SLOTS];
        for (name, x) in [
            ("infantry", 30.0),
            ("cavalry", 5.0),
            ("motorized", 10.0),
            ("mechanized", 5.0),
            ("armor", 10.0),
            ("multi_role", 8.0),
            ("interceptor", 10.0),
            ("tactical_bomber", 2.0),
            ("light_cruiser", 2.0),
            ("destroyer", 5.0),
            ("submarine", 5.0),
            ("transport", 8.0),
        ] {
            divisions[division_index(name).unwrap()] = x;
        }
        let mut brigades = [0.0; TYPE_SLOTS];
        for (name, x) in [
            ("artillery", 15.0),
            ("sp_artillery", 5.0),
            ("sp_rct_artillery", 2.0),
            ("anti_tank", 3.0),
            ("tank_destroyer", 5.0),
            ("anti_air", 5.0),
            ("engineer", 5.0),
            ("cag", 100.0),
            ("escort", 100.0),
            ("naval_asw", 20.0),
            ("naval_anti_air_s", 20.0),
            ("naval_radar_s", 20.0),
            ("naval_fire_controll_s", 20.0),
            ("naval_improved_hull_s", 10.0),
            ("naval_torpedoes_s", 10.0),
        ] {
            brigades[brigade_index(name).unwrap()] = x;
        }
        MilitaryAi {
            relative_build_scheme: true,
            max_batch_peace: 800,
            max_batch_war: 500,
            max_batch_home_front: 190,
            extra_convoys_peace: 0.05,
            extra_convoys_war: 0.05,
            divisions,
            brigades,
        }
    }
}

impl MilitaryAi {
    /// Reads a `military` block over the current values; returns the keys
    /// it does not know (logged, skipped). The division shares are zeroed
    /// at the block's first division key, the brigade shares at its first
    /// brigade key; at the closing `}` the division shares are normalised
    /// ([`MilitaryAi::normalise`]) whatever the block held (`0x6C4E7B`
    /// resets the flag first).
    pub fn apply(&mut self, b: &Block) -> Vec<String> {
        let mut unknown = Vec::new();
        let (mut divisions, mut brigades) = (false, false);
        for f in b.fields() {
            let v = &f.value;
            match f.key.to_ascii_lowercase().as_str() {
                "relative_build_scheme" => self.relative_build_scheme = yes(v),
                "max_batch_peace" => self.max_batch_peace = int(v),
                "max_batch_war" => self.max_batch_war = int(v),
                "max_batch_home_front" => self.max_batch_home_front = int(v),
                "extra_convoys_peace" => self.extra_convoys_peace = float(v),
                "extra_convoys_war" => self.extra_convoys_war = float(v),
                key => {
                    if let Some(t) = division_index(key) {
                        if !divisions {
                            self.divisions = [0.0; TYPE_SLOTS];
                            divisions = true;
                        }
                        self.divisions[t] = float(v);
                    } else if let Some(t) = brigade_index(key) {
                        if !brigades {
                            self.brigades = [0.0; TYPE_SLOTS];
                            brigades = true;
                        }
                        self.brigades[t] = float(v);
                    } else {
                        unknown.push(f.key.clone());
                    }
                }
            }
        }
        self.normalise();
        unknown
    }

    /// Makes the division shares add up to exactly 100 (at the block's
    /// `}`, `0x6C4E9D`): while the (single precision) sum is above 100,
    /// the first type with at least 1 loses 1 and the sum 1 (even when no
    /// type has 1 left); a sum below 100 tops up infantry.
    pub fn normalise(&mut self) {
        let mut s = self.divisions.iter().fold(0.0f32, |s, x| s + x);
        while s > 100.0 {
            if let Some(x) = self.divisions.iter_mut().find(|x| **x >= 1.0) {
                *x -= 1.0;
            }
            s -= 1.0;
        }
        if s < 100.0 {
            self.divisions[0] += 100.0 - s;
        }
    }

    /// The share of division type `t` (0 past the table).
    pub fn division(&self, t: usize) -> f32 {
        self.divisions.get(t).copied().unwrap_or(0.0)
    }

    /// The chance of brigade type `b` (0 past the table).
    pub fn brigade(&self, b: usize) -> f32 {
        self.brigades.get(b).copied().unwrap_or(0.0)
    }
}

/// What the research AI reads of an AI file (research.md §6): the
/// `technology = { … }` block with a weight per category and the
/// `preference`, `ignore` and `endgoal` lists (`0x6B55E0`).
#[derive(Debug, Clone, PartialEq)]
pub struct TechAi {
    /// Weight of each category (`AI+4+4·cat`), keyed by the names of
    /// [`CATEGORIES`]; 1 from the constructor.
    pub weights: [f32; 9],
    /// Technologies the AI weighs double (`AI+0x92`).
    pub preference: Vec<i64>,
    /// Technologies the AI never picks (`AI+0xA4`).
    pub ignore: Vec<i64>,
    /// Goals (`AI+0x84`); how they feed the choice (`0x69C310`) is not
    /// known, so the research AI does not use them.
    pub endgoal: Vec<i64>,
}

impl Default for TechAi {
    fn default() -> Self {
        TechAi {
            weights: [1.0; 9],
            preference: Vec::new(),
            ignore: Vec::new(),
            endgoal: Vec::new(),
        }
    }
}

impl TechAi {
    /// The `technology` blocks of an AI file's root over the defaults.
    pub fn from_root(root: &Block) -> Self {
        let mut ai = TechAi::default();
        for b in root
            .fields()
            .filter(|f| f.key.eq_ignore_ascii_case("technology"))
            .filter_map(|f| f.value.as_block())
        {
            ai.apply(b);
        }
        ai
    }

    /// Reads a `technology` block over the current values: a weight the
    /// block names is replaced, a list it names is read anew.
    pub fn apply(&mut self, b: &Block) {
        for f in b.fields() {
            let key = f.key.to_ascii_lowercase();
            match key.as_str() {
                "preference" => self.preference = ints(&f.value),
                "ignore" => self.ignore = ints(&f.value),
                "endgoal" => self.endgoal = ints(&f.value),
                _ => {
                    if let Some(i) = CATEGORIES.iter().position(|c| *c == key) {
                        self.weights[i] = float(&f.value);
                    }
                }
            }
        }
    }

    /// Reads `ai/<name>` (the scenario's `ai = "…"`, relative to `ai/`)
    /// over the defaults.
    pub fn load(vfs: &Vfs, name: &str, warnings: &mut Vec<Warning>) -> std::io::Result<Self> {
        let path = format!("ai/{}", name.replace('\\', "/"));
        Ok(Self::from_root(&load_script(vfs, &path, warnings)?))
    }
}

/// A country's AI object (`A = [C+0x120]`, constructor `0x6AFD50`): the
/// fields of §1.4–§1.6 with the constructor's values, overlaid by AI files
/// ([`AiFile::apply`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AiFile {
    /// Share of the IC reinforcement and upgrading get at most (`A+0x74`,
    /// `A+0x78`).
    pub reinforcement: f32,
    pub upgrading: f32,
    /// Share of the home IC lost to the enemy above which the planner
    /// builds militia (`A+0x7C`).
    pub desperation: f32,
    /// Switch to the newest `<TAG>_<year>.ai` every year (`A+0xCA`; `= yes`).
    pub switch: bool,
    pub war: i32,
    pub neutrality: f32,
    pub ferocity: bool,
    pub claim_acceptance: i32,
    pub technology: TechAi,
    pub military: MilitaryAi,
    /// The front AI's settings: top-level `max_front_ratio` and the
    /// garrison shares, the front's `military` knobs.
    pub front: crate::front::MilitaryFront,
    /// The `front = { … }` block (every key it writes replaces the old
    /// value; the lists `enemy_handicap`/`passivity` are read anew).
    pub front_ai: crate::front::FrontAi,
    /// The `garrison = { … }` block (likewise; the priority lists are
    /// read anew).
    pub garrison: crate::front::GarrisonAi,
    pub construction: ConstructionAi,
    /// The `upgrade` block (`A+0x7E0`): a byte per division type
    /// (`A+0x870`) and brigade type (`A+0x7E4`), 1 from the constructor.
    /// What the game does with them (messages 0x1B1 / 0x1B2) is not
    /// traced.
    pub upgrade_divisions: [u8; TYPE_SLOTS],
    pub upgrade_brigades: [u8; TYPE_SLOTS],
    /// The other keys, as last written (lower case): a list key replaces
    /// the list.
    pub other: BTreeMap<String, Value>,
}

impl Default for AiFile {
    fn default() -> Self {
        AiFile {
            reinforcement: 0.1,
            upgrading: 0.1,
            desperation: 0.3,
            switch: false,
            war: 50,
            neutrality: 0.0,
            ferocity: false,
            claim_acceptance: 0,
            technology: TechAi::default(),
            military: MilitaryAi::default(),
            front: crate::front::MilitaryFront::default(),
            front_ai: crate::front::FrontAi::default(),
            garrison: crate::front::GarrisonAi::default(),
            construction: ConstructionAi::default(),
            upgrade_divisions: [1; TYPE_SLOTS],
            upgrade_brigades: [1; TYPE_SLOTS],
            other: BTreeMap::new(),
        }
    }
}

impl AiFile {
    /// An AI file read over the constructor's values.
    pub fn from_root(root: &Block) -> Self {
        let mut ai = AiFile::default();
        let _ = ai.apply(root);
        ai
    }

    /// Reads an AI file's root over the current values (`0x6B3890`);
    /// returns the keys it does not know: those of the `military`,
    /// `construction`, `front` and `garrison` blocks are skipped, an unknown
    /// top-level key ends the reading there. The `flags` block (the country's local flags,
    /// `A+0x4C`) is the caller's ([`Applied::flags`]).
    pub fn apply(&mut self, root: &Block) -> Applied {
        let mut out = Applied::default();
        let unknown = &mut out.unknown;
        for f in root.fields() {
            let v = &f.value;
            let key = f.key.to_ascii_lowercase();
            match key.as_str() {
                "flags" => out.flags = v.as_block().map(flags_of),
                "reinforcement" => self.reinforcement = float(v),
                "upgrading" => self.upgrading = float(v),
                "desperation" => self.desperation = float(v),
                "switch" => self.switch = yes(v),
                "war" => self.war = int(v),
                "neutrality" => self.neutrality = float(v),
                "ferocity" => self.ferocity = yes(v),
                "claim_acceptance" => self.claim_acceptance = int(v),
                "technology" => {
                    if let Some(b) = v.as_block() {
                        self.technology.apply(b);
                    }
                }
                "military" => {
                    if let Some(b) = v.as_block() {
                        unknown.extend(self.military.apply(b));
                    }
                }
                "front" => {
                    if let Some(b) = v.as_block() {
                        self.front_ai.apply(b);
                    }
                }
                "garrison" => {
                    if let Some(b) = v.as_block() {
                        self.garrison.apply(b);
                    }
                }
                "construction" => {
                    if let Some(b) = v.as_block() {
                        unknown.extend(self.construction.apply(b));
                    }
                }
                "upgrade" => {
                    for u in v.as_block().into_iter().flat_map(Block::fields) {
                        let x = u
                            .value
                            .as_scalar()
                            .map_or(0, |s| s.as_bool().map_or(atoi(s.as_str()) as u8, u8::from));
                        if let Some(t) = division_index(&u.key) {
                            self.upgrade_divisions[t] = x;
                        } else if let Some(t) = brigade_index(&u.key) {
                            self.upgrade_brigades[t] = x;
                        }
                    }
                }
                // Obsolete: only an error in the log.
                "bomber" => {}
                _ if OTHER_KEYS.contains(&key.as_str()) => {
                    if crate::front::MilitaryFront::KEYS.contains(&key.as_str()) {
                        self.front.apply(root);
                    }
                    self.other.insert(key, v.clone());
                }
                // "ai-prefs : Unexpected field": the rest of the file is
                // not read (`0x6B4634` returns −2).
                _ => {
                    unknown.push(f.key.clone());
                    break;
                }
            }
        }
        out
    }
}

/// What [`AiFile::apply`] leaves to the caller.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    /// Keys it did not know (see [`AiFile::apply`]).
    pub unknown: Vec<String>,
    /// The last `flags = { name = value … }` block read: the country's
    /// local flags (`A+0x4C`), which it replaces (a list: emptied, then
    /// read).
    pub flags: Option<BTreeMap<String, i32>>,
}

/// The other top-level keys of an AI file (`0x6B3890`), which neither the
/// production planner nor the research AI reads.
pub const OTHER_KEYS: [&str; 29] = [
    "invasion",
    "admiral",
    "trade",
    "tech_sharing",
    "combat",
    "resistance",
    "befriend",
    "protect",
    "target",
    "demand_claims",
    "liberate",
    "liberate_nation",
    "front",
    "garrison",
    "air_marshal",
    "leader_ratio",
    "spyprefs",
    "max_front_ratio",
    "max_front_ratios",
    "max_garrison_prop",
    "min_garrison_prop",
    "strat_redeploy_threshold",
    "max_redeploying",
    "evac_islands",
    "use_offensive_supply",
    "max_fuel_offensive",
    "exp_force_ratio",
    "exp_force_ratios",
    "no_exp_forces_to",
];

/// A `flags` block: a value is a number (truncated) or `yes` / `no`; zero
/// ones are left out.
fn flags_of(b: &Block) -> BTreeMap<String, i32> {
    let mut flags = BTreeMap::new();
    for f in b.fields() {
        let Some(v) = f.value.as_scalar() else {
            continue;
        };
        let v = match v.as_f64() {
            Some(x) => x as i32,
            None => i32::from(v.as_str().eq_ignore_ascii_case("yes")),
        };
        if v != 0 {
            flags.insert(f.key.clone(), v);
        }
    }
    flags
}

/// Countries whose fallback AI file is `default.ai` (the byte table
/// `0x540E20` over IDs 1..=52): ENG, FRA, GER, ITA, SOV, SPA, TUR, JAP,
/// CHI, POL, NZL, CAN, AST, USA and SPR.
pub const DEFAULT_AI_IDS: [u32; 15] = [1, 2, 3, 6, 7, 8, 10, 11, 12, 13, 44, 45, 46, 49, 52];

/// The AI file a country with game ID `id` gets in `year` (`0x540C10`):
/// the newest `<TAG>_<year>.ai` from `year` back to `year − 9` that
/// `exists` (a name relative to `ai/`), then `<TAG>.ai`, else `default.ai`
/// for [`DEFAULT_AI_IDS`] and `minor_default.ai` for the rest.
pub fn choose_ai_file(
    tag: &str,
    year: i32,
    id: Option<u32>,
    exists: impl Fn(&str) -> bool,
) -> String {
    let tag = tag.to_ascii_uppercase();
    for back in 0..=9 {
        let name = format!("{tag}_{}.ai", year - back);
        if exists(&name) {
            return name;
        }
    }
    let name = format!("{tag}.ai");
    if exists(&name) {
        return name;
    }
    if id.is_some_and(|i| DEFAULT_AI_IDS.contains(&i)) {
        "default.ai".to_owned()
    } else {
        "minor_default.ai".to_owned()
    }
}

/// Every AI file under `ai/`, parsed once (the game opens them as it needs
/// them): the game's and the mod's. Names are relative to `ai/`, with
/// either slash and in any case.
///
/// The choice ([`AiLibrary::choose`], `0x540C10`) sees a name in the mod's
/// folder, else in the game's unless `LoadAiFilesModdirOnly`; loading
/// ([`AiLibrary::get`], `0x5407F0`) opens the mod's file, else the game's
/// unless that flag is set while there is a mod (without a mod folder the
/// flag is not tested, so `default.ai` and `minor_default.ai` still load).
#[derive(Debug, Clone, Default)]
pub struct AiLibrary {
    base: BTreeMap<String, Arc<Block>>,
    modded: BTreeMap<String, Arc<Block>>,
    /// A mod folder is set (`[0xDC2B60] ≠ ""`).
    pub has_mod: bool,
    /// `LoadAiFilesModdirOnly` (`[0xDC191B]`, `mod[40]`).
    pub moddir_only: bool,
}

impl AiLibrary {
    /// Reads every file under `ai/` of each root of `vfs`: the first root
    /// is the game's, the others (a later one over an earlier one) the
    /// mod's.
    pub fn load(vfs: &Vfs, moddir_only: bool, warnings: &mut Vec<Warning>) -> Self {
        let mut lib = AiLibrary {
            has_mod: vfs.roots().len() > 1,
            moddir_only,
            ..Default::default()
        };
        let mut base = BTreeMap::new();
        let mut modded = BTreeMap::new();
        for (i, root) in vfs.roots().iter().enumerate() {
            let Some(dir) = Vfs::new(root.clone()).resolve("ai") else {
                continue;
            };
            walk(&dir, "", if i == 0 { &mut base } else { &mut modded });
        }
        let mut read = |paths: BTreeMap<String, PathBuf>| {
            let mut out = BTreeMap::new();
            for (key, path) in paths {
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let doc = dh_text::parse(&bytes);
                warnings.extend(doc.errors.into_iter().map(|e| Warning {
                    file: format!("ai/{key}"),
                    line: e.line,
                    message: e.message,
                }));
                out.insert(key, Arc::new(doc.root));
            }
            out
        };
        lib.base = read(base);
        lib.modded = read(modded);
        lib
    }

    fn key(name: &str) -> String {
        name.split(['/', '\\'])
            .filter(|p| !p.is_empty() && *p != ".")
            .collect::<Vec<_>>()
            .join("/")
            .to_ascii_lowercase()
    }

    /// Adds a file of the game's from text (`name` relative to `ai/`).
    pub fn insert(&mut self, name: &str, text: &str) {
        self.base.insert(
            Self::key(name),
            Arc::new(dh_text::script::parse_str(text).root),
        );
    }

    /// Adds a file of the mod's from text.
    pub fn insert_mod(&mut self, name: &str, text: &str) {
        self.has_mod = true;
        self.modded.insert(
            Self::key(name),
            Arc::new(dh_text::script::parse_str(text).root),
        );
    }

    /// The parsed file `name` as `0x5407F0` opens it.
    pub fn get(&self, name: &str) -> Option<&Block> {
        let k = Self::key(name);
        let base = || {
            (!(self.has_mod && self.moddir_only))
                .then(|| self.base.get(&k))
                .flatten()
        };
        self.modded.get(&k).or_else(base).map(|b| b.as_ref())
    }

    /// Whether `0x540C10` finds `name`: in the mod's folder, or the game's
    /// without `LoadAiFilesModdirOnly`.
    pub fn contains(&self, name: &str) -> bool {
        let k = Self::key(name);
        self.modded.contains_key(&k) || (!self.moddir_only && self.base.contains_key(&k))
    }

    /// The names of the game's and the mod's files, relative to `ai/`, in
    /// lower case.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let modded = self.modded.keys().filter(|k| !self.base.contains_key(*k));
        self.base.keys().chain(modded).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.names().count()
    }

    pub fn is_empty(&self) -> bool {
        self.base.is_empty() && self.modded.is_empty()
    }

    /// [`choose_ai_file`] among these files.
    pub fn choose(&self, tag: &str, year: i32, id: Option<u32>) -> String {
        choose_ai_file(tag, year, id, |n| self.contains(n))
    }
}

/// Files under `dir` into `out`, keyed by their lower-case path relative
/// to `ai/`.
fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let child = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path(), &child, out),
            Ok(t) if t.is_file() => {
                out.insert(child.to_ascii_lowercase(), e.path());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Block {
        dh_text::script::parse_str(text).root
    }

    #[test]
    fn reads_the_technology_block() {
        let doc = parse(
            "technology = { endgoal = { } preference = { 5050 5060 # Tools
                 5080 } ignore = { 4220 } armor = 5 infantry = 6 air_doctrines = 0.5 }
             garrison = { capital = 40 }",
        );
        let ai = TechAi::from_root(&doc);
        assert_eq!(ai.weights, [6.0, 5.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5]);
        assert_eq!(ai.preference, [5050, 5060, 5080]);
        assert_eq!(ai.ignore, [4220]);
        assert!(ai.endgoal.is_empty());
        assert_eq!(TechAi::from_root(&parse("x = 1")), TechAi::default());
    }

    #[test]
    fn type_names_and_indices() {
        assert_eq!(division_index("Infantry"), Some(0));
        assert_eq!(division_index("transports"), Some(30));
        assert_eq!(division_index("transport"), Some(30));
        assert_eq!(division_index("rocket_interceptor"), Some(32));
        assert_eq!(division_index("d_rsv_33"), Some(33));
        assert_eq!(division_index("d_01"), Some(41));
        assert_eq!(division_index("d_99"), Some(139));
        assert_eq!(division_index("artillery"), None);
        assert_eq!(brigade_index("sp_rct_artillery"), Some(4));
        // The documentation's `sp_rocket_artillery` is no key.
        assert_eq!(brigade_index("sp_rocket_artillery"), None);
        assert_eq!(brigade_index("super_heavy_artillery"), Some(35));
        assert_eq!(brigade_index("b_rsv_36"), Some(36));
        assert_eq!(brigade_index("b_02"), Some(42));
        for t in 0..TYPE_SLOTS {
            assert_eq!(division_index(&division_name(t).unwrap()), Some(t));
            assert_eq!(brigade_index(&brigade_name(t).unwrap()), Some(t));
        }
        assert_eq!(division_name(TYPE_SLOTS), None);
    }

    #[test]
    fn the_constructor_defaults() {
        let ai = AiFile::default();
        assert_eq!(
            (ai.reinforcement, ai.upgrading, ai.desperation, ai.war),
            (0.1, 0.1, 0.3, 50)
        );
        assert!(!ai.switch);
        let m = &ai.military;
        assert!(m.relative_build_scheme);
        assert_eq!(
            (m.max_batch_peace, m.max_batch_war, m.max_batch_home_front),
            (800, 500, 190)
        );
        assert_eq!(m.divisions.iter().sum::<f32>(), 100.0);
        assert_eq!(
            (m.division(0), m.division(12), m.division(30)),
            (30.0, 8.0, 8.0)
        );
        assert_eq!((m.brigade(14), m.brigade(4)), (100.0, 2.0));
        let k = &ai.construction;
        assert_eq!(
            (k.max_factor, k.aa.max_level, k.land_fort.max_level),
            (0.2, 10, 5)
        );
        assert_eq!(k.aa.mode, BuildMode::No);
        assert!(k.ic_at_war);
        assert_eq!((k.force_ic_until, k.ic_end_year), (1900, 1946));
    }

    /// Germany 1936's file in short: the division shares are replaced at
    /// the first division key (the defaults' cavalry, mechanized… go to 0)
    /// and add up to 100; `transports` is the transport.
    #[test]
    fn a_file_over_the_defaults() {
        let root = parse(
            "switch = no reinforcement = 0.10 desperation = 0.25
             military = { relative_build_scheme = yes max_batch_peace = 360
               infantry = 40 motorized = 3 light_armor = 5 bergsjaeger = 1 garrison = 9 hq = 2
               interceptor = 5 multi_role = 5 cas = 4 tactical_bomber = 5 naval_bomber = 1
               destroyer = 5 light_cruiser = 3 submarine = 10 transports = 2
               artillery = 20 cag = 100 }
             construction = { max_factor = 0.020 AA_batteries = yes max_AA_level = 4
               AA_provs = { 76 67 } coastal_fort = atwar land_fort = maybe
               fort_borders = { pol cze } ic_at_war = no force_ic_until = 1935 }
             protect = { ROM = 80 }
             flags = { GC1939 = yes x = 0 }",
        );
        let ai = AiFile::from_root(&root);
        assert_eq!((ai.reinforcement, ai.desperation), (0.1, 0.25));
        let m = &ai.military;
        assert_eq!(m.max_batch_peace, 360);
        assert_eq!(m.max_batch_war, 500, "the constructor's");
        assert_eq!(m.divisions.iter().sum::<f32>(), 100.0);
        assert_eq!(
            (m.division(0), m.division(1), m.division(30)),
            (40.0, 0.0, 2.0)
        );
        // Brigades zeroed at `artillery`: the defaults' sp_artillery goes.
        assert_eq!(
            (m.brigade(1), m.brigade(2), m.brigade(14)),
            (20.0, 0.0, 100.0)
        );
        let k = &ai.construction;
        assert_eq!((k.max_factor, k.aa.max_level), (0.02, 4));
        assert_eq!(
            (k.aa.mode, k.coastal_fort.mode),
            (BuildMode::Yes, BuildMode::AtWar)
        );
        assert_eq!(k.land_fort.mode, BuildMode::No, "an unknown word");
        assert_eq!(k.aa.provinces, [76, 67]);
        assert_eq!(k.fort_borders, ["POL", "CZE"]);
        assert!(!k.ic_at_war);
        assert_eq!((k.force_ic_until, k.ic_end_year), (1935, 1946));
        assert!(ai.other.contains_key("protect"));
        let applied = AiFile::default().apply(&root);
        let flags = applied.flags.unwrap();
        assert_eq!(flags, BTreeMap::from([("GC1939".to_owned(), 1)]));
        assert_eq!(AiFile::default().apply(&parse("war = 1")).flags, None);
        // An unknown top-level key ends the reading.
        let mut ai = AiFile::default();
        let applied = ai.apply(&parse("war = 1 bogus = 2 war = 3 flags = { a = 1 }"));
        assert_eq!(
            (ai.war, applied.unknown, applied.flags),
            (1, vec!["bogus".to_owned()], None)
        );
        // Unknown keys of `military` are only skipped.
        let applied = ai.apply(&parse("military = { sp_rocket_artillery = 5 } war = 4"));
        assert_eq!(
            (ai.war, applied.unknown),
            (4, vec!["sp_rocket_artillery".to_owned()])
        );
    }

    /// A switch file overlays: what it lacks stays; a list it names is
    /// read anew; a `military` block without type keys keeps the shares.
    #[test]
    fn overlays_keep_what_the_file_lacks() {
        let mut ai = AiFile::from_root(&parse(
            "war = 10 military = { infantry = 60 armor = 40 artillery = 50 max_batch_war = 100 }
             construction = { AA_provs = { 1 2 3 } max_AA_level = 3 }",
        ));
        let _ = ai.apply(&parse(
            "military = { max_batch_peace = 200 }
             construction = { AA_provs = { 9 } }",
        ));
        let m = &ai.military;
        assert_eq!(
            (m.division(0), m.division(5), m.brigade(1)),
            (60.0, 40.0, 50.0)
        );
        assert_eq!((m.max_batch_war, m.max_batch_peace), (100, 200));
        assert_eq!(ai.war, 10);
        assert_eq!(ai.construction.aa.provinces, [9]);
        assert_eq!(ai.construction.aa.max_level, 3);
        // A brigade key alone zeroes only the brigades.
        let _ = ai.apply(&parse("military = { anti_tank = 7 }"));
        assert_eq!(
            (ai.military.division(0), ai.military.brigade(1)),
            (60.0, 0.0)
        );
        assert_eq!(ai.military.brigade(5), 7.0);
    }

    #[test]
    fn division_shares_are_made_to_add_up_to_100() {
        let mut m = MilitaryAi::default();
        // 150: the first types with at least 1 lose 1 each round (infantry
        // first: 50 rounds, all of them on infantry).
        m.apply(&parse("cavalry = 0.5 infantry = 120 armor = 29.5"));
        assert_eq!(
            (m.division(0), m.division(1), m.division(5)),
            (70.0, 0.5, 29.5)
        );
        // 30 → infantry gets the 70 missing.
        m.apply(&parse("armor = 30"));
        assert_eq!((m.division(0), m.division(5)), (70.0, 30.0));
        // Every closing brace normalises, even of a block without type keys.
        m.divisions[0] = 20.0;
        m.apply(&parse("max_batch_war = 1"));
        assert_eq!((m.division(0), m.division(5)), (70.0, 30.0));
        // Only types of at least 1 lose: 0.5 + 0.5 + 101 → 101 loses 1.
        m.apply(&parse("infantry = 0.5 cavalry = 0.5 armor = 101"));
        assert_eq!(
            (m.division(0), m.division(1), m.division(5)),
            (0.5, 0.5, 99.0)
        );
    }

    #[test]
    fn upgrade_block_bytes() {
        let ai = AiFile::from_root(&parse(
            "upgrade = { infantry = no artillery = 0 armor = yes }",
        ));
        assert_eq!(
            (
                ai.upgrade_divisions[0],
                ai.upgrade_brigades[1],
                ai.upgrade_divisions[5]
            ),
            (0, 0, 1)
        );
        assert_eq!(ai.upgrade_divisions[1], 1);
    }

    /// `0x540C10`: back nine years, then the tag, then by the ID table.
    #[test]
    fn choosing_the_file() {
        let mut lib = AiLibrary::default();
        for name in [
            "ger_1936.ai",
            "GER_1939_PhonyWar.ai",
            "switch/x.ai",
            "ITA.ai",
        ] {
            lib.insert(name, "war = 1");
        }
        assert_eq!(lib.choose("GER", 1936, Some(3)), "GER_1936.ai");
        assert_eq!(
            lib.choose("ger", 1945, Some(3)),
            "GER_1936.ai",
            "9 years back"
        );
        assert_eq!(
            lib.choose("GER", 1946, Some(3)),
            "default.ai",
            "10 is too far"
        );
        assert_eq!(lib.choose("GER", 1935, Some(3)), "default.ai");
        assert_eq!(lib.choose("ITA", 1936, Some(6)), "ITA.ai");
        assert_eq!(lib.choose("HOL", 1936, Some(4)), "minor_default.ai");
        assert_eq!(lib.choose("SPR", 1936, Some(52)), "default.ai");
        assert_eq!(lib.choose("MIN", 1936, Some(164)), "minor_default.ai");
        assert_eq!(lib.choose("XXX", 1936, None), "minor_default.ai");
        assert!(lib.contains("Switch\\X.AI"));
        assert!(lib.get("SWITCH/x.ai").is_some());

        // The mod's folder first.
        lib.insert_mod("GER.ai", "war = 2");
        lib.insert_mod("ger_1936.ai", "war = 3");
        assert_eq!(lib.choose("GER", 1937, Some(3)), "GER_1936.ai");
        assert_eq!(lib.get("ger_1936.ai").unwrap().get_i64("war"), Some(3));
        // Mod folder only: the game's GER_1939 is not seen any more.
        lib.moddir_only = true;
        assert_eq!(lib.choose("GER", 1939, Some(3)), "GER_1936.ai");
        assert_eq!(lib.choose("ITA", 1936, Some(6)), "default.ai");
        assert!(lib.get("ITA.ai").is_none());
        // Without a mod folder the flag hides the game's files from the
        // choice, but they still load.
        let mut lib = AiLibrary {
            moddir_only: true,
            ..AiLibrary::default()
        };
        lib.insert("ger_1936.ai", "war = 1");
        lib.insert("default.ai", "war = 1");
        assert_eq!(lib.choose("GER", 1936, Some(3)), "default.ai");
        assert!(lib.get("default.ai").is_some());
    }

    #[test]
    fn front_and_garrison_blocks() {
        let ai = AiFile::from_root(&parse(
            "max_front_ratio = 1.2 max_front_ratios = { TUR = 8 }
             front = { recklessness = 2 distrib_vs_human = reactive occupied = 0.5 }
             garrison = { beach = 10 war_target = 50 country_priorities = { FRA = -1 } }
             military = { evac_islands = yes max_front_ratio = 4 max_batch_war = 200 }",
        ));
        assert_eq!(
            ai.front.max_front_ratio,
            Some(1.2),
            "military does not read it"
        );
        assert_eq!(ai.front.max_front_ratios["TUR"], 8.0);
        assert_eq!(ai.front.evac_islands, None, "nor that");
        assert_eq!(ai.front_ai.recklessness, 2);
        assert_eq!(
            ai.front_ai.distrib_vs_human,
            crate::front::Distrib::Reactive
        );
        assert_eq!(ai.front_ai.weights.occupied, 0.5);
        assert_eq!(ai.front_ai.weights.owned, 0.7);
        assert_eq!(ai.garrison.priority("beach"), 10);
        assert_eq!(ai.garrison.country_priorities.len(), 1);
        assert_eq!(ai.military.max_batch_war, 200, "the planner still reads it");
        // The front and garrison blocks' keys are known ones, not unknown
        // top-level keys that end the reading.
        let applied = AiFile::default().apply(&parse(
            "front = { a_unknown = 1 } garrison = { b_unknown = 2 } war = 7",
        ));
        assert!(applied.unknown.is_empty(), "{applied:?}");
    }

    #[test]
    fn modes() {
        assert!(BuildMode::Yes.allows(false) && BuildMode::Yes.allows(true));
        assert!(!BuildMode::No.allows(true));
        assert!(BuildMode::AtWar.allows(true) && !BuildMode::AtWar.allows(false));
        assert!(BuildMode::NotAtWar.allows(false) && !BuildMode::NotAtWar.allows(true));
        assert_eq!(BuildMode::parse("NOT_ATWAR"), BuildMode::NotAtWar);
    }
}
