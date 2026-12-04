//! Test vectors from the research memo (docs/research-memo.md, section 9), computed from
//! the shipped XIVAPI snapshot. They pin the formula port to SubmarineTracker's behaviour.

use rw_core::build::{parse_code, SubBuild};
use rw_core::loot::{sector_ev, tier_probabilities, SurvBucket};
use rw_core::model::{GameData, LootData};
use rw_core::optimize::{search, EconParams, Objective, SearchRequest, SetSpace};
use rw_core::voyage::*;

fn data() -> (GameData, LootData) {
    let gd: GameData = serde_json::from_str(include_str!("../../../data/gamedata.json")).unwrap();
    let loot: LootData = serde_json::from_str(include_str!("../../../data/loot.json")).unwrap();
    (gd, loot)
}

fn wsuc85(gd: &GameData) -> SubBuild {
    SubBuild::from_classes(gd, 85, parse_code("WSUC").unwrap()).unwrap()
}

#[test]
fn sheet_shape() {
    let (gd, loot) = data();
    let real: Vec<_> = gd.sub_sectors.iter().filter(|s| !s.starting_point).collect();
    assert_eq!(real.len(), 143);
    let counts: Vec<usize> = (1..=7).map(|m| gd.map_sectors(m).count()).collect();
    assert_eq!(counts, vec![30, 20, 20, 20, 20, 20, 13]);
    assert_eq!(gd.sub_parts.len(), 40);
    assert_eq!(gd.last_rank(), 145);
    assert_eq!(loot.sectors.len(), 143);
    for s in &real {
        assert!(s.breakpoint.is_some(), "breakpoint for {}", s.id);
        if let Some(p) = s.unlocked_from {
            assert!(gd.sector(p).is_some(), "parent {p} of {}", s.id);
        }
    }
    // Item mapping: Shark-class Pressure Hull is row 3, Modified Syldra-class Bow row 37.
    assert_eq!(gd.part(3).unwrap().item_id, 21794);
    assert_eq!(gd.part(37).unwrap().item_id, 24364);
}

#[test]
fn rank_bonus_85() {
    let (gd, _) = data();
    let b = gd.rank(85).unwrap().bonus;
    assert_eq!((b.surveillance, b.retrieval, b.speed, b.range, b.favor), (48, 58, 33, 49, 39));
    assert_eq!(gd.rank(1).unwrap().exp_to_next, 6180);
}

#[test]
fn wsuc_stats() {
    let (gd, _) = data();
    let info = wsuc85(&gd).info(&gd);
    let s = info.stats;
    assert_eq!((s.surveillance, s.retrieval, s.speed, s.range, s.favor), (118, 173, 183, 64, 134));
    assert!(info.valid);
    assert_eq!(info.repair_materials, 10);
}

#[test]
fn oj_distance_duration_exp_damage() {
    let (gd, _) = data();
    let st = wsuc85(&gd).info(&gd);
    let (start, oj) = resolve_route(&gd, &[15, 10]).unwrap();
    let (_, jo) = resolve_route(&gd, &[10, 15]).unwrap();
    assert_eq!(route_distance(start, &oj), 59);
    assert_eq!(route_distance(start, &jo), 64);
    assert_eq!(route_seconds(start, &oj, 183), 82_292);
    assert_eq!(route_seconds(start, &jo, 183), 83_867);
    assert_eq!(route_seconds(start, &oj, 100), 114_740);
    assert_eq!(route_seconds(start, &jo, 100), 117_622);
    assert_eq!(route_exp(&oj, &st.stats, ExpMode::Guaranteed), 472_449);
    assert_eq!(route_exp(&oj, &st.stats, ExpMode::Average), 566_940);
    let dmg = voyage_damage(&oj, st.part_ranks);
    assert_eq!(dmg, 5026);
    assert_eq!(voyages_until_repair(dmg), Some(6));
    assert_eq!(voyages_until_repair(1), None);
    assert_eq!(route_tanks(&oj), 9);
}

#[test]
fn tier_split_matches_dataset() {
    let (_, loot) = data();
    let p = tier_probabilities(&loot.sectors[&15], SurvBucket::High);
    assert!((p[0] - 0.512).abs() < 0.002 && (p[1] - 0.332).abs() < 0.002 && (p[2] - 0.156).abs() < 0.002, "{p:?}");
    let p28 = tier_probabilities(&loot.sectors[&28], SurvBucket::High);
    assert!((p28[2] - 0.238).abs() < 0.003, "{p28:?}");
}

#[test]
fn salvage_ev_is_vendor_value() {
    let (gd, loot) = data();
    let st = wsuc85(&gd).stats(&gd);
    let vendor = |i: u32| gd.items.get(&i).map(|x| x.vendor_price as f64).unwrap_or(0.0);
    let e = sector_ev(gd.sector(15).unwrap(), &loot, &st, &vendor).unwrap();
    // About 31k gil primary per O visit from salvaged jewelry (memo 7.2: ~31.8k with mean quantities).
    assert!(e.primary > 28_000.0 && e.primary < 34_000.0, "{}", e.primary);
    assert!(e.favor_met);
}

#[test]
fn code_parsing() {
    assert_eq!(parse_code("WSUC"), Some([2, 0, 1, 3]));
    assert_eq!(parse_code("3124"), Some([2, 0, 1, 3]));
    assert_eq!(parse_code("W+S+U+C+"), Some([7, 5, 6, 8]));
    assert_eq!(parse_code("SSUC++"), Some([5, 5, 6, 8]));
    assert_eq!(parse_code("4改2改5改4改"), Some([8, 6, 9, 8]));
    assert_eq!(parse_code("WSU"), None);
}

#[test]
fn set_space_and_fastest_order() {
    let (gd, _) = data();
    let space = SetSpace::new(&gd, 1, &[15, 10], 5).unwrap();
    assert_eq!(space.sets.len(), 3);
    let pair = space.sets.iter().find(|s| s.len == 2).unwrap();
    let o = space.best_order(pair, 64).unwrap();
    assert_eq!(space.order_ids(o), vec![15, 10]);
    // Full Deep-sea Site space: C(30,1..5) sets.
    let all: Vec<u32> = gd.map_sectors(1).map(|s| s.id).collect();
    assert_eq!(SetSpace::new(&gd, 1, &all, 5).unwrap().sets.len(), 174_436);
}

#[test]
fn search_fixed_build_prefers_known_gil_route() {
    let (gd, loot) = data();
    let vendor = |i: u32| gd.items.get(&i).map(|x| x.vendor_price as f64).unwrap_or(0.0);
    let req = SearchRequest {
        rank: 85,
        maps: vec![1],
        build: Some(wsuc85(&gd)),
        objective: Objective::GilPerHour,
        econ: EconParams::default(),
        top: 5,
        max_sectors: 5,
        distinct_routes: true,
        ..Default::default()
    };
    let res = search(&gd, Some(&loot), &req, &vendor);
    assert!(!res.is_empty());
    // With vendor values only, the best one-day WSUC routes are built from O/J/R/Z/M salvage sectors.
    let salvage = [10u32, 13, 15, 18, 26];
    assert!(res[0].sectors.iter().any(|s| salvage.contains(s)), "{:?}", res[0].sectors);
    assert!(res[0].duration_s <= 24 * 3600);
}
