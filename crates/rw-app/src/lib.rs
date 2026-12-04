//! Red Wings application layer: state, settings and every command the UI can call.
//! The Tauri app and the `redwings serve` dev server both route through `dispatch`.

use anyhow::{anyhow, Context};
use rw_core::loot::{all_loot_items, sector_ev, SectorEv};
use rw_core::model::{CERULEUM_TANK, MAGITEK_REPAIR_MATERIALS};
use rw_core::optimize::{level_plan, search, LevelRequest, LevelStep, RouteResult, SearchRequest};
use rw_core::voyage::{self, ExpMode};
use rw_core::{GameData, LootData, SubBuild};
use rw_prices::{price_value, AscianMapping, AscianSource, Price, PriceCache, PriceSource, SchemaReport, UniversalisSource, Valuation};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub const SNAP_GD: &str = include_str!("../../../data/gamedata.json");
pub const SNAP_LOOT: &str = include_str!("../../../data/loot.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "universalis", "ascian" or "none" (vendor prices only).
    pub price_source: String,
    pub ascian_path: String,
    pub ascian_mapping: Option<AscianMapping>,
    pub world: String,
    pub world_id: u32,
    pub valuation: Valuation,
    /// None = use the market price of Magitek Repair Materials when known.
    pub kit_value: Option<f64>,
    /// Ceruleum tanks are not on the marketboard; set your own value (FC credits, craft cost).
    pub tank_value: f64,
    pub second_reward_factor: f64,
    pub window_hours: f64,
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            price_source: "universalis".into(),
            ascian_path: String::new(),
            ascian_mapping: None,
            world: "Cactuar".into(),
            world_id: 79,
            valuation: Valuation::default(),
            kit_value: None,
            tank_value: 0.0,
            second_reward_factor: 1.0,
            window_hours: 24.0,
            theme: "enterprise".into(),
        }
    }
}

pub struct AppState {
    pub gd: GameData,
    pub loot: LootData,
    pub prices: HashMap<u32, Price>,
    pub price_source_name: String,
    pub settings: Settings,
    pub dir: PathBuf,
}

pub type Shared = Mutex<AppState>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

impl AppState {
    fn value_fn(&self) -> impl Fn(u32) -> f64 + '_ {
        let t = rw_prices::now();
        move |item: u32| {
            let vendor = self.gd.items.get(&item).map(|x| x.vendor_price).unwrap_or(0);
            price_value(vendor, self.prices.get(&item), &self.settings.valuation, t)
        }
    }

    fn kit_value(&self) -> f64 {
        if let Some(v) = self.settings.kit_value {
            return v;
        }
        self.prices.get(&MAGITEK_REPAIR_MATERIALS).and_then(|p| p.min_listing.or(p.recent_sale)).unwrap_or(1700.0)
    }

    fn save_settings(&self) -> anyhow::Result<()> {
        std::fs::write(self.dir.join("settings.json"), serde_json::to_vec_pretty(&self.settings)?)?;
        Ok(())
    }
}

#[derive(Serialize)]
struct Overview {
    version_name: String,
    version_key: String,
    data_fetched_at: i64,
    loot_records: u64,
    loot_fetched_at: i64,
    loot_sha: String,
    sources: Vec<String>,
    price_source: String,
    priced_items: usize,
    newest_price: i64,
    settings: Settings,
    data_dir: String,
    kit_value: f64,
}

fn overview(st: &Shared) -> Overview {
    let s = st.lock().unwrap();
    Overview {
        version_name: s.gd.version_name.clone(),
        version_key: s.gd.version_key.clone(),
        data_fetched_at: s.gd.fetched_at,
        loot_records: s.loot.total_records,
        loot_fetched_at: s.loot.fetched_at,
        loot_sha: s.loot.sha256.chars().take(12).collect(),
        sources: s.gd.sources.clone(),
        price_source: s.price_source_name.clone(),
        priced_items: s.prices.values().filter(|p| p.marketable).count(),
        newest_price: s.prices.values().map(|p| p.updated_at).max().unwrap_or(0),
        settings: s.settings.clone(),
        data_dir: s.dir.display().to_string(),
        kit_value: s.kit_value(),
    }
}

fn game_data(st: &Shared) -> GameData {
    st.lock().unwrap().gd.clone()
}

fn set_settings(st: &Shared, settings: Settings) -> Result<(), String> {
    let mut s = st.lock().unwrap();
    s.settings = settings;
    s.save_settings().map_err(err)
}

fn load_json(st: &Shared, name: String) -> Option<serde_json::Value> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let s = st.lock().unwrap();
    std::fs::read(s.dir.join(format!("{name}.json"))).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn save_json(st: &Shared, name: String, value: serde_json::Value) -> Result<(), String> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("bad name".into());
    }
    let s = st.lock().unwrap();
    std::fs::write(s.dir.join(format!("{name}.json")), serde_json::to_vec_pretty(&value).map_err(err)?).map_err(err)
}

