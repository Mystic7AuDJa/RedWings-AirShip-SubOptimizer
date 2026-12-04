//! Game data model. Everything here is filled from XIVAPI v2 sheets plus the
//! two community tables (breakpoints, unlocks) and the community loot dataset.
//! Nothing in this module is hand-typed game data.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The five vessel stats, in the order the game sheets list them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stats {
    pub surveillance: i32,
    pub retrieval: i32,
    pub speed: i32,
    pub range: i32,
    pub favor: i32,
}

impl Stats {
    pub fn add(self, o: Stats) -> Stats {
        Stats {
            surveillance: self.surveillance + o.surveillance,
            retrieval: self.retrieval + o.retrieval,
            speed: self.speed + o.speed,
            range: self.range + o.range,
            favor: self.favor + o.favor,
        }
    }

    /// True when every stat of `self` is >= the matching stat of `o`.
    pub fn dominates(&self, o: &Stats) -> bool {
        self.surveillance >= o.surveillance
            && self.retrieval >= o.retrieval
            && self.speed >= o.speed
            && self.range >= o.range
            && self.favor >= o.favor
    }
}

/// Per-sector stat thresholds (community table, SubmarineTracker Data/Sectors.cs).
/// Field order matches the C# record: Breakpoint(T2, T3, Normal, Optimal, Favor).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub t2: i32,
    pub t3: i32,
    pub normal: i32,
    pub optimal: i32,
    pub favor: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubMap {
    pub id: u32,
    pub name: String,
    /// Row id of the map's StartingPoint sector.
    pub start: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubSector {
    pub id: u32,
    pub map: u32,
    /// Sheet `Destination`, e.g. "the Wreckage of Discovery I (O)".
    pub name: String,
    /// Sheet `Location`, e.g. "O".
    pub letter: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub exp: u32,
    pub survey_min: u32,
    pub survey_distance: u32,
    pub rank_req: u32,
    pub tanks: u32,
    pub stars: u32,
    pub starting_point: bool,
    #[serde(default)]
    pub breakpoint: Option<Breakpoint>,
    /// Parent sector whose survey unlocks this one (None = available from the start).
    #[serde(default)]
    pub unlocked_from: Option<u32>,
    /// Surveying this sector unlocks another submarine slot.
    #[serde(default)]
    pub unlocks_slot: bool,
    /// Surveying this sector unlocks the next map.
    #[serde(default)]
    pub unlocks_map: bool,
    /// SubmarineTracker "Main" flag: appears to mark the main progression line.
    #[serde(default)]
    pub main_line: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubSlot {
    Hull,
    Stern,
    Bow,
    Bridge,
}

impl SubSlot {
    pub const ALL: [SubSlot; 4] = [SubSlot::Hull, SubSlot::Stern, SubSlot::Bow, SubSlot::Bridge];
    /// Sheet `Slot` column value: 0 Hull, 1 Stern, 2 Bow, 3 Bridge.
    pub fn from_sheet(v: u32) -> Option<SubSlot> {
        match v {
            0 => Some(SubSlot::Hull),
            1 => Some(SubSlot::Stern),
            2 => Some(SubSlot::Bow),
            3 => Some(SubSlot::Bridge),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SubSlot::Hull => "Hull",
            SubSlot::Stern => "Stern",
            SubSlot::Bow => "Bow",
            SubSlot::Bridge => "Bridge",
        }
    }
}

/// Submarine part classes in row order. Row ids 1..=40: class = (row-1)/4,
/// position inside the block = Bow, Bridge, Hull, Stern.
pub const SUB_CLASS_LETTERS: [&str; 10] = ["S", "U", "W", "C", "Y", "S+", "U+", "W+", "C+", "Y+"];
pub const SUB_CLASS_NAMES: [&str; 10] = [
    "Shark",
    "Unkiu",
    "Whale",
    "Coelacanth",
    "Syldra",
    "Modified Shark",
    "Modified Unkiu",
    "Modified Whale",
    "Modified Coelacanth",
    "Modified Syldra",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubPart {
    /// SubmarinePart row id (1..=40).
    pub row: u32,
    /// 0..=9 index into SUB_CLASS_LETTERS / SUB_CLASS_NAMES.
    pub class_index: u32,
    pub slot: SubSlot,
    pub rank: u32,
    pub components: u32,
    pub repair_materials: u32,
    pub stats: Stats,
    /// Item id of the part (Item.FilterGroup 36, AdditionalData -> this row).
    pub item_id: u32,
    pub name: String,
}

impl SubPart {
    pub fn letter(&self) -> &'static str {
        SUB_CLASS_LETTERS[self.class_index as usize]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankRow {
    pub rank: u32,
    pub exp_to_next: u64,
    pub capacity: u32,
    pub bonus: Stats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirSector {
    pub id: u32,
    pub name: String,
    pub short_name: String,
    pub x: i32,
    pub y: i32,
    pub exp: u32,
    pub survey_min: u32,
    pub survey_distance: u32,
    pub rank_req: u32,
    pub surveillance_req: u32,
    pub tanks: u32,
    pub passengers: bool,
    /// Parent sector whose voyage can discover this one (community chart; None = available at start).
    #[serde(default)]
    pub unlocked_from: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AirSlot {
    Hull,
    Rigging,
    Forecastle,
    Aftcastle,
}

impl AirSlot {
    pub const ALL: [AirSlot; 4] = [AirSlot::Hull, AirSlot::Rigging, AirSlot::Forecastle, AirSlot::Aftcastle];
    pub fn from_sheet(v: u32) -> Option<AirSlot> {
        match v {
            0 => Some(AirSlot::Hull),
            1 => Some(AirSlot::Rigging),
            2 => Some(AirSlot::Forecastle),
            3 => Some(AirSlot::Aftcastle),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirPart {
    pub row: u32,
    pub class: u32,
    pub slot: AirSlot,
    pub rank: u32,
    pub components: u32,
    pub repair_materials: u32,
    pub stats: Stats,
    pub item_id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirLevel {
    pub rank: u32,
    pub exp_to_next: u64,
    pub capacity: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemInfo {
    pub id: u32,
    pub name: String,
    /// Item.PriceLow: the NPC vendor sell price by community convention.
    pub vendor_price: u32,
    pub untradable: bool,
}

/// Everything the planner needs from game sheets, keyed by the XIVAPI version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameData {
    pub version_key: String,
    pub version_name: String,
    pub fetched_at: i64,
    pub sub_maps: Vec<SubMap>,
    pub sub_sectors: Vec<SubSector>,
    pub sub_parts: Vec<SubPart>,
    pub sub_ranks: Vec<RankRow>,
    pub air_sectors: Vec<AirSector>,
    pub air_parts: Vec<AirPart>,
    pub air_levels: Vec<AirLevel>,
    pub items: HashMap<u32, ItemInfo>,
    /// Items seen per airship sector (Teamcraft voyage-sources.json). Membership only, no rates.
    #[serde(default)]
    pub air_loot: HashMap<u32, Vec<u32>>,
    /// Provenance notes shown in the UI.
    #[serde(default)]
    pub sources: Vec<String>,
}

pub const CERULEUM_TANK: u32 = 10155;
pub const MAGITEK_REPAIR_MATERIALS: u32 = 10373;

impl GameData {
    pub fn sector(&self, id: u32) -> Option<&SubSector> {
        // Sector ids are dense and sorted; fall back to a scan if not.
        self.sub_sectors
            .get(id as usize)
            .filter(|s| s.id == id)
            .or_else(|| self.sub_sectors.iter().find(|s| s.id == id))
    }

    pub fn map_start(&self, map: u32) -> Option<&SubSector> {
        self.sub_maps.iter().find(|m| m.id == map).and_then(|m| self.sector(m.start))
    }

    pub fn part(&self, row: u32) -> Option<&SubPart> {
        self.sub_parts
            .get((row as usize).wrapping_sub(1))
            .filter(|p| p.row == row)
            .or_else(|| self.sub_parts.iter().find(|p| p.row == row))
    }

    pub fn part_by(&self, class_index: u32, slot: SubSlot) -> Option<&SubPart> {
        self.sub_parts.iter().find(|p| p.class_index == class_index && p.slot == slot)
    }

    pub fn rank(&self, rank: u32) -> Option<&RankRow> {
        self.sub_ranks.iter().find(|r| r.rank == rank)
    }

    /// Highest rank whose row has a capacity (SubmarineTracker's LastRank).
    pub fn last_rank(&self) -> u32 {
        self.sub_ranks.iter().filter(|r| r.capacity > 0).map(|r| r.rank).max().unwrap_or(1)
    }

    /// Real (non-start) sectors of a map.
    pub fn map_sectors(&self, map: u32) -> impl Iterator<Item = &SubSector> {
        self.sub_sectors.iter().filter(move |s| s.map == map && !s.starting_point)
    }

    /// Chain of sectors (root first) needed to unlock `id`.
    pub fn unlock_path(&self, id: u32) -> Vec<u32> {
        let mut path = vec![];
        let mut cur = Some(id);
        let mut guard = 0;
        while let Some(c) = cur {
            path.push(c);
            cur = self.sector(c).and_then(|s| s.unlocked_from);
            guard += 1;
            if guard > 400 {
                break;
            }
        }
        path.reverse();
        path
    }
}

// ---------------------------------------------------------------------------
// Loot dataset (Infiziert90/FFXIVGachaSpreadsheet Submarines.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PoolStats {
    /// Records where the build was below T2 / between T2 and T3 / at or above T3.
    pub min: u64,
    pub mid: u64,
    pub high: u64,
    /// Retrieval outcome counts (Low = Poor).
    pub low: u64,
    pub normal: u64,
    pub optimal: u64,
    pub favor: u64,
    pub double_dips: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reward {
    pub item: u32,
    /// Records where this item was the primary reward.
    pub amount: u64,
    /// Sum of quantities over those records.
    pub total: u64,
    /// Observed [min, max] quantity per retrieval tier: Poor, Normal, Optimal. [0,0] = unseen.
    pub minmax: [[u32; 2]; 3],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pool {
    pub records: u64,
    pub rewards: Vec<Reward>,
    pub stats: PoolStats,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SectorLoot {
    pub id: u32,
    pub records: u64,
    /// Tier1, Tier2, Tier3.
    pub pools: [Pool; 3],
    #[serde(default)]
    pub unlocked_from: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LootData {
    pub processed_id: u64,
    pub total_records: u64,
    pub fetched_at: i64,
    pub sha256: String,
    pub sectors: HashMap<u32, SectorLoot>,
}
