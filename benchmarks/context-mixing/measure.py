#!/usr/bin/env python3
"""Measure the context-mixing method and conventional compressors on a frozen corpus.

`run` checks every input against its manifest, runs one single-threaded process
at a time and compares every restored file with its source. `table` prints the
results as Markdown. Peak memory and times come from macOS `/usr/bin/time -l`.
"""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
from statistics import median
import subprocess
import tempfile
import time

CANDIDATE = "soul-cm"
GENERAL = ["xz-9e", "zstd-19", "zstd-22-long", "brotli-11-lw24", "bzip2-9"]
REFERENCES = ["7z-ppmd", "zpaq-m5"]
STREAMS = {
    "xz-9e": (["xz", "-9e", "--threads=1", "-c"], ["xz", "-dc", "--threads=1"]),
    "zstd-19": (["zstd", "-q", "-19", "--single-thread", "-c"], ["zstd", "-q", "-dc"]),
    "zstd-22-long": (
        ["zstd", "-q", "--ultra", "-22", "--long=27", "--single-thread", "-c"],
        ["zstd", "-q", "-dc", "--long=27"],
    ),
    "brotli-11-lw24": (
        ["brotli", "-q", "11", "--large_window=24", "-c"],
        ["brotli", "-dc", "--large_window=24"],
    ),
    "bzip2-9": (["bzip2", "-9", "-c"], ["bzip2", "-dc"]),
}
LADDER = [0, 1, 3, 5, 10, 20, 30, 50]


def sha256(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def timed(command, cwd, output=None):
    """Run a command and return its wall and CPU seconds and its peak resident bytes."""
    with tempfile.TemporaryFile() as errors:
        sink = open(output, "wb") if output else open(os.devnull, "wb")
        with sink:
            start = time.perf_counter()
            done = subprocess.run(["/usr/bin/time", "-l", *map(str, command)], cwd=cwd,
                                  stdin=subprocess.DEVNULL, stdout=sink, stderr=errors)
            wall = time.perf_counter() - start
        errors.seek(0)
        text = errors.read().decode(errors="replace")
    if done.returncode:
        raise RuntimeError(f"{command} failed: {text[:500]}")
    clock = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", text)
    peak = re.search(r"(\d+)\s+maximum resident set size", text)
    return {
        "wall_seconds": round(wall, 4),
        "cpu_seconds": round(float(clock[2]) + float(clock[3]), 2),
        "peak_rss_bytes": int(peak[1]),
        "load_1m": round(os.getloadavg()[0], 1),
    }


class Methods:
    def __init__(self, args):
        self.candidate = args.candidate.resolve()
        self.level = args.level
        self.zpaq = args.zpaq.resolve() if args.zpaq else None

    def encode(self, method, source, work):
        archive = work / "archive"
        if method == CANDIDATE:
            command = [self.candidate, "compress", source, "-o", archive, "--method", "cm",
                       "--level", self.level]
            return archive, timed(command, work)
        if method == "7z-ppmd":
            archive = work / "archive.7z"
            command = ["7z", "a", "-m0=PPMd:o=8:mem=192m", "-mmt=off", "-mtm=off", archive, source]
            return archive, timed(command, work)
        if method == "zpaq-m5":
            archive = work / "archive.zpaq"
            command = [self.zpaq, "a", archive, source.name, "-m5", "-t1"]
            return archive, timed(command, source.parent)
        return archive, timed([*STREAMS[method][0], source], work, archive)

    def decode(self, method, archive, source, work):
        restored = work / "restored"
        if method == CANDIDATE:
            return restored, timed([self.candidate, "decompress", archive, "-o", restored], work)
        if method == "7z-ppmd":
            return restored, timed(["7z", "x", "-so", archive], work, restored)
        if method == "zpaq-m5":
            folder = work / "extracted"
            folder.mkdir()
            return folder / source.name, timed([self.zpaq, "x", archive, "-t1"], folder)
        return restored, timed([*STREAMS[method][1], archive], work, restored)


def versions(args):
    def first_line(*command):
        done = subprocess.run(command, capture_output=True, text=True)
        lines = (done.stdout + done.stderr).strip().splitlines()
        return next((line.strip() for line in lines if line.strip()), "")

    found = {name: first_line(name, "--version") for name in ("xz", "zstd", "brotli")}
    found["bzip2"] = first_line("bzip2", "--help")
    found["7z"] = first_line("7z")
    if args.zpaq:
        found["zpaq"] = {"version": first_line(str(args.zpaq)), "sha256": sha256(args.zpaq)}
    return found


def run(args):
    if args.output.exists():
        raise SystemExit(f"{args.output} exists; results are never overwritten")
    manifest = json.loads(args.manifest.read_text())
    entries = manifest["files"]
    names = args.methods or [CANDIDATE, *GENERAL, *REFERENCES]
    for entry in entries:
        path = args.corpus / entry["file"]
        if path.stat().st_size != entry["bytes"] or sha256(path) != entry["sha256"]:
            raise SystemExit(f"{path} does not match its manifest")
    report = {
        "version": 1,
        "corpus": manifest["corpus"],
        "manifest_sha256": sha256(args.manifest),
        "started_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "candidate": {
            "source_commit": args.source_commit,
            "sha256": sha256(args.candidate),
            "level": args.level,
        },
        "host": {
            "system": platform.platform(),
            "machine": platform.machine(),
            "processor": subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"],
                                        capture_output=True, text=True).stdout.strip(),
            "logical_cpus": os.cpu_count(),
            "uptime_at_start": subprocess.run(["uptime"], capture_output=True, text=True)
            .stdout.strip(),
        },
        "tools": versions(args),
        "repeats": args.repeats,
        "files": {entry["file"]: {"bytes": entry["bytes"], "methods": {}} for entry in entries},
    }
    methods = Methods(args)
    for repeat in range(args.repeats):
        for entry in entries:
            source = (args.corpus / entry["file"]).resolve()
            source.read_bytes()
            for name in names:
                with tempfile.TemporaryDirectory(dir=args.work) as folder:
                    work = Path(folder).resolve()
                    archive, encoded = methods.encode(name, source, work)
                    restored, decoded = methods.decode(name, archive, source, work)
                    if sha256(restored) != entry["sha256"]:
                        raise RuntimeError(f"{name} changed {entry['file']}")
                    size, digest = archive.stat().st_size, sha256(archive)
                results = report["files"][entry["file"]]["methods"].setdefault(
                    name, {"archive_bytes": size, "archive_sha256": digest, "exact": True,
                           "encode": [], "decode": []})
                if name == CANDIDATE and results["archive_sha256"] != digest:
                    raise RuntimeError(f"archives of {entry['file']} differ between runs")
                if results["archive_bytes"] != size:
                    results.setdefault("other_archive_bytes", []).append(size)
                results["encode"].append(encoded)
                results["decode"].append(decoded)
            print(f"[{repeat + 1}/{args.repeats}] {entry['file']}: " + " ".join(
                f"{name}={report['files'][entry['file']]['methods'][name]['archive_bytes']}"
                for name in names), flush=True)
    report["host"]["uptime_at_end"] = subprocess.run(
        ["uptime"], capture_output=True, text=True).stdout.strip()
    report["finished_utc"] = datetime.now(timezone.utc).isoformat(timespec="seconds")
    args.output.write_text(json.dumps(report, indent=1) + "\n")


