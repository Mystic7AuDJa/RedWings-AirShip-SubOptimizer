//! Price sources.
//!
//! * `AscianSource` reads Ascian Marketboard's SQLite database read-only. Ascian's schema
//!   is detected at runtime (tables/columns that look like listings and sales). If the
//!   guess is wrong, a custom SQL query can be set in settings.
//! * `UniversalisSource` calls the Universalis aggregated endpoint directly (Aether DC,
//!   Cactuar world by default), 100 ids per call, cached on disk for 24 h like Ascian.
//! * `price_value` turns a price into gil per unit for the optimizer, falling back to the
//!   NPC vendor price for items that are not on the marketboard.

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const STALE_SECS: i64 = 24 * 3600;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Price {
    pub item: u32,
    /// Cheapest NQ listing (home world if known, else data center), gil per unit.
    pub min_listing: Option<f64>,
    /// Cheapest NQ listing across the data center.
    pub dc_min_listing: Option<f64>,
    /// Median (Ascian) or most recent (Universalis) sale price.
    pub recent_sale: Option<f64>,
    /// Units sold per day.
    pub velocity: Option<f64>,
    /// Unix seconds of the newest data point.
    pub updated_at: i64,
    pub marketable: bool,
    pub source: String,
}

impl Price {
    pub fn is_stale(&self, now: i64) -> bool {
        now - self.updated_at > STALE_SECS
    }
}

