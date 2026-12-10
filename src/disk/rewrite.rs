//! Atomic region replacement: build a compacted image, then rename it into place.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use log::warn;

use crate::disk::region::{CompressionType, REGION_SIZE, SECTOR_SIZE};
use crate::disk::scan::ScannedChunk;
use crate::error::ProcessError;

pub fn rewrite_region(
    region_path: &Path,
    chunks: &[ScannedChunk],
    raw_region: &[u8],
    inhabited_time_threshold: u32,
) -> Result<(), ProcessError> {
    let (header, body) = build_compacted_region(chunks, raw_region, inhabited_time_threshold)?;

    let temp_path = pending_region_path(region_path)?;
    // Removing the temp file on every failure keeps interrupted runs from leaving debris.
    let mut temp = TempRegion::new(temp_path.clone());
    {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temp_path)?;
        file.write_all(&header)?;
        file.write_all(&body)?;
        file.set_permissions(fs::metadata(region_path)?.permissions())?;
        // The replacement must be durable before it becomes visible.
        file.sync_all()?;
    }

    // Rename is the commit point: the directory entry flips from the old file to the
    // new one atomically, so an interrupt leaves exactly one complete version.
    fs::rename(&temp_path, region_path)?;
    temp.keep();
    sync_parent_directory(region_path);

    Ok(())
}

/// Builds the replacement region as a complete image: header, timestamps, then chunk bodies.
fn build_compacted_region(
    chunks: &[ScannedChunk],
    raw_region: &[u8],
    inhabited_time_threshold: u32,
) -> Result<([u8; 2 * SECTOR_SIZE], Vec<u8>), ProcessError> {
    // First sector: chunk offsets. Second sector: chunk timestamps (zeroed for removed chunks).
    let mut header = [0u8; 2 * SECTOR_SIZE];
    let mut body = Vec::with_capacity(raw_region.len());
    let mut next_sector = 2usize;

    for chunk in chunks {
        if chunk.inhabited_time <= i64::from(inhabited_time_threshold) {
            continue;
        }

        let meta = chunk.metadata;
        let compressed = raw_region.get(meta.start..meta.end).ok_or_else(|| {
            ProcessError::ChunkError(format!(
                "Chunk ({}, {}) points outside region data",
                meta.x, meta.z
            ))
        })?;

        // The length field counts the compression byte and payload, but the
        // on-disk record and its sector allocation also include these four bytes.
        let exact_len = compressed.len() + 1;
        let record_len = exact_len + size_of::<u32>();
        let exact_len_u32 = u32::try_from(exact_len)
            .map_err(|_| ProcessError::ChunkError("Chunk payload too large".into()))?;
        let sector_count = record_len.div_ceil(SECTOR_SIZE);
        if sector_count > 255 {
            warn!("Chunk ({}, {}) too large, skipping", meta.x, meta.z);
            continue;
        }

        body.extend_from_slice(&exact_len_u32.to_be_bytes());
        body.push(match meta.compression {
            CompressionType::GZip => 1,
            CompressionType::Zlib => 2,
        });
        body.extend_from_slice(compressed);
        body.resize(body.len() + (sector_count * SECTOR_SIZE - record_len), 0);

        let entry = (meta.x + meta.z * REGION_SIZE) * 4;
        let location = (next_sector << 8) | sector_count;
        header[entry..entry + 4]
            .copy_from_slice(&u32::try_from(location).unwrap_or(u32::MAX).to_be_bytes());
        header[SECTOR_SIZE + entry..SECTOR_SIZE + entry + 4]
            .copy_from_slice(&raw_region[SECTOR_SIZE + entry..SECTOR_SIZE + entry + 4]);

        next_sector += sector_count;
    }

    Ok((header, body))
}

/// Path of the in-flight copy. The suffix is not `.mca`, so a leftover from a killed
/// run is never mistaken for a region file. The pid keeps concurrent runs apart.
pub fn pending_region_path(region_path: &Path) -> Result<PathBuf, ProcessError> {
    let file_name = region_path.file_name().ok_or_else(|| {
        ProcessError::RegionError(format!(
            "Region path has no file name: {}",
            region_path.display()
        ))
    })?;
    let mut name = file_name.to_os_string();
    name.push(format!(".{}.rori-tmp", std::process::id()));
    Ok(region_path.with_file_name(name))
}

/// Deletes the temp file unless the rewrite reached its commit point.
struct TempRegion {
    path: PathBuf,
    keep: bool,
}

impl TempRegion {
    const fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    const fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for TempRegion {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Flushes the directory entry so the rename survives a power loss. A failure here risks
/// reverting to the old (still complete) file, not corrupting it, so it is only reported.
fn sync_parent_directory(region_path: &Path) {
    let parent = region_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let Err(error) = fs::File::open(parent).and_then(|directory| directory.sync_all()) {
        warn!(
            "Could not flush directory {} after rewriting {}: {error}",
            parent.display(),
            region_path.display()
        );
    }
}
