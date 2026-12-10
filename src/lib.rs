//! Deletes inactive chunks from Minecraft worlds.
//!
//! A run detects the world layout, lists the region files of each requested dimension, scans
//! every chunk for its `InhabitedTime`, and then deletes or compacts what falls at or below the
//! threshold. Scanning runs over memory-mapped region files and inflates only as much of a chunk
//! as it needs to read that one field.
//!
//! Rewrites are published with an atomic rename, so an interrupted run leaves each region file
//! either fully old or fully new.
//!
//! # Example
//!
//! ```no_run
//! use std::path::Path;
//!
//! use rori::{Config, Dimension, Policy, process_world};
//!
//! let config = Config::new()
//!     .with_dimensions([Dimension::Overworld])
//!     .with_inhabited_time(200)
//!     .with_policy(Policy::Regions)
//!     .with_dry_run(true);
//!
//! let result = process_world(Path::new("/path/to/world"), &config)?;
//! println!("{} regions compacted", result.compacted_regions);
//! # Ok::<(), rori::ProcessError>(())
//! ```
//!
//! # Layout
//!
//! - [`compression`] inflates chunk payloads; [`nbt`] reads the tags inside them.
//! - `disk` covers region files: their layout, how they are scanned, and how they are replaced.
//! - `pipeline` turns region counts into an [`Action`] and carries it out.
//! - `world` resolves dimension directories; `stats` and `timing` hold measurements.
//!
//! Everything a caller needs is re-exported here, so the module tree is an implementation detail.

pub mod compression;

pub mod nbt;

mod disk;

mod error;

mod pipeline;

mod progress;

mod stats;

mod timing;

mod world;

pub use disk::{Chunk, CompressionType, Region, load_region};
pub use error::ProcessError;
pub use pipeline::{
    Action, Config, DimensionResult, Policy, ProcessingResult, RegionFailure, RegionOutcome,
    process_region, process_world,
};
pub use progress::log_writer;
pub use stats::{ChunkStats, RegionStats};
pub use world::{Dimension, WorldFormat, detect_world_format};
