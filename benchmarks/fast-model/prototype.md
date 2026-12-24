# The fast method

`--method fast` writes [archive version 3](../../docs/FORMAT.md). This directory holds
its measurements.

- [`heldout-everyday-v1.json`](heldout-everyday-v1.json) fixes 26 files that were never
  used for tuning, the commands and the scoring. The evaluation has not been run yet.
- [`measure.py`](measure.py) downloads and checks the files, runs every method and
  prints the tables.
- The note below describes the prototype that came before the format. Its numbers are
  not those of the product.

## Development note: what speed costs

**Development data and a prototype.** The model below was designed and tuned on
these same files, so the table shows a trade-off, not a generalization claim. The
prototype has no file format and cannot be reached from the command line. A frozen
build on a new held-out set has to confirm any of it.

### The curve

50 real files, 97,608,824 bytes: Canterbury and the two further development sets of
[context-mixing](../context-mixing/README.md). One thread, one block per file.

| Method | Bytes | Against `xz -9e` | Archive MB/s | Restore MB/s | Memory MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Version 2, level 4 | 16,767,137 | -27.4% | 0.41 | 0.56 | 231 |
| Prototype, 16 contexts and 7 runs | 18,416,384 | -20.2% | 6.2 | 5.4 | 20 |
| Prototype, 8 contexts and 7 runs | 18,983,808 | -17.8% | 10.6 | 9.5 | 8 |
| **Prototype, 8 contexts and 3 runs** | **19,094,680** | **-17.3%** | **12.8** | **11.5** | **8** |
| Prototype, 4 contexts and 3 runs | 19,812,244 | -14.2% | 17.5 | 14.2 | 6 |
| `7z` PPMd, order 8, 192 MB | 22,681,192 | -1.7% | 10.6 | 9.5 | 121 |
| `xz -9e` | 23,082,268 | | 2.9 | 76 | 210 |
| `zstd -19` | 24,554,298 | +6.4% | 3.5 | 223 | 92 |
| `bzip2 -9` | 26,083,090 | +13.0% | 18.7 | 43 | 8 |

The goal of 10 MB/s on one thread, clearly below `xz -9e`, is within reach. The marked
row archives 31 times and restores 21 times as fast as version 2, for 14% more bytes.
Restoring stays 7 times slower than `xz` and 19 times slower than `zstd`. This is the
speed class of PPMd.

### What the numbers leave out

- **The choice of contexts is not in the archive time.** It came from a slow offline
  search per file, on the middle 3 MB of each file. The evidence tables were fitted on
  the same excerpts. A product needs a quick choice, which will cost size, time or
  both.
- **The tables are not in the sizes.** Stored plainly they would add 0.6 to 1.9 KB per
  file, 0.2% to 0.5% in total. A compact form is planned.
- Memory of the prototype is its tables alone. Input and output are held besides.
- The prototype was timed inside one process, best of three. The other rows are single
  runs of whole commands, including process start and file output.
- Apple M4 Pro on mains power, shared with other work: load average 14 to 53 for the
  prototype, 41 to 108 for the other rows. Speeds should be read as rough.

All restorations were exact. Portable integer code and NEON gave identical archives
for all four shapes, checked on excerpts of all 50 files (43,909,256 bytes).

### Where the speed comes from

- Half bytes instead of bits: two predictions per byte, each over 16 values at once.
- Each context keeps a 5-bit state per value. Fixed tables turn states into evidence,
  and only the weights that add it up learn from every symbol.
- The slots for the second half of a byte lie next to the slot for the first, mostly in
  the same cache line.
- While restoring, the processor goes on with the likeliest value and corrects itself
  when the decoded one differs. That raised restoring from 8.9 to 10.7 MB/s for 8
  contexts and 3 runs without changing the archive.

### What did not help

- Restoring two blocks alternately on one thread: faster than one before the previous
  change, slower or equal after it, and it needs two blocks. Removed.
- More contexts in the same memory: with 4 MiB of slots, 16 contexts were no better
  than 8 in a simulation. They pay with 16 MiB, at half the speed.
- A first version measured learning against a probability that can never reach one. The
  weights grew without limit on very regular data, and one archive doubled in size.

**0 B of this saving is attributable to SOUL Engine.**
