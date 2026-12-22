# SOUL Compress

Experimental lossless file archives built with the published SOUL Engine Rust library. The v1 archive uses exact Scope replay for blocks matching its documented coordinate layout and stores other blocks literally. Archiving one file at a time requires no service or retained model.

## Build and run

Install Rust and Cargo. The first fetch uses the pinned dependencies in `Cargo.lock`. The executable works locally after compilation.

```sh
cargo fetch --locked
cargo build --offline --locked --release
target/release/soul-compress compress input.bin
target/release/soul-compress inspect input.bin.soul
target/release/soul-compress verify input.bin.soul
target/release/soul-compress decompress input.bin.soul -o restored.bin
cmp input.bin restored.bin
target/release/soul-compress analyze input.bin
target/release/soul-compress benchmark dataset/
```

On Windows, use `target/release/soul-compress.exe`. Use `-o` to choose an output path. The CLI preserves existing files and publishes a completed file through a sibling temporary file. The destination filesystem must support hard links. Decoding defaults to a 64 GiB output cap. Set a different cap with `--max-output BYTES`.

`inspect` and `verify` read and check the entire archive, including reconstructed bytes, without writing a file. The CLI benchmark times archiving and verification for each direct regular file in a directory. The [archive format](docs/FORMAT.md) specifies framing, checksums, resource bounds and the Rust streaming API. Archive version 1 is experimental. A stable compatibility contract is a separate release milestone.

## Compare complete archives

```sh
python3 tests/independent_decoder.py self-test target/release/soul-compress
python3 tools/compare.py target/release/soul-compress benchmarks/external-development-v1.json
```

The comparison downloads the frozen development files, checks each source digest and byte-compares every restoration. It records archive bytes, tool options, warm end-to-end timings and the smallest tested conventional archive per file. Install gzip, LZ4, Zstandard, Brotli, xz and bzip2 for all baseline rows. The published manifest pins source revisions and links each upstream license. Inputs are fetched on demand.

The first [macOS arm64 run](benchmarks/external-development-v1.macos-arm64.json) restored all five external files exactly. The literal path used 225,680 archive bytes for 225,546 input bytes. The sum of the smallest tested conventional archives per file was 42,940 bytes. These are small development files. The timing includes process startup and file I/O. Milestone scoring uses a separately frozen corpus. The [controlled development measurements](docs/performance-development.md) record warm timings and peak RSS on generated Scope and literal inputs.

## Research and delivery

SOUL Research maintains hypotheses, experiments and independent reports. SOUL Engine owns reusable mathematical capabilities. The GitHub Project tracks product qualification and scientific targets. Source is available under AGPL-3.0-only.

- [SOUL Compress Project](https://github.com/users/yochaiak/projects/5)
- [Engine 0.3.1](https://github.com/yochaiak/soul-engine/releases/tag/v0.3.1)
- [First compression study](https://github.com/yochaiak/soul-research/pull/59)

## Rehearse an offline source kit

From a Git checkout with Python 3.12 or newer, run `python3 tools/source_kit.py /tmp/soul-compress-source.tar.gz --ref HEAD`. The packager needs Cargo dependency access. The resulting source archive contains the precise dependency sources and a file inventory. Extract it and run `cargo test --offline --locked` and `cargo install --offline --locked --path .` from the extracted `soul-compress` directory. The hosted source-kit workflow tests the same archive on its receiver matrix. See the [third-party notices](THIRD_PARTY_NOTICES.md).
