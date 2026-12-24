# SOUL Compress

SOUL Compress packs a file into less space and restores it exactly. It is a command-line program for macOS, Linux and Windows.

It learns the structure of a file while it reads it, and needs less space for what it can predict. Its archives are usually smaller than those of `xz` and `zstd`. Restoring them takes much longer.

Version 0.3.1 is the first public release. **The program and its archive format are an experiment. Keep your originals.**

## Is it for you?

It can help if you

- keep or send large files that are rarely opened, such as logs, databases, tables, maps, programs or source code
- care more about size than about time

Use another program if you

- restore files often. On one processor core, `zstd` restores about 70 times as fast and `xz` about 8 times
- need archives that other programs can open, or that must still open in ten years
- want to pack a folder. This program packs one file, so you would need `tar` first
- have files that are already compressed, such as photos, videos, ZIP files and most PDF files. There is almost nothing left to save

## How small and how fast

The test used 26 real files of 26 kinds, 451 MB together. They were chosen before the `fast` method was finished and were not used to improve it. Every program ran on one core of an Apple M4 Pro. Every file came back exactly.

| Command | Size of all archives | Against `xz -9e` | Speed of archiving / restoring | Memory for archiving / restoring |
| --- | ---: | ---: | ---: | ---: |
| `soul-compress`, `--method fast` | 124.3 MB | 10.2% smaller | 11 / 11 MB/s | 42 / 40 MiB |
| `soul-compress`, `--method fast --level 2` | 121.0 MB | 12.6% smaller | 4.7 / 4.7 MB/s | 80 / 70 MiB |
| `soul-compress`, `--method cm` | 113.7 MB | 17.9% smaller | 0.3 / 0.3 MB/s | 249 / 226 MiB |
| `xz -9e` | 138.4 MB | | 2.9 / 86 MB/s | 479 / 48 MiB |
| `zstd -19` | 148.0 MB | 6.9% larger | 3.9 / 820 MB/s | 93 / 13 MiB |
| `zstd --ultra -22 --long=27` | 147.0 MB | 6.2% larger | 2.9 / 813 MB/s | 681 / 50 MiB |

- **Where `fast` wins:** its archives were smaller than those of `xz` for 22 of the 26 files, and than those of `zstd -19` for 23. It saved 49% against `xz` on a log, 29% on map data, about 20% on programs and databases, and 3% to 8% on plain text.
- **Where `fast` loses to `xz`:** an archive of related programs became 26% larger, a network capture 13%, a PDF 5% and a video 0.1%.
- **`cm` was smaller than `xz` for all 26 files,** but it needs between half an hour and an hour for 1 GB, in each direction.
- **More cores help `fast` with files above 8 MiB.** With ten cores it archived one file of 451 MB at 58 MB/s and restored it at 52 MB/s. That took 319 MiB of memory.
- **Other computers can be slower.** On rented servers one core restored only 3 to 6 MB/s.
- **Similar programs exist.** `zpaq -m5` belongs to the same family. It needed 122.2 MB here, at 0.3 MB/s and with 885 MiB of memory. Slower ones, such as paq8px and cmix, were not tested. Expect them to make smaller archives.

The reports show every file, every loss and the exact commands: [`fast`](benchmarks/fast-model/README.md) and [`cm`](benchmarks/context-mixing/README.md).

## Build and use it

