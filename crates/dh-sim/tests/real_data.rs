//! Movement against a real Darkest Hour install; skipped unless `DH_GAME_DIR` is set.

use dh_data::{Scenario, Vfs};
use dh_sim::march::March;
use dh_sim::movement::MoveContext;
use dh_sim::{Simulation, World};
use std::sync::Arc;

fn game_vfs() -> Option<Vfs> {
    let dir = std::path::PathBuf::from(std::env::var_os("DH_GAME_DIR")?);
    Some(Vfs::new(dir))
}

fn load() -> Option<(MoveContext, Scenario)> {
    let vfs = game_vfs()?;
    let mut warnings = Vec::new();
    let scenario = Scenario::load(&vfs, "scenarios/1936.eug", &mut warnings).ok()?;
    Some((MoveContext::load(&vfs).unwrap(), scenario))
}

/// The worked example of `docs/spec/land-movement.md` §9 for VIII. Armeekorps,
/// in the variants without the chief of staff's speed bonus (not modelled yet).
#[test]
fn hop_times_match_worked_example() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let corps = scenario
        .countries
        .iter()
        .flat_map(|c| &c.units)
        .find(|u| u.name == "VIII. Armeekorps")
        .expect("VIII. Armeekorps in the 1936 scenario");
    assert_eq!(corps.location, Some(300));
    let hours = |from: u32, to: u32| {
        ctx.hop_hours(
            &corps.divisions,
            from,
            ctx.adjacency.link(from, to).unwrap(),
            false,
            &Default::default(),
        )
    };
    assert_eq!(hours(300, 299), Some(21), "Berlin → Potsdam");
    assert_eq!(
        hours(300, 308),
        Some(60),
        "Berlin → Küstrin across the Oder"
    );
    assert_eq!(
        hours(302, 301),
        Some(125),
        "Stettin → Stralsund (forest, river)"
    );

    // Weather at Potsdam scales infantry speed by 1 + MOV_<weather>.
    let link = ctx.adjacency.link(300, 299).unwrap();
    let mut cond = dh_sim::movement::MoveConditions::default();
    let mut weather_hours = |w| {
        cond.weather = w;
        ctx.hop_hours(&corps.divisions, 300, link, false, &cond)
            .unwrap()
    };
    use dh_data::Weather;
    // 21 h in clear weather means distance / speed is in 21..22 h.
    assert_eq!(weather_hours(Weather::Snowing), 33); // ÷ 0.65
    assert_eq!(weather_hours(Weather::Muddy), 43); // ÷ 0.5
    assert_eq!(weather_hours(Weather::Blizzard), 72); // ÷ 0.3
}

#[test]
fn corps_marches_along_its_route() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (world, _) = World::from_scenario(&scenario);
    let mut sim = Simulation::new(world, 1);
    let index = sim
        .world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    let route = March::order(&ctx, &mut sim.world, index, 299).unwrap();
    assert_eq!(route, [300, 299]);
    sim.add_system(March::new(ctx));
    sim.run_hours(20);
    assert_eq!(sim.world.units[index].unit.location, Some(300));
    sim.run_hours(1);
    assert_eq!(sim.world.units[index].unit.location, Some(299));
    assert!(sim.world.units[index].route.is_empty());
}

/// Without a war German troops stay out of France; with one they cross the
/// border and take control of the French provinces they enter (French troops
/// on the route are removed first, as battles are not resolved yet).
#[test]
fn war_opens_the_border() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    let index = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    assert!(March::order(&ctx, &mut world, index, 56).is_err());
    world.add_war("GER", "FRA");
    let route = March::order(&ctx, &mut world, index, 56).expect("route to Paris once at war");
    assert_eq!(route.first(), Some(&300));
    for &p in &route {
        let defenders: Vec<usize> = world.enemy_land_units("GER", p).collect();
        for d in defenders {
            world.units[d].unit.location = None;
        }
    }
    let mut sim = Simulation::new(world, 1);
    sim.add_system(March::new(ctx));
    while !sim.world.units[index].route.is_empty() && sim.world.hour < 5000 {
        sim.tick();
    }
    assert_eq!(sim.world.units[index].unit.location, Some(56));
    assert_eq!(
        sim.world.controller.get(&56).map(String::as_str),
        Some("GER")
    );
    assert_eq!(sim.world.owner.get(&56).map(String::as_str), Some("FRA"));
}

/// A battle starts as soon as the next province on the route holds enemy land
/// units; the attacker waits at the border until the province is clear.
#[test]
fn battle_starts_before_entering_a_defended_province() {
    use dh_sim::Engage;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    world.add_war("GER", "FRA");
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    let route = March::order(&ctx, &mut world, corps, 56).unwrap();
    // The first French-held province on the way and the stop before it.
    let pos = route
        .iter()
        .position(|&p| world.enemy_land_units("GER", p).next().is_some())
        .expect("French troops somewhere on the road to Paris");
    let (border, defended) = (route[pos - 1], route[pos]);
    let defenders: Vec<usize> = world.enemy_land_units("GER", defended).collect();

    let mut sim = Simulation::new(world, 1);
    sim.add_system(Engage);
    sim.add_system(March::new(ctx));
    let limit = 5000;
    while sim.world.units[corps].unit.location != Some(border) && sim.world.hour < limit {
        sim.tick();
    }
    assert_eq!(sim.world.units[corps].unit.location, Some(border));
    let reached = sim.world.hour;
    sim.tick();
    let battle = sim
        .world
        .battle_at(defended)
        .expect("battle for the defended province");
    assert!(battle.attackers.contains(&corps));
    assert!(battle.started <= reached + 1);

    sim.run_hours(1000); // far past any hop time: still held up at the border
    assert_eq!(sim.world.units[corps].unit.location, Some(border));

    for d in defenders {
        sim.world.units[d].unit.location = None; // defenders destroyed
    }
    sim.run_hours(2);
    assert!(sim.world.battle_at(defended).is_none());
    assert_eq!(sim.world.units[corps].unit.location, Some(defended));
    assert_eq!(
        sim.world.controller.get(&defended).map(String::as_str),
        Some("GER")
    );
}

/// The worked example of `docs/spec/land-combat.md` §6: V. Armeekorps attacks
/// 8ème Armée in Strasbourg across the Rhine and into the Maginot forts. The
/// spec's own simulation (no night, 2000 runs) has the attackers break off in
/// every run, after 11–24 hours (mean 15.5) — with the random damage ranges
/// of `misc.txt` as they are written; the game adds one to each (§8.1: ORG
/// and STR `1 + rand() % 3` instead of `% 2`), which makes the attack
/// break off sooner, after about 12 hours on average. Like the example it assumes no
/// leaders, no command-limit penalty, no surprise and no combat events,
/// dig-in 0 and dissent 0 (both sides have neither in the 1936 scenario).
#[test]
fn strasbourg_attack_breaks_off_like_the_spec_example() {
    use dh_sim::{Combat, Engage};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut base, _) = World::from_scenario(&scenario);
    base.add_war("GER", "FRA");
    let corps = base
        .units
        .iter()
        .position(|u| u.unit.name == "V. Armeekorps")
        .unwrap();
    assert_eq!(base.units[corps].unit.location, Some(314));
    assert!(
        base.enemy_land_units("GER", 73).next().is_some(),
        "French troops in Strasbourg"
    );

    let (mut broke_off, mut hours) = (0, Vec::new());
    for seed in 1..=200u64 {
        let mut world = base.clone();
        March::order(&ctx, &mut world, corps, 73).unwrap();
        let mut sim = Simulation::new(world, seed);
        let mut combat = Combat::new(ctx.clone(), &scenario);
        combat.night = false;
        combat.supply = false; // the example assumes ESE = 1
        combat.leaders = false;
        combat.command_limit = false;
        combat.surprise = false;
        combat.events = false;
        sim.add_system(Engage);
        sim.add_system(combat);
        sim.add_system(March::new(ctx.clone()));
        let start = sim.world.hour;
        while sim.world.units[corps].route.front() == Some(&73) && sim.world.hour < start + 200 {
            sim.tick();
        }
        if sim.world.units[corps].unit.location == Some(314) {
            broke_off += 1;
            hours.push(sim.world.hour - start);
        }
    }
    let mean = hours.iter().sum::<u64>() as f64 / hours.len().max(1) as f64;
    eprintln!(
        "attack broke off in {broke_off}/200 runs after {}..={} h (mean {mean:.1})",
        hours.iter().min().unwrap_or(&0),
        hours.iter().max().unwrap_or(&0)
    );
    assert!(broke_off >= 190);
    assert!((9.0..=15.0).contains(&mean), "mean {mean}");
}

/// Berlin connects to the German capital; a lone captured Paris does not.
#[test]
fn supply_follows_controlled_land_to_the_capital() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let (mut world, _) = World::from_scenario(&scenario);
    assert!(world.in_supply(&ctx, "GER", 300));
    world.add_war("GER", "FRA");
    world.controller.insert(56, "GER".into());
    assert!(!world.in_supply(&ctx, "GER", 56));
    assert_eq!(world.supply_speed_factor(&ctx, "GER", 56), 0.1);
}

/// Leaders of the 1936 scenario (land-combat.md §2.3): the German corps have
/// none and fight under the built-in rank-25 leader (limit 1, skill 0); the
/// 21 `leader = N` lines of China and Yunnan all resolve, with the ranks the
/// spec lists for 1 January 1936.
#[test]
fn scenario_1936_leaders_resolve() {
    use dh_sim::leaders::UNRANKED;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let (mut world, _) = World::from_scenario(&scenario);
    let notes = world.load_leaders(&game_vfs().unwrap()).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(world.leaders.len(), 16757);

    for name in ["VIII. Armeekorps", "V. Armeekorps"] {
        let corps = world
            .units
            .iter()
            .position(|u| u.unit.name == name)
            .unwrap();
        let leader = world.stack_leader(corps);
        assert_eq!(
            (leader.id, leader.rank, leader.country.as_str()),
            (None, UNRANKED, "GER")
        );
        assert_eq!(leader.command_limit(&world.params), 1);
        assert_eq!(world.leader_skill(&leader), 0.0);
        assert_eq!(world.units[corps].unit.divisions.len(), 3);
        assert!(!world.within_command_limit(corps));
        assert!(!world.under_hq_influence(&ctx, corps));
    }

    let assigned: Vec<_> = world
        .leaders
        .values()
        .filter(|l| l.unit.is_some())
        .collect();
    assert_eq!(assigned.len(), 21);
    let rank = |id: i64| world.leaders[&id].rank;
    assert_eq!((rank(50250), rank(501006)), (1, 1));
    assert_eq!(
        [rank(50082), rank(50208), rank(50206), rank(50319)],
        [2, 2, 2, 2]
    );
    assert_eq!(assigned.iter().filter(|l| l.rank == 3).count(), 15);

    // Long Yun (skill 1, rank 1) commands Yunnan Jingbei, now of Yunnan.
    let yunnan = world
        .units
        .iter()
        .position(|u| u.unit.name == "Yunnan Jingbei")
        .unwrap();
    let long_yun = world.stack_leader(yunnan);
    assert_eq!(
        (long_yun.id, long_yun.country.as_str()),
        (Some(501006), "CYN")
    );
    assert_eq!(long_yun.command_limit(&world.params), 9);
    assert_eq!(world.leader_skill(&long_yun), 1.0);
    assert!(world.within_command_limit(yunnan));

    // German land leaders available in 1936 by rank 0..=3 (§2.3.3: 2/16/67/94).
    let data = dh_data::Leaders::load(&game_vfs().unwrap(), &mut Vec::new()).unwrap();
    let mut by_rank = [0; 4];
    for l in data
        .of_country("GER")
        .filter(|l| l.branch == Some(dh_data::Branch::Land) && l.start_year <= 1936)
    {
        by_rank[world.leaders[&l.id].rank as usize] += 1;
    }
    assert_eq!(by_rank, [2, 16, 67, 94]);
    // No stack of the 1936 scenario is a real HQ: no leader of rank 0 or 1 has
    // an HQ division.
    assert!((0..world.units.len()).all(|u| !world.is_hq(u)));
}

/// Islands of the shipped map (land-combat.md §4.3): 125 land provinces
/// whose regular neighbours are all sea, Malta and Crete among them;
/// multi-province islands such as Sicily are not.
#[test]
fn islands_of_the_shipped_map() {
    let Some((ctx, _)) = load() else {
        return;
    };
    // Province 0 is the dummy without links.
    let islands: Vec<u32> = (1..ctx.provinces.len() as u32)
        .filter(|&p| ctx.is_island(p))
        .collect();
    for p in [31, 396, 444, 576, 800, 1193, 1599, 1685, 1729, 1867] {
        assert!(islands.contains(&p), "{p} is an island");
    }
    for p in [292, 293, 294, 405] {
        assert!(!islands.contains(&p), "{p} is linked to land");
    }
    assert_eq!(islands.len(), 125);
}

/// Country dissent and stack dig-in come from the 1936 scenario
/// (land-combat.md §4.4, §4.6); the shipped difficulty table has no combat
/// modifier on NORMAL.
#[test]
fn scenario_dissent_dig_in_and_difficulty() {
    let Some((_, scenario)) = load() else {
        return;
    };
    let (world, _) = World::from_scenario(&scenario);
    let dissent = |tag: &str| world.countries[tag].dissent;
    assert_eq!(
        [
            dissent("SOV"),
            dissent("CHI"),
            dissent("SIK"),
            dissent("GER")
        ],
        [15.0, 25.0, 30.0, 0.0]
    );
    let jun = world
        .units
        .iter()
        .find(|u| u.owner == "CHI" && u.unit.name == "1. Jun")
        .unwrap();
    assert_eq!(jun.dig_in, 20.0);
    let corps = world
        .units
        .iter()
        .find(|u| u.unit.name == "V. Armeekorps")
        .unwrap();
    assert_eq!(corps.dig_in, 0.0);

    let difficulty = dh_data::Difficulty::load(&game_vfs().unwrap()).unwrap();
    let combat =
        |block: &str| -> Vec<i32> { (0..5).map(|l| difficulty.get(block, "COMBAT", l)).collect() };
    assert_eq!(combat("HUMAN"), [10, 5, 0, -5, -10]);
    assert_eq!(combat("AI"), [-20, -10, 0, 10, 20]);
    for block in ["AXIS", "ALLIES", "COMINTERN", "NEUTRAL"] {
        assert_eq!(combat(block), [0; 5]);
    }
    assert_eq!(difficulty.modifier("COMBAT", 2, false, None), 0.0);
}

/// The Strasbourg battle of `strasbourg_attack_breaks_off_like_the_spec_example`
/// with leaders loaded and the command limit on, as in the game: the
/// variant with command limits of land-combat.md §6. Neither stack has a
/// leader, so each has limit 1: two of the three attacking divisions and
/// three of the four defending ones fight at a quarter. Prints the outcome
/// the spec quotes.
#[test]
fn strasbourg_attack_with_command_limits() {
    use dh_sim::{Combat, Engage};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut base, _) = World::from_scenario(&scenario);
    base.load_leaders(&game_vfs().unwrap()).unwrap();
    base.add_war("GER", "FRA");
    let corps = base
        .units
        .iter()
        .position(|u| u.unit.name == "V. Armeekorps")
        .unwrap();
    let defenders: Vec<usize> = base.enemy_land_units("GER", 73).collect();
    assert!(defenders
        .iter()
        .all(|&d| base.units[d].unit.leader.is_none()));
    let strength = |world: &World, units: &[usize]| -> f64 {
        units
            .iter()
            .flat_map(|&u| &world.units[u].unit.divisions)
            .map(|d| d.strength.unwrap_or(100.0))
            .sum()
    };

    let runs = 200u64;
    let (mut broke_off, mut held, mut hours) = (0, 0, Vec::new());
    let (mut att_left, mut def_left) = (0.0, 0.0);
    for seed in 1..=runs {
        let mut world = base.clone();
        March::order(&ctx, &mut world, corps, 73).unwrap();
        let mut sim = Simulation::new(world, seed);
        let mut combat = Combat::new(ctx.clone(), &scenario);
        combat.night = false;
        combat.supply = false;
        sim.add_system(Engage);
        sim.add_system(combat);
        sim.add_system(March::new(ctx.clone()));
        let start = sim.world.hour;
        while sim.world.units[corps].route.front() == Some(&73) && sim.world.hour < start + 300 {
            sim.tick();
        }
        match sim.world.units[corps].unit.location {
            Some(314) => broke_off += 1,
            Some(73) => held += 1,
            _ => {}
        }
        hours.push(sim.world.hour - start);
        att_left += strength(&sim.world, &[corps]);
        def_left += strength(&sim.world, &defenders);
    }
    let mean = hours.iter().sum::<u64>() as f64 / hours.len() as f64;
    eprintln!(
        "with command limits: attack broke off in {broke_off}/{runs} runs, took the province in \
         {held}; {}..={} h (mean {mean:.1}); strength left: attackers {:.0}/300, defenders {:.0}/340",
        hours.iter().min().unwrap(),
        hours.iter().max().unwrap(),
        att_left / runs as f64,
        def_left / runs as f64,
    );
    assert_eq!(broke_off + held, runs);
    // Both sides hit far less often, so the attack holds on longer than
    // without the penalty (mean about 12 h), but still breaks off.
    assert!(broke_off >= 190);
    assert!((35.0..=70.0).contains(&mean), "mean {mean}");
}

