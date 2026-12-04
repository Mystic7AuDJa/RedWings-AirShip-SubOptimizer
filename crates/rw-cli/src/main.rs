//! `redwings` command line.
//!
//! redwings update [--data DIR]
//! redwings route  --rank 85 --build WSUC  O J          (letters on --map, default 1) or sector ids
//! redwings search --rank 85 [--build WSUC] [--objective gil|gilvoyage|exp|expvoyage] [--window 24]
//!                 [--maps 1,2] [--top 10] [--prices none|universalis|ascian=PATH] [--tank 0] [--kit 1700]
//! redwings level  --from 1 --to 90 [--window 24]
//! redwings ascian PATH                                   (show detected schema)
//! redwings serve  [--port 8787] [--ui app/ui] [--data DIR] (browser dev server for the desktop UI)

use anyhow::{anyhow, bail, Result};
use rw_core::build::{parse_code, SubBuild};
use rw_core::loot::{all_loot_items, sector_ev};
use rw_core::optimize::{level_plan, search, EconParams, LevelRequest, Objective, SearchRequest};
use rw_core::voyage::{self, fmt_duration, ExpMode};
use rw_core::{GameData, LootData};
use rw_prices::{price_value, AscianSource, PriceCache, PriceSource, UniversalisSource, Valuation};
use std::collections::HashMap;
use std::path::PathBuf;

struct Args {
    pos: Vec<String>,
    kv: HashMap<String, String>,
}

fn args() -> Args {
    let mut pos = vec![];
    let mut kv = HashMap::new();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < raw.len() {
        if let Some(k) = raw[i].strip_prefix("--") {
            let v = raw.get(i + 1).filter(|v| !v.starts_with("--")).cloned();
            if v.is_some() {
                i += 1;
            }
            kv.insert(k.to_string(), v.unwrap_or_else(|| "true".into()));
        } else {
            pos.push(raw[i].clone());
        }
        i += 1;
    }
    Args { pos, kv }
}

