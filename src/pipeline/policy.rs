//! What a run is allowed to do, and the table that maps counts to actions.

use crate::stats::ChunkStats;
use crate::world::{Dimension, WorldFormat};

/// What may happen to the chunks that fall below the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    /// Keep every region file and drop the chunks below the threshold from it.
    #[default]
    Chunks,
    /// Leave a region file untouched unless none of its chunks meet the threshold, in which case
    /// the whole file is removed.
    Regions,
}

/// What processing decided to do with one region file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The file needs no changes.
    Keep,
    /// The file is replaced by a copy holding only the chunks above the threshold.
    Compact,
    /// The file is removed.
    Delete,
}

/// Decides what to do with a region from its chunk counts.
///
/// This function is the entire decision table. [`Config::dry_run`] never changes the action; it
/// only controls whether the action is carried out.
pub const fn decide(policy: Policy, stats: ChunkStats) -> Action {
    if stats.total == 0 {
        // Nothing could be read, so there is nothing to compact.
        return match policy {
            Policy::Chunks => Action::Keep,
            Policy::Regions => Action::Delete,
        };
    }
    if stats.inhabited == 0 {
        return Action::Delete;
    }
    if stats.inhabited == stats.total {
        return Action::Keep;
    }
    match policy {
        Policy::Chunks => Action::Compact,
        Policy::Regions => Action::Keep,
    }
}

/// Options for one processing run.
///
/// Build it with [`Config::new`] and the `with_*` methods, or set the fields directly.
#[derive(Debug, Clone)]
pub struct Config {
    /// What to do with chunks below the threshold.
    pub policy: Policy,
    /// If true, report the intended actions and write nothing.
    pub dry_run: bool,
    /// Chunks whose `InhabitedTime` is at or below this many ticks are removed.
    pub inhabited_time: u32,
    /// Show a progress bar while processing.
    pub show_progress: bool,
    /// Dimensions to process, in order.
    pub dimensions: Vec<Dimension>,
    /// Use this storage format instead of detecting one.
    pub format: Option<WorldFormat>,
}

impl Config {
    /// Processes every dimension, keeping chunks with more than 100 ticks.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Processes only the given dimensions.
    #[must_use]
    pub fn with_dimensions(mut self, dimensions: impl IntoIterator<Item = Dimension>) -> Self {
        self.dimensions = dimensions.into_iter().collect();
        self
    }

    /// Keeps only chunks with more than `ticks` of `InhabitedTime`.
    #[must_use]
    pub const fn with_inhabited_time(mut self, ticks: u32) -> Self {
        self.inhabited_time = ticks;
        self
    }

    /// Selects what happens to the chunks below the threshold.
    #[must_use]
    pub const fn with_policy(mut self, policy: Policy) -> Self {
        self.policy = policy;
        self
    }

    /// Reports the intended actions without touching any file.
    #[must_use]
    pub const fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    /// Shows or hides the progress bar.
    #[must_use]
    pub const fn with_progress(mut self, show_progress: bool) -> Self {
        self.show_progress = show_progress;
        self
    }

    /// Uses `format` instead of detecting the world layout.
    #[must_use]
    pub const fn with_format(mut self, format: WorldFormat) -> Self {
        self.format = Some(format);
        self
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            policy: Policy::default(),
            dry_run: false,
            inhabited_time: 100,
            show_progress: true,
            dimensions: Dimension::ALL.to_vec(),
            format: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::ChunkStats;

    #[test]
    fn decision_table_covers_every_region_shape() {
        let stats = |total, inhabited| ChunkStats { total, inhabited };

        // Chunk policy keeps empty regions and compacts mixed ones.
        assert_eq!(decide(Policy::Chunks, stats(0, 0)), Action::Keep);
        assert_eq!(decide(Policy::Chunks, stats(10, 0)), Action::Delete);
        assert_eq!(decide(Policy::Chunks, stats(10, 10)), Action::Keep);
        assert_eq!(decide(Policy::Chunks, stats(10, 4)), Action::Compact);

        // Region policy never compacts; it only deletes regions with nothing inside.
        assert_eq!(decide(Policy::Regions, stats(0, 0)), Action::Delete);
        assert_eq!(decide(Policy::Regions, stats(10, 0)), Action::Delete);
        assert_eq!(decide(Policy::Regions, stats(10, 10)), Action::Keep);
        assert_eq!(decide(Policy::Regions, stats(10, 4)), Action::Keep);
    }
}