/// Technologies the 1936 countries start with (land-combat.md §3.7, §4.4):
/// Basic Construction Engineering (5080) lets 59 of the 78 dig in, and
/// Japan's cryptography (5350) raises its land surprise to 1.15. Only
/// stacks of countries at war dig in: China's grow from 01:00 on the first
/// day (its scenario level of 20 is already the maximum), Germany's only
/// once it goes to war.
#[test]
fn scenario_techs_and_dig_in() {
    use dh_sim::DigIn;
    let Some((_, scenario)) = load() else {
        return;
    };
    let (mut world, _) = World::from_scenario(&scenario);
    let warnings = world.load_techs(&game_vfs().unwrap());
    assert!(warnings.is_empty(), "{warnings:?}");
    let country = |world: &World, tag: &str| world.countries[tag].clone();
    assert!((country(&world, "JAP").land_surprise - 1.15).abs() < 1e-6);
    assert_eq!(country(&world, "GER").land_surprise, 1.0);
    for tag in ["GER", "FRA", "ITA", "JAP", "CHI", "CHC"] {
        assert!(country(&world, tag).allow_dig_in, "{tag}");
    }
    let unable: Vec<&str> = world
        .countries
        .values()
        .filter(|c| !c.allow_dig_in)
        .map(|c| c.tag.as_str())
        .collect();
    assert_eq!(world.countries.len(), 78);
    assert_eq!(
        unable,
        [
            "AFG", "BHU", "CGX", "CSX", "CXB", "CYN", "ETH", "HAI", "IRQ", "LIB", "MON", "NEP",
            "OMN", "PER", "SAU", "SIK", "TAN", "TIB", "YEM"
        ]
    );
    // Only Japan starts with a land surprise technology.
    let surprising: Vec<&str> = world
        .countries
        .values()
        .filter(|c| c.land_surprise != 1.0)
        .map(|c| c.tag.as_str())
        .collect();
    assert_eq!(surprising, ["JAP"]);

    let find = |world: &World, owner: &str, dug: bool| {
        world
            .units
            .iter()
            .position(|u| {
                u.owner == owner
                    && u.unit.branch == dh_data::Branch::Land
                    && u.unit.location.is_some()
                    && (u.dig_in > 0.0) == dug
            })
            .unwrap()
    };
    let (chi_dug, chi_new) = (find(&world, "CHI", true), find(&world, "CHI", false));
    assert_eq!(world.units[chi_dug].dig_in, 20.0);
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(DigIn);
    while sim.date().hour != 1 {
        sim.tick();
    }
    let level = |sim: &Simulation, u: usize| sim.world.units[u].dig_in;
    assert_eq!(
        [chi_dug, chi_new, corps].map(|u| level(&sim, u)),
        [20.0, 1.0, 0.0]
    );
    sim.world.add_war("GER", "FRA");
    sim.run_days(3);
    assert_eq!(
        [chi_dug, chi_new, corps].map(|u| level(&sim, u)),
        [20.0, 4.0, 3.0]
    );
}

/// The Strasbourg battle with von Rundstedt (rank 1, skill 5, both
/// doctrines) given to V. Armeekorps, leaders, command limits, surprise and
/// combat events on (land-combat.md §2.4, §3.6, §3.7). He commands the
/// attackers; his three divisions are within his limit of 9 and fight at
/// 1.1 · 1.25. Surprise catches the defenders with 5 in 1000 (skill 5
/// against the built-in leader's 0), and an attackers' event comes with
/// 25 in 1000 an hour, of which about one in 25 draws an event. Prints the
/// outcome.
#[test]
fn strasbourg_attack_under_von_rundstedt() {
    use dh_sim::{Combat, Engage};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut base, _) = World::from_scenario(&scenario);
    base.load_leaders(&game_vfs().unwrap()).unwrap();
    base.add_war("GER", "FRA");
    let corps = base
        .units
        .iter()
        .position(|u| u.unit.name == "V. Armeekorps")
        .unwrap();
    let rundstedt = base.leaders.get_mut(&335).unwrap();
    assert_eq!((rundstedt.rank, rundstedt.skill), (1, 5));
    rundstedt.unit = Some(corps);
    base.units[corps].unit.leader = Some(335);
    assert!(base.within_command_limit(corps));

    let runs = 200u64;
    let (mut broke_off, mut held, mut hours) = (0, 0, Vec::new());
    let (mut surprised, mut events) = (0, std::collections::BTreeMap::new());
    for seed in 1..=runs {
        let mut world = base.clone();
        March::order(&ctx, &mut world, corps, 73).unwrap();
        let mut sim = Simulation::new(world, seed);
        let mut combat = Combat::new(ctx.clone(), &scenario);
        combat.night = false;
        combat.supply = false;
        sim.add_system(Engage);
        sim.add_system(combat);
        sim.add_system(March::new(ctx.clone()));
        let start = sim.world.hour;
        let mut last_event = None;
        while sim.world.units[corps].route.front() == Some(&73) && sim.world.hour < start + 400 {
            sim.tick();
            let Some(battle) = sim.world.battle_at(73) else {
                continue;
            };
            assert_eq!(battle.side(true).commander, Some(corps));
            assert_eq!(battle.side(true).country.as_deref(), Some("GER"));
            if battle.hours == 1 && battle.side(false).surprised {
                surprised += 1;
            }
            if battle.event != last_event {
                if let Some(e) = battle.event {
                    assert!(!e.kind.defensive(), "the defenders have no skill");
                    *events.entry(format!("{:?}", e.kind)).or_insert(0) += 1;
                }
                last_event = battle.event;
            }
        }
        match sim.world.units[corps].unit.location {
            Some(314) => broke_off += 1,
            Some(73) => held += 1,
            _ => {}
        }
        hours.push(sim.world.hour - start);
    }
    let mean = hours.iter().sum::<u64>() as f64 / hours.len() as f64;
    eprintln!(
        "under von Rundstedt: attack broke off in {broke_off}/{runs} runs, took the province in \
         {held}; {}..={} h (mean {mean:.1}); defenders surprised in {surprised}; events {events:?}",
        hours.iter().min().unwrap(),
        hours.iter().max().unwrap(),
    );
    assert_eq!(broke_off + held, runs);
    // About 1 surprise and 15 events expected over all runs.
    assert!(surprised <= 6);
    assert!((1..=40).contains(&events.values().sum::<u32>()));
}

/// Military access of the 1936 scenario (land-movement.md §1.4): the
/// country whose block has `relation = { tag = X access = yes }` may enter
/// X's territory, e.g. Britain Iraq's and the Soviet Union Mongolia's, not
/// the other way round.
#[test]
fn scenario_military_access() {
    let Some((_, scenario)) = load() else {
        return;
    };
    let (world, _) = World::from_scenario(&scenario);
    let pairs: Vec<String> = world
        .access
        .iter()
        .map(|(a, b)| format!("{a}>{b}"))
        .collect();
    assert_eq!(
        pairs,
        [
            "CHI>CSX", "CHI>CXB", "CSX>CHI", "CSX>CXB", "CXB>CHI", "CXB>CSX", "ENG>BHU", "ENG>IRQ",
            "ENG>NEP", "ENG>OMN", "ENG>YEM", "JAP>MAN", "MAN>JAP", "POR>SAF", "SOV>MON", "SOV>TAN",
            "USA>CUB", "USA>LIB", "USA>PHI"
        ]
    );
    assert!(world.has_access("ENG", "IRQ") && !world.has_access("IRQ", "ENG"));
}

/// The defaults are the shipped `misc.txt` read at the documented positions;
/// the mod `settings.cfg` selects changes them.
#[test]
fn params_come_from_misc_txt() {
    use dh_data::{open_install, Misc};
    use dh_sim::Params;
    let Some(dir) = std::env::var_os("DH_GAME_DIR") else {
        return;
    };
    let vanilla = Params::from_misc(&Misc::load(&Vfs::new(&dir)).unwrap());
    assert_eq!(vanilla, Params::default());

    let modded = Params::from_misc(&Misc::load(&open_install(&dir)).unwrap());
    assert_eq!(modded.surprise, -0.4);
    assert_eq!(modded.land_command_limit, [12, 9, 6, 3]);
    assert_eq!(modded.ground_defence_efficiency, 1.0);
    assert_eq!((modded.dig_in_max, modded.dig_in_daily), (30.0, 1.5));

    let (_, scenario) = load().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&open_install(&dir)).unwrap();
    assert_eq!(world.params, modded);
}

/// The mod `settings.cfg` selects ("Darkest Hour Full") switches to its own
/// map (`map[1]` = 1: `map/Map_1`, 2770 provinces) with real distances
/// (`map[3]` = 1: `airdist.tbl`); the base game keeps the pixel model.
#[test]
fn the_selected_mod_brings_its_own_map() {
    use dh_data::localisation::Language;
    use dh_data::{open_install, Localisation};
    let Some(dir) = std::env::var_os("DH_GAME_DIR") else {
        return;
    };
    let vanilla = MoveContext::load(&Vfs::new(&dir)).unwrap();
    assert!(vanilla.airdist.is_none());

    let vfs = open_install(&dir);
    let ctx = MoveContext::load(&vfs).unwrap();
    assert_eq!(ctx.provinces.len(), 2770);
    let airdist = ctx.airdist.as_ref().expect("airdist.tbl of Map_1");
    assert_eq!(airdist.max_province(), 2769);
    let loc = Localisation::load(&vfs, Language::English);
    assert_eq!(loc.text("PROV107"), "Strasbourg");
    assert_eq!(loc.text("PROV134"), "Stuttgart");
    // Stuttgart and Strasbourg are about 120 km apart.
    let d = ctx.distance(134, 107).unwrap() * 100.0;
    assert!((90.0..150.0).contains(&d), "{d} km");
}

/// A year of weather on the 1936 map: fronts build up to 24, arctic winters
/// freeze, and summers thaw the temperate north.
#[test]
fn a_year_of_weather() {
    use dh_data::{Climate, Weather};
    use dh_sim::WeatherSystem;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (world, _) = World::from_scenario(&scenario);
    let mut sim = Simulation::new(world, 7);
    sim.add_system(WeatherSystem::new(ctx.clone()));
    let share = |w: &World, climate: Climate, f: &dyn Fn(Weather) -> bool| {
        let ps: Vec<u32> = (0..ctx.provinces.len() as u32)
            .filter(|&p| {
                ctx.province(p)
                    .is_some_and(|i| i.climate == climate && i.north && !i.is_water())
            })
            .collect();
        ps.iter().filter(|&&p| f(w.weather_at(p))).count() as f32 / ps.len() as f32
    };
    // The state on the first of each month, February 1936 to January 1937.
    let mut stats = Vec::new();
    for month in 1..=12 {
        while sim.world.date.month == month && sim.world.hour < 24 * 400 {
            sim.tick();
        }
        let w = &sim.world;
        let wet = (0..ctx.provinces.len() as u32)
            .filter(|&p| w.weather_at(p).is_precipitation())
            .count() as f32
            / ctx.provinces.len() as f32;
        stats.push((
            w.weather_fronts.len(),
            wet,
            share(w, Climate::Arctic, &|x| x.is_cold()),
            share(w, Climate::Temperate, &|x| x.is_cold()),
            share(w, Climate::Muddy, &|x| x == Weather::Muddy),
        ));
    }
    eprintln!("{stats:?}");
    assert!(
        stats.iter().all(|s| s.0 == 24),
        "one front per update up to 24"
    );
    assert!(
        stats.iter().all(|s| (0.05..0.4).contains(&s.1)),
        "rain or snow"
    );
    let arctic = |i: usize| stats[i].2;
    let temperate = |i: usize| stats[i].3;
    let mud = |i: usize| stats[i].4;
    // Arctic north: frozen from October to April, thawed in summer.
    assert!([0, 1, 2, 9, 10, 11].iter().all(|&i| arctic(i) == 1.0));
    assert!([4, 5, 6].iter().all(|&i| arctic(i) == 0.0));
    // Temperate north: no frost in the first winter (no deep winter there,
    // and the year starts clear), frost from November, gone by April.
    assert_eq!(temperate(0), 0.0);
    assert!(temperate(10) > 0.5 && temperate(11) > 0.5);
    assert!([3, 4, 5, 6, 7, 8].iter().all(|&i| temperate(i) == 0.0));
    // Muddy climate: mud after the April thaw, dried up by July.
    assert!(mud(3) > 0.3 && mud(5) < 0.05);
}

/// A German corps cut off in a Soviet province under a blizzard loses
/// `(1 − infrastructure) · 0.05 %` of its strength a day (half for divisions
/// that use no fuel) plus 0.5 for being out of supply; at home in peace it
/// loses nothing.
#[test]
fn winter_attrition_in_enemy_territory() {
    use dh_data::Weather;
    use dh_sim::movement::terrain;
    use dh_sim::Attrition;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    assert_eq!(world.attrition_rate(&ctx, corps), 0.0, "Berlin in peace");

    world.add_war("GER", "SOV");
    let place = world
        .provinces_owned_by("SOV")
        .find(|&p| {
            ctx.province(p).is_some_and(|i| {
                !i.is_water() && i.terrain != terrain::DESERT && i.terrain != terrain::JUNGLE
            })
        })
        .unwrap();
    let infra = ctx.province(place).unwrap().infra;
    world.set_weather(place, Weather::Blizzard);
    world.units[corps].unit.location = Some(place);
    let rate = world.attrition_rate(&ctx, corps);
    assert!((rate - (1.0 - infra)).abs() < 1e-6, "{rate} vs {infra}");

    let before: Vec<f64> = world.units[corps]
        .unit
        .divisions
        .iter()
        .map(|d| d.strength.unwrap_or(100.0))
        .collect();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(Attrition::new(ctx.clone()));
    sim.run_hours(24);
    for (d, str) in sim.world.units[corps].unit.divisions.iter().zip(before) {
        let fuel = ctx
            .units
            .division_stats(d)
            .is_some_and(|s| s.get("fuelconsumption") != 0.0);
        let t = if fuel { rate } else { rate * 0.5 };
        let expected = str - f64::from(t * 0.05 * str as f32 / 100.0 + 0.5);
        let after = d.strength.unwrap();
        assert!((after - expected).abs() < 1e-4, "{after} vs {expected}");
    }
}

