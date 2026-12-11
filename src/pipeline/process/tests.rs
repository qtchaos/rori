//! Tests for the processing pipeline, driven by real region fixtures where possible.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::disk::region::{REGION_SIZE, SECTOR_SIZE};
use crate::disk::rewrite::pending_region_path;
use crate::disk::scan::scan_region_owned;
use crate::pipeline::policy::Policy;

static NEXT_TEST_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

const THRESHOLD: u32 = 100;

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new(test_name: &str) -> Self {
        let id = NEXT_TEST_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rori-{test_name}-{}-{id}", std::process::id()));
        fs::create_dir(&path).expect("create test directory");
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_fixture(test_name: &str) -> (TestDirectory, PathBuf) {
    let directory = TestDirectory::new(test_name);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/test_data/region/r.0.0.mca");
    let destination = directory.0.join("r.0.0.mca");
    fs::copy(source, &destination).expect("copy region fixture");
    (directory, destination)
}

fn compressed_chunks(scanned: &ScannedRegion) -> BTreeMap<(usize, usize), Vec<u8>> {
    let raw_region = scanned.storage.as_ref();
    scanned
        .chunks
        .iter()
        .filter(|chunk| chunk.inhabited_time > i64::from(THRESHOLD))
        .map(|chunk| {
            let metadata = chunk.metadata;
            (
                (metadata.x, metadata.z),
                raw_region[metadata.start..metadata.end].to_vec(),
            )
        })
        .collect()
}

fn config() -> Config {
    Config::new()
        .with_policy(Policy::Chunks)
        .with_dry_run(false)
        .with_inhabited_time(THRESHOLD)
        .with_progress(false)
}

#[test]
fn unreadable_region_is_reported_with_its_reason() {
    let directory = TestDirectory::new("unreadable-region");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/test_data/region/r.0.0.mca");
    fs::copy(source, directory.0.join("r.0.0.mca")).expect("copy region fixture");
    fs::write(directory.0.join("r.0.1.mca"), [0_u8; 100]).expect("write undersized region");

    let result = process_world(&directory.0, &config()).expect("process region directory");

    assert_eq!(result.total_regions, 1, "the good region still counts");
    assert_eq!(result.failures.len(), 1);
    let failure = &result.failures[0];
    assert_eq!(
        failure.path.file_name().and_then(|name| name.to_str()),
        Some("r.0.1.mca")
    );
    assert!(
        failure.message.contains("100 bytes"),
        "unexpected message: {}",
        failure.message
    );
}

#[test]
fn mixed_rewrite_round_trips_mapped_and_owned_storage() {
    for owned in [false, true] {
        let (_directory, path) = copy_fixture("mixed-rewrite");
        let original = fs::read(&path).expect("read original region");
        let scanned = if owned {
            scan_region_owned(&path, THRESHOLD)
        } else {
            scan_region(&path, THRESHOLD)
        }
        .expect("scan region fixture");

        assert_eq!(scanned.stats.chunks.total, 1024, "owned={owned}");
        assert_eq!(scanned.stats.chunks.inhabited, 21, "owned={owned}");
        let expected = compressed_chunks(&scanned);
        let kept = scanned
            .chunks
            .iter()
            .find(|chunk| chunk.inhabited_time > i64::from(THRESHOLD))
            .expect("fixture keeps at least one chunk")
            .metadata;
        let removed = scanned
            .chunks
            .iter()
            .find(|chunk| chunk.inhabited_time <= i64::from(THRESHOLD))
            .expect("fixture drops at least one chunk")
            .metadata;
        let result = process_scanned_region(&path, scanned, &config()).expect("rewrite region");
        assert_eq!(result.action, Action::Compact, "owned={owned}");
        assert_eq!(result.stats.chunks.total, 1024, "owned={owned}");
        assert_eq!(result.stats.chunks.inhabited, 21, "owned={owned}");
        assert_eq!(
            fs::metadata(&path).expect("rewritten metadata").len() % SECTOR_SIZE as u64,
            0,
            "owned={owned}"
        );
        // The temp file is renamed into place, never left behind.
        assert!(
            !pending_region_path(&path).expect("temp path").exists(),
            "temp file left behind, owned={owned}"
        );

        let reread = scan_region(&path, THRESHOLD).expect("reread region");
        assert_eq!(reread.stats.chunks.total, 21, "owned={owned}");
        assert_eq!(reread.stats.chunks.inhabited, 21, "owned={owned}");
        assert_eq!(compressed_chunks(&reread), expected, "owned={owned}");

        let rewritten = fs::read(&path).expect("read rewritten region");
        let kept_entry = timestamp_entry(kept.x, kept.z);
        assert_eq!(
            &rewritten[kept_entry..kept_entry + 4],
            &original[kept_entry..kept_entry + 4],
            "kept chunk keeps its timestamp, owned={owned}"
        );
        let removed_entry = timestamp_entry(removed.x, removed.z);
        assert_eq!(
            &rewritten[removed_entry..removed_entry + 4],
            [0, 0, 0, 0],
            "removed chunk must not leave a stale timestamp, owned={owned}"
        );
    }
}

#[test]
fn failed_rewrite_leaves_original_region_untouched() {
    let (_directory, path) = copy_fixture("rewrite-failure");
    let original = fs::read(&path).expect("read original region");
    let scanned = scan_region(&path, THRESHOLD).expect("scan fixture");

    // Occupying the temp path with a directory makes the write fail before any
    // replacement happens, standing in for any mid-run write error.
    let temp_path = pending_region_path(&path).expect("temp path");
    assert_eq!(
        temp_path.extension(),
        Some(std::ffi::OsStr::new("rori-tmp")),
        "temp files must not look like region files"
    );
    fs::create_dir(&temp_path).expect("block temp path with a directory");

    let error = process_scanned_region(&path, scanned, &config())
        .expect_err("rewrite must fail when the temp file cannot be created");
    assert!(
        matches!(error, ProcessError::Io(_)),
        "unexpected error: {error}"
    );

    assert_eq!(
        fs::read(&path).expect("reread original region"),
        original,
        "a failed rewrite must not modify the original"
    );
}

#[test]
fn chunks_with_an_unknown_compression_type_are_kept_verbatim() {
    let directory = TestDirectory::new("unknown-compression");
    let path = directory.0.join("r.0.0.mca");
    let unsupported_payload = b"compression type this build does not know".to_vec();
    write_region(
        &path,
        &[
            (0, 0, 3, unsupported_payload.clone()),
            (0, 1, 2, zlib_chunk(0)),
        ],
    );

    let scanned = scan_region(&path, THRESHOLD).expect("scan crafted region");
    assert_eq!(scanned.stats.chunks.total, 2);
    assert_eq!(
        scanned.stats.chunks.inhabited, 1,
        "the chunk with an unknown compression type must count as kept"
    );

    let outcome = process_scanned_region(&path, scanned, &config()).expect("rewrite region");
    assert_eq!(outcome.action, Action::Compact);

    let rescanned = scan_region(&path, THRESHOLD).expect("rescan rewritten region");
    assert_eq!(
        rescanned.stats.chunks.total, 1,
        "only the removable chunk is dropped"
    );
    let kept = rescanned
        .chunks
        .iter()
        .find(|chunk| chunk.metadata.x == 0 && chunk.metadata.z == 0)
        .expect("the chunk with an unknown compression type must survive");
    assert_eq!(
        &rescanned.storage.as_ref()[kept.metadata.start..kept.metadata.end],
        &unsupported_payload[..],
        "an undecodable chunk must be copied byte for byte"
    );
}

/// Writes a region file from `(x, z, compression byte, payload)` records.
fn write_region(path: &Path, chunks: &[(usize, usize, u8, Vec<u8>)]) {
    let mut data = vec![0_u8; 2 * SECTOR_SIZE];
    let mut sector = 2_usize;

    for (x, z, compression, payload) in chunks {
        let record_len = size_of::<u32>() + 1 + payload.len();
        let sector_count = record_len.div_ceil(SECTOR_SIZE);
        let start = sector * SECTOR_SIZE;
        data.resize(start + sector_count * SECTOR_SIZE, 0);

        let entry = (x + z * REGION_SIZE) * 4;
        let location = u32::try_from((sector << 8) | sector_count).expect("test offset fits u32");
        data[entry..entry + 4].copy_from_slice(&location.to_be_bytes());
        let exact_len = u32::try_from(payload.len() + 1).expect("test payload fits u32");
        data[start..start + 4].copy_from_slice(&exact_len.to_be_bytes());
        data[start + 4] = *compression;
        data[start + 5..start + 5 + payload.len()].copy_from_slice(payload);

        sector += sector_count;
    }

    fs::write(path, data).expect("write crafted region");
}

/// A zlib-compressed chunk whose only tag is `InhabitedTime`.
fn zlib_chunk(inhabited_time: i64) -> Vec<u8> {
    let mut nbt = vec![10, 0, 0, 4];
    nbt.extend_from_slice(&13_u16.to_be_bytes());
    nbt.extend_from_slice(b"InhabitedTime");
    nbt.extend_from_slice(&inhabited_time.to_be_bytes());
    nbt.push(0);

    let mut compressor = libdeflater::Compressor::new(libdeflater::CompressionLvl::default());
    let mut compressed = vec![0; compressor.zlib_compress_bound(nbt.len())];
    let size = compressor
        .zlib_compress(&nbt, &mut compressed)
        .expect("compress test NBT");
    compressed.truncate(size);
    compressed
}

/// Offset of a chunk's 4-byte timestamp entry within a region file.
const fn timestamp_entry(x: usize, z: usize) -> usize {
    SECTOR_SIZE + (x + z * REGION_SIZE) * 4
}