#[derive(Serialize)]
struct SectorDetail {
    id: u32,
    letter: String,
    name: String,
    leg_distance: u32,
    travel_s: u64,
    survey_s: u64,
    exp: u64,
    ev: Option<SectorEv>,
}

#[derive(Serialize)]
struct RouteEval {
    build: rw_core::build::BuildInfo,
    valid_route: bool,
    distance: u32,
    in_range: bool,
    duration_s: u64,
    exp_guaranteed: u64,
    exp_average: u64,
    tanks: u32,
    damage: i64,
    voyages_per_repair: Option<u32>,
    sectors: Vec<SectorDetail>,
    ev_primary: f64,
    ev_second: f64,
    fuel_cost: f64,
    repair_cost: f64,
    net: f64,
    cycle_h: f64,
    rank_after: (u32, u64),
}

fn eval_route(st: &Shared, build: SubBuild, sectors: Vec<u32>, exp: Option<u64>) -> Result<RouteEval, String> {
    let s = st.lock().unwrap();
    let gd = &s.gd;
    let info = build.info(gd);
    let stats = info.stats;
    let vf = s.value_fn();
    let (start, secs) = voyage::resolve_route(gd, &sectors).ok_or_else(|| "pick 1-5 sectors on one map".to_string())?;
    let mut prev = start;
    let mut details = vec![];
    let (mut evp, mut evs) = (0.0, 0.0);
    for sec in &secs {
        let ev = sector_ev(sec, &s.loot, &stats, &vf);
        if let Some(e) = &ev {
            evp += e.primary;
            evs += e.second;
        }
        let (g, _, _) = voyage::bonus_steps(sec.breakpoint.as_ref(), &stats);
        details.push(SectorDetail {
            id: sec.id,
            letter: sec.letter.clone(),
            name: sec.name.clone(),
            leg_distance: voyage::leg_distance(prev, sec) + sec.survey_distance,
            travel_s: voyage::travel_seconds(prev, sec, stats.speed),
            survey_s: voyage::survey_seconds(sec, stats.speed),
            exp: voyage::bonus_exp(g, sec.exp),
            ev,
        });
        prev = sec;
    }
    let distance = voyage::route_distance(start, &secs);
    let duration = voyage::route_seconds(start, &secs, stats.speed);
    let damage = voyage::voyage_damage(&secs, info.part_ranks);
    let vpr = voyage::voyages_until_repair(damage);
    let tanks = voyage::route_tanks(&secs);
    let repair_cost = vpr.map(|n| info.repair_materials as f64 * s.kit_value() / n as f64).unwrap_or(0.0);
    let fuel_cost = tanks as f64 * s.settings.tank_value;
    let net = evp + evs * s.settings.second_reward_factor - fuel_cost - repair_cost;
    let w = s.settings.window_hours;
    let h = duration as f64 / 3600.0;
    let cycle_h = if w > 0.0 { (h / w).ceil().max(1.0) * w } else { h };
    let eg = voyage::route_exp(&secs, &stats, ExpMode::Guaranteed);
    Ok(RouteEval {
        valid_route: true,
        distance,
        in_range: distance as i32 <= stats.range,
        duration_s: duration,
        exp_guaranteed: eg,
        exp_average: voyage::route_exp(&secs, &stats, ExpMode::Average),
        tanks,
        damage,
        voyages_per_repair: vpr,
        sectors: details,
        ev_primary: evp,
        ev_second: evs,
        fuel_cost,
        repair_cost,
        net,
        cycle_h,
        rank_after: voyage::rank_up(gd, build.rank, exp.unwrap_or(0) + eg),
        build: info,
    })
}

fn build_info(st: &Shared, build: SubBuild) -> rw_core::build::BuildInfo {
    let s = st.lock().unwrap();
    build.info(&s.gd)
}

fn optimize(st: &Shared, mut req: SearchRequest) -> Vec<RouteResult> {
    let s = st.lock().unwrap();
    req.econ.kit_value = s.kit_value();
    req.econ.tank_value = s.settings.tank_value;
    let vf = s.value_fn();
    search(&s.gd, Some(&s.loot), &req, &vf)
}

fn leveling(st: &Shared, mut req: LevelRequest) -> Vec<LevelStep> {
    let gd = st.lock().unwrap().gd.clone();
    req.max_voyages = req.max_voyages.clamp(1, 1000);
    level_plan(&gd, &req)
}