/// Old (vanilla) ORG rules on the 1936 map: VIII. Armeekorps at 5 ORG in
/// Berlin regains a tenth of
/// `ESE · (1 + m) · min(2 · infra, 1.2) · 3 + m` per hour, `m` being
/// `(morale − 30) / 100`; it climbs back to its maximum, and on the march
/// it loses 0.02 an hour.
#[test]
fn organisation_recovers_at_home_and_wears_on_the_march() {
    use dh_sim::OrgRegain;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    for d in &mut world.units[corps].unit.divisions {
        d.organisation = Some(5.0);
    }
    let infra = ctx.province(300).unwrap().infra;
    let leader = world.stack_leader(corps).into_owned();
    let hq = world.under_hq_influence(&ctx, corps);
    let ese = world.stack_supply_efficiency(&ctx, corps, &leader, hq);
    let expected: Vec<f32> = world.units[corps]
        .unit
        .divisions
        .iter()
        .map(|d| {
            let s = ctx.units.division_stats(d).unwrap();
            let m = (s.get("morale") as f32 - 30.0) * 0.01;
            assert!(5.0 / s.get("defaultorganisation") < 0.25);
            (ese * (1.0 + m) * (2.0 * infra).min(1.2) * 3.0 + m) * 0.1
        })
        .collect();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(OrgRegain::new(ctx.clone()));
    sim.tick();
    for (d, r) in sim.world.units[corps].unit.divisions.iter().zip(&expected) {
        let gained = d.organisation.unwrap() as f32 - 5.0;
        assert!((gained - r).abs() < 1e-4, "{gained} vs {r}");
        assert!(*r > 0.1, "{r}");
    }
    sim.run_hours(300);
    for d in &sim.world.units[corps].unit.divisions {
        assert_eq!(
            d.organisation.unwrap() as f32,
            sim.world.max_org(&ctx, "GER", d),
            "back to full"
        );
    }
    March::order(&ctx, &mut sim.world, corps, 299).unwrap(); // Potsdam, 21 h away
    sim.add_system(March::new(ctx.clone()));
    let full: Vec<f32> = sim.world.units[corps]
        .unit
        .divisions
        .iter()
        .map(|d| d.organisation.unwrap() as f32)
        .collect();
    sim.run_hours(5);
    for (d, f) in sim.world.units[corps].unit.divisions.iter().zip(full) {
        let lost = f - d.organisation.unwrap() as f32;
        assert!((lost - 5.0 * 0.02).abs() < 1e-4, "{lost}");
    }
}

/// The newer ORG rules, as "Darkest Hour Full" switches them on: at home a
/// division regains `ESE · (1 + morale/100) · (1 + (1 − q) · 3) · 1.3 / 24`
/// an hour (`q` its share of full ORG), and nothing on the march.
#[test]
fn organisation_by_the_newer_rules() {
    use dh_data::{open_install, Misc};
    use dh_sim::{OrgRegain, Params};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let dir = std::env::var_os("DH_GAME_DIR").unwrap();
    let params = Params::from_misc(&Misc::load(&open_install(&dir)).unwrap());
    assert!(params.new_org_logic);
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    world.set_params(params);
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    for d in &mut world.units[corps].unit.divisions {
        d.organisation = Some(5.0);
    }
    let leader = world.stack_leader(corps).into_owned();
    let hq = world.under_hq_influence(&ctx, corps);
    let ese = world.stack_supply_efficiency(&ctx, corps, &leader, hq);
    let expected: Vec<f32> = world.units[corps]
        .unit
        .divisions
        .iter()
        .map(|d| {
            let s = ctx.units.division_stats(d).unwrap();
            let q = 5.0 / s.get("defaultorganisation") as f32;
            ese * (1.0 + s.get("morale") as f32 * 0.01) * (1.0 + (1.0 - q) * 3.0) * 1.3 / 24.0
        })
        .collect();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(OrgRegain::new(ctx.clone()));
    sim.tick();
    for (d, r) in sim.world.units[corps].unit.divisions.iter().zip(&expected) {
        let gained = d.organisation.unwrap() as f32 - 5.0;
        assert!((gained - r).abs() < 1e-4, "{gained} vs {r}");
    }
}

/// German divisions standing in supply draw a day's supplies (and an idle
/// quarter of their fuel) from the national stockpile; with the stockpile
/// empty they go short, and VIII. Armeekorps' ORG then falls by 0.05 an hour.
#[test]
fn divisions_draw_supplies_and_fuel_from_the_stockpile() {
    use dh_sim::OrgRegain;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let (world, _) = World::from_scenario(&scenario);
    let german: Vec<usize> = (0..world.units.len())
        .filter(|&i| {
            let u = &world.units[i];
            u.owner == "GER"
                && u.unit.branch == dh_data::Branch::Land
                && u.unit
                    .location
                    .is_some_and(|p| world.in_supply(&ctx, "GER", p))
        })
        .collect();
    let (mut supplies, mut oil) = (0.0f64, 0.0f64);
    for &i in &german {
        let cond = world.need_conditions(&ctx, i);
        for d in &world.units[i].unit.divisions {
            let s = ctx.units.division_stats(d).unwrap();
            let share = d.strength.unwrap_or(100.0) / 100.0;
            supplies += f64::from(world.supply_need(&ctx, &cond, d));
            oil += f64::from(world.fuel_need(&ctx, &cond, d));
            // Idle on easy ground: the model's use times strength, a
            // quarter of it for fuel.
            if !matches!(cond.terrain, 3 | 4 | 6) {
                let expected = s.get("supplyconsumption") * share;
                assert!((f64::from(world.supply_need(&ctx, &cond, d)) - expected).abs() < 1e-4);
            }
            let fuel = s.get("fuelconsumption") * share * 0.25;
            assert!((f64::from(world.fuel_need(&ctx, &cond, d)) - fuel).abs() < 1e-4);
        }
    }
    assert!(supplies > 0.0 && oil > 0.0, "{supplies} {oil}");
    let start = world.countries["GER"].stock;
    let mut sim = Simulation::new(world, 1);
    sim.add_system(OrgRegain::new(ctx.clone()));
    sim.run_hours(24);
    let after = sim.world.countries["GER"].stock;
    assert!(
        (start.supplies - after.supplies - supplies).abs() < 0.01,
        "{supplies}"
    );
    assert!((start.oil - after.oil - oil).abs() < 0.01, "{oil}");
    assert!(german
        .iter()
        .flat_map(|&i| &sim.world.units[i].unit.divisions)
        .all(|d| !d.no_supplies && !d.no_fuel));

    // An empty stockpile: every draw fails.
    let corps = sim
        .world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    sim.world.countries.get_mut("GER").unwrap().stock.supplies = 0.0;
    let before: Vec<f64> = sim.world.units[corps]
        .unit
        .divisions
        .iter()
        .map(|d| d.organisation.unwrap())
        .collect();
    sim.tick();
    for (d, b) in sim.world.units[corps].unit.divisions.iter().zip(before) {
        assert!(d.no_supplies);
        // Full ORG: −0.5 a tenth at a time, kept at most at the maximum.
        assert!((b - d.organisation.unwrap() - 0.05).abs() < 1e-4);
    }
}

/// A division without fuel takes three times as long over a hop
/// (`combat[210]`).
#[test]
fn no_fuel_triples_the_hop() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let corps = scenario
        .countries
        .iter()
        .flat_map(|c| &c.units)
        .find(|u| u.name == "VIII. Armeekorps")
        .unwrap();
    let link = ctx.adjacency.link(300, 299).unwrap();
    let cond = dh_sim::movement::MoveConditions::default();
    let mut divisions = corps.divisions.clone();
    assert_eq!(ctx.hop_hours(&divisions, 300, link, false, &cond), Some(21));
    divisions[0].no_fuel = true;
    // 21 h means distance / speed is in 21..22 h, so 63..66 h.
    let h = ctx.hop_hours(&divisions, 300, link, false, &cond).unwrap();
    assert!((63..66).contains(&h), "{h}");
}

/// Germany at the start of 1936: IC 128 (142 national IC, peacetime
/// modifier 0.9; the game has 135 with Hess's +5 %, ministers are not
/// modelled), TC 211 (1.5 per IC, ×1.1 from technology 1310's `tc_mod`),
/// load 62 from its divisions' daily needs (as the independent
/// derivation got), and the national supply efficiency TC/load at most 1.
#[test]
fn germany_ic_and_transport_capacity_in_1936() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let dir = std::env::var_os("DH_GAME_DIR").unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_policies(&Vfs::new(&dir)).unwrap();
    world.load_techs(&Vfs::new(&dir));
    world.update_logistics(&ctx);
    let ger = &world.countries["GER"];
    eprintln!(
        "GER ic {} tc {} load {} ese {}",
        ger.ic, ger.tc, ger.load, ger.ese
    );
    assert_eq!(ger.ic, 128);
    assert!((ger.tc_bonus - 0.1).abs() < 1e-6);
    assert_eq!(ger.tc, 211);
    assert_eq!(ger.load, 62);
    let ese = (ger.tc as f32 / ger.load as f32).min(1.0);
    assert_eq!(ger.ese, ese);
}

/// Reinforcement on the 1936 map: with no IC on the slider (the starting
/// split) nothing happens; with all of it, a VIII. Armeekorps division at
/// half strength gains `100 / time` a day, `time` being its model's build
/// time · 0.5, and costs `0.8 · manpower / time` manpower.
#[test]
fn divisions_reinforce_from_ic_and_manpower() {
    use dh_sim::{Logistics, Reinforce};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let dir = std::env::var_os("DH_GAME_DIR").unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_policies(&Vfs::new(&dir)).unwrap();
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    world.units[corps].unit.divisions[0].strength = Some(50.0);
    world.update_logistics(&ctx);
    let mut idle = Simulation::new(world.clone(), 1);
    idle.add_system(Reinforce::new(ctx.clone()));
    idle.run_hours(24);
    assert_eq!(
        idle.world.units[corps].unit.divisions[0].strength,
        Some(50.0)
    );

    world
        .countries
        .get_mut("GER")
        .unwrap()
        .sliders
        .reinforcement = 1.0;
    let d = &world.units[corps].unit.divisions[0];
    let model = ctx.units.division_model(&d.kind, d.model).unwrap();
    let time = (model.get("buildtime") * 0.5).max(1.0) as f32;
    let manpower = 0.8 * model.get("manpower") as f32 / time;
    let before = world.countries["GER"].stock.manpower as f32;
    let mut sim = Simulation::new(world, 1);
    sim.add_system(Logistics::new(ctx.clone()));
    sim.add_system(Reinforce::new(ctx.clone()));
    sim.run_hours(24);
    let w = &sim.world;
    assert_eq!(w.countries["GER"].ese, 1.0);
    let gained = w.units[corps].unit.divisions[0].strength.unwrap() as f32 - 50.0;
    let used = before - w.countries["GER"].stock.manpower as f32;
    // Berlin is the corps' own province, so the distance factor is 1.
    assert!(
        (gained - 100.0 / time).abs() < 1e-3,
        "{gained} vs {}",
        100.0 / time
    );
    assert!((used - manpower).abs() < 1e-3, "{used} vs {manpower}");
}

/// Germany's 1936 cabinet: Hess (Silent Workhorse) +5 % production gives
/// IC 135 and so TC 223, as the independent derivation found; Beck (School
/// of Manoeuvre) ×1.1 land speed; Fritsch (Armoured Spearhead Doctrine)
/// armour time and cost ×0.95 and attack +0.05; Frick (Prince of Terror)
/// +0.15 non-national production and ×1.1 consumer goods.
#[test]
fn german_cabinet_modifiers() {
    use dh_sim::ministers::{ATTACK, COST, TIME};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let dir = std::env::var_os("DH_GAME_DIR").unwrap();
    let vfs = Vfs::new(&dir);
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    let m = &world.countries["GER"].ministers;
    assert_eq!(m.production, 1.05);
    assert!((m.non_national_production - 0.15).abs() < 1e-6);
    assert!((m.consumer - 1.1).abs() < 1e-6);
    assert!((m.speed - 1.1).abs() < 1e-6);
    let armor = m.unit("armor");
    assert!((armor[TIME] - 0.95).abs() < 1e-6 && (armor[COST] - 0.95).abs() < 1e-6);
    assert!((armor[ATTACK] - 0.05).abs() < 1e-6);
    assert_eq!(m.unit("infantry")[ATTACK], 0.0);
    world.update_logistics(&ctx);
    let ger = &world.countries["GER"];
    assert_eq!((ger.ic, ger.tc), (135, 223));
}

/// The 1936 cabinets as the game starts them (`docs/spec/cabinet.md` §6
/// and its review): Germany's sliders (democratic 1, political left 1)
/// make it national socialist, so fascist, and its ten ministers are 0, 0,
/// 1, 0, 0, 1, 2, 2, 0, 0 away from that. The start check at 4.0 replaces
/// nobody anywhere: the 780 slots of the 78 countries with a cabinet all
/// name ministers that have started, and the only ones further than 4
/// away are Guangxi's (5), whose pool holds nobody else. Cabinets and
/// dissent stay as the scenario has them. At 2.0 — what a change of
/// Sweden's political sliders would run — its chief of navy Charles de
/// Champs (PA, 4 from SD) would give way to Erik Palmstierna (SD).
#[test]
fn cabinets_of_1936() {
    use dh_data::{Government, Ideology};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    let before = world.clone();
    let warnings = world.load_ministers(&vfs, &ctx.units);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(world.ideology("GER"), Some(Ideology::NationalSocialist));
    assert_eq!(world.government("GER"), Some(Government::Fascist));
    let distance = |w: &World, tag: &str, k: usize| {
        let gov = w.ideology(tag).unwrap().index() as i32;
        (w.slot_minister(tag, k).unwrap().ideology.index() as i32 - gov).abs()
    };
    let ger: Vec<i32> = (0..10).map(|k| distance(&world, "GER", k)).collect();
    assert_eq!(ger, [0, 0, 1, 0, 0, 1, 2, 2, 0, 0]);
    let (mut slots, mut countries) = (0, 0);
    let mut far = std::collections::BTreeSet::new();
    for (tag, c) in &world.countries {
        assert_eq!(c.cabinet, before.countries[tag].cabinet, "{tag}");
        assert_eq!(c.dissent, before.countries[tag].dissent, "{tag}");
        let mut any = false;
        for k in 0..10 {
            if let Some(m) = world.slot_minister(tag, k) {
                assert!(m.start_year <= 1936 && !m.dead, "{tag} {m:?}");
                slots += 1;
                any = true;
                if distance(&world, tag, k) > 4 {
                    far.insert(tag.as_str());
                }
            }
        }
        countries += usize::from(any);
    }
    assert_eq!((slots, countries), (780, 78));
    assert_eq!(far, std::collections::BTreeSet::from(["CGX"]));
    // Germany's pool: every minister of its CSV, the cabinet's first.
    let pool = &world.countries["GER"].minister_pool;
    let in_csv = world
        .ministers
        .values()
        .filter(|m| m.country == "GER")
        .count();
    assert_eq!(pool.len(), in_csv);
    assert!(pool.iter().take(10).map(|e| e.id).eq(1..=10));

    let swe = world.countries["SWE"].cabinet[8].unwrap();
    assert_eq!(world.ministers[&swe].name, "Charles de Champs");
    assert_eq!(distance(&world, "SWE", 8), 4);
    world.cabinet_check("SWE", 2.0);
    let navy = world.slot_minister("SWE", 8).unwrap();
    assert_eq!(
        (navy.name.as_str(), navy.ideology),
        ("Erik Palmstierna", Ideology::SocialDemocrat)
    );
}

