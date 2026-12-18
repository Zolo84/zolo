//! Scenarios: `scenarios/*.eug` files plus the files they `include`.
//!
//! An `.eug` holds a `header = { name startdate selectable }` block and then
//! global data and `country = { ... }` blocks, typically split into included
//! files per country.

use crate::{load_script, Diplomacy, GameDate, Relation, Unit, Vfs, Warning};
use dh_text::{Block, Item};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct ScenarioInfo {
    /// Game-relative path of the `.eug` file.
    pub path: String,
    pub name: String,
    pub start: Option<GameDate>,
    pub selectable: Vec<String>,
}

impl ScenarioInfo {
    fn from_root(path: &str, root: &Block) -> Self {
        let header = root.get_block("header");
        ScenarioInfo {
            path: path.to_owned(),
            name: header
                .and_then(|h| h.get_str("name"))
                .unwrap_or(path)
                .to_owned(),
            start: header
                .and_then(|h| h.get_block("startdate"))
                .and_then(GameDate::from_block),
            selectable: header
                .and_then(|h| h.get_block("selectable"))
                .map(|b| {
                    b.values()
                        .filter_map(|v| Some(v.as_scalar()?.text.clone()))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CountrySetup {
    pub tag: String,
    pub capital: Option<u32>,
    pub owned: Vec<u32>,
    pub controlled: Vec<u32>,
    pub national: Vec<u32>,
    pub units: Vec<Unit>,
    pub relations: Vec<Relation>,
    pub stockpiles: Stockpiles,
    /// Its production queue (`division_development` and the other item
    /// blocks), in queue order.
    pub production: Vec<crate::Development>,
    /// The full block, for fields not yet modelled.
    pub raw: Block,
}

/// National stockpiles a scenario starts a country with.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stockpiles {
    pub supplies: f64,
    pub oil: f64,
    pub manpower: f64,
    pub energy: f64,
    pub metal: f64,
    pub rare_materials: f64,
    pub money: f64,
    pub transports: f64,
    pub escorts: f64,
}

impl Stockpiles {
    pub fn from_block(b: &Block) -> Self {
        let v = |key: &str| b.get_f64(key).unwrap_or(0.0);
        Stockpiles {
            supplies: v("supplies"),
            oil: v("oil"),
            manpower: v("manpower"),
            energy: v("energy"),
            metal: v("metal"),
            rare_materials: v("rare_materials"),
            money: v("money"),
            transports: v("transports"),
            escorts: v("escorts"),
        }
    }
}

impl CountrySetup {
    pub fn from_block(b: &Block) -> Option<Self> {
        let ids = |key: &str| -> Vec<u32> {
            b.get_block(key)
                .map(|l| l.ints().filter_map(|i| u32::try_from(i).ok()).collect())
                .unwrap_or_default()
        };
        Some(CountrySetup {
            tag: b.get_str("tag")?.to_ascii_uppercase(),
            capital: b.get_i64("capital").and_then(|c| u32::try_from(c).ok()),
            owned: ids("ownedprovinces"),
            controlled: ids("controlledprovinces"),
            national: ids("nationalprovinces"),
            units: Unit::all_in(b),
            relations: Relation::all_in(b),
            stockpiles: Stockpiles::from_block(b),
            production: crate::Development::all_in(b),
            raw: b.clone(),
        })
    }
}

/// Buildings and other per-province state set by a scenario `province` block.
#[derive(Debug, Clone, PartialEq)]
pub struct ProvinceSetup {
    pub id: u32,
    /// Current land fort level.
    pub land_fort: f64,
    pub coastal_fort: f64,
    /// Current IC (`ic = { size current_size }` or `ic = n`), when set.
    pub ic: Option<f64>,
    /// Current weather, when the block sets it.
    pub weather: Option<crate::Weather>,
    /// Victory points (`points`, the province's `+0x19E`), when set.
    pub points: Option<i64>,
    /// Naval and air base levels (`naval_base`, `air_base`: building
    /// slots 7 and 6, `0x4ECC40` / `0x4ECC30`), when the block sets them.
    /// A province's buildings may come in several blocks.
    pub naval_base: Option<f64>,
    pub air_base: Option<f64>,
    /// Anti-aircraft and radar levels (`anti_air`, `radar_station`:
    /// building slots 4 and 8), when the block sets them.
    pub anti_air: Option<f64>,
    pub radar_station: Option<f64>,
    /// `province_revoltrisk` (token 0xF5, `0x562033`): the province's
    /// nationalism (`P+0x21E`, `atof`, not clamped), when set.
    pub nationalism: Option<f64>,
}

impl ProvinceSetup {
    pub fn from_block(b: &Block) -> Option<Self> {
        // A building is `key = n` or `key = { size = n current_size = m }`.
        let size = |key: &str| match b.get(key) {
            Some(dh_text::Value::Block(s)) => s
                .get_f64("current_size")
                .or(s.get_f64("size"))
                .unwrap_or(0.0),
            Some(dh_text::Value::Scalar(v)) => v.as_f64().unwrap_or(0.0),
            None => 0.0,
        };
        Some(ProvinceSetup {
            id: u32::try_from(b.get_i64("id")?).ok()?,
            land_fort: size("landfort"),
            coastal_fort: size("coastalfort"),
            ic: b.get("ic").map(|_| size("ic")),
            weather: b.get_str("weather").and_then(crate::Weather::from_name),
            points: b.get_i64("points"),
            naval_base: b.get("naval_base").map(|_| size("naval_base")),
            air_base: b.get("air_base").map(|_| size("air_base")),
            anti_air: b.get("anti_air").map(|_| size("anti_air")),
            radar_station: b.get("radar_station").map(|_| size("radar_station")),
            nationalism: b.get_f64("province_revoltrisk"),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Scenario {
    pub info: ScenarioInfo,
    /// All top-level items with includes spliced in place.
    pub root: Block,
    pub countries: Vec<CountrySetup>,
    pub diplomacy: Diplomacy,
    pub provinces: Vec<ProvinceSetup>,
    /// The `weather` block (`globaldata.weather`, or a top-level one).
    pub weather: crate::WeatherSetup,
    pub rules: Rules,
}

/// The scenario's `rules` block (`globaldata.rules`, or a top-level one):
/// which parts of the game run. A missing key means `yes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub diplomacy: bool,
    /// Off: provinces yield nothing, the IC makes no supplies or money and
    /// manpower does not grow (economy.md §1).
    pub production: bool,
    pub technology: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            diplomacy: true,
            production: true,
            technology: true,
        }
    }
}

impl Rules {
    pub fn from_block(b: &Block) -> Self {
        let get = |k| b.get_bool(k).unwrap_or(true);
        Rules {
            diplomacy: get("diplomacy"),
            production: get("production"),
            technology: get("technology"),
        }
    }
}

impl Scenario {
    /// Lists `scenarios/*.eug` with their headers.
    pub fn list(vfs: &Vfs, warnings: &mut Vec<Warning>) -> Vec<ScenarioInfo> {
        vfs.list_files("scenarios")
            .into_iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".eug"))
            .filter_map(|f| {
                let root = load_script(vfs, &f, warnings).ok()?;
                Some(ScenarioInfo::from_root(&f, &root))
            })
            .collect()
    }

    pub fn load(vfs: &Vfs, path: &str, warnings: &mut Vec<Warning>) -> std::io::Result<Self> {
        let mut seen = HashSet::new();
        let root = load_with_includes(vfs, path, &mut seen, warnings)?;
        let countries = root
            .get_all("country")
            .filter_map(|v| CountrySetup::from_block(v.as_block()?))
            .collect();
        let weather = root
            .get_block("globaldata")
            .and_then(|g| g.get_block("weather"))
            .or_else(|| root.get_block("weather"))
            .map(crate::WeatherSetup::from_block)
            .unwrap_or_default();
        let rules = root
            .get_block("globaldata")
            .and_then(|g| g.get_block("rules"))
            .or_else(|| root.get_block("rules"))
            .map(Rules::from_block)
            .unwrap_or_default();
        Ok(Scenario {
            info: ScenarioInfo::from_root(path, &root),
            weather,
            rules,
            diplomacy: Diplomacy::from_globaldata(root.get_block("globaldata")),
            provinces: root
                .get_all("province")
                .filter_map(|v| ProvinceSetup::from_block(v.as_block()?))
                .collect(),
            root,
            countries,
        })
    }
}

fn load_with_includes(
    vfs: &Vfs,
    path: &str,
    seen: &mut HashSet<String>,
    warnings: &mut Vec<Warning>,
) -> std::io::Result<Block> {
    seen.insert(normalize(path));
    let mut out = Block::default();
    for item in load_script(vfs, path, warnings)?.items {
        let include = match &item {
            Item::Field(f) if f.key.eq_ignore_ascii_case("include") => {
                f.value.as_scalar().map(|s| (s.text.clone(), f.line))
            }
            _ => None,
        };
        let Some((target, line)) = include else {
            out.items.push(item);
            continue;
        };
        let warn = |message: String| Warning {
            file: path.to_owned(),
            line,
            message,
        };
        // Paths are game-relative; fall back to relative to the including file.
        let resolved = [target.clone(), sibling(path, &target)]
            .into_iter()
            .find(|p| vfs.exists(p));
        match resolved {
            None => warnings.push(warn(format!("include not found: {target}"))),
            Some(p) if seen.contains(&normalize(&p)) => {
                warnings.push(warn(format!("include cycle: {target}")))
            }
            Some(p) => match load_with_includes(vfs, &p, seen, warnings) {
                Ok(inner) => out.items.extend(inner.items),
                Err(e) => warnings.push(warn(format!("include {target}: {e}"))),
            },
        }
    }
    seen.remove(&normalize(path));
    Ok(out)
}

fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn sibling(path: &str, name: &str) -> String {
    let path = path.replace('\\', "/");
    match path.rfind('/') {
        Some(i) => format!("{}/{name}", &path[..i]),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn loads_scenario_with_includes() {
        let dir = std::env::temp_dir().join(format!("dh-data-scn-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Scenarios/1936")).unwrap();
        fs::write(
            dir.join("Scenarios/1936.eug"),
            "header = { name = \"Test 1936\" startdate = { year = 1936 month = january day = 0 } selectable = { GER } }\n\
             globaldata = { rules = { production = no } }\n\
             include = \"scenarios\\1936\\ger.inc\"\ninclude = \"missing.inc\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("Scenarios/1936/GER.inc"),
            "country = { tag = ger capital = 2 ownedprovinces = { 1 2 3 } controlledprovinces = { 1 2 } }\n\
             include = \"scenarios/1936.eug\"\n",
        )
        .unwrap();

        let vfs = Vfs::new(&dir);
        let mut warnings = Vec::new();
        let list = Scenario::list(&vfs, &mut warnings);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].start, Some(GameDate::new(1936, 1, 1)));

        let s = Scenario::load(&vfs, &list[0].path, &mut warnings).unwrap();
        assert_eq!(s.info.name, "Test 1936");
        assert_eq!(
            (s.rules.production, s.rules.diplomacy),
            (false, true),
            "a missing rule is on"
        );
        assert_eq!(s.countries.len(), 1);
        let ger = &s.countries[0];
        assert_eq!(
            (
                ger.tag.as_str(),
                ger.capital,
                ger.owned.len(),
                ger.controlled.len()
            ),
            ("GER", Some(2), 3, 2)
        );
        let msgs: Vec<_> = warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(
            msgs,
            [
                "include cycle: scenarios/1936.eug",
                "include not found: missing.inc"
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
