# Measurements

| Folder or file | Method | Contents |
| --- | --- | --- |
| [fast-model/](fast-model/README.md) | `fast` | 26 everyday files that were not used for tuning, and 50 that were |
| [context-mixing/](context-mixing/README.md) | `cm` | The Silesia corpus, which was not used for tuning, and the same 50 other files |
| [canterbury/](canterbury/README.md) | `scope` | The Canterbury corpus with version 0.1.0. The method saves nothing on it |
| [external-development-v1.json](external-development-v1.json) and its [result](external-development-v1.macos-arm64.json) | `scope` | Five small files with version 0.1.0. Again no saving |
| [Speed of the first version](../docs/performance-development.md) | `scope` | Generated data only |

The JSON lists name every file with its address, size and SHA-256 digest. The files themselves are not stored here. Every program checks the digests before it measures. The results are kept as they were recorded.

## What you cannot check here

The commit hashes in these records belong to the time before this repository was published. That history is not public, so you cannot look them up. You also cannot check for yourself that the lists and the builds were fixed before the scoring. The records say so and give the times, but nobody else watched.

You can check the results. Version 0.3.1 writes the same archives as the measured builds, so the recorded SHA-256 digests of the archives must come out again.