/// Germany's first day of 1936 (economy.md §7), at 1936-01-02 00:00 with
/// the cabinet, policies and technologies loaded and the AI on Normal.
/// Expected values come from the game files: Germany controls 38
/// provinces, all national, whose `Province.csv` columns sum to energy
/// 759, metal 159, rare materials 70, oil 2 and manpower 61 (worked out
/// with a separate script); the peacetime IC modifier is 0.9 and its IC
/// 135 with the starting sliders (consumer goods 0.4, supplies 0.4).
/// - Resources: output · 0.9, less 54 IC of supplies and 54 of consumer
///   goods (metal 1, energy 2, rare materials 0.5 each). The game also
///   spends 8.8 IC on its production queue (not loaded here; see
///   `germany_1936_production_in_the_economy`) and turns up to 135 energy
///   into 13.5 oil (technology 5190, not modelled).
/// - Supplies: 4 · 0.4 · 135 = +216, no troops drawing (OrgRegain is off).
///   East Prussia (304, 510) is cut off by the Polish corridor; the game
///   may send its output to a provincial depot and merges Elbing's
///   `supplypool = 100`; here all goes to the national stockpile and pools
///   are not read.
/// - Money: CG_TO_MONEY 0.9 (free_market 5) · 135 · 0.4 · 0.25 = 12.15
///   (tech team salaries are not modelled).
/// - Manpower: 0.01 · 61 · MP_GROWTH 1.02 (defense_lobby 6) · relative
///   manpower 1.0 (0.9 + 0.05 from each of technologies 5010 and 5020).
/// - The AI then asks for 0.8 · 0.2 · 1.36 · 1.1 = 0.23936 consumer goods
///   (difficulty DISSENT +20 for the AI, CG_DEMAND 1.36, Frick ×1.1) and
///   puts the rest on supplies, no division needing reinforcement.
#[test]
fn germany_first_day_of_the_economy() {
    use dh_sim::{Economy, Logistics};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    let ger = &world.countries["GER"];
    assert!((ger.relative_manpower - 1.0).abs() < 1e-6);
    assert_eq!((ger.supply_modifier, ger.ministers.supplies), (1.0, 1.0));
    assert_eq!((ger.ministers.money, ger.ministers.energy), (1.0, 1.0));
    let man = &world.countries["MAN"].free;
    assert_eq!(
        (man.energy, man.metal, man.rare_materials),
        (14.0, 7.0, 4.0)
    );

    let mut sums = [0.0f32; 5];
    for (&p, tag) in &world.controller {
        if tag == "GER" {
            let i = ctx.province(p).unwrap();
            assert!(world.countries["GER"].national.contains(&p));
            for (s, v) in
                sums.iter_mut()
                    .zip([i.energy, i.metal, i.rare_materials, i.oil, i.manpower])
            {
                *s += v;
            }
        }
    }
    assert_eq!(sums, [759.0, 159.0, 70.0, 2.0, 61.0]);

    let before = world.countries["GER"].stock;
    let mut economy = Economy::new(ctx.clone());
    economy.difficulty = dh_data::Difficulty::load(&vfs).unwrap();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(economy);
    sim.add_system(Logistics::new(ctx.clone()));
    sim.run_hours(24);
    assert_eq!(sim.date().to_string(), "1936-01-02 00:00");
    let ger = &sim.world.countries["GER"];
    assert_eq!(ger.ic, 135);
    let after = ger.stock;
    let delta = |a: f64, b: f64| a - b;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-3;
    eprintln!(
        "GER before {before:?}\nGER after  {after:?}\nsliders {:?}",
        ger.sliders
    );
    // East Prussia (304, 510) is cut off by Poland: its output stays in a
    // depot, so 0.9 · (759 − 6) energy, 0.9 · (159 − 3) metal and
    // 0.9 · (70 − 2) rare materials reach the stockpile.
    let area = sim.world.capital_area(&ctx, "GER", true).unwrap();
    assert!(!area.contains(&304) && !area.contains(&510) && area.contains(&299));
    assert!(close(
        delta(after.energy, before.energy),
        677.7 - 108.0 - 108.0
    ));
    assert!(close(delta(after.metal, before.metal), 140.4 - 54.0 - 54.0));
    assert!(close(
        delta(after.rare_materials, before.rare_materials),
        61.2 - 27.0 - 27.0
    ));
    assert!(close(delta(after.oil, before.oil), 1.8));
    assert!(close(delta(after.supplies, before.supplies), 216.0));
    assert!(close(delta(after.money, before.money), 12.15));
    assert!((delta(after.manpower, before.manpower) - 0.6222).abs() < 1e-4);
    let s = ger.sliders;
    assert!((s.consumer - 0.23936).abs() < 1e-5, "{s:?}");
    assert_eq!((s.production, s.reinforcement, s.upgrade), (0.0, 0.0, 0.0));
    assert!((s.supplies - (1.0 - s.consumer)).abs() < 1e-6);
}

/// The reinforcement IC need the AI's slider follows (`C+0x39F4`): a
/// VIII. Armeekorps division at half strength needs half its reinforcement
/// cost a day (full rate: supply efficiency 1, manpower to spare, Berlin);
/// the AI gives it that share of the IC up to its cap of 0.1. With the IC
/// on the slider to finish it today, it no longer counts (`0x450368`).
#[test]
fn reinforcement_need_sets_the_ai_slider() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let dir = std::env::var_os("DH_GAME_DIR").unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_policies(&Vfs::new(&dir)).unwrap();
    world.update_logistics(&ctx);
    assert_eq!(world.reinforcement_need(&ctx, "GER"), 0.0);
    let corps = world
        .units
        .iter()
        .position(|u| u.unit.name == "VIII. Armeekorps")
        .unwrap();
    world.units[corps].unit.divisions[0].strength = Some(50.0);
    let d = &world.units[corps].unit.divisions[0];
    let model = ctx.units.division_model(&d.kind, d.model).unwrap();
    let cost = (model.get("cost") * 0.8 * model.get("reinforce_cost")) as f32;
    let need = world.reinforcement_need(&ctx, "GER");
    assert!((need - 0.5 * cost).abs() < 1e-4, "{need} vs {}", 0.5 * cost);

    let ic = world.countries["GER"].ic as f32;
    world.set_ai_sliders(&ctx, "GER", 0.0, 0.1);
    let s = world.countries["GER"].sliders;
    assert!(
        (s.reinforcement - (need / ic).min(0.1)).abs() < 1e-6,
        "{s:?}"
    );
    assert!((s.consumer + s.supplies + s.reinforcement - 1.0).abs() < 1e-6);

    // All the IC cannot bring it back faster than `100 / time` a day…
    let slider = |w: &mut World, x| w.countries.get_mut("GER").unwrap().sliders.reinforcement = x;
    slider(&mut world, 1.0);
    assert_eq!(world.reinforcement_need(&ctx, "GER"), need);
    // …but finishes one a hair below full strength, which then needs nothing.
    world.units[corps].unit.divisions[0].strength = Some(99.99);
    assert_eq!(world.reinforcement_need(&ctx, "GER"), 0.0);
    slider(&mut world, 0.0);
    assert!(world.reinforcement_need(&ctx, "GER") > 0.0);
}

/// Germany's production queue in 1936 (production.md §7): three ships
/// under construction, read on 1936-01-01 (the game's `day = 0`).
/// - Graf Spee (heavy cruiser model 3: cost 7, build time 310, manpower 1)
///   is due on 1936-01-06, six days away: progress `1 − 6/310`; destroyers
///   and submarines (model 1: cost 2, 120 and 110 days, manpower 0.5) on
///   1936-03-01, 61 days away. The ministers' TIME and COST and the
///   policy's PRODUCTION_TIME are 1 for these types, so the days are the
///   models' build times; the IC is the file's (5.6, 1.6), lower than the
///   models' (the AI only ever lowers it); manpower is not taken.
/// - Day 1 at IC 135 and the starting production slider 0.2: 27 IC, of
///   which the items use 5.6, 1.6 and 1.6 (metal 8.8, energy 17.6, rare
///   materials 4.4) and the rest is lost; progress grows by 1/310, 1/120
///   and 1/110, the continuity accumulator to 1.2 − 1.
/// - Fully funded, Graf Spee is done on day 6 and goes to the undeployed
///   pool; the destroyers and submarines stop a hair below 1 after 61 days
///   (single precision) and are done on day 62, a day after their date.
#[test]
fn germany_1936_production_queue() {
    use dh_data::production::Build;
    use dh_sim::Undeployed;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    assert!(world.load_production_costs(&vfs).is_empty());
    world.load_production(&scenario, &ctx.units);
    let ger = &world.countries["GER"];
    let q = &ger.production;
    let names: Vec<&str> = q.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "KMS Admiral Graf Spee",
            "8. Zerstörergeschwader",
            "4. Unterseebootsflottille"
        ]
    );
    assert!(
        matches!(&q[0].build, Build::Division { kind, model: 3, .. } if kind == "heavy_cruiser")
    );
    let days: Vec<i32> = q.iter().map(|i| i.days).collect();
    assert_eq!(days, [310, 120, 110]);
    // The notes' values, written to more digits than an f32 holds.
    let f = |x: f64| x as f32;
    let progress: Vec<f32> = q.iter().map(|i| i.progress).collect();
    assert_eq!(progress, [f(0.98064518), f(0.49166667), f(0.44545454)]);
    let ic: Vec<f32> = q.iter().map(|i| i.ic).collect();
    assert_eq!(ic, [5.6, 1.6, 1.6]);
    let manpower: Vec<f32> = q.iter().map(|i| i.manpower).collect();
    assert_eq!(manpower, [1.0, 0.5, 0.5]);
    assert!(q
        .iter()
        .all(|i| (i.size, i.done, i.halted, i.gearing) == (1, 0, false, 0.0)));
    // The policy's gearing bonus (professional army 7: −0.04).
    let rates = world.production_rates("GER", &ctx.units).unwrap();
    assert_eq!((rates.time, rates.cost, rates.gearing), (1.0, 1.0, 0.96));
    assert_eq!(rates.ic(&q[0].build), 7.0);

    let mut w = world.clone();
    w.countries.get_mut("GER").unwrap().ic = 135;
    assert_eq!(w.countries["GER"].sliders.production, 0.2);
    let before = w.countries["GER"].stock;
    w.run_production("GER");
    let ger = &w.countries["GER"];
    let progress: Vec<f32> = ger.production.iter().map(|i| i.progress).collect();
    assert_eq!(progress, [f(0.98387098), 0.5, f(0.45454544)]);
    // f32(1.2) − 1, in single precision.
    let continuity = (f64::from(1.2f32) - 1.0) as f32;
    assert_eq!(continuity, 0.20000005);
    assert!(ger
        .production
        .iter()
        .all(|i| i.continuity == continuity && i.funded == 1.0));
    let after = ger.stock;
    assert!((before.metal - after.metal - 8.8).abs() < 1e-5);
    assert!((before.energy - after.energy - 17.6).abs() < 1e-5);
    assert!((before.rare_materials - after.rare_materials - 4.4).abs() < 1e-5);
    assert_eq!(before.manpower, after.manpower);

    let day = |w: &mut World| w.run_production("GER");
    for _ in 2..6 {
        day(&mut w);
    }
    assert_eq!(w.countries["GER"].production.len(), 3, "after day 5");
    day(&mut w);
    let ger = &w.countries["GER"];
    assert_eq!(ger.production.len(), 2, "Graf Spee is done on day 6");
    let [Undeployed::Division(spee)] = ger.undeployed.as_slice() else {
        panic!("{:?}", ger.undeployed);
    };
    assert_eq!(
        (spee.name.as_str(), spee.kind.as_str(), spee.model),
        ("KMS Admiral Graf Spee", "heavy_cruiser", Some(3))
    );
    assert_eq!(
        (spee.strength, spee.max_strength),
        (Some(100.0), Some(100.0))
    );
    for _ in 7..62 {
        day(&mut w);
    }
    let progress: Vec<f32> = w.countries["GER"]
        .production
        .iter()
        .map(|i| i.progress)
        .collect();
    assert_eq!(progress, [f(0.99999952), f(0.99999946)], "after day 61");
    day(&mut w);
    let ger = &w.countries["GER"];
    assert!(ger.production.is_empty(), "done on day 62");
    let kinds: Vec<&str> = ger
        .undeployed
        .iter()
        .map(|u| match u {
            Undeployed::Division(d) => d.kind.as_str(),
            Undeployed::Brigade { .. } => "brigade",
        })
        .collect();
    assert_eq!(kinds, ["heavy_cruiser", "destroyer", "submarine"]);
}

/// The queue in the daily economy: the 23 hourly recomputations before
/// day 1 leave the AI's IC at the file's 5.6 / 1.6 / 1.6 (the models' 7
/// and 2 are not lower), so on day 1 the starting slider's 27 IC funds the
/// three ships with 8.8 (the resources of 8.8 IC more are used than
/// without the queue; a human would pay 11); every hour the ships draw
/// half their model's supply consumption (naval) a day. Then the AI gives
/// production what the queue asks for, 8.8 / 135 of the IC, which still
/// funds every item fully: Graf Spee joins the pool on day 6 (1936-01-07
/// 00:00), the destroyers and submarines on day 62 (1936-03-03 00:00).
#[test]
fn germany_1936_production_in_the_economy() {
    use dh_sim::{Economy, Logistics};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    world.load_production_costs(&vfs);
    let without = world.clone();
    world.load_production(&scenario, &ctx.units);
    let sim = |world: World| {
        let mut economy = Economy::new(ctx.clone());
        economy.difficulty = dh_data::Difficulty::load(&vfs).unwrap();
        let mut sim = Simulation::new(world, 1);
        sim.add_system(economy);
        sim.add_system(Logistics::new(ctx.clone()));
        sim
    };
    let mut a = sim(without);
    let mut b = sim(world);
    a.run_days(1);
    b.run_days(1);
    let (sa, sb) = (
        a.world.countries["GER"].stock,
        b.world.countries["GER"].stock,
    );
    assert!((sa.metal - sb.metal - 8.8).abs() < 1e-4, "{sa:?} {sb:?}");
    assert!((sa.energy - sb.energy - 17.6).abs() < 1e-4);
    assert!((sa.rare_materials - sb.rare_materials - 4.4).abs() < 1e-4);
    let ships: f64 = [("heavy_cruiser", 3), ("destroyer", 1), ("submarine", 1)]
        .into_iter()
        .map(|(k, m)| {
            let model = ctx.units.division_model(k, Some(m)).unwrap();
            model.get("supplyconsumption") * 0.5
        })
        .sum();
    assert!(ships > 0.0);
    let drawn = sa.supplies - sb.supplies;
    assert!((drawn - ships).abs() < 1e-3, "{drawn} vs {ships}");
    let ger = &b.world.countries["GER"];
    assert_eq!(ger.ic, 135);
    let ic: Vec<f32> = ger.production.iter().map(|i| i.ic).collect();
    assert_eq!(ic, [5.6, 1.6, 1.6]);
    let s = ger.sliders;
    assert_eq!(s.production, (8.8f32 / 135.0));
    assert!((s.consumer + s.production + s.supplies - 1.0).abs() < 1e-6);
    assert_eq!(a.world.countries["GER"].sliders.production, 0.0);

    b.run_days(4);
    assert!(b.world.countries["GER"].undeployed.is_empty());
    b.run_days(1);
    assert_eq!(b.date().to_string(), "1936-01-07 00:00");
    let ger = &b.world.countries["GER"];
    assert_eq!((ger.production.len(), ger.undeployed.len()), (2, 1));
    assert!(ger.production.iter().all(|i| i.funded == 1.0));
    b.run_days(55);
    let ger = &b.world.countries["GER"];
    assert_eq!(ger.production.len(), 2);
    assert!(ger.production.iter().all(|i| i.funded == 1.0));
    b.run_days(1);
    assert_eq!(b.date().to_string(), "1936-03-03 00:00");
    let ger = &b.world.countries["GER"];
    assert!(ger.production.is_empty());
    assert_eq!(ger.undeployed.len(), 3);
    assert_eq!(ger.sliders.production, 0.0);
}