fn wanted_price_items(gd: &GameData, loot: &LootData) -> Vec<u32> {
    let mut items = all_loot_items(loot);
    items.extend(gd.sub_parts.iter().map(|p| p.item_id));
    items.extend(gd.air_parts.iter().map(|p| p.item_id));
    items.extend([CERULEUM_TANK, MAGITEK_REPAIR_MATERIALS]);
    items.extend(gd.air_loot.values().flatten().copied());
    items.retain(|i| *i > 0 && !gd.items.get(i).map(|x| x.untradable).unwrap_or(false));
    items.sort_unstable();
    items.dedup();
    items
}

#[derive(Serialize)]
struct PriceSummary {
    source: String,
    items: usize,
    marketable: usize,
    stale: usize,
}

fn refresh_prices(st: &Shared, force: bool) -> Result<PriceSummary, String> {
    (|| -> anyhow::Result<PriceSummary> {
        let (items, settings, dir) = {
            let s = st.lock().unwrap();
            (wanted_price_items(&s.gd, &s.loot), s.settings.clone(), s.dir.clone())
        };
        let (name, prices) = match settings.price_source.as_str() {
            "none" => ("Vendor prices only".to_string(), HashMap::new()),
            "ascian" => {
                let path = if settings.ascian_path.is_empty() {
                    rw_prices::ascian_candidates().into_iter().next().ok_or_else(|| anyhow!("Ascian database not found; set its path in Settings"))?
                } else {
                    PathBuf::from(&settings.ascian_path)
                };
                let mut src = AscianSource::open(&path, settings.world_id, settings.ascian_mapping.clone())?;
                (src.name(), src.prices(&items)?)
            }
            _ => {
                let cache = PriceCache::open(&dir.join("price-cache.sqlite")).ok();
                let mut src = UniversalisSource::new(&settings.world, cache)?;
                src.force = force;
                (src.name(), src.prices(&items)?)
            }
        };
        let t = rw_prices::now();
        let summary = PriceSummary { source: name.clone(), items: prices.len(), marketable: prices.values().filter(|p| p.marketable).count(), stale: prices.values().filter(|p| p.marketable && p.is_stale(t)).count() };
        let mut s = st.lock().unwrap();
        s.prices = prices;
        s.price_source_name = name;
        Ok(summary)
    })()
    .map_err(err)
}

#[derive(Serialize)]
struct PriceRow {
    item: u32,
    name: String,
    vendor: u32,
    price: Option<Price>,
    value: f64,
}

fn price_table(st: &Shared) -> Vec<PriceRow> {
    let s = st.lock().unwrap();
    let vf = s.value_fn();
    let mut rows: Vec<PriceRow> = wanted_price_items(&s.gd, &s.loot)
        .into_iter()
        .chain(all_loot_items(&s.loot))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|i| PriceRow { item: i, name: s.gd.items.get(&i).map(|x| x.name.clone()).unwrap_or_default(), vendor: s.gd.items.get(&i).map(|x| x.vendor_price).unwrap_or(0), price: s.prices.get(&i).cloned(), value: vf(i) })
        .collect();
    rows.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal));
    rows
}

fn sector_loot(st: &Shared, sector: u32) -> Option<rw_core::model::SectorLoot> {
    st.lock().unwrap().loot.sectors.get(&sector).cloned()
}

fn refresh_data(st: &Shared) -> Result<Vec<String>, String> {
    (|| -> anyhow::Result<Vec<String>> {
        let (gd, loot, warnings) = rw_data::update_all()?;
        let mut s = st.lock().unwrap();
        rw_data::save_snapshot(&s.dir, &gd, &loot)?;
        s.gd = gd;
        s.loot = loot;
        Ok(warnings)
    })()
    .map_err(err)
}

fn check_data_version() -> Result<String, String> {
    rw_data::latest_version_key().map_err(err)
}

fn ascian_inspect(path: String) -> Result<SchemaReport, String> {
    AscianSource::inspect(std::path::Path::new(&path)).map_err(err)
}

fn ascian_candidates() -> Vec<String> {
    rw_prices::ascian_candidates().into_iter().map(|p| p.display().to_string()).collect()
}

#[derive(Serialize)]
struct TrackerSub {
    name: String,
    rank: u32,
    exp: u64,
    hull: u32,
    stern: u32,
    bow: u32,
    bridge: u32,
    returns_at: i64,
    route: Vec<u32>,
}

#[derive(Serialize)]
struct TrackerFc {
    tag: String,
    world: String,
    character: String,
    unlocked: Vec<u32>,
    explored: Vec<u32>,
    subs: Vec<TrackerSub>,
}

