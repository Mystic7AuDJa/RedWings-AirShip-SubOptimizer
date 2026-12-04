//! Submarine builds: four part rows plus a rank.

use crate::model::{GameData, Stats, SubSlot, SUB_CLASS_LETTERS};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SubBuild {
    pub rank: u32,
    /// SubmarinePart row ids.
    pub hull: u32,
    pub stern: u32,
    pub bow: u32,
    pub bridge: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildInfo {
    pub build: SubBuild,
    pub code: String,
    pub stats: Stats,
    pub components: u32,
    pub capacity: u32,
    pub repair_materials: u32,
    pub highest_part_rank: u32,
    pub part_ranks: [u32; 4],
    pub part_items: [u32; 4],
    pub valid: bool,
    pub problems: Vec<String>,
}

impl SubBuild {
    pub fn rows(&self) -> [u32; 4] {
        [self.hull, self.stern, self.bow, self.bridge]
    }

    /// Build from class indices (0..=9) in hull, stern, bow, bridge order.
    pub fn from_classes(gd: &GameData, rank: u32, classes: [u32; 4]) -> Option<SubBuild> {
        let row = |c: u32, s: SubSlot| gd.part_by(c, s).map(|p| p.row);
        Some(SubBuild {
            rank,
            hull: row(classes[0], SubSlot::Hull)?,
            stern: row(classes[1], SubSlot::Stern)?,
            bow: row(classes[2], SubSlot::Bow)?,
            bridge: row(classes[3], SubSlot::Bridge)?,
        })
    }

    pub fn classes(&self, gd: &GameData) -> Option<[u32; 4]> {
        let c = |r: u32| gd.part(r).map(|p| p.class_index);
        Some([c(self.hull)?, c(self.stern)?, c(self.bow)?, c(self.bridge)?])
    }

    /// Community letter code, hull-stern-bow-bridge, e.g. "WSUC" or "W+S+U+C+".
    pub fn code(&self, gd: &GameData) -> String {
        match self.classes(gd) {
            Some(cs) => cs.iter().map(|c| SUB_CLASS_LETTERS[*c as usize]).collect(),
            None => "????".into(),
        }
    }

    pub fn stats(&self, gd: &GameData) -> Stats {
        let mut st = rank_bonus(gd, self.rank);
        for r in self.rows() {
            if let Some(p) = gd.part(r) {
                st = st.add(p.stats);
            }
        }
        st
    }

    pub fn info(&self, gd: &GameData) -> BuildInfo {
        let mut problems = vec![];
        let parts: Vec<_> = self.rows().iter().map(|r| gd.part(*r)).collect();
        let mut components = 0;
        let mut repair = 0;
        let mut highest = 0;
        let mut ranks = [0u32; 4];
        let mut items = [0u32; 4];
        for (i, (p, slot)) in parts.iter().zip(SubSlot::ALL).enumerate() {
            match p {
                Some(p) => {
                    if p.slot != slot {
                        problems.push(format!("{} row {} is a {} part", slot.label(), p.row, p.slot.label()));
                    }
                    components += p.components;
                    repair += p.repair_materials;
                    highest = highest.max(p.rank);
                    ranks[i] = p.rank;
                    items[i] = p.item_id;
                }
                None => problems.push(format!("{} part missing", slot.label())),
            }
        }
        let capacity = gd.rank(self.rank).map(|r| r.capacity).unwrap_or(0);
        if components > capacity {
            problems.push(format!("needs {components} component capacity, rank {} has {capacity}", self.rank));
        }
        if highest > self.rank {
            problems.push(format!("a part needs rank {highest}"));
        }
        BuildInfo {
            build: *self,
            code: self.code(gd),
            stats: self.stats(gd),
            components,
            capacity,
            repair_materials: repair,
            highest_part_rank: highest,
            part_ranks: ranks,
            part_items: items,
            valid: problems.is_empty(),
            problems,
        }
    }
}

/// Rank stat bonus. Above the last sheet rank SubmarineTracker extrapolates +1 per rank.
pub fn rank_bonus(gd: &GameData, rank: u32) -> Stats {
    if let Some(r) = gd.rank(rank) {
        if r.capacity > 0 {
            return r.bonus;
        }
    }
    let last = gd.last_rank();
    match gd.rank(last) {
        Some(l) if rank > last => {
            let d = (rank - last) as i32;
            Stats {
                surveillance: l.bonus.surveillance + d,
                retrieval: l.bonus.retrieval + d,
                speed: l.bonus.speed + d,
                range: l.bonus.range + d,
                favor: l.bonus.favor + d,
            }
        }
        _ => Stats::default(),
    }
}

/// Parse a build code. Accepts letter codes ("WSUC", "W+S+U+C+", "SSUC++" = all modified)
/// and Estelle-style digit codes ("3124", with "改" or "+" after a digit for modified).
pub fn parse_code(code: &str) -> Option<[u32; 4]> {
    let code = code.trim().to_uppercase().replace(' ', "");
    let (body, all_mod) = match code.strip_suffix("++") {
        Some(b) if !b.contains('+') => (b.to_string(), true),
        _ => (code.clone(), false),
    };
    let mut out = vec![];
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let base = match chars[i] {
            'S' | '1' => 0,
            'U' | '2' => 1,
            'W' | '3' => 2,
            'C' | '4' => 3,
            'Y' | '5' => 4,
            _ => return None,
        };
        let mut modded = all_mod;
        if i + 1 < chars.len() && (chars[i + 1] == '+' || chars[i + 1] == '改') {
            modded = true;
            i += 1;
        }
        out.push(if modded { base + 5 } else { base });
        i += 1;
    }
    if out.len() != 4 {
        return None;
    }
    Some([out[0], out[1], out[2], out[3]])
}

/// Every buildable combination at a rank (10^4 before filtering).
pub fn all_builds(gd: &GameData, rank: u32, allow_modified: bool, owned: Option<&dyn Fn(u32) -> bool>) -> Vec<SubBuild> {
    let capacity = gd.rank(rank).map(|r| r.capacity).unwrap_or(0);
    let by_slot = |slot: SubSlot| -> Vec<&crate::model::SubPart> {
        gd.sub_parts
            .iter()
            .filter(|p| p.slot == slot && p.rank <= rank && (allow_modified || p.class_index < 5))
            .filter(|p| owned.map(|f| f(p.item_id)).unwrap_or(true))
            .collect()
    };
    let (h, s, b, r) = (by_slot(SubSlot::Hull), by_slot(SubSlot::Stern), by_slot(SubSlot::Bow), by_slot(SubSlot::Bridge));
    let mut out = Vec::with_capacity(h.len() * s.len() * b.len() * r.len());
    for ph in &h {
        for ps in &s {
            for pb in &b {
                for pr in &r {
                    if ph.components + ps.components + pb.components + pr.components > capacity {
                        continue;
                    }
                    out.push(SubBuild { rank, hull: ph.row, stern: ps.row, bow: pb.row, bridge: pr.row });
                }
            }
        }
    }
    out
}