/// Germany's research in 1936 (research.md §7): five slots (base IC 142),
/// research speed 1.05 from Census Tabulating Machine (5310) among its
/// starting technologies, and Basic Machine Tools (5050) with I.G. Farben
/// (skill 9, the speciality of every component) gaining 6.75, 6.75, 6.75,
/// 5.906 and 5.25 a day on its five components: 101 days, so it completes
/// at the tick of 11 April 1936, and its `industrial_modifier total`
/// raises the IC. The research AI is off so that no other project
/// changes the research speed meanwhile. Alone, Krupp (no chemistry)
/// needs 116 days, I.G. Farben without money (as a human: skill 0) 253,
/// and Konrad Zuse (7) 198 on Mechanical Computing Machine (5320).
#[test]
fn germany_1936_research() {
    use dh_sim::{Economy, Logistics, Research};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    let mut warnings = Vec::new();
    let techs = Arc::new(dh_data::Techs::load(&vfs, &mut warnings));
    world.add_techs(&techs);
    world.load_ministers(&vfs, &ctx.units);
    let teams = Arc::new(dh_data::TechTeams::load(&vfs, &mut warnings));
    assert!(warnings.is_empty(), "{warnings:?}");
    let farben = teams
        .of("GER")
        .find(|t| t.name == "I.G. Farben")
        .expect("I.G. Farben");
    assert_eq!((farben.id, farben.skill), (3, 9.0));
    assert_eq!(farben.specialities.len(), 5);

    let ger = &world.countries["GER"];
    assert_eq!(ger.research.modifier, 1.05);
    assert!(ger.research.blueprints.is_empty());
    assert_eq!(ger.ministers.research[0][0], 0.9, "Blomberg, infantry");
    assert_eq!(ger.ministers.research[4], [1.0, 1.0]);
    // A human would pay 9 · 0.1 · 0.79 a day (freedom 2, free market 5).
    let cost = world.research_cost(&techs, farben, Some(5050));
    assert!((cost - 0.711).abs() < 1e-5, "{cost}");
    // Researchable from 1936 on (any year is allowed, only slower). The
    // notes' list adds 6010 and 6300, but 6210 and 6220 among the starting
    // technologies deactivate them, and the scenario loader runs
    // `deactivate` commands (`0x7261E0` → DEACTIVATE_TECH).
    let mut now: Vec<i64> = world
        .researchable(&techs, "GER")
        .into_iter()
        .filter(|&id| techs.app(id).unwrap().year <= 1936)
        .collect();
    now.sort();
    assert_eq!(now, [3030, 3330, 5030, 5050, 5320, 12100]);
    // 6210, 6220 and 8080 deactivate 6010, 6300, 8060 and 8070.
    let deactivated: Vec<i64> = ger.research.deactivated.iter().copied().collect();
    assert_eq!(deactivated, [6010, 6300, 8060, 8070]);
    assert_eq!(ger.energy_to_oil, 0.1, "5190 sets it");

    let days_alone = |tech: i64, team: &str, human: bool| {
        let mut w = world.clone();
        w.countries.get_mut("GER").unwrap().stock.money = 0.0;
        let team = teams.of("GER").find(|t| t.name == team).unwrap().id;
        assert!(w.start_project(&techs, &teams, "GER", tech, team));
        for day in 1..1000 {
            w.date = w.date.next_day();
            if !w
                .tick_research(&techs, &teams, "GER", 0.0, human, None)
                .is_empty()
            {
                return day;
            }
        }
        panic!("{tech} never finishes");
    };
    assert_eq!(days_alone(5050, "I.G. Farben", false), 101);
    assert_eq!(days_alone(5050, "Krupp", false), 116);
    assert_eq!(days_alone(5050, "I.G. Farben", true), 253);
    assert_eq!(days_alone(5320, "Konrad Zuse", false), 198);

    world.activate_team(&techs, "GER", 0, farben.id);
    assert!(world.start_project(&techs, &teams, "GER", 5050, farben.id));
    let mut economy = Economy::new(ctx.clone());
    economy.difficulty = dh_data::Difficulty::load(&vfs).unwrap();
    let mut research = Research::new(techs.clone(), teams.clone());
    research.difficulty = economy.difficulty.clone();
    research.ai_enabled = false;
    let mut sim = Simulation::new(world, 1);
    sim.add_system(economy);
    sim.add_system(Logistics::new(ctx.clone()));
    sim.add_system(research);

    let app = techs.app(5050).unwrap();
    let mut gains: Vec<(usize, f32, u32)> = Vec::new();
    let mut days = 0;
    while !sim.world.countries["GER"].techs.contains(&5050) {
        let before = sim.world.countries["GER"].research.projects[0].clone();
        let i = before.current(app).unwrap();
        sim.run_days(1);
        days += 1;
        let ger = &sim.world.countries["GER"];
        if days == 1 {
            assert_eq!(ger.base_ic, 142);
            assert_eq!(sim.world.research_slots("GER"), 5);
        }
        let after = ger
            .research
            .projects
            .first()
            .map_or(app.components[i].points() as f32, |p| p.progress[i]);
        match gains.last_mut() {
            Some(g) if g.0 == i => g.2 += 1,
            _ => gains.push((i, after - before.progress[i], 1)),
        }
        assert!(days <= 101, "{gains:?}");
    }
    eprintln!("5050 by I.G. Farben: {gains:?}");
    assert_eq!(days, 101);
    assert_eq!(sim.date().to_string(), "1936-04-11 00:00");
    let ticks: Vec<u32> = gains.iter().map(|g| g.2).collect();
    assert_eq!(ticks, [15, 15, 15, 17, 39]);
    for (g, want) in gains.iter().zip([6.75, 6.75, 6.75, 5.90625, 5.25]) {
        assert!((g.1 - want).abs() < 1e-5, "{gains:?}");
    }
    let ger = &sim.world.countries["GER"];
    assert!(ger.research.projects.is_empty());
    assert_eq!(ger.research.slot(0), Some(farben.id), "still in its slot");
    assert!((ger.industrial_modifier - 1.05).abs() < 1e-6);
    // 142 · (1 + 0.05 cabinet + 0.05 technology − 0.1 peacetime), with
    // resources to feed it (101 days of the AI economy without trade
    // have used up the stockpiles that cap it).
    let mut world = sim.world.clone();
    let s = &mut world.countries.get_mut("GER").unwrap().stock;
    (s.energy, s.metal, s.rare_materials) = (1e6, 1e6, 1e6);
    world.update_logistics(&ctx);
    assert_eq!(world.countries["GER"].ic, 142);
}

/// The research AI on Germany's first day of 1936 with its 1936 AI file
/// (assumed to be the one the game picks): every slot gets a project, each
/// with its own team, all researchable before. Prints the picks.
#[test]
fn germany_1936_research_ai() {
    use dh_sim::{Logistics, Research};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    let mut warnings = Vec::new();
    let techs = Arc::new(dh_data::Techs::load(&vfs, &mut warnings));
    world.add_techs(&techs);
    world.load_ministers(&vfs, &ctx.units);
    let researchable = world.researchable(&techs, "GER");
    let teams = Arc::new(dh_data::TechTeams::load(&vfs, &mut warnings));
    let mut research = Research::new(techs.clone(), teams.clone());
    let ai = dh_data::TechAi::load(&vfs, "ger_1936.ai", &mut warnings).unwrap();
    assert_eq!(ai.weights, [6.0, 5.0, 1.0, 5.0, 5.0, 2.0, 1.0, 1.0, 1.0]);
    research.ai.insert("GER".into(), ai);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut sim = Simulation::new(world, 1);
    sim.add_system(Logistics::new(ctx.clone()));
    sim.add_system(research);
    sim.run_days(1);
    let ger = &sim.world.countries["GER"];
    let picks: Vec<(i64, &str)> = ger
        .research
        .projects
        .iter()
        .map(|p| (p.tech, teams.by_id[&p.team].name.as_str()))
        .collect();
    eprintln!("GER research AI, 1936-01-02: {picks:?}");
    assert_eq!(picks.len(), 5);
    assert!(ger
        .research
        .projects
        .iter()
        .all(|p| researchable.contains(&p.tech)));
    let mut team_ids: Vec<i64> = ger.research.projects.iter().map(|p| p.team).collect();
    team_ids.sort();
    team_ids.dedup();
    assert_eq!(team_ids.len(), 5);
    assert!((0..5).all(|k| ger.research.slot(k).is_some()));
    // Every country with teams researches something.
    let idle: Vec<&str> = sim
        .world
        .countries
        .values()
        .filter(|c| teams.of(&c.tag).next().is_some() && c.research.projects.is_empty())
        .map(|c| c.tag.as_str())
        .collect();
    assert!(idle.is_empty(), "{idle:?}");
}

/// The vanilla 1936 scenario with its policies, ministers, leaders and
/// events loaded and the events scheduled (with the map and unit data).
fn events_1936(seed: u64) -> Option<(Simulation, Arc<dh_data::EventDb>)> {
    let vfs = game_vfs()?;
    let (ctx, scenario) = load()?;
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_ministers(&vfs, &ctx.units);
    world.load_leaders(&vfs).unwrap();
    assert!(world.load_revolt(&vfs).is_empty());
    world.set_continents(&ctx);
    let mut warnings = Vec::new();
    let db = Arc::new(dh_data::EventDb::load(&vfs, &scenario.root, &mut warnings));
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut sim = Simulation::new(world, seed);
    let mut events = dh_sim::Events::new(db.clone());
    events.ctx = Some(Arc::new(ctx));
    events.start(&sim.world, &mut sim.rng);
    sim.add_system(events);
    Some((sim, db))
}

/// Re-occupation of the Rhineland (`re/events/events.md` §6 and its
/// review): event 2060 (AI Germany, 6 March 1936 on the game's calendar,
/// no offset) is checked once, on 7 March, and fires. Its `trigger`s check
/// 51 (Britain) and 52 (France) at once, it puts the human version 2000
/// to sleep and moves the defence lobby; its relation, belligerence,
/// dissent, money and manpower messages land after the action, and the
/// choices of 51 and 52 run after them.
#[test]
fn rhineland_for_an_ai_germany() {
    let Some((mut sim, db)) = events_1936(0x2060) else {
        return;
    };
    fn events(sim: &Simulation) -> &dh_sim::Events {
        sim.system::<dh_sim::Events>().unwrap()
    }
    let start = events(&sim);
    assert_eq!(
        start.scheduled(2060),
        [(1936 * 360 + 2 * 30 + 6, "GER".into())]
    );
    // The human version is checked daily from 2 January.
    assert_eq!(start.scheduled(2000).len(), 1);
    // Up to the evening of 6 March.
    while sim.date() < dh_data::GameDate::new(1936, 3, 6).add_hours(23) {
        sim.tick();
    }
    assert!(!events(&sim).fired.iter().any(|f| f.id == 2060));
    let before = sim.world.clone();
    let n = events(&sim).fired.len();

    sim.tick();
    assert_eq!(sim.date(), dh_data::GameDate::new(1936, 3, 7));
    // Other countries' events fire that day too (China's 90, …); these
    // three come one after the other, 2060's own commands first.
    let today: Vec<(i64, &str)> = events(&sim).fired[n..]
        .iter()
        .map(|f| (f.id, f.country.as_str()))
        .collect();
    let at = today.iter().position(|f| f.0 == 2060).unwrap();
    assert_eq!(today[at..at + 3], [(2060, "GER"), (51, "ENG"), (52, "FRA")]);
    assert!(today
        .iter()
        .all(|f| [2060, 51, 52].contains(&f.0) || !["GER", "ENG", "FRA"].contains(&f.1)));

    let w = &sim.world;
    let (ger, ger0) = (&w.countries["GER"], &before.countries["GER"]);
    for (tag, d) in [("FRA", -15.0), ("ENG", -5.0), ("BEL", -10.0), ("HOL", -5.0)] {
        let expected = (before.relation("GER", tag) + d).clamp(-200.0, 200.0);
        assert_eq!(w.relation("GER", tag), expected, "GER → {tag}");
        assert_eq!(w.relation(tag, "GER"), expected, "{tag} → GER");
    }
    assert_eq!(ger.belligerence, ger0.belligerence + 5.0);
    assert_eq!(ger.dissent, (ger0.dissent - 2.0).max(0.0));
    assert_eq!(ger.stock.money, ger0.stock.money + 500.0);
    assert_eq!(ger.stock.manpower, ger0.stock.manpower + 50.0);
    let lobby = 5; // defense_lobby
    assert_eq!(ger.policy[lobby], (ger0.policy[lobby] + 1).min(10));
    // 51: defense lobby +1 and 15 manpower for Britain; 52: 15 for France.
    let (eng, eng0) = (&w.countries["ENG"], &before.countries["ENG"]);
    assert_eq!(eng.stock.manpower, eng0.stock.manpower + 15.0);
    assert_eq!(eng.policy[lobby], (eng0.policy[lobby] + 1).min(10));
    assert_eq!(
        w.countries["FRA"].stock.manpower,
        before.countries["FRA"].stock.manpower + 15.0
    );
    let e = events(&sim);
    assert!(e.history.contains(&2060) && e.slept.contains(&2000));
    // 51 and 52 are persistent without a date: not in the history, not
    // checked again.
    assert!(!e.history.contains(&51) && e.scheduled(51).is_empty());
    // Their `peacetime_ic_mod` and 2060's `ai` change nothing here.
    assert!(e.stats.commands_unmodelled["peacetime_ic_mod"] >= 3);

    // 2000 is not checked again; 2061 (human, persistent) never fires.
    sim.run_days(60);
    let e = events(&sim);
    assert!(e.scheduled(2000).is_empty());
    assert!(!e.fired.iter().any(|f| [2000, 2061].contains(&f.id)));
    assert_eq!(e.fired.iter().filter(|f| f.id == 2060).count(), 1);
    assert!(db.get(2060).is_some());
}

/// Event 20540 "Hjalmar Schacht takes power" (AI Germany, from 1 January
/// 1936 with offset 7, persistent): `minister = 77` holds (Schacht has
/// started; his country is not looked at) and `incabinet = 77` does not.
/// Its action puts him in the armament slot through CHANGE_MINISTER —
/// Blomberg goes to the pool he is already in — so administrative genius
/// (+0.1 production, `when` national by default) replaces infantry
/// proponent (−0.1 infantry research time): production 1.05 → 1.15,
/// infantry research time 0.9 → 1.0. No cabinet check follows; its
/// `dissent −1` lands after the action. Checked again a week later, it no
/// longer holds.
#[test]
fn schacht_takes_the_armament_ministry() {
    use dh_sim::ministers::TIME;
    let Some((mut sim, _)) = events_1936(0x20540) else {
        return;
    };
    fn fired(sim: &Simulation) -> usize {
        let e = sim.system::<dh_sim::Events>().unwrap();
        e.fired.iter().filter(|f| f.id == 20540).count()
    }
    sim.world.countries.get_mut("GER").unwrap().dissent = 3.0;
    let ger = &sim.world.countries["GER"];
    assert_eq!(ger.cabinet[3], Some(4));
    assert_eq!(ger.ministers.production, 1.05);
    assert!((ger.ministers.research[0][TIME] - 0.9).abs() < 1e-6);
    let mut before = None;
    for _ in 0..8 {
        let b = sim.world.clone();
        sim.run_hours(24);
        if fired(&sim) > 0 {
            before = Some(b);
            break;
        }
    }
    let before = before.expect("fired within the first week");
    let (ger, ger0) = (&sim.world.countries["GER"], &before.countries["GER"]);
    assert_eq!(ger.cabinet[3], Some(77));
    assert_eq!(sim.world.ministers[&77].name, "Hjalmar Schacht");
    assert!(ger
        .cabinet
        .iter()
        .zip(&ger0.cabinet)
        .enumerate()
        .all(|(k, (a, b))| k == 3 || a == b));
    assert!(
        (ger.ministers.production - 1.15).abs() < 1e-6,
        "{}",
        ger.ministers.production
    );
    assert_eq!(ger.ministers.research[0][TIME], 1.0);
    assert_eq!(ger.minister_pool, ger0.minister_pool);
    assert_eq!(ger.dissent, ger0.dissent - 1.0);
    sim.run_days(30);
    assert_eq!(fired(&sim), 1);
}

