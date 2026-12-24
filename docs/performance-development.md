# Warm CLI performance on two development controls

Measured commit `89223c891f587089cd00085c3b4b785cdec71e29` built with Rust
1.97.1 in release mode. Host was an Apple M4 Pro with 24 GiB RAM, macOS
26.2 (25C56), and local APFS storage. Each CLI command ran in a fresh
process with one codec thread.

| Input | Source bytes | Complete archive bytes | Saved | Encode median ms (range) | Decode median ms (range) | Encode / decode MB/s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Generated Scope, 1 MiB | 1,048,576 | 8,352 | 99.2035% | 9.880 (8.514–10.272) | 8.892 (8.530–9.581) | 106.1 / 117.9 |
| Pseudorandom literal, 1 MiB | 1,048,576 | 1,048,736 | −0.0153% | 7.882 (7.553–14.730) | 7.798 (7.536–8.686) | 133.0 / 134.5 |
| Generated Scope, 10 MiB | 10,485,760 | 83,376 | 99.2049% | 27.813 (25.319–32.881) | 22.447 (20.522–67.733) | 377.0 / 467.1 |
| Pseudorandom literal, 10 MiB | 10,485,760 | 10,487,216 | −0.0139% | 14.949 (13.339–16.263) | 14.111 (12.943–16.129) | 701.4 / 743.1 |

Peak RSS was 1,687,552 bytes (1.61 MiB) in each of 24 separate macOS
`/usr/bin/time -l` process measurements. The two 1 MiB archives used 16
blocks each, and the two 10 MiB archives used 160 blocks each. All Scope
blocks used the Engine representation. Every pseudorandom block used the
literal fallback and paid the complete header, block and footer cost.

Each workload had one warm-up pair, nine end-to-end timed pairs, and three
separately instrumented RSS pairs. Elapsed wall time includes process launch,
file reads, checksums, writes, output synchronization and publication.
Throughput divides original bytes by median elapsed seconds in decimal MB/s.
Every pair restored the source byte-for-byte, and all archives for each input
were byte-identical. These are single-host warm development measurements on
a known generator and a pseudorandom control. Cold-cache, concurrent
and held-out data performance remain open.

**Note of 24 December 2026.** This page records the first archive version. For
version 0.2.0, held-out files and restores with a cold cache were measured, see
the [benchmark report](../benchmarks/context-mixing/README.md).

## Reproduction

From the measured commit, build `cargo build --release --locked --offline`
after installing Rust 1.97.1 and fetching the dependencies. Run the following
with Python 3.11 on macOS. The existing Python verifier supplies the
independent Scope fixture generator.

```python
from pathlib import Path
import random
import re
import runpy
import statistics
import subprocess
import tempfile
import time

replay = runpy.run_path("tests/independent_decoder.py")["replay_scope"]
binary = Path("target/release/soul-compress").resolve()
with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    original, archive, restored = (root / name for name in
                                   ("source.bin", "archive.soul", "restored.bin"))
    for size in (1 << 20, 10 << 20):
        for seed in (173, 4173):
            scoped = seed == 173
            rng = random.Random(seed)
            raw = bytes(rng.getrandbits(8) for _ in range(size // 128 if scoped else size))
            data = replay(raw, size // 16) if scoped else raw
            original.write_bytes(data)
            durations = {"compress": [], "decompress": []}
            rss = {"compress": [], "decompress": []}
            expected = None
            for iteration in range(13):
                timed_rss = iteration >= 10
                prefix = ["/usr/bin/time", "-l"] if timed_rss else []
                for verb, source, target in (("compress", original, archive),
                                             ("decompress", archive, restored)):
                    start = time.perf_counter_ns()
                    result = subprocess.run(prefix + [str(binary), verb, str(source), "-o", str(target)],
                                            check=True, capture_output=True, text=True)
                    elapsed = (time.perf_counter_ns() - start) / 1e6
                    if timed_rss:
                        rss[verb].append(int(re.search(r"(\d+)\s+maximum resident set size",
                                                       result.stderr)[1]))
                    elif iteration:
                        durations[verb].append(elapsed)
                    if verb == "compress":
                        actual = archive.read_bytes()
                        if expected is None:
                            expected = actual
                        assert actual == expected
                    else:
                        assert restored.read_bytes() == data
                archive.unlink()
                restored.unlink()
            print("scope" if scoped else "literal", size, len(expected),
                  {verb: (statistics.median(samples), min(samples), max(samples))
                   for verb, samples in durations.items()}, rss)
```
