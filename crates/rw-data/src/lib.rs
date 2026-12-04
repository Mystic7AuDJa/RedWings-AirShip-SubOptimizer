//! Data layer: builds `GameData` and `LootData` from public sources.
//!
//! * XIVAPI v2 sheets (https://v2.xivapi.com), cached by the game-data version key.
//! * Breakpoint and unlock tables from SubmarineTracker (MIT) source files.
//! * Loot aggregate `Submarines.json` from Infiziert90/FFXIVGachaSpreadsheet (MIT).
//!
//! A snapshot of all three ships inside the app (data/ folder) so it works offline;
//! `update_all` refreshes them.

use anyhow::{anyhow, bail, Context, Result};
use regex::Regex;
use rw_core::model::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

pub const XIVAPI: &str = "https://v2.xivapi.com/api";
pub const TRACKER_RAW: &str = "https://raw.githubusercontent.com/Infiziert90/SubmarineTracker/master/SubmarineTracker";
pub const TEAMCRAFT_VOYAGE_SOURCES: &str = "https://raw.githubusercontent.com/ffxiv-teamcraft/ffxiv-teamcraft/staging/libs/data/src/lib/json/voyage-sources.json";
pub const LOOT_URL: &str = "https://raw.githubusercontent.com/Infiziert90/FFXIVGachaSpreadsheet/refs/heads/master/website/static/data/Submarines.json";
const UA: &str = concat!("RedWingsEnterprise/", env!("CARGO_PKG_VERSION"), " (FFXIV workshop planner)");

pub fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().user_agent(UA).timeout(Duration::from_secs(60)).gzip(true).build()?)
}

fn get_json(c: &reqwest::blocking::Client, url: &str) -> Result<Value> {
    let mut last = None;
    for attempt in 0..4 {
        match c.get(url).send() {
            Ok(r) if r.status().is_success() => return Ok(r.json()?),
            Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => last = Some(anyhow!("HTTP {} for {url}", r.status())),
            Ok(r) => bail!("HTTP {} for {url}", r.status()),
            Err(e) => last = Some(e.into()),
        }
        std::thread::sleep(Duration::from_millis(500 * (1 << attempt)));
    }
    Err(last.unwrap_or_else(|| anyhow!("request failed: {url}")))
}

fn get_text(c: &reqwest::blocking::Client, url: &str) -> Result<String> {
    let r = c.get(url).send()?;
    if !r.status().is_success() {
        bail!("HTTP {} for {url}", r.status());
    }
    Ok(r.text()?)
}

/// Airship discovery tree as (child, parent) in the game's "Sector NN" numbering.
/// Source: community chart from the r/ffxiv airship threads (supplied by the user), consistent
/// with the SE forum guide's observed pairs (5 -> 7, 6 -> 11). Not in game data.
pub const AIR_UNLOCK_TREE: [(u32, u32); 22] = [
    (3, 1), (4, 2), (5, 2), (6, 5), (7, 5), (8, 7), (9, 8), (10, 7), (11, 6), (12, 10), (13, 11),
    (14, 11), (15, 13), (16, 12), (17, 16), (18, 17), (19, 15), (20, 19), (21, 20), (22, 20), (23, 19), (24, 21),
];

/// "Sector NN" number to AirshipExplorationPoint row id (row 22 is the Diadem).
pub fn air_row(sector_no: u32) -> u32 {
    if sector_no <= 22 { sector_no - 1 } else { sector_no }
}