/// Every vanilla 1936 event for a year, every country under the AI (which
/// deploys what the events add to the pools): no panic; what fired and
/// what is not modelled.
#[test]
fn a_year_of_1936_events() {
    let Some((mut sim, db)) = events_1936(1) else {
        return;
    };
    let ctx = sim.system::<dh_sim::Events>().unwrap().ctx.clone().unwrap();
    sim.add_system(dh_sim::Deployment::new(ctx.clone()));
    sim.add_system(dh_sim::Revolts::new(ctx));
    let start = sim.world.clone();
    sim.run_days(365);
    let r = sim.system::<dh_sim::Revolts>().unwrap();
    let risky = sim
        .world
        .province_risk
        .values()
        .filter(|x| x.risk > 0)
        .count();
    eprintln!(
        "revolts: {} provinces at risk at the end; rebels rose in {:?}; countries risen: {:?}; rebel stacks {}, rebel-held provinces {:?}",
        risky,
        r.uprisings,
        r.risen,
        sim.world
            .units
            .iter()
            .filter(|u| u.owner == "REB" && u.unit.location.is_some())
            .count(),
        sim.world
            .controller
            .iter()
            .filter(|(_, c)| *c == "REB")
            .map(|(p, _)| *p)
            .collect::<Vec<_>>(),
    );
    let e = sim.system::<dh_sim::Events>().unwrap();
    let w = &sim.world;
    let changed = |f: &dyn Fn(&str, &World) -> Option<String>| {
        w.countries
            .keys()
            .filter(|t| f(t, w) != f(t, &start))
            .count()
    };
    eprintln!(
        "cabinets: {} ministers made up, {} slept; {} countries changed a minister, {} their ideology, {} sliders",
        w.ministers.len() - start.ministers.len(),
        w.ministers.values().filter(|m| m.dead).count(),
        changed(&|t, w| w.countries.get(t).map(|c| format!("{:?}", c.cabinet))),
        changed(&|t, w| w.ideology(t).map(|i| i.code().to_owned())),
        changed(&|t, w| w.countries.get(t).map(|c| format!("{:?}", c.policy))),
    );
    let mut ids: Vec<i64> = e.fired.iter().map(|f| f.id).collect();
    ids.sort_unstable();
    ids.dedup();
    let top = |m: &std::collections::BTreeMap<String, u64>| {
        let mut v: Vec<_> = m.iter().map(|(k, n)| (*n, k.clone())).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.truncate(40);
        v
    };
    eprintln!(
        "{} events, {} obsolete at load; {} checks, {} firings of {} events, {} commands run",
        db.events.len(),
        e.stats.obsolete,
        e.stats.checks,
        e.stats.fired,
        ids.len(),
        e.stats.commands
    );
    eprintln!(
        "unmodelled triggers: {:?}",
        top(&e.stats.triggers_unmodelled)
    );
    eprintln!(
        "unmodelled commands: {:?}",
        top(&e.stats.commands_unmodelled)
    );
    let alive = |w: &World| -> std::collections::BTreeSet<String> { w.alive() };
    let (now, then) = (alive(w), alive(&start));
    eprintln!(
        "countries gone: {:?}, new: {:?}; wars at the end: {:?}; alliances: {:?}",
        then.difference(&now).collect::<Vec<_>>(),
        now.difference(&then).collect::<Vec<_>>(),
        w.diplomacy
            .wars
            .iter()
            .map(|x| (x.attackers.clone(), x.defenders.clone()))
            .collect::<Vec<_>>(),
        w.diplomacy
            .alliances
            .iter()
            .map(|a| a.members.clone())
            .collect::<Vec<_>>(),
    );
    let pools: usize = w.countries.values().map(|c| c.undeployed.len()).sum();
    eprintln!(
        "stacks: {} new, {} gone; {} units left in the pools; {} leaders asleep",
        w.units.len() - start.units.len(),
        w.units.iter().filter(|u| u.unit.location.is_none()).count(),
        pools,
        w.leaders.values().filter(|l| l.dormant).count(),
    );
    for f in e.fired.iter().take(40) {
        eprintln!("  {} {:>5} {}", f.date, f.id, f.country);
    }
    assert!(e.fired.iter().any(|f| f.id == 2060));
    assert!(e.stats.fired >= 50, "{}", e.stats.fired);
    // SPR 3100 (16 July): `civil_war which = SPA` makes Nationalist Spain
    // of its `minimum` provinces, at war with the Republic.
    assert!(e.fired.iter().any(|f| f.id == 3100));
    assert!(w.exists("SPA") && w.at_war("SPR", "SPA"));
    assert!(!e.stats.commands_unmodelled.contains_key("civil_war"));
    // Random events need a human country.
    assert!(!e.fired.iter().any(|f| db.get(f.id).unwrap().random));
}

/// The Anschluss chain (`re/diplomacy/diplomacy.md` §6.1) on the 1936
/// world moved to 1 March 1938, with only its events: GER 2020 (addcore of
/// Austria's provinces, `trigger 2100`, relations, belligerence +5) → AUS
/// 2100 (`trigger 2001`) → GER 2001 (`inherit AUS`). Austria, `regular_id =
/// GER`, is the same nation: its provinces, units, stockpiles and manpower
/// go to Germany and the annexation adds no belligerence.
#[test]
fn anschluss_annexes_austria() {
    let Some(vfs) = game_vfs() else {
        return;
    };
    let (ctx, scenario) = load().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_ministers(&vfs, &ctx.units);
    assert!(world.load_revolt(&vfs).is_empty());
    world.set_continents(&ctx);
    world.date = dh_data::GameDate::new(1938, 2, 28);
    let mut warnings = Vec::new();
    let all = dh_data::EventDb::load(&vfs, &scenario.root, &mut warnings);
    let mut db = dh_data::EventDb::default();
    for id in [2020, 2100, 2001, 51, 52] {
        db.push(all.get(id).unwrap().clone());
    }
    let austria: Vec<u32> = world.provinces_owned_by("AUS").collect();
    assert_eq!(austria, [373, 377, 460, 461, 462, 463, 464, 465]);
    let units: Vec<usize> = (0..world.units.len())
        .filter(|&i| world.units[i].owner == "AUS")
        .collect();
    assert!(!units.is_empty());
    assert!(world.guarantees("AUS", "HUN"));
    let mut sim = Simulation::new(world, 0x2020);
    let mut events = dh_sim::Events::new(Arc::new(db));
    events.start(&sim.world, &mut sim.rng);
    sim.add_system(events);
    let (ger0, aus0) = (
        sim.world.countries["GER"].clone(),
        sim.world.countries["AUS"].clone(),
    );
    for _ in 0..40 {
        sim.run_days(1);
        if !sim.world.countries.contains_key("AUS") {
            break;
        }
    }
    let e = sim.system::<dh_sim::Events>().unwrap();
    let chain: Vec<(i64, &str, usize)> = e
        .fired
        .iter()
        .filter(|f| [2020, 2100, 2001].contains(&f.id))
        .map(|f| (f.id, f.country.as_str(), f.action))
        .collect();
    assert_eq!(
        chain,
        [(2020, "GER", 0), (2100, "AUS", 0), (2001, "GER", 0)]
    );
    let w = &sim.world;
    assert!(!w.exists("AUS") && !w.countries.contains_key("AUS"));
    for p in &austria {
        assert_eq!(
            (w.owner[p].as_str(), w.controller[p].as_str()),
            ("GER", "GER")
        );
        assert!(w.countries["GER"].national.contains(p));
    }
    assert!(units.iter().all(|&u| w.units[u].owner == "GER"));
    let (ger, a) = (&w.countries["GER"], &aus0.stock);
    let g = &ger0.stock;
    assert_eq!(ger.stock.oil, g.oil + a.oil);
    assert_eq!(ger.stock.metal, g.metal + a.metal);
    assert_eq!(ger.stock.energy, g.energy + a.energy);
    assert_eq!(
        ger.stock.rare_materials,
        g.rare_materials + a.rare_materials
    );
    assert_eq!(ger.stock.supplies, g.supplies + a.supplies);
    assert_eq!(ger.stock.money, g.money + a.money);
    // Austria's pool (the same nation) and 2001's `manpowerpool 300`.
    assert_eq!(ger.stock.manpower, g.manpower + a.manpower + 300.0);
    // 2020's `belligerence 5` only.
    assert_eq!(ger.belligerence, ger0.belligerence + 5.0);
    assert!(!w.guarantees("AUS", "HUN"));
    assert!(!w.relations.keys().any(|(x, y)| x == "AUS" || y == "AUS"));
    assert!(w
        .diplomacy
        .alliances
        .iter()
        .all(|a| !a.members.iter().any(|m| m == "AUS")));
}

/// The scenario's wars at the start (`globaldata`, notes §6.2): ITA
/// attacks ETH alone, CHC attacks CHI and CXB (also allies). A peace of
/// ETH's side gives back what ITA occupies and ends the war.
#[test]
fn italo_ethiopian_war_at_the_start() {
    let Some((_, scenario)) = load() else {
        return;
    };
    let (mut world, _) = World::from_scenario(&scenario);
    let sides: Vec<(Vec<String>, Vec<String>)> = world
        .diplomacy
        .wars
        .iter()
        .map(|w| (w.attackers.clone(), w.defenders.clone()))
        .collect();
    let tags = |l: &[&str]| l.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(
        sides,
        [
            (tags(&["ITA"]), tags(&["ETH"])),
            (tags(&["CHC"]), tags(&["CHI", "CXB"]))
        ]
    );
    assert!(world.at_war("ITA", "ETH") && world.at_war("ETH", "ITA"));
    assert!(world.diplomacy.in_war("ITA") && !world.diplomacy.in_war("GER"));
    assert!(!world.war_allies("ITA", "ETH") && world.war_allies("CHI", "CXB"));
    assert!(world.diplomacy.allied("CHI", "CXB") && world.at_war("CXB", "CHC"));
    // Italy takes an Ethiopian province; peace restores it.
    let ita = world.countries["ITA"].belligerence;
    world.change_control(1044, "ITA", true);
    assert_eq!(world.controller[&1044], "ITA");
    assert!(world.countries["ITA"].belligerence > ita);
    world.make_peace("ETH", "ITA", false);
    assert_eq!(world.controller[&1044], "ETH");
    assert!(!world.at_war("ITA", "ETH") && world.diplomacy.wars.len() == 1);
    assert!(world.diplomacy.treaties.iter().any(|t| {
        t.kind == dh_data::diplomacy::TreatyKind::Peace
            && t.countries.contains(&"ITA".to_owned())
            && t.countries.contains(&"ETH".to_owned())
    }));
}

/// A declaration on France in 1936 calls in the Allies (France is in the
/// faction, so the faction rule does not apply); an event's declaration
/// gives Germany no belligerence.
#[test]
fn germany_declares_war_on_france_in_1936() {
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let (mut world, _) = World::from_scenario(&scenario);
    world.set_continents(&ctx);
    world.declare_war("GER", "FRA", dh_sim::WarFlags::EVENT);
    let w = world.diplomacy.wars.last().unwrap();
    assert_eq!(w.attackers, ["GER"]);
    // Britain, leading the Allies, takes the lead of France's side.
    assert_eq!(w.defenders[..2], ["ENG", "FRA"]);
    for ally in ["ENG", "IRQ", "AST", "NZL", "CAN", "SAF"] {
        assert!(world.at_war("GER", ally), "{ally}");
    }
    assert_eq!(world.relation("GER", "FRA"), -200.0);
    assert_eq!(world.countries["GER"].belligerence, 0.0);
}

/// The production of Germany's 1936 queue with the AI's deployment
/// (`re/units-events/units-events.md` §5.5): KMS Admiral Graf Spee joins
/// the pool on day 6 (1936-01-07 00:00) without organisation and, Germany
/// being the AI, the finished series sends it the same day into the first
/// German fleet where a ship may go: Kriegsmarine, in its home port 80
/// (Wilhelmshaven: a port with naval base 10 in the capital's region), at
/// organisation 0 · 0.5 = 0. The destroyers and submarines follow on day
/// 62, into Wilhelmshaven too (a new fleet there for the destroyers when
/// they draw the role of escorts of a transport group).
#[test]
fn graf_spee_deploys_at_wilhelmshaven_the_day_it_is_done() {
    use dh_sim::{Deployment, Economy, Logistics};
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    world.load_production_costs(&vfs);
    world.load_production(&scenario, &ctx.units);
    assert_eq!(world.building_level(80, 7), 10.0);
    assert!(ctx.province(80).unwrap().port);
    let fleet = world
        .units
        .iter()
        .position(|u| u.unit.name == "Kriegsmarine")
        .unwrap();
    assert_eq!(world.units[fleet].unit.location, Some(80));
    let ships = world.units[fleet].unit.divisions.len();
    let mut economy = Economy::new(ctx.clone());
    economy.difficulty = dh_data::Difficulty::load(&vfs).unwrap();
    let mut sim = Simulation::new(world, 1);
    sim.add_system(economy);
    sim.add_system(Logistics::new(ctx.clone()));
    // Only the scenario's queue: the economy agent deploys, plans nothing.
    let mut deployment = Deployment::new(ctx.clone());
    deployment.planner = false;
    sim.add_system(deployment);
    sim.run_days(5);
    assert_eq!(sim.world.units[fleet].unit.divisions.len(), ships);
    sim.run_days(1);
    assert_eq!(sim.date().to_string(), "1936-01-07 00:00");
    let w = &sim.world;
    assert!(w.countries["GER"].undeployed.is_empty());
    let kriegsmarine = &w.units[fleet].unit;
    assert_eq!(kriegsmarine.divisions.len(), ships + 1);
    let spee = kriegsmarine.divisions.last().unwrap();
    assert_eq!(
        (spee.name.as_str(), spee.kind.as_str(), spee.organisation),
        ("KMS Admiral Graf Spee", "heavy_cruiser", Some(0.0))
    );
    // Province 80, the day it is done, organisation 0.
    assert_eq!(kriegsmarine.location, Some(80));
    sim.run_days(56);
    assert_eq!(sim.date().to_string(), "1936-03-03 00:00");
    let w = &sim.world;
    assert!(w.countries["GER"].production.is_empty());
    assert!(w.countries["GER"].undeployed.is_empty());
    for name in ["8. Zerstörergeschwader", "4. Unterseebootsflottille"] {
        let at = w
            .units
            .iter()
            .find(|u| u.unit.divisions.iter().any(|d| d.name == name))
            .unwrap();
        assert_eq!(
            (at.owner.as_str(), at.unit.location),
            ("GER", Some(80)),
            "{name}"
        );
    }
}

/// Event 3001, the Nationalist uprising (SPA, 17 July 1936, notes §5.1):
/// the first three militias go to the pool at full organisation (no
/// corps yet); `add_corps` makes Tropas de África in 347 (Seville) under
/// El Mizzian (3422), and the six divisions after it join it at half
/// organisation; the two transports stay in the pool (a land corps).
/// Sanjurjo (3460) falls asleep. (Both generals have SPA as their country
/// here from the start; when the game gives the leaders of a country made
/// in game their country is not traced.) Then the AI deploys the pool: the
/// militias join SPA's land forces (daily, SPA is at war) and the
/// transports a fleet in a port.
#[test]
fn nationalist_uprising_raises_tropas_de_africa() {
    let Some((mut sim, db)) = events_1936(0x3001) else {
        return;
    };
    let fired = |sim: &Simulation| {
        let e = sim.system::<dh_sim::Events>().unwrap();
        e.fired.iter().any(|f| f.id == 3001)
    };
    let mut day = 0;
    while !fired(&sim) {
        assert!(day < 220, "3001 did not fire");
        sim.run_days(1);
        day += 1;
    }
    assert!(db.get(3001).is_some());
    let w = &sim.world;
    let spa = &w.countries["SPA"];
    let pool: Vec<(&str, &str, f64)> = spa
        .undeployed
        .iter()
        .map(|u| match u {
            dh_sim::Undeployed::Division(d) => {
                (d.name.as_str(), d.kind.as_str(), d.organisation.unwrap())
            }
            dh_sim::Undeployed::Brigade { .. } => unreachable!(),
        })
        .collect();
    let names: Vec<(&str, &str)> = pool.iter().map(|p| (p.0, p.1)).collect();
    assert_eq!(
        names,
        [
            ("1a Milicia Falangista", "militia"),
            ("2a Milicia Falangista", "militia"),
            ("Brigadas Navarras", "militia"),
            ("", "transport"),
            ("", "transport")
        ]
    );
    let ctx = sim.system::<dh_sim::Events>().unwrap().ctx.clone().unwrap();
    let full = |kind: &str, model| {
        let d = dh_data::Division {
            id: None,
            name: String::new(),
            kind: kind.into(),
            model: Some(model),
            strength: None,
            max_strength: None,
            organisation: None,
            experience: None,
            brigades: Vec::new(),
            locked: false,
            no_supplies: false,
            no_fuel: false,
            raw: Default::default(),
        };
        f64::from(w.max_org(&ctx, "SPA", &d))
    };
    assert!(full("militia", 0) > 0.0);
    assert_eq!(pool[0].2, full("militia", 0));
    assert_eq!(pool[3].2, full("transport", 0));
    let tropas = w
        .units
        .iter()
        .position(|u| u.unit.name == "Tropas de África")
        .expect("Tropas de África");
    let t = &w.units[tropas];
    assert_eq!((t.owner.as_str(), t.unit.location), ("SPA", Some(347)));
    assert_eq!(t.unit.leader, Some(3422));
    assert_eq!(w.leaders[&3422].unit, Some(tropas));
    let divisions: Vec<(&str, &str, Option<i64>)> = t
        .unit
        .divisions
        .iter()
        .map(|d| (d.name.as_str(), d.kind.as_str(), d.model))
        .collect();
    assert_eq!(
        divisions,
        [
            ("Regulares Marroquíes", "infantry", Some(0)),
            ("", "militia", Some(0)),
            ("", "militia", Some(0)),
            ("", "militia", Some(0)),
            ("", "militia", Some(0)),
            ("", "militia", Some(0))
        ]
    );
    for d in &t.unit.divisions {
        let half = f64::from((0.5 * full(&d.kind, 0)) as f32);
        assert_eq!(d.organisation, Some(half), "{}", d.kind);
        assert_eq!(d.strength, Some(100.0));
    }
    assert!(w.leaders[&3460].dormant);
    assert!(w.leaders[&3413].dormant && w.leaders[&3494].dormant);
    let e = sim.system::<dh_sim::Events>().unwrap();
    for kind in ["add_corps", "add_division", "sleepleader"] {
        assert!(!e.stats.commands_unmodelled.contains_key(kind), "{kind}");
    }

    // The AI's deployment: SPA is at war, so its military agent runs
    // daily; the transports go at once.
    sim.add_system(dh_sim::Deployment::new(ctx.clone()));
    sim.run_days(2);
    let w = &sim.world;
    assert!(
        w.countries["SPA"].undeployed.is_empty(),
        "{:?}",
        w.countries["SPA"].undeployed
    );
    let at = |name: &str| {
        w.units
            .iter()
            .find(|u| u.owner == "SPA" && u.unit.divisions.iter().any(|d| d.name == name))
            .unwrap()
    };
    assert_eq!(at("Brigadas Navarras").unit.branch, dh_data::Branch::Land);
    let fleet = w
        .units
        .iter()
        .find(|u| {
            u.owner == "SPA"
                && u.unit.branch == dh_data::Branch::Naval
                && u.unit.divisions.iter().any(|d| d.kind == "transport")
        })
        .unwrap();
    assert!(ctx.province(fleet.unit.location.unwrap()).unwrap().port);
}

