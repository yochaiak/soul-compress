# Third-party notices

SOUL Compress is built with three libraries. [Cargo.lock](Cargo.lock) fixes their exact versions. This repository does not contain their code. The source kit described below does, with the original licence files.

| Library | Version | Licence and origin |
| --- | --- | --- |
| `soul-runtime`, a part of SOUL Engine | 0.3.1, commit `6f0b14dcd1c9d95f8560e614985d11563474fa37` | Copyright Yochai Akoka, AGPL-3.0-only. [Source and licence](https://github.com/yochaiak/soul-engine/tree/v0.3.1), [rights and credit](https://github.com/yochaiak/soul-engine/blob/v0.3.1/RIGHTS.md) |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0. [Source](https://crates.io/crates/crc32fast/1.5.6). Both licence files are in `vendor/crc32fast-1.5.6/` of the source kit |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0. [Source](https://crates.io/crates/cfg-if/1.0.5). Both licence files are in `vendor/cfg-if-1.0.5/` of the source kit |

SOUL Compress uses the same [licence text](LICENSE) as SOUL Engine. The documents inside `soul-runtime` are by Yochai Akoka and available under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

If you pass on the source kit, keep these notices, the licence texts and the sources of the libraries together. If you pass on a built program, you also need the notices of the Rust standard library for its platform.

The files used for the measurements are not part of this repository or of the source kit. The lists in [benchmarks/](benchmarks/README.md) name their origins.

## The source kit

The source kit is an archive of this repository with the sources of all three libraries. It builds without internet access. `SOURCE-FILES.json` in it lists the commit and the SHA-256 digest of every file.

To make one, you need Git, Cargo and Python 3.11 or newer:

```sh
python3 -B tools/source_kit.py ../SOUL-Compress-0.3.1-SOURCE.tar.gz --ref HEAD
```

To use one, compare its SHA-256 digest with the one published beside it. Unpack it into an empty folder, open a terminal in `soul-compress` and run:

```sh
cargo test --locked --offline --all-targets
cargo install --locked --offline --path . --root ./installed --no-track
python3 -B tests/independent_decoder.py self-test ./installed/bin/soul-compress
```

You still need Rust 1.93 or newer and a linker. On Windows the program is `installed/bin/soul-compress.exe`.
