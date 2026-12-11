//! Thread-local buffers and decompressors, reused across chunks.
//!
//! Chunk scanning runs one chunk per task on a rayon worker, so a worker-local pool removes the
//! per-chunk allocation from the hot path without sharing state between workers.

use std::cell::RefCell;

use libdeflater::Decompressor;

thread_local! {
    /// Output buffer shared by every inflate path, grown on demand.
    pub(crate) static DECOMP_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(1_000_000));

    /// libdeflater decompressor; rebuilding it per chunk is measurable.
    pub(crate) static LIBDEFLATER: RefCell<Decompressor> = RefCell::new(Decompressor::new());
}
