//! Airship voyage formulas.
//!
//! No plugin or datamine documents these. They are community-derived and calibrated here:
//! * Launch point: same workshop coordinates as the submarine start, (483, 927).
//! * Leg distance = floor(2D distance × 0.052); Range check = Σ legs + 13 per sector
//!   (the sheet's SurveyDistance). Fitted to 80 route Range values posted by Nyalia in the
//!   SE forum "Airship Guide" thread (2015): 79 of 80 match exactly.
//! * Travel minutes = leg distance × 1150 / Speed (formula by Lauphin Faux, same thread),
//!   using the floored leg distance; no return leg.
//! * Survey uses the submarine survey formula on SurveyDurationmin (= 12600 × tanks / Speed
//!   minutes in the forum's form, with 6-tank sectors counted as 8 — the sheet already
//!   stores 1440 min for those).
//! * Fixed 12 h per voyage.
//! The model reproduces the forum's 26h23m (Speed 154) and 26h46m (Speed 150) Sector 24
//! trips to the displayed minute; detour times match within about 2 minutes.

use crate::model::{AirPart, AirSector, AirSlot, GameData, Stats};
use serde::{Deserialize, Serialize};

pub const AIR_HOME: (i32, i32) = (483, 927);
pub const AIR_DIST_SCALE: f64 = 0.052;
pub const AIR_TRAVEL_PER_UNIT_MIN: f64 = 1150.0;
pub const FIXED_SECONDS: u64 = 43_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AirBuild {
    pub rank: u32,
    /// AirshipExplorationPart row ids.
    pub hull: u32,
    pub rigging: u32,
    pub forecastle: u32,
    pub aftcastle: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirBuildInfo {
    pub build: AirBuild,
    pub stats: Stats,
    pub components: u32,
    pub capacity: u32,
    pub repair_materials: u32,
    pub valid: bool,
    pub problems: Vec<String>,
}

fn air_part(gd: &GameData, row: u32) -> Option<&AirPart> {
    gd.air_parts.iter().find(|p| p.row == row)
}

impl AirBuild {
    pub fn rows(&self) -> [u32; 4] {
        [self.hull, self.rigging, self.forecastle, self.aftcastle]
    }
    /// Airships have no rank stat bonus in the sheets (AirshipExplorationLevel has only capacity and EXP).
    pub fn info(&self, gd: &GameData) -> AirBuildInfo {
        let mut st = Stats::default();
        let (mut comps, mut rep, mut hi) = (0, 0, 0);
        let mut problems = vec![];
        for (row, slot) in self.rows().iter().zip(AirSlot::ALL) {
            match air_part(gd, *row) {
                Some(p) => {
                    if p.slot != slot {
                        problems.push(format!("row {} is not a {:?} part", p.row, slot));
                    }
                    st = st.add(p.stats);
                    comps += p.components;
                    rep += p.repair_materials;
                    hi = hi.max(p.rank);
                }
                None => problems.push(format!("{slot:?} part missing")),
            }
        }
        let capacity = gd.air_levels.iter().find(|l| l.rank == self.rank).map(|l| l.capacity).unwrap_or(0);
        if comps > capacity {
            problems.push(format!("needs {comps} capacity, rank {} has {capacity}", self.rank));
        }
        if hi > self.rank {
            problems.push(format!("a part needs rank {hi}"));
        }
        AirBuildInfo { build: *self, stats: st, components: comps, capacity, repair_materials: rep, valid: problems.is_empty(), problems }
    }
}

fn pt(s: &AirSector) -> (i32, i32) {
    (s.x, s.y)
}

pub fn leg_distance(a: (i32, i32), b: (i32, i32)) -> u32 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    ((dx * dx + dy * dy).sqrt() * AIR_DIST_SCALE).floor() as u32
}

/// Sectors a voyage can target (excludes the Diadem passenger entry).
pub fn routable(gd: &GameData) -> impl Iterator<Item = &AirSector> {
    gd.air_sectors.iter().filter(|s| !s.passengers)
}

pub fn route_distance(route: &[&AirSector]) -> u32 {
    let mut prev = AIR_HOME;
    let mut d = 0;
    for s in route {
        d += leg_distance(prev, pt(s)) + s.survey_distance;
        prev = pt(s);
    }
    d
}

pub fn travel_seconds(leg: u32, speed: i32) -> u64 {
    let spd = (speed as f64).max(1.0);
    (leg as f64 * AIR_TRAVEL_PER_UNIT_MIN * 60.0 / spd).floor() as u64
}

