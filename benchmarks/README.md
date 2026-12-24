# Measurements

| Folder or file | Method | Contents |
| --- | --- | --- |
| [fast-model/](fast-model/README.md) | `fast` | 26 everyday files that were not used for tuning, and 50 that were |
| [context-mixing/](context-mixing/README.md) | `cm` | The Silesia corpus, which was not used for tuning, and the same 50 other files |
| [canterbury/](canterbury/README.md) | `scope` | The Canterbury corpus with version 0.1.0. The method saves nothing on it |
| [external-development-v1.json](external-development-v1.json) and its [result](external-development-v1.macos-arm64.json) | `scope` | Five small files with version 0.1.0. Again no saving |
| [Speed of the first version](../docs/performance-development.md) | `scope` | Generated data only |

The JSON lists name every file with its address, size and SHA-256 digest. The files themselves are not stored here. Every program checks the digests before it measures. The results are kept as they were recorded.

## The order of the steps

The files were chosen before the methods were tuned, and each build was fixed before it was scored. These commits in the [history](https://github.com/yochaiak/soul-compress/commits/main) show it. The times are those of the author's computer in December 2026, and nobody else watched.

| Step | `cm` | `fast` |
| --- | --- | --- |
| Files chosen | 23 December, 12:59: *Freeze the held-out Silesia manifest before tuning context mixing* | 24 December, 09:44: *Freeze a new held-out set for the fast method* |
| Build fixed | 23 December, 19:29: *Freeze the context-mixing candidate before the held-out evaluation* | 24 December, 10:35: *Record the frozen candidate of the fast method before scoring* |
| Result recorded | 23 December, 21:10: *Record the single held-out Silesia evaluation of the frozen candidate* | 24 December, 14:31: *Report the held-out result of the fast method* |

The commit hashes inside the records are from an earlier copy of this history. The contents and times are the same, but the hashes changed before the repository was published.

You can check the results. Version 0.3.1 writes the same archives as the measured builds, so the recorded SHA-256 digests of the archives must come out again.
