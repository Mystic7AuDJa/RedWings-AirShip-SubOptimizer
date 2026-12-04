//! Route and build search.
//!
//! SubmarineTracker evaluates each sector set only in its shortest-distance order. Travel
//! time follows the raw (unrounded) distance while the range check uses the rounded leg
//! distance, so the fastest order that still fits the build's Range can differ. For every
//! set we keep the Pareto front of orders on (range distance, raw distance) and, for a
//! given build, pick the fastest order its Range allows. Survey time does not depend on
//! order, so minimum raw distance is minimum travel time (up to per-leg floor rounding,
//! which we then compute exactly for the chosen order).

use crate::build::{all_builds, SubBuild};
use crate::loot::sector_ev;
use crate::model::{GameData, LootData, Stats, SubSector};
use crate::voyage::{self, ExpMode};
use serde::{Deserialize, Serialize};
use std::collections::{BinaryHeap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct OrderOpt {
    /// Local indices into `SetSpace::sectors`.
    pub order: [u8; 5],
    pub len: u8,
    pub dist: u32,
    pub raw: f32,
}

#[derive(Debug, Clone)]
pub struct RouteSet {
    pub members: [u8; 5],
    pub len: u8,
    /// Bit i set = local sector i is in the set.
    pub mask: u64,
    /// Pareto front sorted by dist ascending (raw descending).
    pub orders: Vec<OrderOpt>,
}

/// Precomputed candidate sets for one map and one pool of eligible sectors.
pub struct SetSpace<'a> {
    pub map: u32,
    pub start: &'a SubSector,
    pub sectors: Vec<&'a SubSector>,
    pub sets: Vec<RouteSet>,
    /// raw distance from start to each sector, and between sectors.
    pub raw_start: Vec<f32>,
    pub raw: Vec<Vec<f32>>,
}

fn permutations(items: &[u8]) -> Vec<Vec<u8>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let x = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, x);
            out.push(p);
        }
    }
    out
}

