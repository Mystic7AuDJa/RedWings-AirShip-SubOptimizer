//! Submarine voyage formulas.
//!
//! Ported from SubmarineTracker (MIT, Infiziert90): SubExplPretty.cs, Data/Voyage.cs,
//! Data/Sectors.cs, Data/Build.cs. The C# code does the time math in f32 in a fixed
//! order; this module keeps that order on purpose so floors land on the same second.

use crate::model::{Breakpoint, GameData, Stats, SubSector};

/// Every voyage carries a fixed 12 hours on top of travel and survey time.
pub const FIXED_VOYAGE_SECONDS: u64 = 43_200;
/// The game allows at most five sectors per voyage.
pub const MAX_SECTORS: usize = 5;

/// Straight-line distance between two sectors in sheet units (f32, like System.Numerics.Vector3).
#[inline]
pub fn raw_distance(a: &SubSector, b: &SubSector) -> f32 {
    let dx = (a.x - b.x) as f32;
    let dy = (a.y - b.y) as f32;
    let dz = (a.z - b.z) as f32;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// "Voyage distance" used only for the range check: floor(raw * 0.035).
/// In C# the 0.035 literal is a double, so the multiply happens in f64.
#[inline]
pub fn leg_distance(a: &SubSector, b: &SubSector) -> u32 {
    ((raw_distance(a, b) as f64) * 0.035).floor() as u32
}

/// Travel seconds for one leg: floor(raw * 3990 / (speed*100) * 60), all f32.
#[inline]
pub fn travel_seconds(a: &SubSector, b: &SubSector, speed: i32) -> u64 {
    let speed = (speed as f32).max(1.0);
    let t: f32 = raw_distance(a, b) * 3990.0 / (speed * 100.0) * 60.0;
    t.floor() as u64
}

/// Survey seconds at the destination: floor(SurveyDurationmin*7000 / (speed*100) * 60).
/// The first multiply is integer math in C#.
#[inline]
pub fn survey_seconds(b: &SubSector, speed: i32) -> u64 {
    let speed = (speed as f32).max(1.0);
    let num = (b.survey_min as i64 * 7000) as f32;
    let t: f32 = num / (speed * 100.0) * 60.0;
    t.floor() as u64
}

/// Resolve a list of sector ids into sector refs, all on the same map. Returns the start sector too.
pub fn resolve_route<'a>(gd: &'a GameData, ids: &[u32]) -> Option<(&'a SubSector, Vec<&'a SubSector>)> {
    if ids.is_empty() || ids.len() > MAX_SECTORS {
        return None;
    }
    let secs: Vec<&SubSector> = ids.iter().map(|i| gd.sector(*i)).collect::<Option<_>>()?;
    let map = secs[0].map;
    if secs.iter().any(|s| s.map != map || s.starting_point) {
        return None;
    }
    let start = gd.map_start(map)?;
    Some((start, secs))
}

/// Total voyage seconds for an ordered route (no return leg), including the fixed 12 h.
pub fn route_seconds(start: &SubSector, route: &[&SubSector], speed: i32) -> u64 {
    if route.is_empty() || route.len() > MAX_SECTORS {
        return 0;
    }
    let mut total = FIXED_VOYAGE_SECONDS;
    let mut prev = start;
    for s in route {
        total += travel_seconds(prev, s, speed) + survey_seconds(s, speed);
        prev = s;
    }
    total
}

/// Route distance compared against the build's Range: legs (floored) plus each SurveyDistance.
pub fn route_distance(start: &SubSector, route: &[&SubSector]) -> u32 {
    let mut total = 0;
    let mut prev = start;
    for s in route {
        total += leg_distance(prev, s) + s.survey_distance;
        prev = s;
    }
    total
}

/// Sum of raw travel distance (proxy for travel time; order-dependent part of duration).
pub fn route_raw_travel(start: &SubSector, route: &[&SubSector]) -> f32 {
    let mut total = 0.0;
    let mut prev = start;
    for s in route {
        total += raw_distance(prev, s);
        prev = s;
    }
    total
}

pub fn route_tanks(route: &[&SubSector]) -> u32 {
    route.iter().map(|s| s.tanks).sum()
}

