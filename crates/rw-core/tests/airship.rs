//! Airship formula calibration against the SE forum "Airship Guide" thread (2015):
//! Nyalia's route Range table and the Sector 24 trip times.
use rw_core::airship::*;
use rw_core::model::GameData;

fn gd() -> GameData {
    serde_json::from_str(include_str!("../../../data/gamedata.json")).unwrap()
}

/// Forum "SC" numbers to AirshipExplorationPoint rows (row 22 is the Diadem).
fn row(sc: u32) -> u32 {
    if sc <= 22 { sc - 1 } else { sc }
}

fn part(gd: &GameData, item: u32) -> u32 {
    gd.air_parts.iter().find(|p| p.item_id == item).unwrap().row
}

const RANGES: &str = include_str!("airship_ranges.txt");

#[test]
fn range_table_matches_forum() {
    let g = gd();
    let mut total = 0;
    let mut ok = 0;
    for line in RANGES.lines().filter(|l| !l.trim().is_empty()) {
        let n: Vec<u32> = line.split_whitespace().map(|x| x.parse().unwrap()).collect();
        let secs: Vec<_> = n[1..].iter().map(|sc| g.air_sectors.iter().find(|s| s.id == row(*sc)).unwrap()).collect();
        total += 1;
        if route_distance(&secs) == n[0] {
            ok += 1;
        }
    }
    assert_eq!(total, 81);
    assert!(ok >= 80, "{ok}/{total} ranges match");
}

#[test]
fn sector24_trip_times() {
    let g = gd();
    // Monster Hunter: Invincible hull, Viltgance rigging, Odyssey forecastle, Bronco aftcastle.
    let mh = AirBuild { rank: 50, hull: part(&g, 10157), rigging: part(&g, 14004), forecastle: part(&g, 10172), aftcastle: part(&g, 10174) };
    let i = mh.info(&g);
    assert_eq!((i.stats.surveillance, i.stats.retrieval, i.stats.speed, i.stats.range, i.stats.favor), (126, 46, 154, 60, 122));
    let e = eval_route(&g, mh, &[24]).unwrap();
    assert_eq!(e.duration_s / 60, 26 * 60 + 23); // forum: 26h23m
    // Monster Trainer: Bronco hull, Viltgance rigging, Odyssey forecastle, Invincible aftcastle.
    let mt = AirBuild { rank: 50, hull: part(&g, 10156), rigging: part(&g, 14004), forecastle: part(&g, 10172), aftcastle: part(&g, 10175) };
    assert_eq!(mt.info(&g).stats.speed, 150);
    assert_eq!(eval_route(&g, mt, &[24]).unwrap().duration_s / 60, 26 * 60 + 46); // forum: 26h46m
}

#[test]
fn search_runs() {
    let g = gd();
    let r = search(&g, &AirSearch { rank: 50, build: None, unlocked: vec![], window_hours: 24.0, max_hours: 0.0, top: 5, objective: "fastest".into(), must_include: vec![] });
    assert!(!r.is_empty());
    let r = search(&g, &AirSearch { rank: 30, build: None, unlocked: vec![], window_hours: 24.0, max_hours: 0.0, top: 5, objective: "exp_per_hour".into(), must_include: vec![] });
    assert!(r[0].exp > 0);
}

#[test]
fn level_plan_follows_unlock_tree() {
    let mut g = gd();
    rw_data_like_unlocks(&mut g);
    let steps = level_plan(&g, &AirLevelRequest { start_rank: 1, start_exp: 0, target_rank: 50, unlocked: vec![], window_hours: 24.0, prioritize_unlocks: true, swap_threshold: 0.05, max_voyages: 400 });
    assert!(!steps.is_empty());
    assert_eq!(steps.last().unwrap().rank_after, 50, "reaches rank 50");
    // First voyage can only use Sectors 01/02 (rows 0, 1).
    assert!(steps[0].result.sectors.iter().all(|s| *s <= 1));
}

fn rw_data_like_unlocks(g: &mut GameData) {
    // Same tree as rw-data AIR_UNLOCK_TREE (Sector NN numbering).
    let tree = [(3, 1), (4, 2), (5, 2), (6, 5), (7, 5), (8, 7), (9, 8), (10, 7), (11, 6), (12, 10), (13, 11), (14, 11), (15, 13), (16, 12), (17, 16), (18, 17), (19, 15), (20, 19), (21, 20), (22, 20), (23, 19), (24, 21)];
    for (c, p) in tree {
        let id = row(c);
        if let Some(s) = g.air_sectors.iter_mut().find(|s| s.id == id) {
            s.unlocked_from = Some(row(p));
        }
    }
}