impl<'a> SetSpace<'a> {
    /// Build all 1..=5 sector sets over `eligible` (sector ids, all on `map`).
    pub fn new(gd: &'a GameData, map: u32, eligible: &[u32], max_len: usize) -> Option<SetSpace<'a>> {
        let start = gd.map_start(map)?;
        let sectors: Vec<&SubSector> = eligible
            .iter()
            .filter_map(|id| gd.sector(*id))
            .filter(|s| s.map == map && !s.starting_point)
            .collect();
        let n = sectors.len();
        let raw_start: Vec<f32> = sectors.iter().map(|s| voyage::raw_distance(start, s)).collect();
        let gd_start: Vec<u32> = sectors.iter().map(|s| voyage::leg_distance(start, s)).collect();
        let raw: Vec<Vec<f32>> = sectors.iter().map(|a| sectors.iter().map(|b| voyage::raw_distance(a, b)).collect()).collect();
        let gdm: Vec<Vec<u32>> = sectors.iter().map(|a| sectors.iter().map(|b| voyage::leg_distance(a, b)).collect()).collect();
        let sd: Vec<u32> = sectors.iter().map(|s| s.survey_distance).collect();

        let max_len = max_len.clamp(1, voyage::MAX_SECTORS).min(n.max(1));
        let mut perm_cache: HashMap<usize, Vec<Vec<u8>>> = HashMap::new();
        for k in 1..=max_len {
            perm_cache.insert(k, permutations(&(0..k as u8).collect::<Vec<_>>()));
        }
        let mut sets = vec![];
        let mut combo: Vec<u8> = vec![];
        fn rec(
            n: usize,
            from: usize,
            max_len: usize,
            combo: &mut Vec<u8>,
            out: &mut Vec<Vec<u8>>,
        ) {
            if !combo.is_empty() {
                out.push(combo.clone());
            }
            if combo.len() == max_len {
                return;
            }
            for i in from..n {
                combo.push(i as u8);
                rec(n, i + 1, max_len, combo, out);
                combo.pop();
            }
        }
        let mut combos = vec![];
        rec(n, 0, max_len, &mut combo, &mut combos);
        for c in combos {
            let k = c.len();
            let mut front: Vec<OrderOpt> = vec![];
            for p in &perm_cache[&k] {
                let ord: Vec<u8> = p.iter().map(|i| c[*i as usize]).collect();
                let f = ord[0] as usize;
                let mut dist = gd_start[f] + sd[f];
                let mut rawd = raw_start[f];
                for w in ord.windows(2) {
                    let (a, b) = (w[0] as usize, w[1] as usize);
                    dist += gdm[a][b] + sd[b];
                    rawd += raw[a][b];
                }
                // Pareto insert on (dist, raw).
                if front.iter().any(|o| o.dist <= dist && o.raw <= rawd) {
                    continue;
                }
                front.retain(|o| !(dist <= o.dist && rawd <= o.raw));
                let mut order = [0u8; 5];
                order[..k].copy_from_slice(&ord);
                front.push(OrderOpt { order, len: k as u8, dist, raw: rawd });
            }
            front.sort_by(|a, b| a.dist.cmp(&b.dist).then(b.raw.partial_cmp(&a.raw).unwrap()));
            let mut members = [0u8; 5];
            members[..k].copy_from_slice(&c);
            let mask = c.iter().fold(0u64, |m, i| m | (1u64 << *i));
            sets.push(RouteSet { members, len: k as u8, mask, orders: front });
        }
        Some(SetSpace { map, start, sectors, sets, raw_start, raw })
    }

    /// Fastest order of `set` within `range`.
    pub fn best_order<'s>(&self, set: &'s RouteSet, range: i32) -> Option<&'s OrderOpt> {
        set.orders.iter().rfind(|o| o.dist as i32 <= range)
    }

    pub fn order_ids(&self, o: &OrderOpt) -> Vec<u32> {
        o.order[..o.len as usize].iter().map(|i| self.sectors[*i as usize].id).collect()
    }

    pub fn order_refs(&self, o: &OrderOpt) -> Vec<&'a SubSector> {
        o.order[..o.len as usize].iter().map(|i| self.sectors[*i as usize]).collect()
    }

    /// Exact duration (same math as voyage::route_seconds) using cached raw distances.
    pub fn duration(&self, o: &OrderOpt, speed: i32, survey_s: &[u64]) -> u64 {
        let spd = (speed as f32).max(1.0);
        let tr = |d: f32| -> u64 { (d * 3990.0 / (spd * 100.0) * 60.0).floor() as u64 };
        let ord = &o.order[..o.len as usize];
        let mut t = voyage::FIXED_VOYAGE_SECONDS + tr(self.raw_start[ord[0] as usize]) + survey_s[ord[0] as usize];
        for w in ord.windows(2) {
            t += tr(self.raw[w[0] as usize][w[1] as usize]) + survey_s[w[1] as usize];
        }
        t
    }
}

/// Set spaces per map over all of the map's sectors; requests filter them with a mask.
#[derive(Default)]
pub struct SpaceCache<'a> {
    spaces: HashMap<(u32, usize), SetSpace<'a>>,
}