You need [Rust](https://www.rust-lang.org/tools/install) 1.93 or newer. The first build needs internet access. Download or clone this repository, open a terminal in its folder and run three commands:

```sh
cargo build --release --locked
target/release/soul-compress compress FILE --method fast
target/release/soul-compress decompress FILE.soul -o RESTORED
```

The second command writes `FILE.soul` beside your file, and the third restores it under a new name. On Windows the program is `target\release\soul-compress.exe`. To call it from any folder, install it with `cargo install --locked --path .`

**Always choose a method.** Without `--method` the program uses `scope`, which makes ordinary files slightly larger. It is the default only because it came first.

| Command | What it does |
| --- | --- |
| `compress FILE` | Writes `FILE.soul`, or another file with `-o` |
| `decompress FILE.soul` | Restores `FILE` beside the archive, or another file with `-o` |
| `verify ARCHIVE`, `inspect ARCHIVE` | Reads and checks the whole archive and shows its sizes |
| `analyze FILE` | Shows how large the archive would be |
| `benchmark FOLDER` | Archives and checks every file in a folder and shows the times |

`soul-compress --help` lists all options.

## Good to know

**If you delete an original all the same,** run `verify` on its archive first. `compress` does not check its own result.

**The format can change.** Version 0.3.1 reads all archives that it writes. There is no promise that a later version will. Keep the program together with your archives. The [description of the format](docs/FORMAT.md) is complete, and [tests/](tests) holds a second reader in Python that was written from it.

**What an archive leaves out.** It holds the content of one file. It does not hold the name, the date, the owner, the permissions, access control lists or extended attributes.

**Who can read the results.** An archive gets the permissions of its original, and a restored file gets those of the archive. A file that only you can read stays private, also while the program works. New files belong to whoever runs the command. If the system refuses the group of the original, the group loses its access and the program tells you. On Windows, new files get the access rights of their folder.

Access control lists are not copied, and a folder can add its own to new files. If you use such lists, check who can read the output.

**Files that change.** If a file changes while `compress` reads it, the command fails and leaves no archive. It compares the size and the date before and after, and whether it is still the same file. It cannot see a change that keeps all of that.

**Nothing is overwritten.** If the output already exists, the command fails. A new file gets its name only when it is complete. This needs a disk with hard links. Many USB sticks use FAT or exFAT, which have none. The command then fails at once, and you can choose another disk with `-o`. After an interruption, a hidden file named `.soul-compress-*.tmp` can stay beside the output. You can delete it.

**Damage and limits.** Checksums find accidental damage, and a damaged archive is refused. They do not protect against somebody who changes an archive on purpose. Archives are not encrypted. Restoring stops at 64 GiB unless you set another limit with `--max-output BYTES`.

## The three methods

| | `fast` | `cm` | `scope`, the default |
| --- | --- | --- | --- |
| Use it for | Most files | The smallest archives | Nothing but `Scope` data of SOUL Engine |
| Levels | 1 or 2, normally 1 | 1 to 4, normally 4 | None |
| Cores | All, or `--threads N` | One | One |
| Memory | Up to 45 MiB for each core, 85 MiB at level 2 | 70 to 250 MiB, depending on the level | 2 MiB |
| Archive version | 3 | 2 | 1 |

`fast` and `cm` predict what comes next from what came before. They combine many predictions and learn from every mistake. What they predict well needs little space. Restoring repeats the same learning, so it takes as long as archiving.

`fast` works on pieces of 8 MiB and does not see that something repeats farther away. `xz -9` looks back 64 MiB, which explains the loss on related programs. Level 2 is usually smaller than level 1, but it was 39% larger on a 3D model and 9% larger on a log. The number of cores does not change an archive.

These ideas are published and known as context modelling and mixing. The code was written for this project, without code from other compressors.

## What SOUL Engine has to do with it

SOUL is a group of projects by Yochai Akoka. One of them is the library [SOUL Engine](https://github.com/yochaiak/soul-engine). Only `scope` uses it. **It contributes nothing to `fast` and `cm`.** All of their savings come from known methods and ordinary engineering. A [study of 80 public tables](https://github.com/yochaiak/soul-research/blob/main/reproductions/soul-compress-018/REPORT.md) also found no meaningful saving from the Engine.

`scope` recognises number sequences that the Engine itself produces. None of the ordinary files measured so far contained any. It stores everything else unchanged.

## Check it yourself

```sh
cargo test --locked
python3 tests/independent_decoder.py self-test target/release/soul-compress
```

The first command runs the tests. The second compares the program with the Python reader in both directions. GitHub runs both for every change, on Linux (x86-64 and ARM64), macOS (ARM64) and Windows (x86-64). [benchmarks/](benchmarks/README.md) explains how to repeat the measurements.

## Problems, licence and sources

If something goes wrong, open an issue in this repository. For a security problem, follow [SECURITY.md](SECURITY.md).

Copyright © 2026 Yochai Akoka. SOUL Compress is free software under the [GNU Affero General Public License, version 3 only](LICENSE). It comes without any warranty. [Third-party notices](THIRD_PARTY_NOTICES.md) names the libraries it uses and explains the source kit, which builds without internet access.