pub trait PriceSource {
    fn name(&self) -> String;
    fn prices(&mut self, items: &[u32]) -> Result<HashMap<u32, Price>>;
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn norm_ts(t: i64) -> i64 {
    if t > 100_000_000_000 {
        t / 1000
    } else {
        t
    }
}

// ---------------------------------------------------------------------------
// Ascian Marketboard
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TableMap {
    pub table: String,
    pub item: String,
    pub price: String,
    pub world: Option<String>,
    pub hq: Option<String>,
    pub quantity: Option<String>,
    pub time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AscianMapping {
    pub listings: Option<TableMap>,
    pub sales: Option<TableMap>,
    /// Optional override: SQL taking ?1 = item id, returning
    /// (min_listing REAL, recent_sale REAL, velocity REAL, updated_at INTEGER).
    pub custom_sql: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SchemaReport {
    pub path: String,
    pub tables: Vec<(String, Vec<String>)>,
    pub detected: AscianMapping,
    pub notes: Vec<String>,
}

pub struct AscianSource {
    conn: Connection,
    pub mapping: AscianMapping,
    pub world_id: u32,
    pub path: PathBuf,
}

fn pick(cols: &[String], names: &[&str]) -> Option<String> {
    for n in names {
        if let Some(c) = cols.iter().find(|c| c.to_lowercase().replace('_', "") == n.replace('_', "")) {
            return Some(c.clone());
        }
    }
    None
}

fn quote(id: &str) -> String {
    format!("\"{}\"", id.replace('"', "\"\""))
}

/// Likely Ascian database locations on Windows (Tauri app data dirs). Checked in order.
pub fn ascian_candidates() -> Vec<PathBuf> {
    let mut v = vec![];
    for var in ["APPDATA", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(var) {
            let base = PathBuf::from(base);
            if let Ok(rd) = std::fs::read_dir(&base) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if name.contains("ascian") {
                        if let Ok(inner) = std::fs::read_dir(e.path()) {
                            for f in inner.flatten() {
                                let fname = f.file_name().to_string_lossy().to_lowercase();
                                if fname.ends_with(".db") || fname.ends_with(".sqlite") || fname.ends_with(".sqlite3") {
                                    v.push(f.path());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    v
}

impl AscianSource {
    pub fn open(path: &Path, world_id: u32, mapping: Option<AscianMapping>) -> Result<AscianSource> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| format!("cannot open Ascian database {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(3))?;
        let mapping = match mapping {
            Some(m) if m.custom_sql.is_some() || m.listings.is_some() || m.sales.is_some() => m,
            _ => Self::inspect_conn(&conn, path)?.detected,
        };
        if mapping.custom_sql.is_none() && mapping.listings.is_none() && mapping.sales.is_none() {
            bail!("could not find listing or sale tables in {}; set a custom query in Settings", path.display());
        }
        Ok(AscianSource { conn, mapping, world_id, path: path.to_path_buf() })
    }

    pub fn inspect(path: &Path) -> Result<SchemaReport> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::inspect_conn(&conn, path)
    }

    fn inspect_conn(conn: &Connection, path: &Path) -> Result<SchemaReport> {
        let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
        let names: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut tables = vec![];
        for n in &names {
            let mut p = conn.prepare(&format!("PRAGMA table_info({})", quote(n)))?;
            let cols: Vec<String> = p.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
            tables.push((n.clone(), cols));
        }
        let mut notes = vec![];
        let detect = |kind: &str, keys: &[&str]| -> Option<TableMap> {
            let mut best: Option<(i32, TableMap)> = None;
            for (t, cols) in &tables {
                let tl = t.to_lowercase();
                let name_score = if keys.iter().any(|k| tl.contains(k)) { 2 } else { 0 };
                let item = pick(cols, &["item_id", "itemid", "item"]);
                let price = pick(cols, &["price_per_unit", "priceperunit", "unit_price", "price"]);
                let (Some(item), Some(price)) = (item, price) else { continue };
                let tm = TableMap {
                    table: t.clone(),
                    item,
                    price,
                    world: pick(cols, &["world_id", "worldid", "world"]),
                    hq: pick(cols, &["hq", "is_hq", "ishq"]),
                    quantity: pick(cols, &["quantity", "qty"]),
                    time: pick(cols, &["timestamp", "sold_at", "sale_time", "ts", "time", "last_review_time", "updated_at", "fetched_at"]),
                };
                let score = name_score + tm.world.is_some() as i32 + tm.hq.is_some() as i32 + if kind == "sales" { tm.time.is_some() as i32 * 2 } else { 0 };
                if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                    best = Some((score, tm));
                }
            }
            best.filter(|(s, _)| *s >= 2).map(|(_, t)| t)
        };
        let listings = detect("listings", &["listing"]);
        let sales = detect("sales", &["sale", "history"]).filter(|s| listings.as_ref().map(|l| l.table != s.table).unwrap_or(true));
        if listings.is_none() {
            notes.push("no listings-like table found".into());
        }
        if sales.is_none() {
            notes.push("no sales-like table found".into());
        }
        Ok(SchemaReport { path: path.display().to_string(), tables, detected: AscianMapping { listings, sales, custom_sql: None }, notes })
    }

    fn one(&self, item: u32) -> Result<Price> {
        let mut p = Price { item, marketable: false, source: "Ascian".into(), ..Default::default() };
        if let Some(sql) = &self.mapping.custom_sql {
            let row = self
                .conn
                .query_row(sql, [item], |r| Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, Option<f64>>(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, Option<i64>>(3)?)))
                .optional()?;
            if let Some((a, b, c, d)) = row {
                p.min_listing = a;
                p.dc_min_listing = a;
                p.recent_sale = b;
                p.velocity = c;
                p.updated_at = norm_ts(d.unwrap_or(0));
                p.marketable = a.is_some() || b.is_some();
            }
            return Ok(p);
        }
        if let Some(l) = &self.mapping.listings {
            let hq = l.hq.as_ref().map(|h| format!(" AND ({} = 0 OR {} IS NULL)", quote(h), quote(h))).unwrap_or_default();
            let base = format!("SELECT MIN({}) FROM {} WHERE {} = ?1{hq}", quote(&l.price), quote(&l.table), quote(&l.item));
            p.dc_min_listing = self.conn.query_row(&base, [item], |r| r.get::<_, Option<f64>>(0))?;
            p.min_listing = match &l.world {
                Some(w) => self
                    .conn
                    .query_row(&format!("{base} AND {} = ?2", quote(w)), rusqlite::params![item, self.world_id], |r| r.get::<_, Option<f64>>(0))
                    .unwrap_or(None)
                    .or(p.dc_min_listing),
                None => p.dc_min_listing,
            };
            if let Some(t) = &l.time {
                let ts: Option<i64> = self.conn.query_row(&format!("SELECT MAX({}) FROM {} WHERE {} = ?1", quote(t), quote(&l.table), quote(&l.item)), [item], |r| r.get(0)).unwrap_or(None);
                p.updated_at = p.updated_at.max(norm_ts(ts.unwrap_or(0)));
            }
        }
        if let Some(s) = &self.mapping.sales {
            if let Some(t) = &s.time {
                // Detect ms vs s from the newest row.
                let newest: Option<i64> = self.conn.query_row(&format!("SELECT MAX({}) FROM {}", quote(t), quote(&s.table)), [], |r| r.get(0)).unwrap_or(None);
                let ms = newest.map(|n| n > 100_000_000_000).unwrap_or(false);
                let since = (now() - 7 * 86400) * if ms { 1000 } else { 1 };
                let mut st = self.conn.prepare(&format!(
                    "SELECT {}, {} FROM {} WHERE {} = ?1 AND {} >= ?2",
                    quote(&s.price),
                    s.quantity.as_ref().map(|q| quote(q)).unwrap_or_else(|| "1".into()),
                    quote(&s.table),
                    quote(&s.item),
                    quote(t)
                ))?;
                let rows: Vec<(f64, f64)> = st.query_map(rusqlite::params![item, since], |r| Ok((r.get::<_, f64>(0)?, r.get::<_, f64>(1).unwrap_or(1.0))))?.filter_map(|x| x.ok()).collect();
                if !rows.is_empty() {
                    let mut prices: Vec<f64> = rows.iter().map(|r| r.0).collect();
                    prices.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    p.recent_sale = Some(prices[prices.len() / 2]);
                    p.velocity = Some(rows.iter().map(|r| r.1).sum::<f64>() / 7.0);
                } else {
                    p.velocity = Some(0.0);
                }
                let ts: Option<i64> = self.conn.query_row(&format!("SELECT MAX({}) FROM {} WHERE {} = ?1", quote(t), quote(&s.table), quote(&s.item)), [item], |r| r.get(0)).unwrap_or(None);
                p.updated_at = p.updated_at.max(norm_ts(ts.unwrap_or(0)));
            }
        }
        p.marketable = p.min_listing.is_some() || p.recent_sale.is_some();
        Ok(p)
    }
}

impl PriceSource for AscianSource {
    fn name(&self) -> String {
        format!("Ascian ({})", self.path.display())
    }
    fn prices(&mut self, items: &[u32]) -> Result<HashMap<u32, Price>> {
        let mut out = HashMap::new();
        for i in items {
            out.insert(*i, self.one(*i)?);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Universalis (direct fallback) with a small SQLite cache
// ---------------------------------------------------------------------------

pub struct PriceCache {
    conn: Connection,
}

impl PriceCache {
    pub fn open(path: &Path) -> Result<PriceCache> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).ok();
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS price (item INTEGER PRIMARY KEY, json TEXT NOT NULL, fetched_at INTEGER NOT NULL);")?;
        Ok(PriceCache { conn })
    }
    pub fn get(&self, item: u32) -> Option<(Price, i64)> {
        self.conn
            .query_row("SELECT json, fetched_at FROM price WHERE item = ?1", [item], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .ok()
            .and_then(|(j, t)| serde_json::from_str(&j).ok().map(|p| (p, t)))
    }
    pub fn put(&self, p: &Price, fetched_at: i64) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO price (item, json, fetched_at) VALUES (?1, ?2, ?3)", rusqlite::params![p.item, serde_json::to_string(p)?, fetched_at])?;
        Ok(())
    }
}

pub struct UniversalisSource {
    pub world: String,
    pub cache: Option<PriceCache>,
    pub force: bool,
    client: reqwest::blocking::Client,
}

impl UniversalisSource {
    pub fn new(world: &str, cache: Option<PriceCache>) -> Result<UniversalisSource> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("RedWingsEnterprise/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .gzip(true)
            .build()?;
        Ok(UniversalisSource { world: world.to_string(), cache, force: false, client })
    }

    fn fetch_chunk(&self, ids: &[u32]) -> Result<Vec<Price>> {
        let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let url = format!("https://universalis.app/api/v2/aggregated/{}/{}", self.world, list);
        let mut last = None;
        for attempt in 0..4 {
            match self.client.get(&url).send() {
                Ok(r) if r.status().is_success() => {
                    let v: serde_json::Value = r.json()?;
                    return Ok(parse_aggregated(&v, ids));
                }
                Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => last = Some(anyhow!("Universalis HTTP {}", r.status())),
                // A lone unmarketable id comes back as 400/404 instead of failedItems.
                Ok(r) if matches!(r.status().as_u16(), 400 | 404) => {
                    if ids.len() == 1 {
                        return Ok(vec![Price { item: ids[0], marketable: false, updated_at: now(), source: "Universalis".into(), ..Default::default() }]);
                    }
                    let (a, b) = ids.split_at(ids.len() / 2);
                    let mut out = self.fetch_chunk(a)?;
                    out.extend(self.fetch_chunk(b)?);
                    return Ok(out);
                }
                Ok(r) => bail!("Universalis HTTP {} for {url}", r.status()),
                Err(e) => last = Some(e.into()),
            }
            std::thread::sleep(Duration::from_millis(400 * (1 << attempt)));
        }
        Err(last.unwrap_or_else(|| anyhow!("Universalis request failed")))
    }
}

fn price_at(v: &serde_json::Value, scope: &str) -> Option<f64> {
    v[scope]["price"].as_f64()
}

/// Parse the /aggregated response. Items in failedItems come back as not marketable.
pub fn parse_aggregated(v: &serde_json::Value, ids: &[u32]) -> Vec<Price> {
    let t = now();
    let mut out: HashMap<u32, Price> = ids.iter().map(|i| (*i, Price { item: *i, marketable: false, updated_at: t, source: "Universalis".into(), ..Default::default() })).collect();
    for r in v["results"].as_array().cloned().unwrap_or_default() {
        let id = r["itemId"].as_u64().unwrap_or(0) as u32;
        let nq = &r["nq"];
        let ml = &nq["minListing"];
        let rp = &nq["recentPurchase"];
        let vel = &nq["dailySaleVelocity"];
        let upload = r["worldUploadTimes"].as_array().and_then(|a| a.iter().filter_map(|w| w["timestamp"].as_i64()).max()).map(norm_ts).unwrap_or(t);
        let p = Price {
            item: id,
            min_listing: price_at(ml, "world").or_else(|| price_at(ml, "dc")),
            dc_min_listing: price_at(ml, "dc"),
            recent_sale: price_at(rp, "world").or_else(|| price_at(rp, "dc")),
            velocity: vel["world"]["quantity"].as_f64().or_else(|| vel["dc"]["quantity"].as_f64()),
            updated_at: upload,
            marketable: true,
            source: "Universalis".into(),
        };
        out.insert(id, p);
    }
    out.into_values().collect()
}

impl PriceSource for UniversalisSource {
    fn name(&self) -> String {
        format!("Universalis ({})", self.world)
    }
    fn prices(&mut self, items: &[u32]) -> Result<HashMap<u32, Price>> {
        let t = now();
        let mut out = HashMap::new();
        let mut need = vec![];
        for i in items {
            match self.cache.as_ref().and_then(|c| c.get(*i)) {
                Some((p, fetched)) if !self.force && t - fetched < STALE_SECS => {
                    out.insert(*i, p);
                }
                _ => need.push(*i),
            }
        }
        for chunk in need.chunks(100) {
            for p in self.fetch_chunk(chunk)? {
                if let Some(c) = &self.cache {
                    c.put(&p, t).ok();
                }
                out.insert(p.item, p);
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Valuation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum PriceStat {
    #[default]
    MinListing,
    RecentSale,
    /// Lower of min listing and recent sale (conservative).
    Lower,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Valuation {
    pub use_market: bool,
    pub stat: PriceStat,
    /// Marketboard tax percent applied to market sales (Cactuar: 5 in the main cities, 3 elsewhere).
    pub tax_pct: f64,
    /// Below this many units sold per day (or no sales data), market value is cut by `thin_market_haircut`.
    pub min_velocity: f64,
    pub thin_market_haircut: f64,
    /// Ignore prices older than this many seconds (Ascian rule: 24 h).
    pub max_age_secs: i64,
}

impl Default for Valuation {
    fn default() -> Self {
        Valuation { use_market: true, stat: PriceStat::MinListing, tax_pct: 5.0, min_velocity: 1.0, thin_market_haircut: 0.5, max_age_secs: STALE_SECS }
    }
}

/// Gil per unit: the better of the NPC vendor price and the after-tax market price.
pub fn price_value(vendor: u32, price: Option<&Price>, val: &Valuation, now_s: i64) -> f64 {
    let vendor = vendor as f64;
    if !val.use_market {
        return vendor;
    }
    let Some(p) = price.filter(|p| p.marketable && (val.max_age_secs <= 0 || now_s - p.updated_at <= val.max_age_secs)) else { return vendor };
    let m = match val.stat {
        PriceStat::MinListing => p.min_listing.or(p.recent_sale),
        PriceStat::RecentSale => p.recent_sale.or(p.min_listing),
        PriceStat::Lower => match (p.min_listing, p.recent_sale) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        },
    };
    let Some(mut m) = m else { return vendor };
    m *= 1.0 - val.tax_pct / 100.0;
    // No recorded sales counts as a thin market too.
    if p.velocity.unwrap_or(0.0) < val.min_velocity {
        m *= val.thin_market_haircut;
    }
    m.max(vendor)
}
