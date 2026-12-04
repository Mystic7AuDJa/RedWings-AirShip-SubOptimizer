//! Ascian adapter against a synthetic database shaped like a typical listings/sales store.
use rw_prices::*;

#[test]
fn detects_tables_and_prices() {
    let dir = std::env::temp_dir().join(format!("rw-ascian-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ascian.db");
    let _ = std::fs::remove_file(&path);
    let c = rusqlite::Connection::open(&path).unwrap();
    let now = now();
    c.execute_batch(&format!(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE listings (listing_id TEXT, item_id INTEGER, world_id INTEGER, price_per_unit INTEGER, quantity INTEGER, hq INTEGER, last_review_time INTEGER);
         CREATE TABLE sales (item_id INTEGER, world_id INTEGER, price_per_unit INTEGER, quantity INTEGER, hq INTEGER, timestamp INTEGER);
         INSERT INTO listings VALUES ('a', 38580, 79, 529900, 1, 0, {now});
         INSERT INTO listings VALUES ('b', 38580, 54, 429999, 1, 0, {now});
         INSERT INTO listings VALUES ('c', 38580, 79, 400000, 1, 1, {now});
         INSERT INTO sales VALUES (38580, 79, 420000, 1, 0, {t1});
         INSERT INTO sales VALUES (38580, 63, 430000, 2, 0, {t2});
         INSERT INTO sales VALUES (38580, 63, 999999, 1, 0, {old});",
        t1 = now - 3600,
        t2 = now - 86400,
        old = now - 40 * 86400
    ))
    .unwrap();
    drop(c);

    let report = AscianSource::inspect(&path).unwrap();
    let l = report.detected.listings.clone().expect("listings detected");
    assert_eq!(l.table, "listings");
    assert_eq!(l.price, "price_per_unit");
    assert_eq!(l.world.as_deref(), Some("world_id"));
    let s = report.detected.sales.clone().expect("sales detected");
    assert_eq!(s.table, "sales");
    assert_eq!(s.time.as_deref(), Some("timestamp"));

    let mut src = AscianSource::open(&path, 79, None).unwrap();
    let p = src.prices(&[38580, 1]).unwrap();
    let ivy = &p[&38580];
    assert_eq!(ivy.min_listing, Some(529900.0)); // Cactuar NQ only (HQ 400k ignored)
    assert_eq!(ivy.dc_min_listing, Some(429999.0));
    assert_eq!(ivy.recent_sale, Some(430000.0)); // median of the last 7 days, 40-day-old sale ignored
    assert!((ivy.velocity.unwrap() - 3.0 / 7.0).abs() < 1e-9);
    assert!(ivy.marketable);
    assert!(!p[&1].marketable);

    // Valuation: max(vendor, market after 5% tax); thin market (< 1/day) halves it.
    let v = price_value(60, Some(ivy), &Valuation::default(), now);
    assert!((v - 529900.0 * 0.95 * 0.5).abs() < 1e-6, "{v}");
    let vendor_only = price_value(34500, None, &Valuation::default(), now);
    assert_eq!(vendor_only, 34500.0);

    // Custom SQL override.
    let m = AscianMapping { custom_sql: Some("SELECT MIN(price_per_unit), NULL, 5.0, MAX(last_review_time) FROM listings WHERE item_id = ?1".into()), ..Default::default() };
    let mut src = AscianSource::open(&path, 79, Some(m)).unwrap();
    let p = src.prices(&[38580]).unwrap();
    assert_eq!(p[&38580].min_listing, Some(400000.0));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn parses_universalis_aggregated() {
    let v: serde_json::Value = serde_json::from_str(
        r#"{"results":[{"itemId":10373,"nq":{"minListing":{"world":{"price":1700},"dc":{"price":1685,"worldId":57}},"recentPurchase":{"world":{"price":1500,"timestamp":1795800000000}},"dailySaleVelocity":{"dc":{"quantity":54080.3}}},"hq":{},"worldUploadTimes":[{"worldId":79,"timestamp":1795801000000}]}],"failedItems":[22504]}"#,
    )
    .unwrap();
    let out = parse_aggregated(&v, &[10373, 22504]);
    let kit = out.iter().find(|p| p.item == 10373).unwrap();
    assert_eq!(kit.min_listing, Some(1700.0));
    assert_eq!(kit.dc_min_listing, Some(1685.0));
    assert_eq!(kit.updated_at, 1795801000);
    let jewel = out.iter().find(|p| p.item == 22504).unwrap();
    assert!(!jewel.marketable);
}
