# SOUL Compress

Experimental lossless file archives built with the published SOUL Engine Rust library. The v1 archive uses exact Scope replay for blocks matching its documented coordinate layout and stores other blocks literally. Archiving one file at a time requires no service or retained model.

**Current version:** [0.2.0](https://github.com/yochaiak/soul-compress/releases/tag/v0.2.0), an experimental pre-release of 23 December 2026. `--method fast` and archive version 3 are newer than this release and need a build from source, see [#21](https://github.com/yochaiak/soul-compress/issues/21).

Two opt-in methods learn each file while reading it. `--method cm` writes the smallest archives: on the held-out Silesia corpus they were 23.8% smaller than those of `xz -9e`, the best general-purpose command tested, at 0.4 to 0.5 MB/s. `--method fast` is about twenty times as fast on one thread and uses all cores. On 26 held-out everyday files its archives were 10.2% smaller than those of `xz -9e` in total, and smaller on 22 of them. Neither method uses SOUL Engine.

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

`inspect` and `verify` read and check the entire archive, including reconstructed bytes, without writing a file. `compress` does not check its own archive, so run `verify` before you delete an original. An archive holds the contents of a file, not its date, permissions or other attributes. An interrupted command can leave a hidden `.soul-compress-*.tmp` file beside the output, which you can delete. The CLI benchmark times archiving and verification for each direct regular file in a directory. The [archive format](docs/FORMAT.md) specifies framing, checksums, resource bounds and the Rust streaming API. Archive versions 1, 2 and 3 are experimental. A stable compatibility contract is a separate release milestone.

## Learned archives

```sh
target/release/soul-compress compress input.bin --method fast
target/release/soul-compress decompress input.bin.soul -o restored.bin
```

| | `--method fast` | `--method cm` |
| --- | --- | --- |
| Archive version | 3 | 2 |
| Speed in each direction, Apple M4 Pro | 11 MB/s on one thread, 4.7 MB/s at level 2 | 0.4 to 0.5 MB/s |
| Threads | all cores, or `--threads N` | one |
| Memory in each direction | up to 45 MiB for each thread, 85 MiB at level 2 | up to 249 MiB |
| Held-out files, against `xz -9e` | [26 everyday files](benchmarks/fast-model/README.md): 10.2% smaller, 12.6% at level 2 | [Silesia](benchmarks/context-mixing/README.md): 23.8% smaller |
| Development files, against `xz -9e` | 19.5% smaller, 23.4% at level 2 | 27.4% smaller |

`analyze` and `benchmark` accept `--method` as well. `decompress`, `inspect` and `verify` recognise every archive version. Without `--method`, `compress` writes version 1 as before.

Both methods predict the next piece of the file from several contexts of the bytes already coded, mix the predictions with weights that they keep adjusting and code the piece arithmetically. Neither parses a file format. Restoring repeats the same learning, so it takes about as much time and memory as archiving. `xz` and `zstd` restore many times faster.

### The fast method

`fast` predicts half a byte at a time from 8 contexts and 3 match lengths, or 16 and 7 at level 2. The encoder picks the contexts for each 8 MiB frame from eight sets. It copies noise, such as compressed images, without modelling it. In x86 and ARM64 programs it can replace relative branch targets by absolute ones.

- Frames are independent. That is what lets threads work at once, but data repeated farther apart than 8 MiB is stored again. `xz -9` looks back 64 MiB and won clearly on an archive of related programs.
- Repeats inside compressed data are missed where the encoder takes a stretch for noise. A network capture and a PDF became larger than with `xz` for this reason.
- Level 2 is usually smaller than level 1, but it was 39% larger on a 3D model in text form and 9% larger on a log.
- A file below 8 MiB is one frame and uses one thread.
- The number of threads does not change the archive.
- ARM64 processors and x86-64 processors with AVX2 have fast paths. On hosted servers of both kinds one thread reached only 3 to 5 MB/s. Processors without AVX2 write the same archives several times more slowly.

The [measurements](benchmarks/fast-model/README.md) show where it wins and loses.

### The strongest method

`cm` predicts every bit from sixteen contexts and, in records, from numeric predictions. The encoder chooses between contexts for text, for other binary data and for fixed-length records, once per 1 MiB frame. `--level` sets the memory. Small files need less, and the largest measured file, 51 MB, reached 248 MiB at level 4:

| Level | Peak memory to archive redis-7.2.4.tar | Archive bytes, from 16,732,160 |
| --- | ---: | ---: |
| 1 | 68 MiB | 1,735,815 |
| 2 | 93 MiB | 1,689,774 |
| 3 | 142 MiB | 1,658,963 |
| 4 (default) | 233 MiB | 1,643,017 |

| Corpus | Input bytes | `--method cm` | Best general-purpose total | Smaller by |
| --- | ---: | ---: | ---: | ---: |
| Silesia, held out and scored once | 211,938,580 | 36,937,326 | 48,456,004 (`xz -9e`) | 23.77% |
| Canterbury, used for development | 2,810,784 | 333,804 | 490,662 (`brotli -q 11`) | 31.97% |

The [benchmark report](benchmarks/context-mixing/README.md) has every file, seven compared commands, speeds, memory, losses and limits.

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
- [Engine 0.3.1](https://github.com/yochaiak/soul-engine/releases/tag/v0.3.1), the version this crate is pinned to. The current Engine release is [0.4.0](https://github.com/yochaiak/soul-engine/releases/tag/v0.4.0).
- Compression studies in SOUL Research, from the first, [COMPRESS-001](https://github.com/yochaiak/soul-research/tree/main/reproductions/soul-compress-001), to the latest, [COMPRESS-017](https://github.com/yochaiak/soul-research/tree/main/reproductions/soul-compress-017)

## Rehearse an offline source kit

From a Git checkout with Python 3.12 or newer, run `python3 tools/source_kit.py /tmp/soul-compress-source.tar.gz --ref HEAD`. The packager needs Cargo dependency access. The resulting source archive contains the precise dependency sources and a file inventory. Extract it and run `cargo test --offline --locked` and `cargo install --offline --locked --path .` from the extracted `soul-compress` directory. The hosted source-kit workflow tests the same archive on its receiver matrix. See the [third-party notices](THIRD_PARTY_NOTICES.md).