impl<'a> SpaceCache<'a> {
    pub fn new() -> Self {
        SpaceCache { spaces: HashMap::new() }
    }
    pub fn get(&mut self, gd: &'a GameData, map: u32, max_len: usize) -> Option<&SetSpace<'a>> {
        if !self.spaces.contains_key(&(map, max_len)) {
            let all: Vec<u32> = gd.map_sectors(map).map(|s| s.id).collect();
            let sp = SetSpace::new(gd, map, &all, max_len)?;
            self.spaces.insert((map, max_len), sp);
        }
        self.spaces.get(&(map, max_len))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Objective {
    /// Net gil per hour of wall-clock time, rounded up to the check-in window.
    #[default]
    GilPerHour,
    /// Net gil per voyage.
    GilPerVoyage,
    /// EXP per hour (rounded up to the check-in window).
    ExpPerHour,
    /// EXP per voyage.
    ExpPerVoyage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconParams {
    /// Gil value of one Ceruleum Tank (market, craft or FC-credit opportunity cost).
    pub tank_value: f64,
    /// Gil value of one Magitek Repair Materials.
    pub kit_value: f64,
    /// Weight of the favor second reward in EV (0 = ignore, 1 = full estimate).
    pub second_reward_factor: f64,
    /// Check-in window in hours (0 = use raw duration).
    pub window_hours: f64,
    /// Maximum voyage length in hours (0 = no limit).
    pub max_hours: f64,
    pub exp_mode: ExpMode,
}

impl Default for EconParams {
    fn default() -> Self {
        EconParams { tank_value: 0.0, kit_value: 1700.0, second_reward_factor: 1.0, window_hours: 24.0, max_hours: 0.0, exp_mode: ExpMode::Guaranteed }
    }
}

impl EconParams {
    pub fn cycle_hours(&self, duration_s: u64) -> f64 {
        let h = duration_s as f64 / 3600.0;
        if self.window_hours > 0.0 {
            (h / self.window_hours).ceil().max(1.0) * self.window_hours
        } else {
            h
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteResult {
    pub map: u32,
    pub sectors: Vec<u32>,
    pub letters: String,
    pub build: SubBuild,
    pub build_code: String,
    pub stats: Stats,
    pub duration_s: u64,
    pub cycle_h: f64,
    pub distance: u32,
    pub exp: u64,
    pub ev_primary: f64,
    pub ev_second: f64,
    pub fuel_tanks: u32,
    pub fuel_cost: f64,
    pub repair_cost_per_voyage: f64,
    pub voyages_per_repair: Option<u32>,
    pub net_gil: f64,
    pub score: f64,
    /// Smallest dataset sample behind any sector of this route.
    pub min_records: u64,
}

struct Scored(f64, usize);
impl PartialEq for Scored {
    fn eq(&self, o: &Self) -> bool {
        self.0 == o.0
    }
}
impl Eq for Scored {}
impl PartialOrd for Scored {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Scored {
    // Reverse so BinaryHeap is a min-heap on score (keeps the top K).
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.partial_cmp(&self.0).unwrap_or(std::cmp::Ordering::Equal)
    }
}

/// Per-build cache of per-sector numbers inside a SetSpace.
struct BuildCtx {
    build: SubBuild,
    stats: Stats,
    survey_s: Vec<u64>,
    exp: Vec<u64>,
    ev_p: Vec<f64>,
    ev_s: Vec<f64>,
    records: Vec<u64>,
    dmg_terms: Vec<i64>,
    min_part_rank: u32,
    repair_mats: u32,
}

fn build_ctx(gd: &GameData, loot: Option<&LootData>, space: &SetSpace, build: SubBuild, p: &EconParams, value: &dyn Fn(u32) -> f64) -> BuildCtx {
    let info = build.info(gd);
    let st = info.stats;
    let mut ev_p = vec![];
    let mut ev_s = vec![];
    let mut records = vec![];
    for s in &space.sectors {
        match loot.and_then(|l| sector_ev(s, l, &st, value)) {
            Some(e) => {
                ev_p.push(e.primary);
                ev_s.push(e.second);
                records.push(e.records);
            }
            None => {
                ev_p.push(0.0);
                ev_s.push(0.0);
                records.push(0);
            }
        }
    }
    BuildCtx {
        build,
        stats: st,
        survey_s: space.sectors.iter().map(|s| voyage::survey_seconds(s, st.speed)).collect(),
        exp: space
            .sectors
            .iter()
            .map(|s| {
                let (g, a, _) = voyage::bonus_steps(s.breakpoint.as_ref(), &st);
                voyage::bonus_exp(if p.exp_mode == ExpMode::Average { a } else { g }, s.exp)
            })
            .collect(),
        ev_p,
        ev_s,
        records,
        dmg_terms: space.sectors.iter().map(|s| 335 + s.rank_req as i64).collect(),
        min_part_rank: *info.part_ranks.iter().min().unwrap_or(&0),
        repair_mats: info.repair_materials,
    }
}

fn eval_set(gd: &GameData, space: &SetSpace, set: &RouteSet, c: &BuildCtx, p: &EconParams, obj: Objective) -> Option<(f64, RouteResult)> {
    let o = space.best_order(set, c.stats.range)?;
    let dur = space.duration(o, c.stats.speed, &c.survey_s);
    if p.max_hours > 0.0 && dur as f64 / 3600.0 > p.max_hours {
        return None;
    }
    let m = &set.members[..set.len as usize];
    let exp: u64 = m.iter().map(|i| c.exp[*i as usize]).sum();
    let evp: f64 = m.iter().map(|i| c.ev_p[*i as usize]).sum();
    let evs: f64 = m.iter().map(|i| c.ev_s[*i as usize]).sum();
    let tanks: u32 = m.iter().map(|i| space.sectors[*i as usize].tanks).sum();
    // Worst part = lowest rank part.
    let dmg = (m.iter().map(|i| c.dmg_terms[*i as usize]).sum::<i64>() - (m.len() as i64) * c.min_part_rank as i64) * 7;
    let vpr = voyage::voyages_until_repair(dmg.max(1));
    let repair_cost = match vpr {
        Some(n) if n > 0 => c.repair_mats as f64 * p.kit_value / n as f64,
        _ => 0.0,
    };
    let fuel_cost = tanks as f64 * p.tank_value;
    let gross = evp + evs * p.second_reward_factor;
    let net = gross - fuel_cost - repair_cost;
    let cycle = p.cycle_hours(dur);
    let score = match obj {
        Objective::GilPerHour => net / cycle,
        Objective::GilPerVoyage => net,
        Objective::ExpPerHour => exp as f64 / cycle,
        Objective::ExpPerVoyage => exp as f64,
    };
    let ids = space.order_ids(o);
    let letters = ids.iter().filter_map(|i| gd.sector(*i)).map(|s| s.letter.clone()).collect::<Vec<_>>().join("");
    Some((
        score,
        RouteResult {
            map: space.map,
            sectors: ids,
            letters,
            build: c.build,
            build_code: c.build.code(gd),
            stats: c.stats,
            duration_s: dur,
            cycle_h: cycle,
            distance: o.dist,
            exp,
            ev_primary: evp,
            ev_second: evs,
            fuel_tanks: tanks,
            fuel_cost,
            repair_cost_per_voyage: repair_cost,
            voyages_per_repair: vpr,
            net_gil: net,
            score,
            min_records: m.iter().map(|i| c.records[*i as usize]).min().unwrap_or(0),
        },
    ))
}

/// Remove builds that another build beats on every stat with no more repair cost and
/// no lower worst-part rank (lower part rank = more damage).
pub fn pareto_builds(gd: &GameData, builds: Vec<SubBuild>) -> Vec<SubBuild> {
    let infos: Vec<_> = builds.iter().map(|b| b.info(gd)).collect();
    let mut seen: HashSet<(Stats, u32, u32)> = HashSet::new();
    let mut uniq: Vec<usize> = vec![];
    for (i, inf) in infos.iter().enumerate() {
        let key = (inf.stats, inf.repair_materials, *inf.part_ranks.iter().min().unwrap());
        if seen.insert(key) {
            uniq.push(i);
        }
    }
    let mut keep = vec![];
    'outer: for &i in &uniq {
        let a = &infos[i];
        let amin = *a.part_ranks.iter().min().unwrap();
        for &j in &uniq {
            if i == j {
                continue;
            }
            let b = &infos[j];
            let bmin = *b.part_ranks.iter().min().unwrap();
            if b.stats.dominates(&a.stats) && b.repair_materials <= a.repair_materials && bmin >= amin && (b.stats != a.stats || b.repair_materials < a.repair_materials || bmin > amin) {
                continue 'outer;
            }
        }
        keep.push(builds[i]);
    }
    keep
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchRequest {
    pub rank: u32,
    /// Restrict to these maps (empty = every map with an eligible sector).
    pub maps: Vec<u32>,
    /// Unlocked sector ids (empty = treat every sector as unlocked).
    pub unlocked: Vec<u32>,
    /// Fixed build; None = search builds.
    pub build: Option<SubBuild>,
    pub allow_modified: bool,
    /// Limit build search to these owned part item ids (empty = any part).
    pub owned_items: Vec<u32>,
    /// Sectors that must be in the route.
    pub must_include: Vec<u32>,
    pub max_sectors: usize,
    pub objective: Objective,
    pub econ: EconParams,
    pub top: usize,
    /// Keep only the best build per sector set.
    #[serde(default)]
    pub distinct_routes: bool,
}

pub fn eligible_sectors(gd: &GameData, rank: u32, unlocked: &[u32], map: u32) -> Vec<u32> {
    let set: HashSet<u32> = unlocked.iter().copied().collect();
    gd.map_sectors(map).filter(|s| s.rank_req <= rank && (set.is_empty() || set.contains(&s.id))).map(|s| s.id).collect()
}

/// Search routes (and builds, if none fixed). Returns the top results by score.
pub fn search(gd: &GameData, loot: Option<&LootData>, req: &SearchRequest, value: &dyn Fn(u32) -> f64) -> Vec<RouteResult> {
    let mut cache = SpaceCache::new();
    search_cached(gd, loot, req, value, &mut cache)
}

/// Build candidates for a request (Pareto-pruned; EXP objectives ignore repair cost).
pub fn candidate_builds(gd: &GameData, req: &SearchRequest) -> Vec<SubBuild> {
    let owned: HashSet<u32> = req.owned_items.iter().copied().collect();
    match req.build {
        Some(b) => vec![b],
        None => {
            let f = |item: u32| owned.contains(&item);
            let list = all_builds(gd, req.rank, req.allow_modified, if owned.is_empty() { None } else { Some(&f) });
            if matches!(req.objective, Objective::ExpPerHour | Objective::ExpPerVoyage) {
                pareto_stats(gd, list)
            } else {
                pareto_builds(gd, list)
            }
        }
    }
}

/// Keep builds not beaten on every stat by another build.
pub fn pareto_stats(gd: &GameData, builds: Vec<SubBuild>) -> Vec<SubBuild> {
    let mut seen: HashMap<Stats, SubBuild> = HashMap::new();
    for b in builds {
        seen.entry(b.stats(gd)).or_insert(b);
    }
    let all: Vec<(Stats, SubBuild)> = seen.into_iter().collect();
    all.iter().filter(|(a, _)| !all.iter().any(|(b, _)| b != a && b.dominates(a))).map(|(_, b)| *b).collect()
}

pub fn search_cached<'a>(gd: &'a GameData, loot: Option<&LootData>, req: &SearchRequest, value: &dyn Fn(u32) -> f64, cache: &mut SpaceCache<'a>) -> Vec<RouteResult> {
    let maps: Vec<u32> = if req.maps.is_empty() { gd.sub_maps.iter().map(|m| m.id).collect() } else { req.maps.clone() };
    let builds = candidate_builds(gd, req);
    let want = req.top.max(1);
    let top = if req.distinct_routes { want * 40 } else { want };
    let mut heap: BinaryHeap<Scored> = BinaryHeap::new();
    let mut results: Vec<RouteResult> = vec![];
    let must: HashSet<u32> = req.must_include.iter().copied().collect();
    for map in maps {
        let elig = eligible_sectors(gd, req.rank, &req.unlocked, map);
        if elig.is_empty() || !must.iter().all(|m| elig.contains(m) || gd.sector(*m).map(|s| s.map != map).unwrap_or(true)) {
            continue;
        }
        if must.iter().any(|m| gd.sector(*m).map(|s| s.map != map).unwrap_or(false)) {
            continue;
        }
        let Some(space) = cache.get(gd, map, if req.max_sectors == 0 { 5 } else { req.max_sectors }) else { continue };
        let elig_set: HashSet<u32> = elig.iter().copied().collect();
        let elig_mask: u64 = space.sectors.iter().enumerate().filter(|(_, s)| elig_set.contains(&s.id)).fold(0u64, |m, (i, _)| m | (1u64 << i));
        let must_local: Vec<u8> = space.sectors.iter().enumerate().filter(|(_, s)| must.contains(&s.id)).map(|(i, _)| i as u8).collect();
        let ctxs: Vec<BuildCtx> = builds.iter().map(|b| build_ctx(gd, loot, space, *b, &req.econ, value)).collect();
        if ctxs.is_empty() {
            continue;
        }
        // Branch and bound: an optimistic score per set from the best value any build reaches
        // on each sector, the fastest speed and the longest range. Sets are visited best-bound
        // first and the scan stops once no remaining set can beat the current top K.
        let n = space.sectors.len();
        let f = req.econ.second_reward_factor;
        let ub_val: Vec<f64> = (0..n).map(|i| ctxs.iter().map(|c| c.ev_p[i] + c.ev_s[i] * f).fold(f64::MIN, f64::max)).collect();
        let ub_exp: Vec<u64> = (0..n).map(|i| ctxs.iter().map(|c| c.exp[i]).max().unwrap_or(0)).collect();
        let fastest = ctxs.iter().max_by_key(|c| c.stats.speed).unwrap();
        let max_range = ctxs.iter().map(|c| c.stats.range).max().unwrap_or(0);
        let gil = matches!(req.objective, Objective::GilPerHour | Objective::GilPerVoyage);
        let per_hour = matches!(req.objective, Objective::GilPerHour | Objective::ExpPerHour);
        let mut order: Vec<(f64, usize)> = space
            .sets
            .iter()
            .enumerate()
            .filter_map(|(si, set)| {
                if set.mask & !elig_mask != 0 {
                    return None;
                }
                let m = &set.members[..set.len as usize];
                if !must_local.iter().all(|x| m.contains(x)) {
                    return None;
                }
                let o = space.best_order(set, max_range)?;
                let dur = space.duration(o, fastest.stats.speed, &fastest.survey_s);
                if req.econ.max_hours > 0.0 && dur as f64 / 3600.0 > req.econ.max_hours {
                    return None;
                }
                let top_val = if gil {
                    m.iter().map(|i| ub_val[*i as usize]).sum::<f64>() - m.iter().map(|i| space.sectors[*i as usize].tanks).sum::<u32>() as f64 * req.econ.tank_value
                } else {
                    m.iter().map(|i| ub_exp[*i as usize]).sum::<u64>() as f64
                };
                let bound = if per_hour { top_val / req.econ.cycle_hours(dur) } else { top_val };
                Some((bound, si))
            })
            .collect();
        order.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (bound, si) in order {
            if heap.len() >= top && bound <= heap.peek().map(|s| s.0).unwrap_or(f64::MIN) {
                break;
            }
            let set = &space.sets[si];
            for ctx in &ctxs {
                if let Some((score, r)) = eval_set(gd, space, set, ctx, &req.econ, req.objective) {
                    if heap.len() < top {
                        results.push(r);
                        heap.push(Scored(score, results.len() - 1));
                    } else if score > heap.peek().map(|s| s.0).unwrap_or(f64::MIN) {
                        let Scored(_, idx) = heap.pop().unwrap();
                        results[idx] = r;
                        heap.push(Scored(score, idx));
                    }
                }
            }
        }
    }
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    if req.distinct_routes {
        let mut seen = HashSet::new();
        results.retain(|r| {
            let mut k = r.sectors.clone();
            k.sort_unstable();
            seen.insert(k)
        });
    }
    results.truncate(want);
    results
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelStep {
    pub voyage: u32,
    pub rank_before: u32,
    pub rank_after: u32,
    pub exp_after: u64,
    pub result: RouteResult,
    pub build_changed: bool,
    pub newly_unlocked: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelRequest {
    pub start_rank: u32,
    pub start_exp: u64,
    pub target_rank: u32,
    pub unlocked: Vec<u32>,
    pub allow_modified: bool,
    pub owned_items: Vec<u32>,
    /// Assume surveying a parent sector unlocks its children (unverified in game data).
    pub assume_unlocks: bool,
    /// Put one sector that opens new sectors (main line first) into every voyage.
    #[serde(default = "yes")]
    pub prioritize_unlocks: bool,
    /// Keep the current build while it reaches at least (1 - this) of the best score (0.05 = 5%).
    #[serde(default = "swap_default")]
    pub swap_threshold: f64,
    pub econ: EconParams,
    pub max_voyages: u32,
}

fn yes() -> bool {
    true
}

fn swap_default() -> f64 {
    0.05
}

/// Greedy leveling plan: each voyage takes the best EXP-per-cycle route/build available.
pub fn level_plan(gd: &GameData, req: &LevelRequest) -> Vec<LevelStep> {
    let mut rank = req.start_rank.max(1);
    let mut exp = req.start_exp;
    let mut unlocked: HashSet<u32> = req.unlocked.iter().copied().collect();
    if unlocked.is_empty() {
        unlocked.extend(gd.sub_sectors.iter().filter(|s| !s.starting_point && s.unlocked_from.is_none() && s.map != 0).map(|s| s.id));
    }
    let mut steps = vec![];
    let mut cache: HashMap<(u32, u64), RouteResult> = HashMap::new();
    let mut last_build: Option<SubBuild> = None;
    let none = |_: u32| 0.0;
    let mut spaces = SpaceCache::new();
    for v in 1..=req.max_voyages.max(1) {
        if rank >= req.target_rank {
            break;
        }
        let mut ul: Vec<u32> = unlocked.iter().copied().collect();
        ul.sort_unstable();
        // Frontier: unlocked sectors we can reach that still have locked children.
        let mut frontier: Vec<&SubSector> = gd
            .sub_sectors
            .iter()
            .filter(|s| unlocked.contains(&s.id) && s.rank_req <= rank)
            .filter(|s| gd.sub_sectors.iter().any(|c| c.unlocked_from == Some(s.id) && !unlocked.contains(&c.id)))
            .collect();
        frontier.sort_by_key(|s| (!(s.unlocks_map || s.unlocks_slot), !s.main_line, s.id));
        let must: Vec<u32> = if req.prioritize_unlocks && req.assume_unlocks { frontier.first().map(|s| vec![s.id]).unwrap_or_default() } else { vec![] };
        let key = (rank, ul.iter().chain(must.iter()).fold(19u64, |h, x| h.wrapping_mul(31).wrapping_add(*x as u64)));
        let best = match cache.get(&key) {
            Some(r) => Some(r.clone()),
            None => {
                let sr = SearchRequest {
                    rank,
                    maps: vec![],
                    unlocked: ul.clone(),
                    build: None,
                    allow_modified: req.allow_modified,
                    owned_items: req.owned_items.clone(),
                    must_include: must.clone(),
                    max_sectors: 5,
                    objective: Objective::ExpPerHour,
                    econ: req.econ.clone(),
                    top: 1,
                    distinct_routes: false,
                };
                let mut r = search_cached(gd, None, &sr, &none, &mut spaces).into_iter().next();
                if r.is_none() && !sr.must_include.is_empty() {
                    let sr2 = SearchRequest { must_include: vec![], ..sr.clone() };
                    r = search_cached(gd, None, &sr2, &none, &mut spaces).into_iter().next();
                }
                if let Some(r) = &r {
                    cache.insert(key, r.clone());
                }
                r
            }
        };
        let Some(mut best) = best else { break };
        if let Some(lb) = last_build {
            let lb = SubBuild { rank, ..lb };
            if lb.rows() != best.build.rows() && lb.info(gd).valid {
                let sr = SearchRequest {
                    rank,
                    maps: vec![],
                    unlocked: ul.clone(),
                    build: Some(lb),
                    allow_modified: true,
                    owned_items: vec![],
                    must_include: must.clone(),
                    max_sectors: 5,
                    objective: Objective::ExpPerHour,
                    econ: req.econ.clone(),
                    top: 1,
                    distinct_routes: false,
                };
                if let Some(keep) = search_cached(gd, None, &sr, &none, &mut spaces).into_iter().next() {
                    if keep.score >= best.score * (1.0 - req.swap_threshold) {
                        best = keep;
                    }
                }
            }
        }
        let before = rank;
        let (nr, ne) = voyage::rank_up(gd, rank, exp + best.exp);
        rank = nr;
        exp = ne;
        let mut newly = vec![];
        if req.assume_unlocks {
            for s in &gd.sub_sectors {
                if let Some(p) = s.unlocked_from {
                    if best.sectors.contains(&p) && unlocked.insert(s.id) {
                        newly.push(s.id);
                    }
                }
            }
        }
        let changed = last_build.map(|b| b.rows() != best.build.rows()).unwrap_or(true);
        last_build = Some(best.build);
        steps.push(LevelStep { voyage: v, rank_before: before, rank_after: rank, exp_after: exp, result: best, build_changed: changed, newly_unlocked: newly });
    }
    steps
}
