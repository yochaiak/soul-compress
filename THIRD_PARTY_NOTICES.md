# Third-party notices

The [Cargo lockfile](Cargo.lock) records the exact source versions. The
experimental source kit includes those sources and Cargo's relative source
replacement configuration under `.cargo/config.toml`. The kit inventory
records the originating commit and hashes of the shipped files.

| Source | Locked version | License and attribution |
| --- | --- | --- |
| SOUL Engine `soul-runtime` | 0.3.1 at `6f0b14dcd1c9d95f8560e614985d11563474fa37` | Original software by Yochai Akoka, AGPL-3.0-only. [Source and license](https://github.com/yochaiak/soul-engine/tree/v0.3.1), [upstream rights and credit](https://github.com/yochaiak/soul-engine/blob/v0.3.1/RIGHTS.md) |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0. Keep both original license files in `vendor/crc32fast-1.5.6/`. [Versioned source](https://crates.io/crates/crc32fast/1.5.6) |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0. Keep both original license files in `vendor/cfg-if-1.0.5/`. [Versioned source](https://crates.io/crates/cfg-if/1.0.5) |

The [AGPL-3.0 text](LICENSE) is identical to the Engine release's software
license. Original Engine documentation included with the runtime package
is attributed to Yochai Akoka under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Keep these notices, the license texts and the vendored sources together
when redistributing the source kit.

The source kit contains Rust source. Build using a separately installed
Rust/Cargo toolchain and host linker. A shipped executable also needs a
distribution review of notices for the actual target and linked Rust
toolchain components.

## Producing and rebuilding the kit

Use Python 3.11 or newer, Git and Cargo on a checkout of the intended
version. Packaging may fetch the locked dependency sources.

```sh
python3.11 -B tools/source_kit.py ../SOUL-Compress-0.2.0-SOURCE.tar.gz --ref HEAD
```

Check the archive SHA-256 against the qualification record, then extract it
into an empty directory and enter `soul-compress`. With the Rust toolchain
already installed, the kit provides all Cargo dependencies for a build with
an empty `CARGO_HOME`.

```sh
cargo test --locked --offline --all-targets
cargo install --locked --offline --path . --root ./installed --no-track
python3 -B tests/independent_decoder.py self-test ./installed/bin/soul-compress
```

On Windows the executable path is `installed/bin/soul-compress.exe`.