/// Event 3004, the Nationalist victory (notes §5.2), after 3002 (the
/// German intervention): 3002 wakes the Legión Cóndor's leaders and
/// raises its air corps in 334 (a tactical bomber and an interceptor)
/// and its land corps in 333 (an armoured division); 3004 removes those
/// three divisions by name, the emptied corps go after the action, and
/// the twelve other names it lists match nothing (invalid). Their
/// triggers and dates are set aside here (SPR still exists in 1936).
#[test]
fn nationalist_victory_removes_the_foreign_divisions() {
    let Some((mut sim, db)) = events_1936(0x3004) else {
        return;
    };
    let fired = |sim: &Simulation, id| {
        let e = sim.system::<dh_sim::Events>().unwrap();
        e.fired.iter().any(|f| f.id == id)
    };
    while !fired(&sim, 3001) {
        assert!(sim.date().year == 1936);
        sim.run_days(1);
    }
    let today = dh_sim::events::game_day(sim.date());
    let date = |d: i64| dh_data::events::EventDate {
        year: (d / 360) as i32,
        month: (d % 360 / 30) as i32,
        day: (d % 30) as i32,
        hour: 0,
    };
    let mut only = dh_data::EventDb::default();
    for id in [3002, 3004] {
        let mut e = db.get(id).unwrap().clone();
        e.trigger = dh_data::events::Trigger::And(Vec::new());
        e.date = date(today + 2);
        e.deathdate = date(today + 30);
        e.offset = 0;
        only.push(e);
    }
    // The world goes on with these two events alone.
    let mut events = dh_sim::Events::new(Arc::new(only));
    events.ctx = sim.system::<dh_sim::Events>().unwrap().ctx.clone();
    let mut sim = Simulation::new(sim.world.clone(), 0x3004);
    events.start(&sim.world, &mut sim.rng);
    sim.add_system(events);
    let transports = sim.world.countries["SPA"].stock.transports;
    let condor = |w: &World| -> Vec<usize> {
        (0..w.units.len())
            .filter(|&i| w.units[i].unit.name == "Legión Cóndor")
            .collect()
    };
    sim.run_days(1);
    assert!(condor(&sim.world).is_empty());
    sim.run_days(1);
    let w = &sim.world;
    let e = sim.system::<dh_sim::Events>().unwrap();
    let today: Vec<i64> = e.fired.iter().map(|f| f.id).collect();
    assert_eq!(today, [3002, 3004]);
    // 3002 raised an air and a land corps; 3004 emptied them and they went
    // after its action.
    let corps = condor(w);
    let made: Vec<dh_data::Branch> = corps.iter().map(|&i| w.units[i].unit.branch).collect();
    assert_eq!(made, [dh_data::Branch::Air, dh_data::Branch::Land]);
    assert!(corps.iter().all(|&i| !w.stack_exists(i)));
    let names = [
        "Bombarderos Legión Cóndor",
        "Cazas Legión Cóndor",
        "Blindada Legión Cóndor",
    ];
    assert!(!w
        .units
        .iter()
        .flat_map(|u| &u.unit.divisions)
        .any(|d| names.contains(&d.name.as_str())));
    // Of the commands of both, the twelve other names were not found and
    // the four leaders 3001 put to sleep and 3002 did not wake are asleep
    // already.
    let total: usize = [3002, 3004]
        .iter()
        .map(|&id| db.get(id).unwrap().actions[0].commands.len())
        .sum();
    assert_eq!(e.stats.commands as usize, total - 12 - 4);
    // `steal_tech which = GER` twice: blueprints of what Germany knows and
    // Nationalist Spain does not, besides 3002's `gain_tech`s.
    let blueprints = &w.countries["SPA"].research.blueprints;
    let stolen: Vec<&i64> = blueprints
        .iter()
        .filter(|t| ![1020, 9020].contains(*t))
        .collect();
    assert!(!stolen.is_empty() && stolen.len() <= 2, "{blueprints:?}");
    assert!(stolen.iter().all(|t| w.countries["GER"].techs.contains(t)));
    // 3002 woke 3466 and 3493 to lead the corps; 3004 put them to sleep.
    assert!(w.leaders[&3466].dormant && w.leaders[&3493].dormant);
    assert!(w.leaders[&3466].unit.is_none());
    // `transport_pool` +25, then −50 (no floor).
    assert_eq!(w.countries["SPA"].stock.transports, transports - 25.0);
}

/// The vanilla 1936 world with what the revolt risk reads: misc, the
/// policies, the ministers (the ideology matrix) and the provinces'
/// manpower.
fn revolt_world_1936() -> Option<(MoveContext, World)> {
    let vfs = game_vfs()?;
    let (ctx, scenario) = load()?;
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_ministers(&vfs, &ctx.units);
    world.set_continents(&ctx);
    world.update_revolt_risks(&ctx);
    Some((ctx, world))
}

/// `re/revolt/revolt.md` §6 and its review §9: at the 1936 start 90
/// provinces have a base risk — Spain's 31 cores 3 each (dissent 30,
/// freedom 7 → ×1.1, democratic 9 → ×0.96), and 1 in the non-national
/// provinces of Britain (39), France (10), Japan (7), Italy (2) and
/// Portugal (1) outside Africa and the relief regions. Troops leave 3 in
/// exactly 15 Spanish provinces: Bilbao (331) has no Spanish stack in it
/// or next to it, Madrid's (341) 8.3 suppression clears it, Huesca (329)
/// and Zaragoza (330) keep 1 after Tarragona's 1.8. Bilbao's 3 takes 0.06
/// of Spain's IC and adds 0.36 to its supply load.
#[test]
fn revolt_risk_at_the_1936_start() {
    let Some((ctx, world)) = revolt_world_1936() else {
        return;
    };
    let mut by_holder: std::collections::BTreeMap<String, Vec<(u32, i32)>> = Default::default();
    for (&p, r) in &world.province_risk {
        if r.base != 0 {
            let holder = world.risk_holder(p).unwrap().to_owned();
            by_holder.entry(holder).or_default().push((p, r.base));
        }
    }
    let counts: Vec<(&str, usize)> = by_holder
        .iter()
        .map(|(t, v)| (t.as_str(), v.len()))
        .collect();
    eprintln!("base risk by holder: {counts:?}");
    assert_eq!(
        counts,
        [
            ("ENG", 39),
            ("FRA", 10),
            ("ITA", 2),
            ("JAP", 7),
            ("POR", 1),
            ("SPR", 31)
        ]
    );
    for (t, v) in &by_holder {
        let want = if t == "SPR" { 3 } else { 1 };
        assert!(v.iter().all(|&(_, b)| b == want), "{t}: {v:?}");
    }
    let threes: Vec<u32> = world
        .province_risk
        .iter()
        .filter(|(_, r)| r.risk == 3)
        .map(|(&p, _)| p)
        .collect();
    assert_eq!(
        threes,
        [331, 332, 333, 334, 346, 347, 349, 350, 351, 536, 537, 961, 962, 964, 965]
    );
    let at = |p: u32| world.province_risk[&p];
    assert_eq!(
        (at(331).base, at(331).suppression, at(331).risk),
        (3, 0.0, 3)
    );
    assert!((at(341).suppression - 8.3).abs() < 1e-5, "{:?}", at(341));
    assert_eq!(at(341).risk, 0);
    for p in [329, 330] {
        assert!((at(p).suppression - 1.8).abs() < 1e-5, "{p}: {:?}", at(p));
        assert_eq!(at(p).risk, 1);
    }
    // Britain's Caribbean colony: 0.57 → 1.
    assert_eq!((world.risk_holder(538), at(538).risk), (Some("ENG"), 1));

    // Bilbao's share of the IC and the load, alone.
    let mut alone = world.clone();
    for (p, r) in alone.province_risk.iter_mut() {
        if *p != 331 {
            r.risk = 0;
        }
    }
    let (b, b0) = alone.ic_bases(&ctx, "SPR");
    eprintln!("SPR IC base {b0} → {b} with Bilbao's risk");
    assert!((b0 - b - 0.06).abs() < 1e-4, "{b0} {b}");
    assert!((alone.partisan_load("SPR") - 0.36).abs() < 1e-6);
    // All of Spain's: 60 points of risk (15 × 3, 5 × 2, 8 × 1), 0.12 of
    // load each.
    let total: i32 = world
        .controller
        .iter()
        .filter(|(_, c)| *c == "SPR")
        .map(|(&p, _)| world.revolt_risk(p))
        .sum();
    assert_eq!(total, 60);
    assert!((world.partisan_load("SPR") - 7.2).abs() < 1e-4);
}

/// revolt.md §6, hypothetically: Germany (national socialist, freedom 2 →
/// OCCUPIED_DISSENT 1.4, democratic 1 → PARTISAN_RISK 1.05) holding the
/// Polish (paternal autocrat) province 303: `(1 + 2 + 1 + 9) · 1.4 · 1.05`
/// = 19.11 → 19. The notes' 19 / 17 / 15 leave out the three German
/// infantry divisions next door in 302 (`3 · 2 · 100 · 0.002` = 1.2):
/// 18 without troops in 303, 16 with one infantry division (+2), 14 with
/// it on `anti_partisan_duty` (+4).
#[test]
fn german_occupation_of_a_polish_province() {
    let Some((ctx, mut world)) = revolt_world_1936() else {
        return;
    };
    assert_eq!(world.owner[&303], "POL");
    world.change_control(303, "GER", true);
    world.update_revolt_risk(&ctx, 303);
    let r = world.province_risk[&303];
    eprintln!("GER in 303: {r:?}");
    assert_eq!((r.base, r.risk), (19, 18));
    assert!((r.suppression - 1.2).abs() < 1e-6);
    let s = world.create_stack("GER", dh_data::Branch::Land, Some(303), "");
    let doc = dh_text::script::parse_str("d = { type = infantry model = 0 strength = 100 }");
    let d = dh_data::Division::from_block(doc.root.get_block("d").unwrap()).unwrap();
    world.units[s].unit.divisions.push(d);
    world.update_revolt_risk(&ctx, 303);
    assert_eq!(world.revolt_risk(303), 16);
    world.units[s].unit.raw =
        dh_text::script::parse_str("mission = { type = anti_partisan_duty }").root;
    world.update_revolt_risk(&ctx, 303);
    assert_eq!(world.revolt_risk(303), 14);
}

/// Germany 1936 with its full economy and the AI's economy agent
/// (`docs/spec/ai-production.md` §4).
fn germany_1936_planner(seed: u64) -> Option<(Arc<MoveContext>, Simulation)> {
    use dh_sim::{Deployment, Economy, Logistics};
    let (ctx, scenario) = load()?;
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    world.load_production_costs(&vfs);
    world.load_production(&scenario, &ctx.units);
    world.set_continents(&ctx);
    let warnings = world.load_ai_files(&vfs, Some(&scenario));
    assert!(warnings.is_empty(), "{warnings:?}");
    let difficulty = dh_data::Difficulty::load(&vfs).unwrap();
    let mut economy = Economy::new(ctx.clone());
    economy.difficulty = difficulty.clone();
    economy.ai_sliders = false;
    let mut deployment = Deployment::new(ctx.clone());
    deployment.difficulty = difficulty;
    let mut sim = Simulation::new(world, seed);
    sim.add_system(economy);
    sim.add_system(Logistics::new(ctx.clone()));
    sim.add_system(deployment);
    Some((ctx, sim))
}

/// Germany's 1936 economy agent (`docs/spec/ai-production.md` §4): its
/// file is `GER_1936.ai`; the agent first runs on day 1 (1936-01-02):
/// before the warm-up of `trade[2]` = 2 days it orders no division, and the
/// building budget `135 · (P + 0.05) · 0.02` (below 2.5, so no factory)
/// takes one anti-aircraft series of 3 IC a day in one of the 17
/// `AA_provs` below level 4, then stops; the production slider is cut to
/// the queue's 11.8 IC. On day 2 (warm-up over) it orders divisions until
/// the queue asks for `135 · P`: two interceptors (model 1, 150 days each,
/// 292 for the two, 11 IC a day), two more, then garrisons (60 days, 5 IC,
/// one at a time, `ai[4]`) with a brigade drawn from artillery, anti-tank,
/// anti-air, police or engineers.
#[test]
fn germany_1936_ai_production() {
    use dh_data::production::Build;
    let Some((ctx, mut sim)) = germany_1936_planner(1) else {
        return;
    };
    let ger = &sim.world.countries["GER"];
    assert_eq!(ger.ai_file, "GER_1936.ai");
    assert_eq!(ger.ai.construction.aa.provinces.len(), 17);
    assert!(ger.allowed_buildings[4] && !ger.allowed_buildings[8]);
    assert_eq!(ger.unit_types.get("interceptor"), Some(&true));
    assert_eq!(ger.unit_types.get("multi_role"), None);
    let dissent = dh_data::Difficulty::load(&game_vfs().unwrap())
        .unwrap()
        .modifier("DISSENT", dh_data::difficulty::NORMAL, false, None);
    // The production share the agent's slider step gives (economy.md
    // §7.4 with the engine's estimates of the troops' supply need).
    let share = |w: &World| {
        let mut w = w.clone();
        w.ai_slider_step(&ctx, "GER", dissent)
    };
    sim.run_days(1);
    let ger = &sim.world.countries["GER"];
    assert_eq!(ger.ic, 135);
    let q = &ger.production;
    assert_eq!(q.len(), 4, "{q:#?}");
    let aa = &q[3];
    assert_eq!((aa.build.clone(), aa.ic), (Build::Building(4), 3.0));
    let level = sim.world.building_level(aa.location, 4);
    assert!(ger
        .ai
        .construction
        .aa
        .provinces
        .contains(&i64::from(aa.location)));
    assert_eq!(f64::from(level) + f64::from(aa.size), 4.0);
    assert!(!ger.ai_agent.units);
    let need = 5.6f32 + 1.6 + 1.6 + 3.0;
    assert!((ger.sliders.production - need / 135.0).abs() < 1e-6);
    let p1 = share(&sim.world);
    eprintln!(
        "day 1: P = {:.4} (supplies {:.4}, stock {:.0} of {:.0} desired), AA in {} × {}",
        p1.production,
        sim.world.countries["GER"].sliders.supplies,
        p1.stock,
        p1.desired,
        aa.location,
        aa.size
    );
    assert!(p1.production <= 0.876, "no factory below 0.876");

    sim.run_days(1);
    let ger = &sim.world.countries["GER"];
    assert!(ger.ai_agent.units);
    let p2 = ger.sliders.production;
    let orders: Vec<(String, i32, f32, i32, Option<String>)> = ger.production[4..]
        .iter()
        .map(|i| match &i.build {
            Build::Division { kind, brigades, .. } => (
                kind.clone(),
                i.size,
                i.ic,
                i.days,
                brigades[0].as_ref().map(|b| b.kind.clone()),
            ),
            b => (format!("{b:?}"), i.size, i.ic, i.days, None),
        })
        .collect();
    let queue: f32 = ger.production.iter().map(|i| i.ic).sum();
    eprintln!("day 2: P = {p2:.4}, queue {queue:.1} IC a day; orders {orders:?}");
    let first: Vec<(&str, i32, f32, i32)> = orders
        .iter()
        .take(3)
        .map(|o| (o.0.as_str(), o.1, o.2, o.3))
        .collect();
    assert_eq!(
        first,
        [
            ("interceptor", 2, 11.0, 150),
            ("interceptor", 2, 11.0, 150),
            ("garrison", 1, 5.0, 60)
        ]
    );
    assert!(orders.iter().filter(|o| o.0 == "garrison").all(|o| o.1 == 1
        && o.4.as_deref().is_none_or(|b| {
            ["artillery", "anti_tank", "anti_air", "police", "engineer"].contains(&b)
        })));
    // It stopped once the queue asked for 135 · P, the last order past it.
    let last = orders.last().unwrap().2;
    assert!(queue >= 135.0 * p2 && queue - last < 135.0 * p2 + 1e-3);
}

