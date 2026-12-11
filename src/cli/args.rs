//! Command-line arguments and their mapping onto the library configuration.

use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use rori::{Config, Dimension, Policy, WorldFormat};

/// Options accepted by the `rori` binary.
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
pub struct Args {
    /// Path to a world directory, a server root, or a single region directory
    pub path: PathBuf,
    /// Report what would happen without changing any file
    #[arg(long)]
    pub dry_run: bool,
    /// Include debug output; repeat for traces (-v, -vv)
    #[arg(short, long, action = clap::ArgAction::Count)]
    pub verbose: u8,
    /// Number of threads to use for parallel processing
    #[arg(short, long, default_value_t = std::thread::available_parallelism().map_or(1, std::num::NonZero::get))]
    pub threads: usize,
    /// The cumulative number of ticks players have been in a chunk.
    /// Chunks with `InhabitedTime` below or equal to this threshold will be deleted.
    #[arg(short, long, default_value_t = 100)]
    pub inhabited_time: u32,
    /// Delete whole region files instead of individual chunks
    #[arg(long)]
    pub delete_regions: bool,
    /// Hide the progress bar
    #[arg(long)]
    pub no_progress: bool,
    /// Which dimension(s) to process. Only applies if path is a world directory.
    #[arg(short, long, value_enum, default_value = "all")]
    pub dimension: DimensionArg,
    /// World storage format. 'auto' detects the layout from the directory tree.
    #[arg(long, value_enum, default_value = "auto")]
    pub format: FormatArg,
}

impl Args {
    /// Builds the library configuration this invocation describes.
    pub fn config(&self) -> Config {
        let mut config = Config::new()
            .with_policy(if self.delete_regions {
                Policy::Regions
            } else {
                Policy::Chunks
            })
            .with_dry_run(self.dry_run)
            .with_inhabited_time(self.inhabited_time)
            .with_progress(!self.no_progress)
            .with_dimensions(Vec::<Dimension>::from(self.dimension.clone()));

        if let Some(format) = self.format.world_format() {
            config = config.with_format(format);
        }
        config
    }
}

/// Value of `--format`.
#[derive(Debug, Clone, ValueEnum)]
pub enum FormatArg {
    /// Auto-detect world format
    Auto,
    /// Pre-1.26 legacy layout (region/, DIM-1/, DIM1/)
    Legacy,
    /// 1.26+ modern layout (dimensions/minecraft/.../region/)
    Modern,
}

impl FormatArg {
    /// The explicit format, or `None` to detect one.
    const fn world_format(&self) -> Option<WorldFormat> {
        match self {
            Self::Auto => None,
            Self::Legacy => Some(WorldFormat::Legacy),
            Self::Modern => Some(WorldFormat::Modern),
        }
    }
}

/// Value of `--dimension`.
#[derive(Debug, Clone, ValueEnum)]
pub enum DimensionArg {
    /// Process all dimensions (overworld, nether, end)
    All,
    /// Process only the overworld
    Overworld,
    /// Process only the nether (DIM-1)
    Nether,
    /// Process only the end (DIM1)
    End,
}

impl From<DimensionArg> for Vec<Dimension> {
    fn from(arg: DimensionArg) -> Self {
        match arg {
            DimensionArg::All => Dimension::ALL.to_vec(),
            DimensionArg::Overworld => vec![Dimension::Overworld],
            DimensionArg::Nether => vec![Dimension::Nether],
            DimensionArg::End => vec![Dimension::End],
        }
    }
}