/// Read a SubmarineTracker (Dalamud plugin) database: submarine-sqlite.db.
fn import_tracker(path: String) -> Result<Vec<TrackerFc>, String> {
    (|| -> anyhow::Result<Vec<TrackerFc>> {
        let c = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).context("cannot open tracker database")?;
        let mut out = vec![];
        let mut fq = c.prepare("SELECT FreeCompanyId, FreeCompanyTag, World, CharacterName, UnlockedSectors, ExploredSectors FROM freecompany")?;
        let fcs: Vec<(Vec<u8>, String, String, String, Vec<u8>, Vec<u8>)> =
            fq.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<Result<_, _>>()?;
        for (id, tag, world, ch, ul, ex) in fcs {
            let to_list = |b: &[u8]| -> Vec<u32> {
                let m: HashMap<u32, bool> = rmp_serde::from_slice(b).unwrap_or_default();
                let mut v: Vec<u32> = m.into_iter().filter(|(_, x)| *x).map(|(k, _)| k).collect();
                v.sort_unstable();
                v
            };
            let mut sq = c.prepare("SELECT Name, Rank, CExp, Hull, Stern, Bow, Bridge, Return, Route FROM submarine WHERE FreeCompanyId = ?1 ORDER BY SubmarineId")?;
            let subs = sq
                .query_map([&id], |r| {
                    let route: Vec<u8> = r.get(8)?;
                    Ok(TrackerSub {
                        name: r.get(0)?,
                        rank: r.get(1)?,
                        exp: r.get::<_, i64>(2)? as u64,
                        hull: r.get(3)?,
                        stern: r.get(4)?,
                        bow: r.get(5)?,
                        bridge: r.get(6)?,
                        returns_at: r.get(7)?,
                        route: rmp_serde::from_slice(&route).unwrap_or_default(),
                    })
                })?
                .collect::<Result<_, _>>()?;
            out.push(TrackerFc { tag, world, character: ch, unlocked: to_list(&ul), explored: to_list(&ex), subs });
        }
        Ok(out)
    })()
    .map_err(err)
}


/// Load state from the data folder, falling back to the embedded snapshot.
pub fn init_state(dir: PathBuf) -> AppState {
    std::fs::create_dir_all(&dir).ok();
    let (mut gd, loot) = rw_data::load_snapshot(&dir).or_else(|_| rw_data::snapshot_from_str(SNAP_GD, SNAP_LOOT)).expect("embedded snapshot");
    // Older saved snapshots predate the airship discovery tree.
    if gd.air_sectors.iter().all(|s| s.unlocked_from.is_none()) {
        rw_data::apply_air_unlocks(&mut gd);
    }
    let settings: Settings = std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    AppState { gd, loot, prices: HashMap::new(), price_source_name: "not loaded".into(), settings, dir }
}

fn arg<T: serde::de::DeserializeOwned>(args: &serde_json::Value, k: &str) -> Result<T, String> {
    serde_json::from_value(args.get(k).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("argument {k}: {e}"))
}

fn ok<T: Serialize>(v: T) -> Result<serde_json::Value, String> {
    serde_json::to_value(v).map_err(err)
}

/// Single entry point used by the desktop app and the dev server.
pub fn dispatch(st: &Shared, cmd: &str, a: serde_json::Value) -> Result<serde_json::Value, String> {
    match cmd {
        "overview" => ok(overview(st)),
        "game_data" => ok(game_data(st)),
        "set_settings" => ok(set_settings(st, arg(&a, "settings")?)?),
        "load_json" => ok(load_json(st, arg(&a, "name")?)),
        "save_json" => ok(save_json(st, arg(&a, "name")?, arg(&a, "value")?)?),
        "eval_route" => ok(eval_route(st, arg(&a, "build")?, arg(&a, "sectors")?, arg(&a, "exp")?)?),
        "build_info" => ok(build_info(st, arg(&a, "build")?)),
        "optimize" => ok(optimize(st, arg(&a, "req")?)),
        "leveling" => ok(leveling(st, arg(&a, "req")?)),
        "refresh_prices" => ok(refresh_prices(st, arg::<Option<bool>>(&a, "force")?.unwrap_or(false))?),
        "price_table" => ok(price_table(st)),
        "sector_loot" => ok(sector_loot(st, arg(&a, "sector")?)),
        "refresh_data" => ok(refresh_data(st)?),
        "check_data_version" => ok(check_data_version()?),
        "ascian_inspect" => ok(ascian_inspect(arg(&a, "path")?)?),
        "ascian_candidates" => ok(ascian_candidates()),
        "import_tracker" => ok(import_tracker(arg(&a, "path")?)?),
        "air_eval" => {
            let s = st.lock().unwrap();
            ok(rw_core::airship::eval_route(&s.gd, arg(&a, "build")?, &arg::<Vec<u32>>(&a, "sectors")?).ok_or("pick 1-5 airship sectors")?)
        }
        "air_level" => {
            let gd = st.lock().unwrap().gd.clone();
            ok(rw_core::airship::level_plan(&gd, &arg(&a, "req")?))
        }
        "air_search" => {
            let gd = st.lock().unwrap().gd.clone();
            ok(rw_core::airship::search(&gd, &arg(&a, "req")?))
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}
