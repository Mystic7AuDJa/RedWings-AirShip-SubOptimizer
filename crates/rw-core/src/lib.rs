//! Red Wings: Enterprise v2 core.
//!
//! Pure logic, no I/O: the game data model, voyage formulas, build stats, loot
//! expected value and the route/build optimizer. Data comes from `rw-data`, prices
//! from `rw-prices`.

pub mod airship;
pub mod build;
pub mod loot;
pub mod model;
pub mod optimize;
pub mod voyage;

pub use build::{parse_code, SubBuild};
pub use model::{GameData, LootData, Stats};
