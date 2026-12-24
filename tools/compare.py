"""Compare full archive sizes and warm process timings on a frozen manifest."""

import argparse
import hashlib
import json
import platform
import shutil
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path


BASELINES = {
    "gzip": (["-n", "-6", "-c"], ["-dc"]),
    "lz4": (["-1", "-c"], ["-dc"]),
    "zstd": (["-q", "-3", "-c"], ["-q", "-dc"]),
    "brotli": (["-q", "5", "-c"], ["-dc"]),
    "xz": (["-6", "--threads=1", "-c"], ["-dc"]),
    "bzip2": (["-6", "-c"], ["-dc"]),
}


def digest(path):
    checksum = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(128 * 1024):
            checksum.update(chunk)
    return checksum.hexdigest()


def fetch(row, path):
    if not path.exists():
        with urllib.request.urlopen(row["url"], timeout=30) as response:
            with path.open("xb") as output:
                while chunk := response.read(128 * 1024):
                    output.write(chunk)
                    if output.tell() > row["bytes"]:
                        raise ValueError(f"download exceeded frozen size for {path.name}")
    if (path.stat().st_size, digest(path)) != (row["bytes"], row["sha256"]):
        raise ValueError(f"input differs from manifest: {path.name}")


def timed(command, source=None, destination=None):
    start = time.perf_counter()
    if destination is None:
        subprocess.run(command, stdout=subprocess.DEVNULL, check=True)
    else:
        with source.open("rb") as stdin, destination.open("xb") as stdout:
            subprocess.run(command, stdin=stdin, stdout=stdout, check=True)
    return time.perf_counter() - start


def version(command):
    result = subprocess.run(
        [command, "--version"], stdin=subprocess.DEVNULL, text=True, errors="replace",
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False,
    )
    return next((line for line in result.stdout.splitlines() if line.strip()), "unknown")


def exact(source, restored):
    with source.open("rb") as left, restored.open("rb") as right:
        while True:
            chunk = left.read(128 * 1024)
            if chunk != right.read(128 * 1024):
                raise ValueError(f"round trip differs: {source.name}")
            if not chunk:
                return


def measure(binary, row, source, scratch, installed):
    size = source.stat().st_size
    archive = scratch / "archive"
    restored = scratch / "restored"
    encode = timed([binary, "compress", source, "-o", archive, "--method", "scope"])
    decode = timed([binary, "decompress", archive, "-o", restored, "--max-output", str(size)])
    exact(source, restored)
    archive_size = archive.stat().st_size
    archive.unlink()
    restored.unlink()
    baseline_results = {"raw": {"archive_bytes": size, "exact": True}}
    for name, (program, pack, unpack) in installed.items():
        encode_base = timed([program, *pack], source, archive)
        decode_base = timed([program, *unpack], archive, restored)
        exact(source, restored)
        baseline_results[name] = {
            "archive_bytes": archive.stat().st_size,
            "encode_seconds": encode_base,
            "decode_seconds": decode_base,
            "exact": True,
        }
        archive.unlink()
        restored.unlink()
    best = min(baseline_results, key=lambda key: baseline_results[key]["archive_bytes"])
    best_bytes = baseline_results[best]["archive_bytes"]
    return {
        "file": row["file"], "sha256": row["sha256"], "original_bytes": size,
        "archive_bytes": archive_size, "savings": 1 - archive_size / size if size else None,
        "best_baseline": best, "advantage": 1 - archive_size / best_bytes if best_bytes else None,
        "encode_seconds": encode, "decode_seconds": decode,
        "encode_MB_per_second": size / encode / 1e6,
        "decode_MB_per_second": size / decode / 1e6,
        "exact": True, "baselines": baseline_results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    binary = str(args.binary.resolve(strict=True))
    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    installed = {}
    for name, (pack, unpack) in BASELINES.items():
        if program := shutil.which(name):
            installed[name] = (program, pack, unpack)
    results = {
        "manifest_sha256": digest(args.manifest),
        "platform": platform.platform(),
        "machine": platform.machine(),
        "binary": version(binary),
        "binary_sha256": digest(Path(binary)),
        "timing": "one warm end-to-end run, including process launch and file I/O",
        "methods": {
            name: {"version": version(program), "encode_args": pack, "decode_args": unpack}
            for name, (program, pack, unpack) in installed.items()
        },
        "missing_methods": sorted(BASELINES.keys() - installed.keys()),
        "files": [],
    }
    with tempfile.TemporaryDirectory(prefix="soul-compress-compare-") as directory:
        root = Path(directory)
        scratch = root / "scratch"
        scratch.mkdir()
        for index, row in enumerate(manifest["files"]):
            source = root / str(index)
            fetch(row, source)
            results["files"].append(measure(binary, row, source, scratch, installed))
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
