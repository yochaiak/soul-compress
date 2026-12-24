# Canterbury Corpus development comparison

SOUL Compress archived 2,810,784 original bytes in 2,811,401 complete bytes across 11 files. Storage savings were -0.0220%. The best fixed command across the corpus was xz at 492,276 bytes. Product advantage against that command was -471.1026%. SOUL Compress used literal blocks throughout and fell short of byte parity on every file.

## Provenance

The University of Canterbury benchmark fixes the membership and sizes of these 11 files. A local request for the official tarball returned HTTP 503. Every file matched its official listed length and was byte-identical across two repositories pinned to specific commits. The comparator re-fetched and verified the frozen SHA-256 for each file before measuring.
[Canterbury corpus file list](https://corpus.canterbury.ac.nz/descriptions/) · [Arnold and Bell's selection paper](https://corpus.canterbury.ac.nz/research/corpus.pdf) · [Powell's discussion of public-domain selection criteria](https://www.corpus.canterbury.ac.nz/research/evaluate.pdf#page=1)

The artifacts retain provenance, flags, versions, hashes and numeric results. Corpus bytes were temporary. File-level redistribution rights remain unaudited.

Product build commit `b1b927661342e9db4074fd6e78f0cbcb96f15ebc`, pre-release commit `be43629cd2a52d06d3d1184a2c51ff6d4e3fe206` and shared source tree `d10c55fb5f00715336ebb424249504d3f90b36a5`. Comparator reports SOUL Compress 0.1.0 on `macOS-26.2-arm64-arm-64bit`. Binary SHA-256 `7ad6419effffd0cfb687701487bcb736e237675cf346957b1e13db41fe5b5ac7`.

Frozen [manifest](canterbury-development-v1.json) SHA-256 `27a2cd35b97533fecaef92750d52ec0c834edd1b9a68ebb12d384e522087f3f9`. [Machine-readable comparator results](canterbury-comparison-0.1.0.macos-arm64.json) include the per-file exactness checks and process timings.

## Corpus totals

| Method | Complete archive bytes | Storage savings |
| --- | ---: | ---: |
| SOUL Compress 0.1.0 | 2,811,401 | -0.0220% |
| xz | 492,276 | 82.4862% |
| bzip2 | 540,059 | 80.7862% |
| brotli | 565,498 | 79.8811% |
| zstd | 633,153 | 77.4741% |
| gzip | 731,086 | 73.9900% |
| lz4 | 1,229,454 | 56.2594% |
| raw | 2,810,784 | 0.0000% |

The lowest byte count on each individual row totals 450,092 bytes (brotli on 3, bzip2 on 5, xz on 3). That total reflects a retrospective per-file minimum without selector overhead.

## Per-file results

| File | Original bytes | SOUL bytes | Best baseline | Best bytes | Product advantage |
| --- | ---: | ---: | --- | ---: | ---: |
| alice29.txt | 152,089 | 152,132 | bzip2 | 43,202 | -252.1411% |
| asyoulik.txt | 125,179 | 125,213 | bzip2 | 39,569 | -216.4422% |
| cp.html | 24,603 | 24,628 | bzip2 | 7,624 | -223.0325% |
| fields.c | 11,150 | 11,175 | brotli | 3,012 | -271.0159% |
| grammar.lsp | 3,721 | 3,746 | brotli | 1,187 | -215.5855% |
| kennedy.xls | 1,029,744 | 1,029,904 | xz | 49,116 | -1996.8809% |
| lcet10.txt | 426,754 | 426,833 | bzip2 | 107,706 | -296.2945% |
| plrabn12.txt | 481,861 | 481,949 | bzip2 | 145,577 | -231.0612% |
| ptt5 | 513,216 | 513,304 | xz | 41,992 | -1122.3852% |
| sum | 38,240 | 38,265 | xz | 9,452 | -304.8350% |
| xargs.1 | 4,227 | 4,252 | brotli | 1,655 | -156.9184% |

All six compressors and SOUL Compress reconstructed every file byte-for-byte. Raw retained the original bytes. The frozen general-purpose commands used the flags and versions in the JSON files. Each method produced a standalone file for each source. The run records one warm process timing per pair, including startup and file I/O. SOUL Compress also synchronizes the output before publication, while the baseline streams use stdout, so the timing entries describe the commands as run.

This corpus is a public development reference. Held-out scoring, matched resource budgets and domain-specific baselines remain open for the M1 gate.

**Note of 24 December 2026.** This page records version 0.1.0. Version 0.2.0 was scored on held-out files, see the [benchmark report](../context-mixing/README.md). Matched resource budgets and domain-specific baselines are still open in [#20](https://github.com/yochaiak/soul-compress/issues/20).

To rerun the comparison from the pinned source tree, build with `cargo build --release --locked`, then run `python3.11 -B tools/compare.py target/release/soul-compress /path/to/canterbury-development-v1.json`. The comparator checks every downloaded file against its frozen size and digest.