pub fn survey_seconds(s: &AirSector, speed: i32) -> u64 {
    let spd = (speed as f32).max(1.0);
    let num = (s.survey_min as i64 * 7000) as f32;
    (num / (spd * 100.0) * 60.0).floor() as u64
}

pub fn route_seconds(route: &[&AirSector], speed: i32) -> u64 {
    if route.is_empty() || route.len() > 5 {
        return 0;
    }
    let mut prev = AIR_HOME;
    let mut t = FIXED_SECONDS;
    for s in route {
        t += travel_seconds(leg_distance(prev, pt(s)), speed) + survey_seconds(s, speed);
        prev = pt(s);
    }
    t
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirLeg {
    pub id: u32,
    pub name: String,
    pub distance: u32,
    pub travel_s: u64,
    pub survey_s: u64,
    pub exp: u32,
    pub surveillance_ok: bool,
    pub rank_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirRouteEval {
    pub build: AirBuildInfo,
    pub sectors: Vec<u32>,
    pub legs: Vec<AirLeg>,
    pub distance: u32,
    pub in_range: bool,
    pub duration_s: u64,
    /// Base EXP (performance ratings can add 50-150%, not modelled).
    pub exp: u64,
    pub tanks: u32,
    pub reachable: bool,
}

pub fn eval_route(gd: &GameData, build: AirBuild, ids: &[u32]) -> Option<AirRouteEval> {
    let secs: Vec<&AirSector> = ids.iter().map(|i| routable(gd).find(|s| s.id == *i)).collect::<Option<_>>()?;
    if secs.is_empty() || secs.len() > 5 {
        return None;
    }
    let info = build.info(gd);
    let st = info.stats;
    let mut prev = AIR_HOME;
    let legs: Vec<AirLeg> = secs
        .iter()
        .map(|s| {
            let d = leg_distance(prev, pt(s));
            prev = pt(s);
            AirLeg {
                id: s.id,
                name: s.name.clone(),
                distance: d + s.survey_distance,
                travel_s: travel_seconds(d, st.speed),
                survey_s: survey_seconds(s, st.speed),
                exp: s.exp,
                surveillance_ok: st.surveillance >= s.surveillance_req as i32,
                rank_ok: build.rank >= s.rank_req,
            }
        })
        .collect();
    let distance = route_distance(&secs);
    let reachable = legs.iter().all(|l| l.surveillance_ok && l.rank_ok) && distance as i32 <= st.range;
    Some(AirRouteEval {
        sectors: ids.to_vec(),
        distance,
        in_range: distance as i32 <= st.range,
        duration_s: route_seconds(&secs, st.speed),
        exp: secs.iter().map(|s| s.exp as u64).sum(),
        tanks: secs.iter().map(|s| s.tanks).sum(),
        reachable,
        legs,
        build: info,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirSearch {
    pub rank: u32,
    /// None = search every part combination that fits.
    pub build: Option<AirBuild>,
    /// Unlocked sector ids (empty = all).
    pub unlocked: Vec<u32>,
    /// Window for EXP per hour (0 = raw duration).
    pub window_hours: f64,
    pub max_hours: f64,
    pub top: usize,
    /// "exp_per_hour", "exp_per_voyage" or "fastest".
    pub objective: String,
    /// Sector ids every route must contain.
    #[serde(default)]
    pub must_include: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirResult {
    pub sectors: Vec<u32>,
    pub names: String,
    pub build: AirBuild,
    pub stats: Stats,
    pub duration_s: u64,
    pub distance: u32,
    pub exp: u64,
    pub tanks: u32,
    pub score: f64,
}

pub fn all_builds(gd: &GameData, rank: u32) -> Vec<AirBuild> {
    let cap = gd.air_levels.iter().find(|l| l.rank == rank).map(|l| l.capacity).unwrap_or(0);
    let slot = |s: AirSlot| gd.air_parts.iter().filter(move |p| p.slot == s && p.rank <= rank).collect::<Vec<_>>();
    let (h, r, f, a) = (slot(AirSlot::Hull), slot(AirSlot::Rigging), slot(AirSlot::Forecastle), slot(AirSlot::Aftcastle));
    let mut out = vec![];
    for ph in &h {
        for pr in &r {
            for pf in &f {
                for pa in &a {
                    if ph.components + pr.components + pf.components + pa.components <= cap {
                        out.push(AirBuild { rank, hull: ph.row, rigging: pr.row, forecastle: pf.row, aftcastle: pa.row });
                    }
                }
            }
        }
    }
    out
}

fn perms(v: &[usize]) -> Vec<Vec<usize>> {
    if v.len() <= 1 {
        return vec![v.to_vec()];
    }
    let mut out = vec![];
    for i in 0..v.len() {
        let mut rest = v.to_vec();
        let x = rest.remove(i);
        for mut p in perms(&rest) {
            p.insert(0, x);
            out.push(p);
        }
    }
    out
}

/// Exhaustive airship route search (25 sectors at most, so cheap).
pub fn search(gd: &GameData, req: &AirSearch) -> Vec<AirResult> {
    let builds = match req.build {
        Some(b) => vec![b],
        None => {
            // Keep builds not dominated on Surveillance (gate), Speed and Range.
            let all = all_builds(gd, req.rank);
            let infos: Vec<(AirBuild, Stats)> = all.iter().map(|b| (*b, b.info(gd).stats)).collect();
            let mut keep: Vec<(AirBuild, Stats)> = vec![];
            for (b, s) in &infos {
                let dominated = infos.iter().any(|(_, o)| {
                    o.surveillance >= s.surveillance && o.speed >= s.speed && o.range >= s.range && (o.surveillance, o.speed, o.range) != (s.surveillance, s.speed, s.range)
                });
                if !dominated && !keep.iter().any(|(_, k)| (k.surveillance, k.speed, k.range) == (s.surveillance, s.speed, s.range)) {
                    keep.push((*b, *s));
                }
            }
            keep.into_iter().map(|(b, _)| b).collect()
        }
    };
    let unl: std::collections::HashSet<u32> = req.unlocked.iter().copied().collect();
    // Range distance = Σ floored legs + 13 per sector, and travel time follows the same
    // floored legs, so the shortest order of a set is also (to the second) the fastest.
    // Precompute the shortest order of every 1..=5 set of reachable-by-rank sectors once.
    let pool: Vec<&AirSector> = routable(gd).filter(|s| s.rank_req <= req.rank && (unl.is_empty() || unl.contains(&s.id))).collect();
    let n = pool.len();
    let mut combos = vec![];
    fn rec(n: usize, from: usize, combo: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if !combo.is_empty() {
            out.push(combo.clone());
        }
        if combo.len() == 5 {
            return;
        }
        for i in from..n {
            combo.push(i);
            rec(n, i + 1, combo, out);
            combo.pop();
        }
    }
    rec(n, 0, &mut vec![], &mut combos);
    let mut perm_cache: std::collections::HashMap<usize, Vec<Vec<usize>>> = std::collections::HashMap::new();
    let sets: Vec<(Vec<&AirSector>, u32, u32)> = combos
        .iter()
        .map(|c| {
            let ps = perm_cache.entry(c.len()).or_insert_with(|| perms(&(0..c.len()).collect::<Vec<_>>()));
            let mut best: Option<(u32, Vec<&AirSector>)> = None;
            for p in ps.iter() {
                let route: Vec<&AirSector> = p.iter().map(|i| pool[c[*i]]).collect();
                let d = route_distance(&route);
                if best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true) {
                    best = Some((d, route));
                }
            }
            let (d, route) = best.unwrap();
            let req_surv = route.iter().map(|s| s.surveillance_req).max().unwrap_or(0);
            (route, d, req_surv)
        })
        .collect();
    let mut results = vec![];
    for b in builds {
        let st = b.info(gd).stats;
        for (route, d, req_surv) in &sets {
            if *d as i32 > st.range || st.surveillance < *req_surv as i32 {
                continue;
            }
            if !req.must_include.iter().all(|m| route.iter().any(|s| s.id == *m)) {
                continue;
            }
            let t = route_seconds(route, st.speed);
            let h = t as f64 / 3600.0;
            if req.max_hours > 0.0 && h > req.max_hours {
                continue;
            }
            let exp: u64 = route.iter().map(|s| s.exp as u64).sum();
            let cycle = if req.window_hours > 0.0 { (h / req.window_hours).ceil().max(1.0) * req.window_hours } else { h };
            let score = match req.objective.as_str() {
                "exp_per_voyage" => exp as f64,
                "fastest" => -(t as f64),
                _ => exp as f64 / cycle,
            };
            results.push(AirResult {
                sectors: route.iter().map(|s| s.id).collect(),
                names: route.iter().map(|s| s.short_name.replace("Sea of Clouds ", "")).collect::<Vec<_>>().join("-"),
                build: b,
                stats: st,
                duration_s: t,
                distance: *d,
                exp,
                tanks: route.iter().map(|s| s.tanks).sum(),
                score,
            });
        }
    }
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap().then(a.duration_s.cmp(&b.duration_s)));
    let mut seen = std::collections::HashSet::new();
    results.retain(|r| {
        let mut k = r.sectors.clone();
        k.sort_unstable();
        seen.insert(k)
    });
    results.truncate(req.top.max(1));
    results
}

/// Apply EXP to (rank, exp into rank) using AirshipExplorationLevel.
pub fn rank_up(gd: &GameData, mut rank: u32, mut exp: u64) -> (u32, u64) {
    loop {
        let Some(l) = gd.air_levels.iter().find(|l| l.rank == rank) else { break };
        if l.exp_to_next == 0 || l.exp_to_next > exp {
            break;
        }
        exp -= l.exp_to_next;
        rank += 1;
    }
    (rank, exp)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirLevelRequest {
    pub start_rank: u32,
    pub start_exp: u64,
    pub target_rank: u32,
    /// Discovered sectors (empty = only the starting sectors).
    pub unlocked: Vec<u32>,
    pub window_hours: f64,
    /// Put one sector that leads to undiscovered sectors into every voyage.
    pub prioritize_unlocks: bool,
    /// Keep the current build while it reaches at least (1 - this) of the best score.
    pub swap_threshold: f64,
    pub max_voyages: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirLevelStep {
    pub voyage: u32,
    pub rank_before: u32,
    pub rank_after: u32,
    pub exp_after: u64,
    pub result: AirResult,
    pub build_changed: bool,
    pub newly_unlocked: Vec<u32>,
}

/// Greedy airship leveling plan (EXP per check-in window). Assumes a visit to a parent
/// sector discovers its children; the community reports roughly a 1 in 3 chance per visit.
pub fn level_plan(gd: &GameData, req: &AirLevelRequest) -> Vec<AirLevelStep> {
    let mut rank = req.start_rank.max(1);
    let mut exp = req.start_exp;
    let mut unlocked: std::collections::HashSet<u32> = req.unlocked.iter().copied().collect();
    if unlocked.is_empty() {
        unlocked.extend(routable(gd).filter(|s| s.unlocked_from.is_none()).map(|s| s.id));
    }
    let mut steps = vec![];
    let mut last: Option<AirBuild> = None;
    for v in 1..=req.max_voyages.max(1) {
        if rank >= req.target_rank {
            break;
        }
        let ul: Vec<u32> = unlocked.iter().copied().collect();
        let mut frontier: Vec<&AirSector> = routable(gd)
            .filter(|s| unlocked.contains(&s.id) && s.rank_req <= rank)
            .filter(|s| routable(gd).any(|c| c.unlocked_from == Some(s.id) && !unlocked.contains(&c.id)))
            .collect();
        frontier.sort_by_key(|s| s.id);
        let must: Vec<u32> = if req.prioritize_unlocks { frontier.first().map(|s| vec![s.id]).unwrap_or_default() } else { vec![] };
        let base = AirSearch { rank, build: None, unlocked: ul.clone(), window_hours: req.window_hours, max_hours: 0.0, top: 1, objective: "exp_per_hour".into(), must_include: must.clone() };
        let mut best = search(gd, &base).into_iter().next();
        if best.is_none() && !must.is_empty() {
            best = search(gd, &AirSearch { must_include: vec![], ..base.clone() }).into_iter().next();
        }
        let Some(mut best) = best else { break };
        if let Some(lb) = last {
            let lb = AirBuild { rank, ..lb };
            if lb.rows() != best.build.rows() && lb.info(gd).valid {
                let keep = search(gd, &AirSearch { build: Some(lb), must_include: best.sectors.iter().copied().filter(|x| must.contains(x)).collect(), ..base.clone() }).into_iter().next();
                if let Some(k) = keep {
                    if k.score >= best.score * (1.0 - req.swap_threshold) {
                        best = k;
                    }
                }
            }
        }
        let before = rank;
        let (r, e) = rank_up(gd, rank, exp + best.exp);
        rank = r;
        exp = e;
        let mut newly = vec![];
        for c in routable(gd) {
            if let Some(p) = c.unlocked_from {
                if best.sectors.contains(&p) && unlocked.insert(c.id) {
                    newly.push(c.id);
                }
            }
        }
        let changed = last.map(|b| b.rows() != best.build.rows()).unwrap_or(true);
        last = Some(best.build);
        steps.push(AirLevelStep { voyage: v, rank_before: before, rank_after: rank, exp_after: exp, result: best, build_changed: changed, newly_unlocked: newly });
    }
    steps
}