pub fn apply_air_unlocks(gd: &mut GameData) {
    for (child, parent) in AIR_UNLOCK_TREE {
        let (c, p) = (air_row(child), air_row(parent));
        if let Some(s) = gd.air_sectors.iter_mut().find(|s| s.id == c) {
            s.unlocked_from = Some(p);
        }
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// (key, display name) of the latest game data on XIVAPI.
pub fn fetch_version(c: &reqwest::blocking::Client) -> Result<(String, String)> {
    let v = get_json(c, &format!("{XIVAPI}/version"))?;
    let versions = v["versions"].as_array().ok_or_else(|| anyhow!("no versions"))?;
    for ver in versions {
        let names: Vec<&str> = ver["names"].as_array().map(|a| a.iter().filter_map(|n| n.as_str()).collect()).unwrap_or_default();
        if names.contains(&"latest") {
            let name = names.iter().find(|n| **n != "latest").copied().unwrap_or("latest");
            return Ok((ver["key"].as_str().unwrap_or_default().to_string(), name.to_string()));
        }
    }
    bail!("no 'latest' version listed")
}

/// All rows of a sheet as (row_id, fields).
pub fn fetch_sheet(c: &reqwest::blocking::Client, sheet: &str, fields: &str, version: &str) -> Result<Vec<(u32, Value)>> {
    let mut out = vec![];
    let mut after: Option<u32> = None;
    loop {
        let mut url = format!("{XIVAPI}/sheet/{sheet}?limit=500&fields={fields}&version={version}");
        if let Some(a) = after {
            url.push_str(&format!("&after={a}"));
        }
        let v = get_json(c, &url)?;
        let rows = v["rows"].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            break;
        }
        for r in &rows {
            let id = r["row_id"].as_u64().unwrap_or(0) as u32;
            out.push((id, r["fields"].clone()));
            after = Some(id);
        }
        if rows.len() < 500 {
            break;
        }
    }
    Ok(out)
}

pub fn fetch_items(c: &reqwest::blocking::Client, ids: &[u32], version: &str) -> Result<HashMap<u32, Value>> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(100) {
        let rows = chunk.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let v = get_json(c, &format!("{XIVAPI}/sheet/Item?rows={rows}&fields=Name,PriceLow,IsUntradable,FilterGroup,AdditionalData@as(raw)&version={version}"))?;
        for r in v["rows"].as_array().cloned().unwrap_or_default() {
            out.insert(r["row_id"].as_u64().unwrap_or(0) as u32, r["fields"].clone());
        }
    }
    Ok(out)
}

fn u(v: &Value, k: &str) -> u32 {
    v[k].as_u64().or_else(|| v[k].as_i64().map(|x| x.max(0) as u64)).unwrap_or(0) as u32
}
fn i(v: &Value, k: &str) -> i32 {
    v[k].as_i64().unwrap_or(0) as i32
}
fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}
fn stats(v: &Value) -> Stats {
    Stats { surveillance: i(v, "Surveillance"), retrieval: i(v, "Retrieval"), speed: i(v, "Speed"), range: i(v, "Range"), favor: i(v, "Favor") }
}