/// Bonus steps for one sector (SubmarineTracker PredictBonusExp).
/// Returns (guaranteed, average, maximum), each 0..=4.
pub fn bonus_steps(bp: Option<&Breakpoint>, stats: &Stats) -> (u32, u32, u32) {
    let Some(bp) = bp else { return (0, 0, 0) };
    let surv = stats.surveillance;
    let mut guaranteed = 0;
    if bp.optimal <= stats.retrieval {
        guaranteed += 1;
    }
    let mut maximum = guaranteed;
    maximum += (bp.t2 <= surv) as i32;
    maximum += (bp.t3 <= surv) as i32;
    if bp.favor <= stats.favor {
        maximum += 1;
        maximum += (bp.t2 <= surv) as i32;
        maximum += (bp.t3 <= surv) as i32;
    }
    let max = maximum.clamp(0, 4);
    let avg = if max == 0 { 0 } else { (guaranteed + max) / 2 };
    (guaranteed as u32, avg as u32, max as u32)
}

/// EXP for one sector at a bonus step (C# `(uint)(exp * 1.25)` etc.).
pub fn bonus_exp(step: u32, exp: u32) -> u64 {
    let mult = match step {
        1 => 1.25,
        2 => 1.50,
        3 => 1.75,
        4 => 2.00,
        _ => return exp as u64,
    };
    (exp as f64 * mult) as u64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum ExpMode {
    /// Count only the guaranteed bonus (Tracker default).
    #[default]
    Guaranteed,
    /// Count the average of guaranteed and maximum bonus.
    Average,
}

/// EXP for a route. Breakpoints are read per sector (PredictRouteBonus), not route-wide.
pub fn route_exp(route: &[&SubSector], stats: &Stats, mode: ExpMode) -> u64 {
    route
        .iter()
        .map(|s| {
            let (g, a, _) = bonus_steps(s.breakpoint.as_ref(), stats);
            bonus_exp(if mode == ExpMode::Average { a } else { g }, s.exp)
        })
        .sum()
}

/// Route breakpoint used by the build filter: per-field maximum over the route's sectors.
pub fn route_breakpoint(route: &[&SubSector]) -> Option<Breakpoint> {
    if route.is_empty() || route.len() > MAX_SECTORS {
        return None;
    }
    let mut out = Breakpoint::default();
    for s in route {
        let b = s.breakpoint?;
        out.t2 = out.t2.max(b.t2);
        out.t3 = out.t3.max(b.t3);
        out.normal = out.normal.max(b.normal);
        out.optimal = out.optimal.max(b.optimal);
        out.favor = out.favor.max(b.favor);
    }
    Some(out)
}

/// Apply EXP to (rank, exp-into-rank); returns the new pair (SubmarineTracker CalculateRankUp).
pub fn rank_up(gd: &GameData, mut rank: u32, mut exp: u64) -> (u32, u64) {
    let last = gd.last_rank();
    loop {
        let Some(row) = gd.rank(rank) else { break };
        if row.exp_to_next == 0 || row.exp_to_next > exp {
            break;
        }
        exp -= row.exp_to_next;
        rank += 1;
        if rank > last {
            return (last, 0);
        }
    }
    (rank, exp)
}

/// Condition damage per voyage for one part (Data/Build.cs VoyageDamage).
pub fn part_damage(route: &[&SubSector], part_rank: u32) -> i64 {
    route.iter().map(|s| (335 + s.rank_req as i64 - part_rank as i64) * 7).sum()
}

/// Damage per voyage for a build: the worst of the four parts, minimum 1.
pub fn voyage_damage(route: &[&SubSector], part_ranks: [u32; 4]) -> i64 {
    part_ranks.iter().map(|r| part_damage(route, *r)).max().unwrap_or(0).max(1)
}

/// Voyages before a repair is due (30,000 condition per part). None = never (damage floor of 1).
pub fn voyages_until_repair(damage: i64) -> Option<u32> {
    if damage <= 1 {
        return None;
    }
    let mut health: i64 = 30_000;
    let mut n = 0;
    while health > 0 {
        n += 1;
        health -= damage;
    }
    Some(n)
}

pub fn fmt_duration(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    if d > 0 {
        format!("{d}d {h}h {m:02}m")
    } else {
        format!("{h}h {m:02}m")
    }
}
