//! Expected loot value per sector from the community loot dataset.
//!
//! Model (research memo §7.2):
//! * The build's Surveillance against the sector's T2/T3 breakpoint picks a capability
//!   bucket (Min, Mid, High). The dataset gives how often each bucket landed in the
//!   Tier1/2/3 pool, so the tier is random even for a T3-capable build.
//! * Retrieval against Normal/Optimal picks the quantity tier; we use the midpoint of the
//!   observed MinMax range for that tier, falling back to the overall mean quantity.
//! * Favor at or above the Favor breakpoint allows a second ("double dip") reward. The
//!   dataset only counts how often that happened, not what dropped, so the second reward
//!   is assumed to follow the same pool. That makes it an estimate, reported separately.

use crate::model::{Breakpoint, LootData, Pool, SectorLoot, Stats, SubSector};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurvBucket {
    Min,
    Mid,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RetTier {
    Poor,
    Normal,
    Optimal,
}

pub fn surv_bucket(bp: &Breakpoint, surv: i32) -> SurvBucket {
    if surv >= bp.t3 {
        SurvBucket::High
    } else if surv >= bp.t2 {
        SurvBucket::Mid
    } else {
        SurvBucket::Min
    }
}

pub fn ret_tier(bp: &Breakpoint, ret: i32) -> RetTier {
    if ret >= bp.optimal {
        RetTier::Optimal
    } else if ret >= bp.normal {
        RetTier::Normal
    } else {
        RetTier::Poor
    }
}

fn bucket_count(p: &Pool, b: SurvBucket) -> u64 {
    match b {
        SurvBucket::Min => p.stats.min,
        SurvBucket::Mid => p.stats.mid,
        SurvBucket::High => p.stats.high,
    }
}

/// P(tier | bucket) for tiers 1..3. Falls back to lower buckets when a bucket has no data.
pub fn tier_probabilities(loot: &SectorLoot, bucket: SurvBucket) -> [f64; 3] {
    let order = match bucket {
        SurvBucket::High => vec![SurvBucket::High, SurvBucket::Mid, SurvBucket::Min],
        SurvBucket::Mid => vec![SurvBucket::Mid, SurvBucket::Min],
        SurvBucket::Min => vec![SurvBucket::Min],
    };
    for b in order {
        let counts: Vec<u64> = loot.pools.iter().map(|p| bucket_count(p, b)).collect();
        let sum: u64 = counts.iter().sum();
        if sum > 0 {
            return [counts[0] as f64 / sum as f64, counts[1] as f64 / sum as f64, counts[2] as f64 / sum as f64];
        }
    }
    // No bucket data at all: use raw pool sizes.
    let sum: u64 = loot.pools.iter().map(|p| p.records).sum();
    if sum == 0 {
        return [0.0; 3];
    }
    let r = |i: usize| loot.pools[i].records as f64 / sum as f64;
    [r(0), r(1), r(2)]
}

/// Expected quantity of one reward at a retrieval tier.
pub fn expected_quantity(r: &crate::model::Reward, tier: RetTier) -> f64 {
    let idx = match tier {
        RetTier::Poor => 0,
        RetTier::Normal => 1,
        RetTier::Optimal => 2,
    };
    let [lo, hi] = r.minmax[idx];
    if hi > 0 {
        (lo as f64 + hi as f64) / 2.0
    } else if r.amount > 0 {
        r.total as f64 / r.amount as f64
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemExpectation {
    pub item: u32,
    /// Expected units per visit (primary reward only).
    pub units: f64,
    pub unit_value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectorEv {
    pub sector: u32,
    pub bucket: SurvBucket,
    pub ret_tier: RetTier,
    pub favor_met: bool,
    pub tier_p: [f64; 3],
    /// Expected gil from the primary reward.
    pub primary: f64,
    /// Expected gil from the favor second reward (estimate; 0 if favor not met).
    pub second: f64,
    pub items: Vec<ItemExpectation>,
    /// Records behind this estimate (sample size).
    pub records: u64,
}

impl SectorEv {
    pub fn total(&self, second_factor: f64) -> f64 {
        self.primary + self.second * second_factor
    }
}

/// Expected value of one visit to `sector` for a build with `stats`. `value(item)` is gil per unit.
pub fn sector_ev(sector: &SubSector, loot: &LootData, stats: &Stats, value: &dyn Fn(u32) -> f64) -> Option<SectorEv> {
    let sl = loot.sectors.get(&sector.id)?;
    let bp = sector.breakpoint.unwrap_or_default();
    let bucket = surv_bucket(&bp, stats.surveillance);
    let rt = ret_tier(&bp, stats.retrieval);
    let favor_met = sector.breakpoint.is_some() && stats.favor >= bp.favor;
    let tp = tier_probabilities(sl, bucket);
    let mut primary = 0.0;
    let mut second = 0.0;
    let mut items: Vec<ItemExpectation> = vec![];
    for (t, pool) in sl.pools.iter().enumerate() {
        if pool.records == 0 || tp[t] == 0.0 {
            continue;
        }
        let mut pool_value = 0.0;
        for r in &pool.rewards {
            let w = r.amount as f64 / pool.records as f64;
            let q = expected_quantity(r, rt);
            let v = value(r.item);
            pool_value += w * q * v;
            let units = tp[t] * w * q;
            match items.iter_mut().find(|i| i.item == r.item) {
                Some(e) => e.units += units,
                None => items.push(ItemExpectation { item: r.item, units, unit_value: v }),
            }
        }
        primary += tp[t] * pool_value;
        if favor_met {
            let dd = pool.stats.double_dips as f64 / pool.records as f64;
            second += tp[t] * dd * pool_value;
        }
    }
    items.sort_by(|a, b| (b.units * b.unit_value).partial_cmp(&(a.units * a.unit_value)).unwrap_or(std::cmp::Ordering::Equal));
    Some(SectorEv { sector: sector.id, bucket, ret_tier: rt, favor_met, tier_p: tp, primary, second, items, records: sl.records })
}

/// All item ids that appear anywhere in the dataset.
pub fn all_loot_items(loot: &LootData) -> Vec<u32> {
    let mut v: Vec<u32> = loot.sectors.values().flat_map(|s| s.pools.iter().flat_map(|p| p.rewards.iter().map(|r| r.item))).collect();
    v.sort_unstable();
    v.dedup();
    v
}