impl Args {
    fn num<T: std::str::FromStr>(&self, k: &str, d: T) -> T {
        self.kv.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
}

fn data_dir(a: &Args) -> PathBuf {
    a.kv.get("data").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data"))
}

fn load(a: &Args) -> Result<(GameData, LootData)> {
    rw_data::load_snapshot(&data_dir(a))
}

fn build_from(gd: &GameData, a: &Args, rank: u32) -> Result<Option<SubBuild>> {
    match a.kv.get("build") {
        None => Ok(None),
        Some(code) => {
            let cls = parse_code(code).ok_or_else(|| anyhow!("bad build code {code}"))?;
            Ok(Some(SubBuild::from_classes(gd, rank, cls).ok_or_else(|| anyhow!("unknown parts in {code}"))?))
        }
    }
}

fn values(gd: &GameData, loot: &LootData, a: &Args) -> Result<HashMap<u32, f64>> {
    let items = all_loot_items(loot);
    let mode = a.kv.get("prices").cloned().unwrap_or_else(|| "none".into());
    let prices = if mode == "none" {
        HashMap::new()
    } else if let Some(path) = mode.strip_prefix("ascian=") {
        let mut s = AscianSource::open(std::path::Path::new(path), 79, None)?;
        eprintln!("prices: {}", s.name());
        s.prices(&items)?
    } else {
        let cache = PriceCache::open(&data_dir(a).join("price-cache.sqlite")).ok();
        let mut s = UniversalisSource::new(a.kv.get("world").map(|s| s.as_str()).unwrap_or("Cactuar"), cache)?;
        eprintln!("prices: {}", s.name());
        s.prices(&items)?
    };
    let val = Valuation::default();
    let t = rw_prices::now();
    Ok(items.iter().map(|i| (*i, price_value(gd.items.get(i).map(|x| x.vendor_price).unwrap_or(0), prices.get(i), &val, t))).collect())
}

fn econ(a: &Args) -> EconParams {
    EconParams {
        tank_value: a.num("tank", 0.0),
        kit_value: a.num("kit", 1700.0),
        second_reward_factor: a.num("second", 1.0),
        window_hours: a.num("window", 24.0),
        max_hours: a.num("max-hours", 0.0),
        exp_mode: if a.kv.contains_key("avg-exp") { ExpMode::Average } else { ExpMode::Guaranteed },
    }
}

fn main() -> Result<()> {
    let a = args();
    let cmd = a.pos.first().cloned().unwrap_or_default();
    match cmd.as_str() {
        "update" => {
            let (gd, loot, warn) = rw_data::update_all()?;
            rw_data::save_snapshot(&data_dir(&a), &gd, &loot)?;
            println!("game data {} ({}), {} sectors, {} parts, {} items; loot {} records", gd.version_name, gd.version_key, gd.sub_sectors.len(), gd.sub_parts.len(), gd.items.len(), loot.total_records);
            for w in warn.iter().take(40) {
                println!("warning: {w}");
            }
        }
        "route" => {
            let (gd, loot) = load(&a)?;
            let rank: u32 = a.num("rank", 1);
            let build = build_from(&gd, &a, rank)?.ok_or_else(|| anyhow!("--build required"))?;
            let map: u32 = a.num("map", 1);
            let ids: Vec<u32> = a.pos[1..]
                .iter()
                .map(|t| t.parse::<u32>().ok().or_else(|| gd.map_sectors(map).find(|s| s.letter.eq_ignore_ascii_case(t)).map(|s| s.id)).ok_or_else(|| anyhow!("unknown sector {t}")))
                .collect::<Result<_>>()?;
            let (start, secs) = voyage::resolve_route(&gd, &ids).ok_or_else(|| anyhow!("invalid route"))?;
            let info = build.info(&gd);
            let st = info.stats;
            let vals = values(&gd, &loot, &a)?;
            let vf = |i: u32| *vals.get(&i).unwrap_or(&0.0);
            println!("build {} rank {} stats S{} R{} Sp{} Rn{} F{} comps {}/{} {}", info.code, rank, st.surveillance, st.retrieval, st.speed, st.range, st.favor, info.components, info.capacity, if info.valid { "" } else { "INVALID" });
            for p in &info.problems {
                println!("  ! {p}");
            }
            let dist = voyage::route_distance(start, &secs);
            let dur = voyage::route_seconds(start, &secs, st.speed);
            println!("route distance {dist} (range {}) {}", st.range, if dist as i32 <= st.range { "ok" } else { "OUT OF RANGE" });
            println!("duration {} ({dur} s)", fmt_duration(dur));
            println!("exp guaranteed {} average {}", voyage::route_exp(&secs, &st, ExpMode::Guaranteed), voyage::route_exp(&secs, &st, ExpMode::Average));
            let dmg = voyage::voyage_damage(&secs, info.part_ranks);
            println!("tanks {} damage {} voyages/repair {:?}", voyage::route_tanks(&secs), dmg, voyage::voyages_until_repair(dmg));
            for s in &secs {
                if let Some(e) = sector_ev(s, &loot, &st, &vf) {
                    println!("  {} {:<36} tiers {:.1}/{:.1}/{:.1}% ret {:?} favor {} EV {:.0} (+{:.0} 2nd) n={}", s.letter, s.name, e.tier_p[0] * 100.0, e.tier_p[1] * 100.0, e.tier_p[2] * 100.0, e.ret_tier, e.favor_met, e.primary, e.second, e.records);
                }
            }
        }
        "search" => {
            let (gd, loot) = load(&a)?;
            let rank: u32 = a.num("rank", gd.last_rank());
            let objective = match a.kv.get("objective").map(|s| s.as_str()).unwrap_or("gil") {
                "gil" => Objective::GilPerHour,
                "gilvoyage" => Objective::GilPerVoyage,
                "exp" => Objective::ExpPerHour,
                "expvoyage" => Objective::ExpPerVoyage,
                o => bail!("unknown objective {o}"),
            };
            let vals = values(&gd, &loot, &a)?;
            let vf = |i: u32| *vals.get(&i).unwrap_or(&0.0);
            let req = SearchRequest {
                rank,
                maps: a.kv.get("maps").map(|m| m.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default(),
                unlocked: vec![],
                build: build_from(&gd, &a, rank)?,
                allow_modified: !a.kv.contains_key("no-modified"),
                owned_items: vec![],
                must_include: vec![],
                max_sectors: a.num("max-sectors", 5),
                objective,
                econ: econ(&a),
                top: a.num("top", 10),
                distinct_routes: !a.kv.contains_key("all-builds"),
            };
            let t0 = std::time::Instant::now();
            let res = search(&gd, Some(&loot), &req, &vf);
            eprintln!("searched in {:.2?}", t0.elapsed());
            for r in res {
                println!(
                    "{:>10.0} | map {} {:<6} {:<10} | {} | dist {} | exp {} | EV {:.0}+{:.0} | fuel {} | repair {:.0}/voy | net {:.0} | n>={}",
                    r.score, r.map, r.letters, r.build_code, fmt_duration(r.duration_s), r.distance, r.exp, r.ev_primary, r.ev_second, r.fuel_tanks, r.repair_cost_per_voyage, r.net_gil, r.min_records
                );
            }
        }
        "level" => {
            let (gd, _) = load(&a)?;
            let req = LevelRequest {
                start_rank: a.num("from", 1),
                start_exp: 0,
                target_rank: a.num("to", 90),
                unlocked: vec![],
                allow_modified: !a.kv.contains_key("no-modified"),
                owned_items: vec![],
                assume_unlocks: true,
                prioritize_unlocks: !a.kv.contains_key("no-unlock-priority"),
                swap_threshold: a.num("swap", 0.05),
                econ: econ(&a),
                max_voyages: a.num("max", 400),
            };
            let t0 = std::time::Instant::now();
            let steps = level_plan(&gd, &req);
            eprintln!("planned in {:.2?}", t0.elapsed());
            let mut hours = 0.0;
            for s in &steps {
                hours += s.result.cycle_h;
                println!(
                    "#{:<3} r{:>3}->{:<3} {}{:<10} map {} {:<6} {} exp {}{}",
                    s.voyage,
                    s.rank_before,
                    s.rank_after,
                    if s.build_changed { "*" } else { " " },
                    s.result.build_code,
                    s.result.map,
                    s.result.letters,
                    fmt_duration(s.result.duration_s),
                    s.result.exp,
                    if s.newly_unlocked.is_empty() { String::new() } else { format!(" unlocks {:?}", s.newly_unlocked) }
                );
            }
            println!("{} voyages, about {:.0} days at one voyage per {}h window", steps.len(), hours / 24.0, req.econ.window_hours);
        }
        "serve" => serve(&a)?,
        "ascian" => {
            let p = a.pos.get(1).ok_or_else(|| anyhow!("path required"))?;
            println!("{}", serde_json::to_string_pretty(&AscianSource::inspect(std::path::Path::new(p))?)?);
        }
        _ => {
            eprintln!("commands: update | route | search | level | ascian  (see src/main.rs header)");
        }
    }
    Ok(())
}

/// Dev server: serves the desktop UI and routes `call` to the same dispatcher the app uses.
fn serve(a: &Args) -> Result<()> {
    let port: u16 = a.num("port", 8787);
    let ui = PathBuf::from(a.kv.get("ui").cloned().unwrap_or_else(|| "app/ui".into()));
    let state = std::sync::Mutex::new(rw_app::init_state(data_dir(a)));
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| anyhow!("{e}"))?;
    eprintln!("Red Wings dev server on http://127.0.0.1:{port}/");
    const SHIM: &str = r#"<script>
window.__TAURI__ = {
  core: { invoke: async (c, a) => { const r = await fetch('/call', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(a) }); const j = await r.json(); if (!r.ok) throw j.error; return j.ok; } },
  dialog: { open: async () => window.prompt('Path') }
};
</script>"#;
    for mut req in server.incoming_requests() {
        let url = req.url().split('?').next().unwrap_or("/").to_string();
        if req.method() == &tiny_http::Method::Post && url == "/call" {
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).ok();
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let cmd = v["cmd"].as_str().unwrap_or_default().to_string();
            let res = rw_app::dispatch(&state, &cmd, v["args"].clone());
            let (code, out) = match res {
                Ok(x) => (200, serde_json::json!({ "ok": x })),
                Err(e) => (400, serde_json::json!({ "error": e })),
            };
            let h = tiny_http::Header::from_bytes("content-type", "application/json").unwrap();
            req.respond(tiny_http::Response::from_string(out.to_string()).with_status_code(code).with_header(h)).ok();
            continue;
        }
        let rel = if url == "/" { "index.html".to_string() } else { url.trim_start_matches('/').replace("..", "") };
        let path = ui.join(&rel);
        match std::fs::read(&path) {
            Ok(mut bytes) => {
                if rel == "index.html" {
                    let html = String::from_utf8_lossy(&bytes).replace("<script src=\"app.js\">", &format!("{SHIM}<script src=\"app.js\">"));
                    bytes = html.into_bytes();
                }
                let ct = match path.extension().and_then(|e| e.to_str()) {
                    Some("html") => "text/html; charset=utf-8",
                    Some("css") => "text/css",
                    Some("js") => "application/javascript",
                    Some("png") => "image/png",
                    Some("webp") => "image/webp",
                    _ => "application/octet-stream",
                };
                let h = tiny_http::Header::from_bytes("content-type", ct).unwrap();
                req.respond(tiny_http::Response::from_data(bytes).with_header(h)).ok();
            }
            Err(_) => {
                req.respond(tiny_http::Response::from_string("not found").with_status_code(404)).ok();
            }
        }
    }
    Ok(())
}
