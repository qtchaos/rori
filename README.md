# rori

A highly multithreaded tool for deleting inactive chunks or regions in Minecraft worlds, focusing on performance and efficiency, designed to be used for large-scale world management.

## Building

Install Rust (nightly) and Cargo, then run:
`cargo build --release`

To build the PGO optimized version, run:
`./pgo.sh`

## Usage

Process all dimensions without pruning, useful for statistics:
```bash
rori /path/to/world --dry-run
```

Prune all dimensions:
```bash
rori /path/to/world
```

## Benchmarks

Measured on a Ryzen 5 5500 (6 cores / 12 threads), 32 GB RAM, NVMe SSD, CachyOS (kernel 7.3.7).

### Scan only (dry run)

| Tool | Version | Time | Throughput | Peak RSS |
| --- | --- | ---: | ---: | ---: |
| **rori** | 0.4.0 | **0.92 s** | ~1.0M chunks/s | 109 MiB |
| PotatoPeeler | 1.3.0 | 24.88 s | 36,925 chunks/s | 364 MiB |
| ChunkCleaner | 0.0.12 | 121.00 s | 7,593 chunks/s | 13 MiB |

### Prune

| Tool | Granularity | Time | Chunks kept | Chunks/s | Region files left | Size after | Peak RSS |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **rori (chunks)** | chunk | **2.29 s** | 23,409 | 401,647 | 565 | 188 MB | 150 MiB |
| **rori (regions)** | region | **1.72 s** | 542,182 | 534,164 | 565 | 4,047 MB | 95 MiB |
| Thanos | chunk | 5.64 s | 23,409 | 163,012 | 565 | 188 MB | 281 MiB |
| PotatoPeeler | chunk | 30.05 s | 23,409 | 30,572 | 1,600 | 197 MB | 364 MiB |
| ChunkCleaner | region | 141.60 s | 542,182 | 6,489 | 565 | 4,047 MB | 17 MiB |

### Thread scaling

Prune time on a 400-region dataset (230,509 chunks):

| Tool | 1 thread | 4 threads | 12 threads |
| --- | ---: | ---: | ---: |
| **rori (chunks)** | **2.92 s** | **1.37 s** | **0.59 s** |
| Thanos | 9.88 s | 3.07 s | 1.76 s |
| PotatoPeeler | 47.74 s | 15.35 s | 7.69 s |
| ChunkCleaner | - | - | 36.40 s |

### Profile-guided builds

`./pgo.sh` builds a PGO binary to squeeze out more performance.

| | Release | PGO | Change |
| --- | ---: | ---: | ---: |
| Scan, 12 threads | 790 ms | 723 ms | −8.5% |
| Scan, 1 thread | 5.97 s | 5.83 s | −2.3% |
| Prune CPU time, 400 regions | 2.92 s | 2.83 s | −3% |
| Binary size | 1,248,952 B | 1,200,488 B | −3.9% |

## Advanced Usage

### Library Use

```rust
use std::path::Path;

use rori::{Config, Dimension, Policy, process_world};

let config = Config::new()
    .with_dimensions([Dimension::Overworld])
    .with_inhabited_time(200)
    .with_policy(Policy::Regions)
    .with_dry_run(true);

let result = process_world(Path::new("/path/to/world"), &config)?;
println!("{} regions compacted", result.compacted_regions);

// Region files that could not be read are reported, not logged or skipped silently.
for failure in &result.failures {
    eprintln!("{}: {}", failure.path.display(), failure.message);
}
```

Scan one region file for inspection with `load_region`, which returns a `Region` whose
`chunk(x, z)` accessor returns `Option<&Chunk>` and whose `chunks()` returns every present
chunk.

### Dimension Selection

Process only specific dimensions:
```bash
# Process only the Overworld
rori /path/to/world --dimension overworld

# Process only the Nether
rori /path/to/world --dimension nether

# Process only the End
rori /path/to/world --dimension end

# Process all dimensions (default)
rori /path/to/world --dimension all
```

### Advanced Examples

```bash
# Process all dimensions with custom inhabited time threshold
rori /path/to/world --inhabited-time 200 --dimension all

# Delete regions instead of individual chunks in the Nether
rori /path/to/world --dimension nether --delete-regions

# Process only Overworld with 8 threads
rori /path/to/world --dimension overworld --threads 8
```

## Arguments

| Argument                | Default           | Description                                                                       |
| ----------------------- | ----------------- | --------------------------------------------------------------------------------- |
| `-h`                    |                   | See the arguments and their usage                                                 |
| `-v` `--verbose`        |                   | Increased verbosity, `-vv` for traces                                             |
| `--dry-run`             | `false`           | Report what would happen without changing any file                                |
| `-t` `--threads`        | `num_cpus::get()` | Number of threads to use for processing regions in parallel                       |
| `-i` `--inhabited-time` | `100`             | Chunks with InhabitedTime below or equal to this threshold will be deleted        |
| `--delete-regions`      | `false`           | Delete whole region files instead of individual chunks                            |
| `-d` `--dimension`      | `all`             | Which dimension(s) to process: `all`, `overworld`, `nether`, or `end`            |
| `--format`              | `auto`            | World layout: `auto`, `legacy` (pre-1.26), or `modern` (1.26+)                    |
| `--no-progress`         | `false`           | Hide the progress bar                                                             |

## Chunk vs Region Mode

<img src="https://raw.githubusercontent.com/qtchaos/rori/refs/heads/master/.github/assets/chunks.png" alt="Chunk Mode" width="200">
<img src="https://raw.githubusercontent.com/qtchaos/rori/refs/heads/master/.github/assets/regions.png" alt="Region Mode" width="200">

## Crash safety

Each region file is replaced atomically to ensure that no data can be corrupted if the pruning process dies abruptly. The compacted region is first written to a temporary file, then flushed to the disk and renamed to the original to overwrite it. If the program dies before renaming to the original then a temporary file is left on disk (`*.rori-tmp`) and are ignored by the directory scan.

## Disclaimer

Although I have tested this tool on various Minecraft versions (1.21+), I cannot guarantee that it will work flawlessly on all versions. Do your own testing and ensure you have backups of your worlds before running this tool, I am not responsible for any data loss or corruption that may occur.
