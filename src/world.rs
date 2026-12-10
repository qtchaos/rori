//! World layouts: how a directory tree maps to a dimension's region directory.

use std::fs;
use std::path::{Path, PathBuf};

/// Represents a Minecraft dimension
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
}

/// World storage format version
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldFormat {
    /// Pre-1.26: region/ at root, DIM-1/, DIM1/
    Legacy,
    /// 1.26+: dimensions/minecraft/overworld/region/ etc.
    Modern,
}

impl Dimension {
    /// Every dimension a vanilla world can contain.
    pub const ALL: [Self; 3] = [Self::Overworld, Self::Nether, Self::End];

    /// Get the region directory path within a world directory for the given format.
    #[must_use]
    pub const fn region_path(&self, format: WorldFormat) -> &'static str {
        match (self, format) {
            (Self::Overworld, WorldFormat::Legacy) => "region",
            (Self::Nether, WorldFormat::Legacy) => "DIM-1/region",
            (Self::End, WorldFormat::Legacy) => "DIM1/region",
            (Self::Overworld, WorldFormat::Modern) => "dimensions/minecraft/overworld/region",
            (Self::Nether, WorldFormat::Modern) => "dimensions/minecraft/the_nether/region",
            (Self::End, WorldFormat::Modern) => "dimensions/minecraft/the_end/region",
        }
    }

    /// Get a human-readable name for this dimension
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Overworld => "Overworld",
            Self::Nether => "Nether",
            Self::End => "End",
        }
    }
}

/// Probes known directory layouts to decide how a world is stored.
///
/// The modern layout is checked first because it is the more specific one.
#[must_use]
pub fn detect_world_format(path: &Path) -> Option<WorldFormat> {
    // Check modern layout first (more specific)
    if path.join("dimensions/minecraft/overworld/region").exists()
        || path.join("dimensions/minecraft/the_nether/region").exists()
        || path.join("dimensions/minecraft/the_end/region").exists()
    {
        return Some(WorldFormat::Modern);
    }
    // Check legacy layout
    if path.join("region").exists() || path.join("DIM-1").exists() || path.join("DIM1").exists() {
        return Some(WorldFormat::Legacy);
    }
    None
}

/// Where a world keeps its region directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    /// `region/`, `DIM-1/region`, `DIM1/region`.
    Legacy,
    /// `dimensions/minecraft/<namespace>/region/`.
    Modern,
    /// A server root, where region directories are named after `level-name`.
    Server { level_name: String },
    /// The path is already a region directory.
    RegionDirectory,
}

impl Layout {
    /// Classifies the path, preferring an explicit format over detection.
    pub(crate) fn detect(root: &Path, format: Option<WorldFormat>) -> Self {
        if let Some(format) = format.or_else(|| detect_world_format(root)) {
            return match format {
                WorldFormat::Legacy => Self::Legacy,
                WorldFormat::Modern => Self::Modern,
            };
        }

        let properties = root.join("server.properties");
        if properties.exists() {
            return Self::Server {
                level_name: read_level_name(&properties),
            };
        }

        Self::RegionDirectory
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Legacy => "Processing as legacy world directory".to_owned(),
            Self::Modern => "Processing as modern world directory".to_owned(),
            Self::Server { level_name } => {
                format!("Processing as server root, level-name: {level_name}")
            }
            Self::RegionDirectory => "Processing as single region directory".to_owned(),
        }
    }

    pub(crate) fn region_dir(&self, root: &Path, dimension: Dimension) -> PathBuf {
        match self {
            Self::Legacy => root.join(dimension.region_path(WorldFormat::Legacy)),
            Self::Modern => root.join(dimension.region_path(WorldFormat::Modern)),
            Self::Server { level_name } => root.join(match dimension {
                Dimension::Overworld => format!("{level_name}/region"),
                Dimension::Nether => format!("{level_name}_nether/region"),
                Dimension::End => format!("{level_name}_the_end/region"),
            }),
            Self::RegionDirectory => root.to_path_buf(),
        }
    }
}

/// Reads `level-name` from `server.properties`, falling back to the vanilla default.
fn read_level_name(properties: &Path) -> String {
    let contents = fs::read_to_string(properties).unwrap_or_default();
    for line in contents.lines() {
        if let Some(value) = line.strip_prefix("level-name=") {
            let trimmed = value.trim().trim_matches('"');
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
    }
    String::from("world")
}
