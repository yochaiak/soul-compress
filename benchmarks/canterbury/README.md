# Canterbury corpus with version 0.1.0

This page records the first version, which had only the method now called `scope`. It was the default up to version 0.3.0, and its archives have not changed. **It saves nothing on ordinary files.** For the two later methods, see the reports on [`fast`](../fast-model/README.md) and [`cm`](../context-mixing/README.md).

The 11 files have 2,810,784 bytes together. SOUL Compress stored all of them unchanged. Its archives had 2,811,401 bytes, 0.022% more than the files. Those of `xz` had 492,276 bytes, so the archives of SOUL Compress were 5.7 times as large.

## Where the files come from

The University of Canterbury chose these 11 files. Its own site answered with an error (HTTP 503) when they were needed, so they come from two public copies on GitHub, each fixed to one commit. The two copies were identical, and every file has the size that the university lists. The comparison downloaded each file again and checked its recorded SHA-256 digest before it measured.

The site still does not answer reliably. These links lead to copies in the Internet Archive:

- [The university's list of the files](https://web.archive.org/web/20261206153137/https://corpus.canterbury.ac.nz/descriptions/)
- [Arnold and Bell: how the files were chosen](https://web.archive.org/web/20250813034728/https://corpus.canterbury.ac.nz/research/corpus.pdf)
- [Powell: the files had to be in the public domain](https://web.archive.org/web/20261013153741/https://corpus.canterbury.ac.nz/research/evaluate.pdf)

This repository holds the results, the digests, and the versions and options of all programs, but not the files. Whether each single file may be passed on was not examined.

The comparison ran SOUL Compress 0.1.0 on `macOS-26.2-arm64-arm-64bit`. The SHA-256 digest of its executable is `7ad6419effffd0cfb687701487bcb736e237675cf346957b1e13db41fe5b5ac7`. The manifest also names commits of a history that [is not public](../README.md#what-you-cannot-check-here).

The [manifest](canterbury-development-v1.json) lists the files. Its SHA-256 digest is `27a2cd35b97533fecaef92750d52ec0c834edd1b9a68ebb12d384e522087f3f9`. The [results](canterbury-comparison-0.1.0.macos-arm64.json) hold every check and every time.

## All files together

| Program | Bytes of all archives | Saved |
| --- | ---: | ---: |
| SOUL Compress 0.1.0 | 2,811,401 | -0.0220% |
| xz | 492,276 | 82.4862% |
| bzip2 | 540,059 | 80.7862% |
| brotli | 565,498 | 79.8811% |
| zstd | 633,153 | 77.4741% |
| gzip | 731,086 | 73.9900% |
| lz4 | 1,229,454 | 56.2594% |
| the files themselves | 2,810,784 | 0.0000% |

The other programs ran with moderate options, such as `xz -6` and `zstd -3`. The smallest archive of each file, chosen afterwards, gives 450,092 bytes: `brotli` for 3 files, `bzip2` for 5 and `xz` for 3.

## Each file

The last column compares SOUL Compress with the smallest archive of the others. A negative number means that SOUL Compress needed more space: -200% is three times the size.

| File | Bytes | SOUL Compress | Smallest other | Its bytes | Advantage |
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

SOUL Compress and the six other programs restored every file exactly. Every time in the results comes from a single run, including the start of the program. SOUL Compress also waits until its output is stored on the disk, and the others do not, so the times are not a fair comparison.

To repeat the comparison with the current version, use Python 3.11 or newer:

```sh
cargo build --release --locked
python3 -B tools/compare.py target/release/soul-compress benchmarks/canterbury/canterbury-development-v1.json
```

The tool downloads the files, checks them against their recorded size and digest and compares SOUL Compress with every program of the table that is installed.