def table(args):
    report = json.loads(args.result.read_text())
    files = report["files"]
    names = list(next(iter(files.values()))["methods"])
    general = [name for name in names if name in GENERAL]
    size = {name: {file: files[file]["methods"][name]["archive_bytes"] for file in files}
            for name in names}
    total = {name: sum(size[name].values()) for name in names}
    raw = sum(entry["bytes"] for entry in files.values())

    def row(*cells):
        print("| " + " | ".join(str(cell) for cell in cells) + " |")

    row("File", "Input", *names, "against best general")
    row("---", *["---:"] * (len(names) + 2))
    wins = 0
    for file, entry in files.items():
        best = min(size[name][file] for name in general)
        wins += size[CANDIDATE][file] < best
        row(file, f"{entry['bytes']:,}", *(f"{size[name][file]:,}" for name in names),
            f"{100 * (size[CANDIDATE][file] / best - 1):+.1f}%")
    best = min(total[name] for name in general)
    row("**Total**", f"{raw:,}", *(f"{total[name]:,}" for name in names),
        f"{100 * (total[CANDIDATE] / best - 1):+.1f}%")
    print()
    row("Method", "Archive bytes", "Bits per byte", "SOUL is smaller by", "Files won by SOUL",
        "Encode MB/s", "Decode MB/s", "Peak encode MiB", "Peak decode MiB")
    row("---", *["---:"] * 8)
    for name in names:
        results = [files[file]["methods"][name] for file in files]

        def speed(phase):
            return raw / 1e6 / sum(median(r["wall_seconds"] for r in result[phase])
                                   for result in results)

        def peak(phase):
            return max(r["peak_rss_bytes"] for result in results for r in result[phase]) / 2**20

        won = sum(size[CANDIDATE][file] < size[name][file] for file in files)
        ours = name == CANDIDATE
        row(name, f"{total[name]:,}", f"{8 * total[name] / raw:.3f}",
            "" if ours else f"{100 * (1 - total[CANDIDATE] / total[name]):.1f}%",
            "" if ours else f"{won} of {len(files)}",
            f"{speed('encode'):.2f}", f"{speed('decode'):.2f}",
            f"{peak('encode'):.0f}", f"{peak('decode'):.0f}")
    minimum = sum(min(size[name][file] for name in general) for file in files)
    saving = 100 * (1 - total[CANDIDATE] / best)
    reached = [step for step in LADDER if saving >= step]
    print(f"\nPrimary comparison: {total[CANDIDATE]:,} against {best:,} bytes, {saving:.2f}% smaller. "
          f"Ladder steps reached: {', '.join(f'{step}%' if step else 'parity' for step in reached)}. "
          f"Smaller than every general-purpose command on {wins} of {len(files)} files, and "
          f"{100 * (1 - total[CANDIDATE] / minimum):.2f}% smaller than the sum of their per-file "
          f"minima ({minimum:,}).")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    measure = commands.add_parser("run")
    measure.add_argument("candidate", type=Path)
    measure.add_argument("manifest", type=Path)
    measure.add_argument("corpus", type=Path, help="directory holding the manifest's files")
    measure.add_argument("output", type=Path)
    measure.add_argument("--source-commit", required=True)
    measure.add_argument("--level", default="4")
    measure.add_argument("--repeats", type=int, default=1)
    measure.add_argument("--zpaq", type=Path)
    measure.add_argument("--work", type=Path, help="directory for temporary archives")
    measure.add_argument("--methods", nargs="*")
    show = commands.add_parser("table")
    show.add_argument("result", type=Path)
    args = parser.parse_args()
    run(args) if args.command == "run" else table(args)


if __name__ == "__main__":
    main()
