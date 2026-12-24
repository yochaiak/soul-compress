# Context-mixing benchmarks

Archive version 2 (`--method cm`, level 4) against conventional compressors.
[FORMAT.md](../../docs/FORMAT.md#soul-compress-archive-format-version-2) specifies
the method.

| Corpus | Role | Input bytes | SOUL bytes | Best general-purpose total | SOUL is smaller by |
| --- | --- | ---: | ---: | ---: | ---: |
| Silesia, 12 files | Held out, scored once | 211,938,580 | 36,937,326 | 48,456,004 (`xz -9e`) | 23.77% |
| Canterbury, 11 files | Development | 2,810,784 | 333,804 | 490,662 (`brotli -q 11`) | 31.97% |
| Further files, 39 | Development | 94,798,040 | 16,433,333 | 22,589,188 (`xz -9e`) | 27.25% |

The archives are smaller than those of every general-purpose command on all 62
files. The price is speed: 0.4 to 0.5 MB/s in each direction and up to 248 MiB of
memory, while `xz` restored Silesia at 86 MB/s and `zstd` at more than 500 MB/s.

**0 B of this saving is attributable to SOUL Engine.** Version 2 makes no Engine
call. The gain comes from context mixing, a published family of methods, written
here from the literature without code from other compressors. Heavier members of
that family, such as paq8px and cmix, were not run. They spend far more time and
memory and should be expected to produce smaller archives. This is a product
result, not a new compression principle.

## How the comparison works

[`measure.py`](measure.py) checks every input against its manifest, runs one
single-threaded process at a time, counts complete archive files and compares
every restored file with its source. All restorations by all methods were exact.
The manifest of the held-out corpus lists the exact commands. The primary
comparison is the total over the corpus against the smallest total among the five
general-purpose commands. `7z` PPMd and `zpaq -m5` predict bytes statistically, as
this method does, and are reported as references beside it.

Host: Apple M4 Pro, 24 GiB, macOS 27.3.1, shared with other work at a load average
of 10 to 54, and up to 177 for short periods of the timing repeat. Each result file records the load next to every timing.

## Held-out result: Silesia

- [`heldout-silesia-v1.json`](heldout-silesia-v1.json) fixed the files, commands and
  scoring before the model was tuned.
- [`heldout-silesia-v1.candidate.json`](heldout-silesia-v1.candidate.json) recorded
  the build, the digest of its executable and the level before the first run on any
  member.
- [`heldout-silesia-v1.macos-arm64.json`](heldout-silesia-v1.macos-arm64.json) is the
  only scored evaluation. The model has not changed since.

The author kept this custody without an outside reviewer. The history that shows the
order of these steps [is not public](../README.md#what-you-cannot-check-here), so readers
cannot check it. Silesia is a public corpus whose composition was known; no member had
been opened, run or tuned on.

| File | Input | soul-cm | xz-9e | zstd-19 | zstd-22-long | brotli-11-lw24 | bzip2-9 | 7z-ppmd | zpaq-m5 | against best general |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| dickens | 10,192,446 | 2,078,165 | 2,831,212 | 2,849,933 | 2,849,101 | 2,827,777 | 2,799,520 | 2,272,508 | 2,094,748 | -25.8% |
| mozilla | 51,220,480 | 11,233,603 | 13,376,240 | 15,084,923 | 14,923,593 | 13,872,265 | 17,914,392 | 16,031,654 | 12,041,060 | -16.0% |
| mr | 9,970,564 | 1,797,099 | 2,751,892 | 3,107,118 | 3,103,545 | 2,823,136 | 2,441,280 | 2,311,224 | 2,181,310 | -26.4% |
| nci | 33,553,445 | 1,035,588 | 1,449,272 | 1,664,770 | 1,578,184 | 1,519,768 | 1,812,734 | 2,191,111 | 1,251,109 | -28.5% |
| ooffice | 6,152,192 | 1,806,898 | 2,427,224 | 2,596,778 | 2,596,600 | 2,478,855 | 2,862,526 | 2,524,207 | **1,766,555** | -25.6% |
| osdb | 10,085,684 | 2,131,288 | 2,844,556 | 3,100,175 | 3,099,939 | 2,816,278 | 2,802,792 | 2,374,588 | 2,204,743 | -24.0% |
| reymont | 6,627,202 | 897,476 | 1,315,592 | 1,347,379 | 1,347,169 | 1,332,158 | 1,246,230 | 1,071,802 | 956,504 | -28.0% |
| samba | 21,606,400 | 2,847,680 | 3,739,524 | 3,896,387 | 3,866,650 | 3,766,340 | 4,549,759 | 3,985,763 | 3,053,823 | -23.8% |
| sao | 7,251,944 | 3,775,302 | 4,425,664 | 5,000,576 | 5,000,576 | 4,586,092 | 4,940,524 | 4,774,471 | 3,899,259 | -14.7% |
| webster | 41,458,703 | 5,556,999 | 8,368,672 | 8,679,940 | 8,430,658 | 8,428,575 | 8,644,714 | 6,396,369 | 5,666,837 | -33.6% |
| x-ray | 8,474,240 | 3,482,478 | 4,491,264 | 5,129,827 | 5,129,828 | 4,682,753 | 4,051,112 | 3,850,896 | 3,669,704 | -14.0% |
| xml | 5,345,280 | 294,750 | 434,892 | 452,695 | 451,132 | 430,566 | 441,186 | 436,466 | 326,947 | -31.5% |
| **Total** | 211,938,580 | 36,937,326 | 48,456,004 | 52,910,501 | 52,376,975 | 49,564,563 | 54,506,769 | 48,221,059 | 39,112,599 | -23.8% |

| Method | Archive bytes | Bits per byte | SOUL is smaller by | Files won by SOUL | Encode MB/s | Decode MB/s | Peak encode MiB | Peak decode MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| soul-cm | 36,937,326 | 1.394 |  |  | 0.36 | 0.44 | 248 | 229 |
| xz-9e | 48,456,004 | 1.829 | 23.8% | 12 of 12 | 1.95 | 85.58 | 502 | 51 |
| zstd-19 | 52,910,501 | 1.997 | 30.2% | 12 of 12 | 2.68 | 549.78 | 93 | 13 |
| zstd-22-long | 52,376,975 | 1.977 | 29.5% | 12 of 12 | 1.81 | 577.80 | 694 | 54 |
| brotli-11-lw24 | 49,564,563 | 1.871 | 25.5% | 12 of 12 | 0.59 | 329.51 | 295 | 24 |
| bzip2-9 | 54,506,769 | 2.057 | 32.2% | 12 of 12 | 14.81 | 32.07 | 8 | 5 |
| 7z-ppmd | 48,221,059 | 1.820 | 23.4% | 12 of 12 | 9.04 | 8.22 | 199 | 198 |
| zpaq-m5 | 39,112,599 | 1.476 | 5.6% | 11 of 12 | 0.42 | 0.39 | 805 | 821 |

- **Of the steps set in advance,** 1%, 3%, 5%, 10% and 20% smaller are reached. 30% is
  not: it needs 33,919,202 bytes, another 8.2% less.
- **Against the best general-purpose command chosen per file** (47,558,096 bytes in
  total, selector cost excluded) the archives are 22.33% smaller.
- **Against stronger `xz` settings**, checked after scoring: the smallest of thirteen
  [settings](heldout-silesia-v1.xz-settings.json) per file gives 47,872,876 bytes, and
  the archives are 22.84% smaller. With the other general-purpose commands included
  per file the margin is 21.44%.
- **Loss:** `zpaq -m5` is 2.2% smaller on `ooffice`, a Windows library. The x86 filter
  of `xz` shrinks that file by 14%, so rewriting its jump addresses probably matters;
  this method has nothing comparable. On `dickens` and `webster` the lead over `zpaq`
  is only 0.8% and 1.9%. `zpaq` used 821 MiB.
- Peak memory stayed below the 256 MiB fixed in the protocol.
- **Timing repeat:** the scored run was partly on battery power, and the computer
  hibernated once during it. A [second run](heldout-silesia-v1.timing-repeat.macos-arm64.json)
  of the same build on mains power wrote identical archives, at 0.41 MB/s to archive
  and 0.53 MB/s to restore. `xz` restored at 94 MB/s and `zpaq` at 0.46 MB/s.

## Development result: Canterbury

The structure and constants of the model were chosen on this corpus and on the
files below, so these numbers show fit, not generalisation. The
[result](canterbury-development-v1.macos-arm64.json) holds three timing repeats on
the [frozen files](../canterbury/canterbury-development-v1.json).

| File | Input | soul-cm | xz-9e | zstd-19 | zstd-22-long | brotli-11-lw24 | bzip2-9 | 7z-ppmd | zpaq-m5 | against best general |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| alice29.txt | 152,089 | 35,533 | 48,528 | 49,215 | 49,215 | 46,487 | 43,202 | 38,874 | 37,600 | -17.8% |
| asyoulik.txt | 125,179 | 33,383 | 44,592 | 45,141 | 45,141 | 42,712 | 39,569 | 36,328 | 35,379 | -15.6% |
| cp.html | 24,603 | 6,000 | 7,652 | 7,717 | 7,717 | 6,894 | 7,624 | 6,672 | 7,423 | -13.0% |
| fields.c | 11,150 | 2,225 | 3,032 | 3,019 | 3,019 | 2,717 | 3,039 | 2,692 | 3,475 | -18.1% |
| grammar.lsp | 3,721 | 956 | 1,292 | 1,215 | 1,215 | 1,124 | 1,283 | 1,221 | 2,078 | -14.9% |
| kennedy.xls | 1,029,744 | 10,424 | 51,868 | 64,829 | 64,818 | 61,498 | 130,280 | 134,330 | 16,822 | -79.9% |
| lcet10.txt | 426,754 | 85,361 | 119,488 | 121,340 | 121,340 | 113,416 | 107,706 | 96,238 | 90,021 | -20.7% |
| plrabn12.txt | 481,861 | 123,923 | 165,456 | 167,442 | 167,442 | 163,267 | 145,577 | 133,107 | 127,578 | -14.9% |
| ptt5 | 513,216 | 26,666 | 39,860 | 43,644 | 43,551 | 40,939 | 49,759 | 48,624 | 28,563 | -33.1% |
| sum | 38,240 | 7,921 | 9,500 | 11,111 | 11,105 | 10,144 | 12,909 | 11,609 | 10,325 | -16.6% |
| xargs.1 | 4,227 | 1,412 | 1,812 | 1,728 | 1,728 | 1,464 | 1,762 | 1,596 | 2,528 | -3.6% |
| **Total** | 2,810,784 | 333,804 | 493,080 | 516,401 | 516,291 | 490,662 | 542,710 | 511,291 | 361,792 | -32.0% |

| Method | Archive bytes | Bits per byte | SOUL is smaller by | Files won by SOUL | Encode MB/s | Decode MB/s | Peak encode MiB | Peak decode MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| soul-cm | 333,804 | 0.950 |  |  | 0.30 | 0.56 | 213 | 196 |
| xz-9e | 493,080 | 1.403 | 32.3% | 11 of 11 | 2.56 | 31.37 | 68 | 3 |
| zstd-19 | 516,401 | 1.470 | 35.4% | 11 of 11 | 4.47 | 38.09 | 21 | 3 |
| zstd-22-long | 516,291 | 1.469 | 35.3% | 11 of 11 | 2.65 | 38.24 | 21 | 3 |
| brotli-11-lw24 | 490,662 | 1.397 | 32.0% | 11 of 11 | 0.89 | 35.36 | 58 | 4 |
| bzip2-9 | 542,710 | 1.545 | 38.5% | 11 of 11 | 17.02 | 26.77 | 7 | 5 |
| 7z-ppmd | 511,291 | 1.455 | 34.7% | 11 of 11 | 10.19 | 9.82 | 13 | 13 |
| zpaq-m5 | 361,792 | 1.030 | 7.7% | 11 of 11 | 0.47 | 0.46 | 92 | 92 |

`zpaq` adds roughly 1 KB to each archive, which decides the smallest files. The
[0.1.0 record](../canterbury/README.md) used `xz -6`, which is 804 bytes smaller than
`xz -9e` here and still larger than `brotli`. A third of the total saving comes from
one spreadsheet, `kennedy.xls`. Without it the best general-purpose total is
`bzip2 -9` at 412,430 bytes, and the archives are 21.6% smaller.

### Further development files

[Thirty-five files](development-extra-v1.json) and [four more](development-extra-v2.json)
widened the development set to source code, executables for three architectures,
tables, databases, maps, images, sound, astronomy and a genome. The results are in
[the first](development-extra-v1.macos-arm64.json) and
[second](development-extra-v2.macos-arm64.json) file; `measure.py table` prints them.

- 94,798,040 input bytes became 16,433,333. The best general-purpose total is
  22,589,188 (`xz -9e`), and the sum of per-file minima is 22,311,750.
- `zpaq -m5` needed 18,045,914 bytes, 9.8% more. It is 0.4% smaller on one file, the
  *E. coli* genome.
- The smallest margins over the general-purpose commands are 1.1% on a PDF, 1.6% on a
  JPEG and 1.7% on the genome. Data that is already compressed, or nearly random,
  leaves little to learn.

## Speed and memory at streaming sizes

[`restore.py`](restore.py) restores prefixes of the Silesia files, joined in manifest
order, with one thread. Three warm runs follow a read of the archive; two cold runs
use a disk image mounted afresh each time. The image file itself may stay cached, so
cold numbers are a lower bound on the cost of a cold disk. The
[result](restore-v1.macos-arm64.json) also holds twenty process starts per method.

| Input | Method | Archive bytes | Archive s | Warm restore s | Warm MB/s | Cold restore s | First output s | Peak restore MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 MiB | cm | 2,214,913 | 23.8 | 18.25–18.30 | 0.57 | 19.06–19.09 | 1.8 | 205 |
| 10 MiB | scope (v1) | 10,487,216 | 0.03 | 0.02–0.03 | 352 | 0.02–0.13 | 0.007 | 2 |
| 100 MiB | cm | 16,266,068 | 250.7 | 181.4–188.5 | 0.58 | 178.4–184.5 | 1.9 | 230 |
| 100 MiB | scope (v1) | 104,872,016 | 0.11 | 0.08–0.11 | 1,114 | 0.16–0.67 | 0.008 | 2 |
| 10 MiB, generated | scope (v1) | 83,376 | 0.05 | 0.03–0.04 | 283 | 0.04–0.28 | 0.008 | 2 |
| 100 MiB, generated | scope (v1) | 833,616 | 0.20 | 0.18–0.22 | 484 | 0.16–0.28 | 0.008 | 2 |

The [generated rows](restore-scope-control-v1.macos-arm64.json) time version 1's Scope
blocks on output of the generator in
[performance-development.md](../../docs/performance-development.md). No natural file
measured here contains such blocks, so these rows say nothing about storage.

`cm` is 17 times too slow for the goal of 10 MB/s. The [fast method](../fast-model/README.md)
was built for that reason. Version 1 is far quicker because it stores these files
literally and saves nothing. The first output of
`cm` waits for a whole 1 MiB frame, since a frame is checked before it is written.
Starting the process and verifying an empty archive takes 6 ms with either method.

## Limits and negative results

- **Speed.** Restoring takes 3,200 to 3,400 instructions per bit on three Canterbury
  files. 10 MB/s are out of reach for this method;
  link-time optimisation and single-unit builds changed nothing.
- **Restoring costs as much as archiving**, in time and in memory. This suits
  archives that are read rarely.
- **Incompressible frames** are stored with a few bytes of overhead, but still cost
  the full model time.
- **Small files** archive more slowly per byte, because the encoder first tries
  several record layouts on a sample. That takes 3.5 times the instructions of
  restoring on `alice29.txt` (152 KB) and 1.3 times on `kennedy.xls` (1 MB). No cheap
  rule skipped these trials safely: `kennedy.xls` looks 24% worse as records until
  its row length is known.
- **Ideas that did not pay on development data** and were left out: a chain of
  refinement stages, match length as a direct mixer input, a second linear
  predictor, a weight set chosen by the expected byte, separate learning rates per
  frame type, learned starting weights and 8-byte samples. Frames smaller than 1 MiB
  cost up to 6.7% on `kennedy.xls`.
- One host was measured. The tests compare archive digests on every hosted platform.

## Reproduce

The files are not stored in this repository. Download them from the addresses in the
manifests; `measure.py` refuses files with other digests. It needs macOS and the
compared programs. `--methods` limits the run to some of them, for example
`--methods soul-cm xz-9e`. Version 0.3.1 writes the same archives as the scored build.

```sh
cargo build --release --locked
python3 benchmarks/context-mixing/measure.py run target/release/soul-compress \
  benchmarks/context-mixing/heldout-silesia-v1.json SILESIA_DIR result.json \
  --source-commit 0.3.1 --zpaq ZPAQ
python3 benchmarks/context-mixing/measure.py table result.json
python3 benchmarks/context-mixing/restore.py target/release/soul-compress \
  benchmarks/context-mixing/heldout-silesia-v1.json SILESIA_DIR restore.json \
  --source-commit 0.3.1
```
