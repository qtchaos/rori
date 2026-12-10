//! One processing run: what to do, how it is carried out, and what it reports.

pub mod policy;

pub mod process;

pub mod results;

pub use policy::{Action, Config, Policy};
pub use process::{process_region, process_world};
pub use results::{DimensionResult, ProcessingResult, RegionFailure, RegionOutcome};
