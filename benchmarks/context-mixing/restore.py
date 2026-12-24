#!/usr/bin/env python3
"""Measure single-thread restoration at streaming sizes on macOS.

Each input is a prefix of the manifest's files joined in order. Warm runs read
the archive and the executable beforehand. Cold runs use copies on a disk image
that is detached and attached again before every run, which drops their cached
pages; the image file itself may stay cached, since purging needs administrator
rights. Every restoration is compared with the input.
"""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
import time

MIB = 1 << 20
METHODS = {"cm": ["--method", "cm", "--level", "4"], "scope": ["--method", "scope"],
           "fast-1": ["--method", "fast", "--level", "1"],
           "fast-2": ["--method", "fast", "--level", "2"]}


def single(name):
    """Version 3 would use every core. Releases before it do not know the option."""
    return ["--threads", "1"] if name.startswith("fast") else []


def digest(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def prefix(corpus, manifest, size, target):
    left = size
    with open(target, "wb") as output:
        for entry in manifest["files"]:
            with open(corpus / entry["file"], "rb") as source:
                data = source.read(left)
            output.write(data)
            left -= len(data)
            if left == 0:
                return
    raise SystemExit("the corpus is smaller than the requested input")


def timed(command, folder):
    """Run a command that writes into an empty folder; report when its first output appears."""
    with tempfile.TemporaryFile() as errors:
        start = time.perf_counter()
        process = subprocess.Popen(["/usr/bin/time", "-l", *map(str, command)],
                                   stdout=subprocess.DEVNULL, stderr=errors)
        first = None
        while process.poll() is None:
            if first is None:
                for entry in os.scandir(folder):
                    try:
                        if entry.stat().st_size:
                            first = time.perf_counter() - start
                    except FileNotFoundError:
                        pass
            time.sleep(0.002 if first is None else 0.01)
        wall = time.perf_counter() - start
        errors.seek(0)
        text = errors.read().decode(errors="replace")
    if process.returncode:
        raise RuntimeError(f"{command} failed: {text[:500]}")
    seconds = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", text)
    return {
        "wall_seconds": round(wall, 4),
        "cpu_seconds": round(float(seconds[2]) + float(seconds[3]), 2),
        "first_output_seconds": None if first is None else round(first, 4),
        "peak_rss_bytes": int(re.search(r"(\d+)\s+maximum resident set size", text)[1]),
        "load_1m": round(os.getloadavg()[0], 1),
    }


def hdiutil(*arguments):
    subprocess.run(["hdiutil", *map(str, arguments)], check=True, capture_output=True)


def detach(mount):
    """Other processes may briefly keep a new volume busy."""
    for _ in range(20):
        if subprocess.run(["hdiutil", "detach", mount], capture_output=True).returncode == 0:
            return
        time.sleep(0.5)
    hdiutil("detach", "-force", mount)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--sizes", type=int, nargs="*", default=[10, 100], help="in MiB")
    parser.add_argument("--warm", type=int, default=3)
    parser.add_argument("--cold", type=int, default=2)
    parser.add_argument("--work", type=Path)
    parser.add_argument("--methods", nargs="*", choices=METHODS, default=["cm", "scope"])
    args = parser.parse_args()
    if args.output.exists():
        raise SystemExit(f"{args.output} exists; results are never overwritten")
    manifest = json.loads(args.manifest.read_text())
    report = {
        "version": 1,
        "input": f"Prefixes of the files of '{manifest['corpus']}' joined in manifest order",
        "manifest_sha256": digest(args.manifest),
        "started_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "candidate": {"source_commit": args.source_commit, "sha256": digest(args.candidate)},
        "host": {"system": platform.platform(), "machine": platform.machine(),
                 "uptime_at_start": subprocess.run(["uptime"], capture_output=True, text=True)
                 .stdout.strip()},
        "process_start": [],
        "inputs": [],
    }
    with tempfile.TemporaryDirectory(dir=args.work) as directory:
        root = Path(directory).resolve()
        out = root / "out"
        out.mkdir()

        def restore(binary, archive, expected, threads):
            result = timed([binary, "decompress", archive, "-o", out / "restored", *threads], out)
            if digest(out / "restored") != expected:
                raise RuntimeError("the restored bytes differ")
            (out / "restored").unlink()
            return result

        empty = root / "empty"
        empty.write_bytes(b"")
        for name in args.methods:
            options = [*METHODS[name], *single(name)]
            archive = root / f"empty.{name}"
            timed([args.candidate, "compress", empty, "-o", archive, *options], out)
            runs = [timed([args.candidate, "verify", archive, *single(name)], out)["wall_seconds"]
                    for _ in range(20)]
            report["process_start"].append({"method": name, "archive": "empty stream",
                                            "wall_seconds": sorted(runs)})
        for size in args.sizes:
            source = root / "source"
            prefix(args.corpus, manifest, size * MIB, source)
            expected = digest(source)
            entry = {"bytes": size * MIB, "sha256": expected, "methods": {}}
            for name in args.methods:
                options = [*METHODS[name], *single(name)]
                archive = root / f"{size}.{name}"
                encoded = timed([args.candidate, "compress", source, "-o", archive, *options], out)
                encoded.pop("first_output_seconds")
                result = {"archive_bytes": archive.stat().st_size, "encode": encoded,
                          "warm": [], "cold": []}
                for _ in range(args.warm):
                    archive.read_bytes()
                    args.candidate.read_bytes()
                    result["warm"].append(restore(args.candidate, archive, expected,
                                                  single(name)))
                image, mount = root / "cold.dmg", root / "mount"
                room = result["archive_bytes"] // MIB + 40
                hdiutil("create", "-size", f"{room}m", "-fs", "HFS+", "-volname", "cold", image)
                hdiutil("attach", image, "-mountpoint", mount, "-nobrowse")
                shutil.copy(archive, mount / "archive")
                shutil.copy(args.candidate, mount / "candidate")
                detach(mount)
                for _ in range(args.cold):
                    hdiutil("attach", image, "-mountpoint", mount, "-nobrowse")
                    try:
                        result["cold"].append(
                            restore(mount / "candidate", mount / "archive", expected, single(name)))
                    finally:
                        detach(mount)
                image.unlink()
                entry["methods"][name] = result
                warm = sorted(run["wall_seconds"] for run in result["warm"])[len(result["warm"]) // 2]
                print(f"{size} MiB {name}: {result['archive_bytes']} bytes, "
                      f"{size * MIB / 1e6 / warm:.2f} MB/s warm", flush=True)
            report["inputs"].append(entry)
            source.unlink()
    report["finished_utc"] = datetime.now(timezone.utc).isoformat(timespec="seconds")
    args.output.write_text(json.dumps(report, indent=1) + "\n")


if __name__ == "__main__":
    main()
