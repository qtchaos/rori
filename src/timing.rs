//! Per-stage timing counters behind the `-v` and `-vv` breakdowns.

use std::time::Duration;

/// Accumulated wall-clock time and counters for each processing stage.
///
/// Values are summed across regions, so a multi-threaded run reports total thread time per stage
/// rather than elapsed time.
#[derive(Debug, Default, Clone, Copy)]
pub struct StageTimings {
    /// Mapping a region file into memory.
    pub mmap: Duration,
    /// Parsing the 8 KiB region header into chunk metadata.
    pub parse_header: Duration,
    /// Total time spent scanning all chunks in the region.
    pub scan_chunks: Duration,
    /// Partial inflate used by the first probe of each chunk.
    pub partial_decompress: Duration,
    /// NBT search inside the partially inflated probe.
    pub partial_nbt: Duration,
    /// Streaming inflate used when the probe missed.
    pub stream_decompress: Duration,
    /// NBT search inside the streaming output.
    pub stream_nbt: Duration,
    /// Full inflate used when streaming did not reach the field.
    pub full_decompress: Duration,
    /// NBT search inside a fully inflated chunk.
    pub full_nbt: Duration,
    /// Assembling the per-chunk results into a [`crate::Region`].
    pub assemble_region: Duration,
    /// Deleting, rewriting, or syncing region files.
    pub filesystem: Duration,
    /// Reading a region with owned I/O after mapping failed.
    pub fallback_read: Duration,
    /// Chunks resolved by the partial probe.
    pub partial_hits: u32,
    /// Chunks resolved by the streaming inflate.
    pub stream_hits: u32,
    /// Chunks the streaming inflate could not resolve.
    pub stream_misses: u32,
    /// Chunks that skipped the partial probe because their payload was too large.
    pub partial_skips: u32,
    /// Chunks that needed a full inflate.
    pub full_fallbacks: u32,
    /// Chunks resolved by a full inflate.
    pub full_hits: u32,
    /// Chunks whose payload could not be read at all.
    pub scan_failures: u32,
    /// Bytes produced by streaming inflates, used to report the average scan depth.
    pub stream_output_bytes: u64,
}

impl StageTimings {
    pub(crate) fn merge(&mut self, other: Self) {
        self.mmap += other.mmap;
        self.parse_header += other.parse_header;
        self.scan_chunks += other.scan_chunks;
        self.partial_decompress += other.partial_decompress;
        self.partial_nbt += other.partial_nbt;
        self.stream_decompress += other.stream_decompress;
        self.stream_nbt += other.stream_nbt;
        self.full_decompress += other.full_decompress;
        self.full_nbt += other.full_nbt;
        self.assemble_region += other.assemble_region;
        self.filesystem += other.filesystem;
        self.fallback_read += other.fallback_read;
        self.partial_hits += other.partial_hits;
        self.stream_hits += other.stream_hits;
        self.stream_misses += other.stream_misses;
        self.partial_skips += other.partial_skips;
        self.full_fallbacks += other.full_fallbacks;
        self.full_hits += other.full_hits;
        self.scan_failures += other.scan_failures;
        self.stream_output_bytes = self
            .stream_output_bytes
            .saturating_add(other.stream_output_bytes);
    }

    pub(crate) fn wall_total(&self) -> Duration {
        self.mmap
            + self.parse_header
            + self.scan_chunks
            + self.assemble_region
            + self.filesystem
            + self.fallback_read
    }

    pub(crate) fn chunk_cpu_total(&self) -> Duration {
        self.partial_decompress
            + self.partial_nbt
            + self.stream_decompress
            + self.stream_nbt
            + self.full_decompress
            + self.full_nbt
    }

    pub(crate) fn decompress_total(&self) -> Duration {
        self.partial_decompress + self.stream_decompress + self.full_decompress
    }

    pub(crate) fn nbt_total(&self) -> Duration {
        self.partial_nbt + self.stream_nbt + self.full_nbt
    }
}
