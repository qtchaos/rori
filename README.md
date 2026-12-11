# rori

A highly multithreaded tool for deleting inactive chunks or regions in Minecraft worlds, focusing on performance and efficiency, designed to be used for large-scale world management.

## Usage

Process all dimensions without pruning, useful for statistics:
```bash
rori /path/to/world --dry-run
```

Prune all dimensions:
```bash
rori /path/to/world
```

## Comparison

### Scan

| Tool | Version | Time | Throughput | Peak RSS |
| --- | --- | ---: | ---: | ---: |
| **rori** | 0.5.0 | **167 ms** | 1.39M chunks/s | 132 MiB |
| PotatoPeeler | 1.3.0 | 7.12 s | 32.5k chunks/s | 361 MiB |
| ChunkCleaner | 0.0.12 | 31.9 s | 7.3k chunks/s | 11 MiB |

### Prune

| Tool | Version | Mode | Time| Chunks/s | Size after | Peak RSS |
| --- | --- | --- | ---: |---: | ---: | ---: |
| **rori** | 0.5.0 | chunk | **187 ms** | 1.24M |47.8 MB | 139 MiB |
| **rori** | 0.5.0 | region | **172 ms** | 1.35M | 1.03 GB | 132 MiB |
| Thanos | 3.1.0 | chunk | 1.62 s | 143k | 47.8 MB | 36 MiB |
| PotatoPeeler | 1.3.0 | chunk | 6.93 s | 33k | 49.9 MB | 367 MiB |
| ChunkCleaner | 0.0.12 | region | 32.2 s  | 7.2k | 1.03 GB | 10 MiB |

## Arguments

| Argument                | Default           | Description                                                                       |
| ----------------------- | ----------------- | --------------------------------------------------------------------------------- |
| `-h`                    |                   | See the arguments and their usage                                                 |
| `-v` `--verbose`        |                   | Increased verbosity, `-vv` for traces                                             |
| `--dry-run`             | `false`           | Report what would happen without changing any file                                |
| `-t` `--threads`        | available CPUs    | Number of threads to use for processing regions in parallel                       |
| `-i` `--inhabited-time` | `100`             | Chunks with InhabitedTime below or equal to this threshold will be deleted        |
| `--delete-regions`      | `false`           | Delete whole region files instead of individual chunks                            |
| `-d` `--dimension`      | `all`             | Which dimension(s) to process: `all`, `overworld`, `nether`, or `end`            |
| `--format`              | `auto`            | World layout: `auto`, `legacy` (pre-1.26), or `modern` (1.26+)                    |
| `--no-progress`         | `false`           | Hide the progress bar                                                             |

## Chunk vs Region Mode

<img src="https://raw.githubusercontent.com/qtchaos/rori/refs/heads/master/.github/assets/chunks.png" alt="Chunk Mode" width="200">
<img src="https://raw.githubusercontent.com/qtchaos/rori/refs/heads/master/.github/assets/regions.png" alt="Region Mode" width="200">

## Disclaimer

Although I have tested this tool on various Minecraft versions (1.21+), I cannot guarantee that it will work flawlessly on all versions. Do your own testing and ensure you have backups of your worlds before running this tool, I am not responsible for any data loss or corruption that may occur.
