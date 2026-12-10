#!/usr/bin/env bash
# Builds a profile-guided release binary.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
cd "$root"

out=$(realpath -m "${PGO_DIR:-target/pgo}")
if [[ $out == / ]]; then
  echo "refusing to use / as PGO_DIR" >&2
  exit 1
fi

profdata=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-profdata
if [[ ! -x $profdata ]]; then
  echo "llvm-profdata not found; run: rustup component add llvm-tools-preview" >&2
  exit 1
fi

# RUSTFLAGS replaces build.rustflags from .cargo/config.toml instead of adding to it, so the
# target flags are mirrored here. Keep them in sync with that file. `out` is absolute because
# cargo runs each dependency's rustc in that package's directory.
target_flags=(-C target-cpu=native -C target-feature=+sse2,+sse3,+sse4.1,+sse4.2,+avx,+avx2)
threads=$(nproc)

rm -rf "$out"
mkdir -p "$out/data"

echo "==> building instrumented binary"
RUSTFLAGS="${target_flags[*]} -C profile-generate=$out/data" cargo build --release
cp target/release/rori "$out/rori-instrumented"
# Build scripts are instrumented too and leave profiles behind; drop them so only the training
# runs shape the optimization.
rm -f "$out"/data/*.profraw

echo "==> training on benches/test_data"
cp -a benches/test_data "$out/chunks"
cp -a benches/test_data "$out/regions"
export LLVM_PROFILE_FILE="$out/data/%p-%m.profraw"
bin="$out/rori-instrumented"
"$bin" benches/test_data --dry-run --no-progress --threads "$threads" --inhabited-time 200 >/dev/null
"$bin" benches/test_data --dry-run --no-progress --threads 1 --inhabited-time 200 >/dev/null
"$bin" "$out/chunks" --no-progress --threads "$threads" --inhabited-time 200 >/dev/null
"$bin" "$out/regions" --no-progress --threads "$threads" --inhabited-time 200 --delete-regions >/dev/null
rm -rf "$out/chunks" "$out/regions"
unset LLVM_PROFILE_FILE

echo "==> merging $(find "$out/data" -name '*.profraw' | wc -l) profiles"
"$profdata" merge -o "$out/merged.profdata" "$out"/data/*.profraw

echo "==> rebuilding with -Cprofile-use"
RUSTFLAGS="${target_flags[*]} -C profile-use=$out/merged.profdata -C llvm-args=-pgo-warn-missing-function" \
  cargo build --release
cp target/release/rori "$out/rori-pgo"

printf '\nPGO binary: %s bytes at %s\n' "$(wc -c < "$out/rori-pgo")" "$out/rori-pgo"
printf 'target/release/rori is this build; run `cargo build --release` to get the normal one back\n'