/// Parse `{ 015, new Breakpoint(080, 115, 120, 160, 090) }` rows from Data/Sectors.cs.
pub fn parse_breakpoints(src: &str) -> HashMap<u32, Breakpoint> {
    let re = Regex::new(r"\{\s*(\d+)\s*,\s*new\s+Breakpoint\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)\s*\}").unwrap();
    re.captures_iter(src)
        .map(|c| {
            let n = |k: usize| c[k].parse::<i32>().unwrap_or(0);
            (c[1].parse::<u32>().unwrap_or(0), Breakpoint { t2: n(2), t3: n(3), normal: n(4), optimal: n(5), favor: n(6) })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockRow {
    pub parent: Option<u32>,
    pub sub: bool,
    pub map: bool,
    pub main: bool,
}

/// Parse `{ 10, new UnlockedFrom(5, sub: true, main: true) }` rows from Data/Unlocks.cs.
pub fn parse_unlocks(src: &str) -> HashMap<u32, UnlockRow> {
    let re = Regex::new(r"\{\s*(\d+)\s*,\s*new\s+UnlockedFrom\(([^)]*)\)\s*\}").unwrap();
    let mut out = HashMap::new();
    for c in re.captures_iter(src) {
        let id: u32 = c[1].parse().unwrap_or(0);
        let args: Vec<String> = c[2].split(',').map(|a| a.trim().to_lowercase()).collect();
        let first = args.first().cloned().unwrap_or_default();
        if first.contains("sectortype.map") || first.contains("unknownunlock") {
            continue;
        }
        let parent = if first.contains("sectortype.begin") { None } else { first.parse::<u32>().ok() };
        let flag = |name: &str| args.iter().any(|a| a.replace(' ', "") == format!("{name}:true"));
        out.insert(id, UnlockRow { parent, sub: flag("sub"), map: flag("map"), main: flag("main") });
    }
    out
}

/// Parse the community loot aggregate.
pub fn parse_loot(text: &str) -> Result<LootData> {
    let v: Value = serde_json::from_str(text).context("Submarines.json is not valid JSON")?;
    let mut sectors = HashMap::new();
    for (k, sv) in v["Sectors"].as_object().ok_or_else(|| anyhow!("no Sectors"))? {
        let id: u32 = k.parse().unwrap_or(0);
        let mut pools: [Pool; 3] = Default::default();
        for (t, name) in ["Tier1", "Tier2", "Tier3"].iter().enumerate() {
            let p = &sv["Pools"][*name];
            if p.is_null() {
                continue;
            }
            let st = &p["Stats"];
            let g = |k: &str| st[k].as_u64().unwrap_or(0);
            let mut rewards = vec![];
            if let Some(obj) = p["Rewards"].as_object() {
                for (_, r) in obj {
                    let mm = |tier: &str| -> [u32; 2] {
                        let a = &r["MinMax"][tier];
                        [a[0].as_u64().unwrap_or(0) as u32, a[1].as_u64().unwrap_or(0) as u32]
                    };
                    rewards.push(Reward {
                        item: r["Id"].as_u64().unwrap_or(0) as u32,
                        amount: r["Amount"].as_u64().unwrap_or(0),
                        total: r["Total"].as_u64().unwrap_or(0),
                        minmax: [mm("Poor"), mm("Normal"), mm("Optimal")],
                    });
                }
            }
            rewards.sort_by_key(|r| std::cmp::Reverse(r.amount));
            pools[t] = Pool {
                records: p["Records"].as_u64().unwrap_or(0),
                rewards,
                stats: PoolStats { min: g("Min"), mid: g("Mid"), high: g("High"), low: g("Low"), normal: g("Normal"), optimal: g("Optimal"), favor: g("Favor"), double_dips: g("DoubleDips") },
            };
        }
        let uf = sv["UnlockedFrom"].as_u64().map(|x| x as u32).filter(|x| *x != 0);
        sectors.insert(id, SectorLoot { id, records: sv["Records"].as_u64().unwrap_or(0), pools, unlocked_from: uf });
    }
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    Ok(LootData {
        processed_id: v["ProcessedId"].as_u64().unwrap_or(0),
        total_records: v["Total"].as_u64().unwrap_or(0),
        fetched_at: now(),
        sha256: format!("{:x}", h.finalize()),
        sectors,
    })
}

/// Sanity checks; returns human-readable warnings.
pub fn validate_loot(loot: &LootData) -> Vec<String> {
    let mut w = vec![];
    for s in loot.sectors.values() {
        for (t, p) in s.pools.iter().enumerate() {
            let sum: u64 = p.rewards.iter().map(|r| r.amount).sum();
            if p.records > 0 && sum != p.records {
                w.push(format!("sector {} tier {}: reward amounts {} != records {}", s.id, t + 1, sum, p.records));
            }
        }
    }
    w
}

pub struct Sources {
    pub sectors_cs: String,
    pub unlocks_cs: String,
    pub loot_json: String,
    /// Teamcraft voyage-sources.json (item id -> [{type: 0 airship | 1 submarine, id}]).
    pub voyage_sources: String,
}

/// Airship sector id -> item ids, from Teamcraft voyage sources (type 0 = airship).
pub fn parse_air_loot(text: &str) -> HashMap<u32, Vec<u32>> {
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(text) {
        for (item, list) in m {
            let Ok(item) = item.parse::<u32>() else { continue };
            for e in list.as_array().cloned().unwrap_or_default() {
                if e["type"].as_u64() == Some(0) {
                    if let Some(id) = e["id"].as_u64() {
                        let v = out.entry(id as u32).or_default();
                        if !v.contains(&item) {
                            v.push(item);
                        }
                    }
                }
            }
        }
    }
    for v in out.values_mut() {
        v.sort_unstable();
    }
    out
}

pub fn fetch_sources(c: &reqwest::blocking::Client) -> Result<Sources> {
    Ok(Sources {
        sectors_cs: get_text(c, &format!("{TRACKER_RAW}/Data/Sectors.cs"))?,
        unlocks_cs: get_text(c, &format!("{TRACKER_RAW}/Data/Unlocks.cs"))?,
        loot_json: get_text(c, LOOT_URL)?,
        voyage_sources: get_text(c, TEAMCRAFT_VOYAGE_SOURCES).unwrap_or_default(),
    })
}

/// Download every sheet and assemble GameData.
pub fn fetch_game_data(c: &reqwest::blocking::Client, src: &Sources, loot: &LootData) -> Result<GameData> {
    let (key, name) = fetch_version(c)?;
    let bps = parse_breakpoints(&src.sectors_cs);
    let unlocks = parse_unlocks(&src.unlocks_cs);
    if bps.len() < 100 || unlocks.len() < 100 {
        bail!("community tables look wrong: {} breakpoints, {} unlocks", bps.len(), unlocks.len());
    }

    let maps = fetch_sheet(c, "SubmarineMap", "Name", &key)?;
    let exp = fetch_sheet(c, "SubmarineExploration", "Destination,Location,ExpReward,SurveyDurationmin,X,Y,Z,Map@as(raw),Stars,RankReq,CeruleumTankReq,SurveyDistance,StartingPoint", &key)?;
    let mut sub_sectors = vec![];
    for (id, f) in &exp {
        let map = u(f, "Map@as(raw)");
        if map == 0 {
            continue;
        }
        let un = unlocks.get(id);
        sub_sectors.push(SubSector {
            id: *id,
            map,
            name: s(f, "Destination"),
            letter: s(f, "Location"),
            x: i(f, "X"),
            y: i(f, "Y"),
            z: i(f, "Z"),
            exp: u(f, "ExpReward"),
            survey_min: u(f, "SurveyDurationmin"),
            survey_distance: u(f, "SurveyDistance"),
            rank_req: u(f, "RankReq"),
            tanks: u(f, "CeruleumTankReq"),
            stars: u(f, "Stars"),
            starting_point: f["StartingPoint"].as_bool().unwrap_or(false),
            breakpoint: bps.get(id).copied(),
            unlocked_from: un.and_then(|x| x.parent).or_else(|| loot.sectors.get(id).and_then(|l| l.unlocked_from)),
            unlocks_slot: un.map(|x| x.sub).unwrap_or(false),
            unlocks_map: un.map(|x| x.map).unwrap_or(false),
            main_line: un.map(|x| x.main).unwrap_or(false),
        });
    }
    sub_sectors.sort_by_key(|s| s.id);
    let sub_maps = maps
        .iter()
        .filter(|(id, _)| *id > 0)
        .filter_map(|(id, f)| {
            let start = sub_sectors.iter().find(|s| s.map == *id && s.starting_point)?.id;
            Some(SubMap { id: *id, name: s(f, "Name"), start })
        })
        .collect();

    let part_rows = fetch_sheet(c, "SubmarinePart", "Class,Slot,Rank,Components,RepairMaterials,Surveillance,Retrieval,Speed,Range,Favor", &key)?;
    let rank_rows = fetch_sheet(c, "SubmarineRank", "ExpToNext,Capacity,SurveillanceBonus,RetrievalBonus,SpeedBonus,RangeBonus,FavorBonus", &key)?;
    let air_pts = fetch_sheet(c, "AirshipExplorationPoint", "Name,NameShort,ExpReward,CeruleumTankReq,SurveyDurationmin,SurveyDistance,X,Y,RankReq,SurveillanceReq,Passengers", &key)?;
    let air_part_rows = fetch_sheet(c, "AirshipExplorationPart", "Class,Slot,Rank,Components,RepairMaterials,Surveillance,Retrieval,Speed,Range,Favor", &key)?;
    let air_lvls = fetch_sheet(c, "AirshipExplorationLevel", "Capacity,ExpToNext", &key)?;

    // Part items: submarine 21792-21799, 22526-22529, 23903-23906, 24344-24367; airship 10156-10179, 14003-14006.
    let mut part_items: Vec<u32> = (21792..=21799).chain(22526..=22529).chain(23903..=23906).chain(24344..=24367).chain(10156..=10179).chain(14003..=14006).collect();
    let loot_items = rw_core::loot::all_loot_items(loot);
    part_items.extend(loot_items.iter().copied());
    part_items.extend([CERULEUM_TANK, MAGITEK_REPAIR_MATERIALS]);
    let air_loot = parse_air_loot(&src.voyage_sources);
    part_items.extend(air_loot.values().flatten().copied());
    part_items.sort_unstable();
    part_items.dedup();
    let item_rows = fetch_items(c, &part_items, &key)?;

    // Map part rows to items via FilterGroup 36 (sub) / 28 (airship) + AdditionalData.
    let mut sub_item: HashMap<u32, (u32, String)> = HashMap::new();
    let mut air_item: HashMap<u32, (u32, String)> = HashMap::new();
    let mut items = HashMap::new();
    for (id, f) in &item_rows {
        let fg = u(f, "FilterGroup");
        let ad = u(f, "AdditionalData@as(raw)");
        if fg == 36 {
            sub_item.insert(ad, (*id, s(f, "Name")));
        } else if fg == 28 {
            air_item.insert(ad, (*id, s(f, "Name")));
        }
        items.insert(*id, ItemInfo { id: *id, name: s(f, "Name"), vendor_price: u(f, "PriceLow"), untradable: f["IsUntradable"].as_bool().unwrap_or(false) });
    }

    let mut sub_parts = vec![];
    for (row, f) in &part_rows {
        if *row == 0 || *row > 40 {
            continue;
        }
        let Some(slot) = SubSlot::from_sheet(u(f, "Slot")) else { continue };
        let (item_id, name) = sub_item.get(row).cloned().unwrap_or((0, format!("Part {row}")));
        sub_parts.push(SubPart { row: *row, class_index: (row - 1) / 4, slot, rank: u(f, "Rank"), components: u(f, "Components"), repair_materials: u(f, "RepairMaterials"), stats: stats(f), item_id, name });
    }
    sub_parts.sort_by_key(|p| p.row);
    if sub_parts.len() != 40 || sub_parts.iter().any(|p| p.item_id == 0) {
        bail!("submarine part to item mapping incomplete ({} parts)", sub_parts.len());
    }

    let sub_ranks = rank_rows
        .iter()
        .filter(|(r, _)| *r > 0)
        .map(|(r, f)| RankRow {
            rank: *r,
            exp_to_next: u(f, "ExpToNext") as u64,
            capacity: u(f, "Capacity"),
            bonus: Stats { surveillance: i(f, "SurveillanceBonus"), retrieval: i(f, "RetrievalBonus"), speed: i(f, "SpeedBonus"), range: i(f, "RangeBonus"), favor: i(f, "FavorBonus") },
        })
        .collect();

    let air_sectors = air_pts
        .iter()
        .filter(|(_, f)| !s(f, "Name").is_empty())
        .map(|(id, f)| AirSector {
            id: *id,
            name: s(f, "Name"),
            short_name: s(f, "NameShort"),
            x: i(f, "X"),
            y: i(f, "Y"),
            exp: u(f, "ExpReward"),
            survey_min: u(f, "SurveyDurationmin"),
            survey_distance: u(f, "SurveyDistance"),
            rank_req: u(f, "RankReq"),
            surveillance_req: u(f, "SurveillanceReq"),
            tanks: u(f, "CeruleumTankReq"),
            passengers: f["Passengers"].as_bool().unwrap_or(false),
            unlocked_from: None,
        })
        .collect();
    let air_parts = air_part_rows
        .iter()
        .filter(|(r, _)| *r > 0)
        .filter_map(|(r, f)| {
            let slot = AirSlot::from_sheet(u(f, "Slot"))?;
            let (item_id, name) = air_item.get(r).cloned().unwrap_or((0, format!("Airship part {r}")));
            Some(AirPart { row: *r, class: u(f, "Class"), slot, rank: u(f, "Rank"), components: u(f, "Components"), repair_materials: u(f, "RepairMaterials"), stats: stats(f), item_id, name })
        })
        .collect();
    let air_levels = air_lvls.iter().filter(|(r, _)| *r > 0).map(|(r, f)| AirLevel { rank: *r, exp_to_next: u(f, "ExpToNext") as u64, capacity: u(f, "Capacity") }).collect();

    let mut gd = GameData {
        version_key: key,
        version_name: name,
        fetched_at: now(),
        sub_maps,
        sub_sectors,
        sub_parts,
        sub_ranks,
        air_sectors,
        air_parts,
        air_levels,
        items,
        air_loot,
        sources: vec![
            "Sheets: XIVAPI v2 (v2.xivapi.com)".into(),
            "Breakpoints and unlocks: SubmarineTracker by Infiziert90 (MIT), Data/Sectors.cs and Data/Unlocks.cs".into(),
            "Loot: FFXIVGachaSpreadsheet Submarines.json by Infiziert90 (MIT), community-uploaded voyage records".into(),
            "Airship sector item lists: FFXIV Teamcraft voyage-sources.json (MIT); which items drop where, no rates".into(),
            "Airship discovery tree: community chart from the r/ffxiv airship threads (not in game data)".into(),
            "Airship voyage formula: SE forum Airship Guide thread 245872 (2015; Lauphin Faux, Nyalia), calibrated to the sheets".into(),
        ],
    };
    apply_air_unlocks(&mut gd);
    Ok(gd)
}

/// Refresh everything. Returns (game data, loot, warnings).
pub fn update_all() -> Result<(GameData, LootData, Vec<String>)> {
    let c = client()?;
    let src = fetch_sources(&c)?;
    let loot = parse_loot(&src.loot_json)?;
    let mut warnings = validate_loot(&loot);
    let gd = fetch_game_data(&c, &src, &loot)?;
    for s in &gd.sub_sectors {
        if !s.starting_point && s.breakpoint.is_none() {
            warnings.push(format!("sector {} ({}) has no breakpoint row", s.id, s.name));
        }
        if !s.starting_point && !loot.sectors.contains_key(&s.id) {
            warnings.push(format!("sector {} ({}) has no loot data", s.id, s.name));
        }
    }
    Ok((gd, loot, warnings))
}

/// Latest version key on XIVAPI, to decide whether a refresh is needed.
pub fn latest_version_key() -> Result<String> {
    Ok(fetch_version(&client()?)?.0)
}

/// Snapshot files written by `save_snapshot` and shipped in the app's data folder.
pub const GAMEDATA_FILE: &str = "gamedata.json";
pub const LOOT_FILE: &str = "loot.json";

pub fn save_snapshot(dir: &std::path::Path, gd: &GameData, loot: &LootData) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(GAMEDATA_FILE), serde_json::to_vec(gd)?)?;
    std::fs::write(dir.join(LOOT_FILE), serde_json::to_vec(loot)?)?;
    Ok(())
}

pub fn load_snapshot(dir: &std::path::Path) -> Result<(GameData, LootData)> {
    let gd: GameData = serde_json::from_slice(&std::fs::read(dir.join(GAMEDATA_FILE)).with_context(|| format!("missing {}", dir.join(GAMEDATA_FILE).display()))?)?;
    let loot: LootData = serde_json::from_slice(&std::fs::read(dir.join(LOOT_FILE))?)?;
    Ok((gd, loot))
}

pub fn snapshot_from_str(gd_json: &str, loot_json: &str) -> Result<(GameData, LootData)> {
    Ok((serde_json::from_str(gd_json)?, serde_json::from_str(loot_json)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tracker_tables() {
        let bp = parse_breakpoints("{ 015, new Breakpoint(080, 115, 120, 160, 090) },\n{ 149, new Breakpoint(260, 275, 315, 360, 265) },");
        assert_eq!(bp[&15], Breakpoint { t2: 80, t3: 115, normal: 120, optimal: 160, favor: 90 });
        assert_eq!(bp.len(), 2);
        let un = parse_unlocks(
            "{ 0, new UnlockedFrom(SectorType.Map) },\n{ 1, new UnlockedFrom(SectorType.Begin) },\n{ 10, new UnlockedFrom(5, sub: true, main: true) },\n{ 30, new UnlockedFrom(28, map: true, main: true) },\n{ 3, new UnlockedFrom(1) },",
        );
        assert!(!un.contains_key(&0));
        assert_eq!(un[&1].parent, None);
        assert_eq!(un[&10], UnlockRow { parent: Some(5), sub: true, map: false, main: true });
        assert!(un[&30].map);
        assert_eq!(un[&3].parent, Some(1));
    }
}