/// A year of 1936 with the AI's economy agents planning production for
/// every country (events, the daily economy, IC and logistics, deployment,
/// revolts and reinforcement): no panic; what the AI built and ordered by
/// type, and what is not modelled.
#[test]
fn a_year_of_1936_ai_production() {
    use dh_data::production::{Build, BUILDINGS};
    use std::collections::BTreeMap;
    let Some(vfs) = game_vfs() else {
        return;
    };
    let (ctx, scenario) = load().unwrap();
    let ctx = Arc::new(ctx);
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_policies(&vfs).unwrap();
    world.load_techs(&vfs);
    world.load_ministers(&vfs, &ctx.units);
    world.load_leaders(&vfs).unwrap();
    world.load_revolt(&vfs);
    world.set_continents(&ctx);
    world.load_production_costs(&vfs);
    world.load_production(&scenario, &ctx.units);
    let warnings = world.load_ai_files(&vfs, Some(&scenario));
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    for c in world.countries.values() {
        let f = c.ai_file.as_str();
        let kind =
            if f.eq_ignore_ascii_case("default.ai") || f.eq_ignore_ascii_case("minor_default.ai") {
                f
            } else {
                "own file"
            };
        *files.entry(kind).or_default() += 1;
    }
    eprintln!("AI files at the start: {files:?}");
    let mut warnings = Vec::new();
    let db = Arc::new(dh_data::EventDb::load(&vfs, &scenario.root, &mut warnings));
    let difficulty = dh_data::Difficulty::load(&vfs).unwrap();
    let mut sim = Simulation::new(world, 0x1936);
    let mut events = dh_sim::Events::new(db);
    events.ctx = Some(ctx.clone());
    events.start(&sim.world, &mut sim.rng);
    sim.add_system(events);
    let mut economy = dh_sim::Economy::new(ctx.clone());
    economy.difficulty = difficulty.clone();
    economy.ai_sliders = false;
    sim.add_system(economy);
    let mut deployment = dh_sim::Deployment::new(ctx.clone());
    deployment.difficulty = difficulty;
    sim.add_system(deployment);
    sim.add_system(dh_sim::Revolts::new(ctx.clone()));
    sim.add_system(dh_sim::Logistics::new(ctx.clone()));
    sim.add_system(dh_sim::Reinforce::new(ctx.clone()));
    let start = sim.world.clone();
    sim.run_days(365);
    let w = &sim.world;

    // Divisions by type on the map and in the pools, then and now.
    let divisions = |w: &World| {
        let mut m: BTreeMap<String, i64> = BTreeMap::new();
        for u in &w.units {
            for d in &u.unit.divisions {
                *m.entry(d.kind.clone()).or_default() += 1;
            }
        }
        for c in w.countries.values() {
            for u in &c.undeployed {
                if let dh_sim::Undeployed::Division(d) = u {
                    *m.entry(d.kind.clone()).or_default() += 1;
                }
            }
        }
        m
    };
    let (then, now) = (divisions(&start), divisions(w));
    let built: BTreeMap<&String, i64> = now
        .iter()
        .map(|(k, n)| (k, n - then.get(k).copied().unwrap_or(0)))
        .filter(|(_, n)| *n != 0)
        .collect();
    let mut buildings: BTreeMap<&str, f64> = BTreeMap::new();
    for levels in w.buildings_built.values() {
        for (b, x) in levels.iter().enumerate() {
            if *x > 0.0 {
                *buildings.entry(BUILDINGS[b]).or_default() += f64::from(*x);
            }
        }
    }
    let mut queued: BTreeMap<String, i64> = BTreeMap::new();
    for c in w.countries.values() {
        for i in &c.production {
            let k = match &i.build {
                Build::Division { kind, .. } => kind.clone(),
                Build::Brigade { kind, .. } => format!("brigade {kind}"),
                Build::Building(b) => BUILDINGS[*b].to_owned(),
                Build::Convoy(t) => format!("convoy {t}"),
            };
            *queued.entry(k).or_default() += i64::from(i.size - i.done);
        }
    }
    let mut ger: BTreeMap<&String, i64> = BTreeMap::new();
    for u in w.units_of("GER") {
        for d in &u.unit.divisions {
            *ger.entry(&d.kind).or_default() += 1;
        }
    }
    eprintln!("divisions gained over the year by type: {built:?}");
    eprintln!("building levels built: {buildings:?}");
    eprintln!("still in the queues (units): {queued:?}");
    eprintln!(
        "Germany's divisions at the end: {ger:?}; sliders {:?}",
        w.countries["GER"].sliders
    );
    let e = sim.system::<dh_sim::Events>().unwrap();
    eprintln!(
        "{} firings; unmodelled commands: {:?}",
        e.stats.fired, e.stats.commands_unmodelled
    );
    let switched: Vec<(&String, &String)> = w
        .countries
        .iter()
        .filter(|(t, c)| {
            start
                .countries
                .get(*t)
                .is_some_and(|s| s.ai_file != c.ai_file)
        })
        .map(|(t, c)| (t, &c.ai_file))
        .collect();
    eprintln!("AI files switched by events: {switched:?}");
    assert!(!e.stats.commands_unmodelled.contains_key("ai"));
    assert!(built.values().sum::<i64>() > 0);
    assert!(!buildings.is_empty());
}

/// The worked example of `re/naval` §4: ITA's "11a Squadra di Marina"
/// (three heavy cruisers and a transport) enters the sea zone of Freetown
/// and attacks ENG's "Africa Station" (two light cruisers, two
/// destroyers) standing there, in clear daylight without admirals. Checks
/// what does not depend on the rolls: the doctrine bounds of positioning,
/// the distances each side wants (0.216, 0.126), the composition (0 and
/// 1), the battle distance at the start (0.2115) and as the British close
/// in (0.18113, 0.15623, 0.13581, 0.126), positioning 25.5 % vs 55 % in
/// the first hour and which ships are in range in the first hours; then
/// prints how one run ends.
#[test]
fn naval_battle_of_the_worked_example() {
    use dh_sim::naval::fleet;
    use dh_sim::NavalWarfare;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    assert!(world.load_techs(&vfs).is_empty());
    let find = |world: &World, name: &str| {
        world
            .units
            .iter()
            .position(|u| u.unit.name == name)
            .unwrap()
    };
    let (ita, eng) = (
        find(&world, "11a Squadra di Marina"),
        find(&world, "Africa Station"),
    );
    // Doctrines 8020, 8050 and 8120: cruisers 0.3..=0.6, destroyers
    // 0.2..=0.5, transports keep 0.1..=0.2.
    for tag in ["ITA", "ENG"] {
        let c = &world.countries[tag];
        for kind in ["heavy_cruiser", "light_cruiser"] {
            let [lo, hi] = c.positioning[kind];
            assert!(
                (lo - 0.2).abs() < 1e-6 && (hi - 0.4).abs() < 1e-6,
                "{tag} {kind}"
            );
        }
        let [lo, hi] = c.positioning["destroyer"];
        assert!((lo - 0.1).abs() < 1e-6 && (hi - 0.3).abs() < 1e-6, "{tag}");
        assert!(!c.positioning.contains_key("transport"));
    }
    // Freetown's sea zone; the Italians arrive under way.
    let zone = ctx.province(988).unwrap().port_sea;
    assert_eq!(zone, 2293);
    world.units[ita].unit.location = Some(zone);
    world.units[ita].route.push_back(988);
    world.units[eng].unit.location = Some(zone);
    world.add_war("ITA", "ENG");
    assert!(world.ready_to_attack(&ctx, ita, eng));
    assert!(!world.ready_to_attack(&ctx, eng, ita));

    let mut naval = NavalWarfare::new(ctx.clone());
    naval.night = false;
    let a = naval.side_ships(&world, &[ita]);
    let d = naval.side_ships(&world, &[eng]);
    let close = |x: f32, y: f32| (x - y).abs() < 1e-5;
    assert!(close(fleet::desired_distance(&a, &d), 0.216));
    assert!(close(fleet::desired_distance(&d, &a), 0.126));
    let comp = |s: &[Vec<fleet::ShipInfo>]| {
        let (sc, ca) = fleet::screens_and_capitals(s);
        fleet::composition(sc, ca, 1.0)
    };
    assert_eq!((comp(&a), comp(&d)), (0.0, 1.0));
    let (speed_a, speed_d) = (fleet::average_speed(&a), fleet::average_speed(&d));
    assert!(close(speed_a, 22.25) && close(speed_d, 24.0));
    assert_eq!(naval.positioning_bounds(&world, &[ita]), (0.25, 0.5));
    let (lo, hi) = naval.positioning_bounds(&world, &[eng]);
    assert!(close(lo, 0.25) && close(hi, 0.55));

    let mut rng = dh_sim::Rng::new(1);
    let i = naval.start_battle(&mut world, ita, eng, &mut rng);
    let mut battle = world.naval_battles.remove(i);
    assert!(close(battle.distance, 0.2115), "{}", battle.distance);
    assert!(close(battle.side(true).positioning, 0.25));
    assert!(close(battle.side(false).positioning, 0.55));

    // The British have the initiative (t = 0.5 · (22.25 − 24)) and close in
    // to their 0.126; the Italians' wish times their composition is 0.
    let t = fleet::initiative(speed_a, speed_d, 0.0, 0.0, 0);
    let mut b = battle.distance;
    let mut steps = Vec::new();
    for _ in 0..4 {
        b = fleet::distance_step(b, 0.0, 0.126, t, false);
        steps.push(b);
    }
    for (b, want) in steps.iter().zip([0.18113, 0.15623, 0.13581, 0.126]) {
        assert!((b - want).abs() < 5e-5, "{steps:?}");
    }
    // Who is in range: hour 1 every cruiser of ITA and Leander alone of
    // ENG, Carlisle from hour 2, the destroyers from hour 3.
    let range = |u: usize| -> Vec<f32> { d_ranges(&naval, &world, u) };
    fn d_ranges(naval: &NavalWarfare, world: &World, u: usize) -> Vec<f32> {
        naval.side_ships(world, &[u])[0]
            .iter()
            .map(|s| s.distance)
            .collect()
    }
    let firing =
        |u: usize, b: f32| -> Vec<bool> { range(u).iter().map(|&r| r - b > -0.0001).collect() };
    assert_eq!(firing(ita, steps[0]), [true, true, true, false]);
    assert_eq!(firing(eng, steps[0]), [true, false, false, false]);
    assert_eq!(firing(eng, steps[1]), [true, true, false, false]);
    assert_eq!(firing(eng, steps[2]), [true, true, true, true]);

    // The first hour as the battle runs it.
    let mut world_run = world.clone();
    naval.hour(&mut world_run, &mut battle, &mut rng);
    assert!((battle.distance - 0.18113).abs() < 5e-5);
    assert!(close(battle.side(true).positioning, 0.255));
    assert!(close(battle.side(false).positioning, 0.55));
    // Then to its end; damage, sinkings and the outcome depend on the rolls.
    while !battle.over() && battle.hours < 500 {
        naval.hour(&mut world_run, &mut battle, &mut rng);
    }
    let state = |u: usize| -> String {
        world_run.units[u]
            .unit
            .divisions
            .iter()
            .map(|d| {
                format!(
                    "{} {:.0}/{:.0}",
                    d.name,
                    d.strength.unwrap_or(100.0),
                    d.organisation.unwrap_or(0.0)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    eprintln!(
        "example battle (seed 1): {} hours, attackers left {}, defenders left {}, sunk {:?}\n  ITA: {}\n  ENG: {}",
        battle.hours,
        battle.side(true).left,
        battle.side(false).left,
        world_run
            .sunk_ships
            .iter()
            .map(|s| s.ship.name.as_str())
            .collect::<Vec<_>>(),
        state(ita),
        state(eng)
    );
}

/// A month of naval war in the Mediterranean in 1936: Italy declares war
/// on Britain, and the Italian squadrons in Taranto, La Spezia, Tripoli,
/// the Sicilian Gap and Sicily as well as the British Mediterranean Fleet
/// and 1st Submarine Squadron from Alexandria all sail for the sea zone of
/// the Sicilian Gap. Nothing may panic; prints the battles and sinkings.
#[test]
fn a_month_of_naval_war_in_the_mediterranean() {
    use dh_sim::NavalWarfare;
    let Some((ctx, scenario)) = load() else {
        return;
    };
    let ctx = Arc::new(ctx);
    let vfs = game_vfs().unwrap();
    let (mut world, _) = World::from_scenario(&scenario);
    world.load_misc(&vfs).unwrap();
    world.load_leaders(&vfs).unwrap();
    world.load_techs(&vfs);
    world.set_continents(&ctx);
    world.declare_war("ITA", "ENG", dh_sim::WarFlags::EVENT);
    assert!(world.at_war("ITA", "ENG"));
    let zone = ctx.province(525).unwrap().port_sea;
    let fleets: Vec<usize> = (0..world.units.len())
        .filter(|&i| {
            let u = &world.units[i];
            u.unit.branch == dh_data::Branch::Naval
                && ((u.owner == "ITA" && u.unit.location != Some(1033))
                    || (u.owner == "ENG" && u.unit.location == Some(906)))
        })
        .collect();
    let mut sailing = 0;
    for &f in &fleets {
        match March::order(&ctx, &mut world, f, zone) {
            Ok(_) => sailing += 1,
            Err(e) => eprintln!("{}: {e}", world.units[f].unit.name),
        }
    }
    let ships = |world: &World, tag: &str| -> usize {
        fleets
            .iter()
            .filter(|&&f| world.units[f].owner == tag)
            .map(|&f| world.units[f].unit.divisions.len())
            .sum()
    };
    let before = (ships(&world, "ITA"), ships(&world, "ENG"));
    let mut sim = Simulation::new(world, 1936);
    sim.add_system(dh_sim::WeatherSystem::new(ctx.clone()));
    sim.add_system(NavalWarfare::new(ctx.clone()));
    sim.add_system(March::new(ctx.clone()));
    let mut most = 0;
    for _ in 0..30 * 24 {
        sim.tick();
        most = most.max(sim.world.naval_battles.len());
        for b in &sim.world.naval_battles {
            assert!(ctx.province(b.province).unwrap().is_water());
            assert!(b.distance >= 0.01 && b.distance <= 2.0);
            for s in &b.sides {
                assert!((0.0..=1.0).contains(&s.positioning));
            }
        }
    }
    let naval = sim.system::<NavalWarfare>().unwrap();
    let after = (ships(&sim.world, "ITA"), ships(&sim.world, "ENG"));
    eprintln!(
        "{sailing}/{} fleets sailed for {zone}; {} naval battles ended ({} going at once at most, {} still on), \
         ships ITA {} → {}, ENG {} → {}; sunk: {}",
        fleets.len(),
        naval.results.len(),
        most,
        sim.world.naval_battles.len(),
        before.0,
        after.0,
        before.1,
        after.1,
        sim.world
            .sunk_ships
            .iter()
            .map(|s| format!("{} {} ({})", s.owner, s.ship.name, s.by.as_deref().unwrap_or("-")))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for r in &naval.results {
        eprintln!(
            "  battle in {} from hour {}: {} h, attacker won {:?}, sunk {:?}",
            r.province, r.started, r.hours, r.attacker_won, r.sunk
        );
    }
    assert_eq!(
        sim.world.sunk_ships.len(),
        naval
            .results
            .iter()
            .map(|r| r.sunk[0] + r.sunk[1])
            .sum::<usize>()
            + sim
                .world
                .naval_battles
                .iter()
                .map(|b| b.sunk[0] + b.sunk[1])
                .sum::<usize>()
    );
}
